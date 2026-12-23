// node verify-preconnect.cjs <new release directory> [baseline directory]
// --burst compares back-to-back dials with a preconnect-capable baseline.
// --recovery compares a closing probe and a failed fresh dial with 0.1.24.
// Real TLS on loopback. Delay the first TLS flight by 60 ms, then every
// HTTP response by 20 ms. Never contact a subscription or public server.
'use strict';
const assert = require('node:assert/strict');
const {spawn, execFileSync} = require('node:child_process');
const {once} = require('node:events');
const {setTimeout: sleep} = require('node:timers/promises');
const fs = require('node:fs'), path = require('node:path'), os = require('node:os');
const net = require('node:net'), tls = require('node:tls'), crypto = require('node:crypto');
const local = '127.0.0.1', id = '97b1d4dc-73c1-4c55-8aad-964a9b7b6fc4';
const listen = async s => { s.listen(0, local); await once(s, 'listening'); return s.address().port; };
async function free() {
  const s = net.createServer(), port = await listen(s);
  await new Promise(resolve => s.close(resolve));
  return port;
}
const median = times => Math.round([...times].sort((a,b)=>a-b)[Math.floor(times.length/2)]);
const burst=process.argv.includes('--burst');
const recovery=process.argv.includes('--recovery');
const headers=process.argv.includes('--headers');
const largeHead='HTTP/1.1 204 No Content\r\nX-Test: '+'a'.repeat(12*1024)+'\r\n\r\n';
async function request(port) {
  const start = performance.now(), s = net.connect(port, local);
  s.setTimeout(3500, () => s.destroy(Error('request timeout')));
  try {
    await once(s, 'connect');
    s.write('CONNECT test.invalid:80 HTTP/1.1\r\nHost: test.invalid:80\r\n\r\n');
    let data = '', connected = false;
    for await (const part of s) {
      data += part.toString();
      if (!data.includes('\r\n\r\n')) continue;
      if (connected) {
        assert.match(data, /^HTTP\/1\.1 204 /);
        return performance.now() - start;
      }
      assert.match(data, /^HTTP\/1\.[01] 200 /);
      connected = true;
      data = '';
      s.write('GET /test HTTP/1.1\r\nHost: test.invalid\r\nConnection: close\r\n\r\n');
    }
    throw Error('closed before response');
  } finally { s.destroy(); }
}

async function run(dir, type, enabled, expectSpare, credentials, cwd, control=false) {
  const clients = new Set(), used = new Set(), peers = new Set();
  let count = 0, requests = 0, child, fixtureError, logs = '', holdNext=false, held;
  let closeProbe=false, rejectNext=false, slowNext=false;
  function track(s) {
    clients.add(s);
    s.on('error', () => s.destroy());
    s.on('close', () => clients.delete(s));
    return s;
  }
  const vless = type === 'vless';
  const prefix = vless
    ? Buffer.concat([Buffer.from([0]), Buffer.from(id.replaceAll('-',''),'hex'), Buffer.from([0,1,0,80,2,12]),Buffer.from("test.invalid")])
    : Buffer.concat([Buffer.from(crypto.createHash('sha224').update('fixture').digest('hex')+'\r\n'), Buffer.from([1,3,12]),Buffer.from("test.invalid"),Buffer.from([0,80,13,10])]);
  const peer = tls.createServer(credentials, s => {
    track(s);
    peers.add(s);
    s.on('close', () => peers.delete(s));
    let buf = Buffer.alloc(0), first = true;
    s.on('data', b => {
      used.add(s);
      buf = Buffer.concat([buf,b]);
      if (first) {
        if (buf.length < prefix.length) return;
        if (!buf.subarray(0,prefix.length).equals(prefix)) {fixtureError = Error("unexpected "+type+" header "+buf.subarray(0,prefix.length).toString("hex"));return s.destroy();}
        buf = buf.subarray(prefix.length);
        first = false;
        if (vless) s.write(Buffer.from([0,0]));
      }
      const end = buf.indexOf('\r\n\r\n');
      if (end < 0) return;
      if (!/^(GET|HEAD) \/test /.test(buf.toString())) {fixtureError=Error("invalid request");return s.destroy();}
      requests++;
      buf = buf.subarray(end+4);
      if(headers){s.write(largeHead);return}
      if(closeProbe){
        // A proxy can announce close but defer its FIN. Never issue a second HEAD.
        if(requests===3)s.write('HTTP/1.1 204 No Content\r\nCoNNection: upgrade, Close\r\n\r\n');
        return;
      }
      setTimeout(() => { if (!s.destroyed) s.write('HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n'); },20);
    });
  });
  const inner = await listen(peer);
  const gate = net.createServer(s => {
    track(s);
    count++;
    if(rejectNext){rejectNext=false;s.destroy();return}
    const wait=headers?0:slowNext?150:60;
    slowNext=false;
    if(holdNext){holdNext=false;held=s;return}
    setTimeout(() => {
      if (s.destroyed) return;
      const target = track(net.connect(inner,local));
      target.on('close',()=>s.destroy());
      s.on('close',()=>target.destroy());
      s.pipe(target).pipe(s);
    },wait);
  });
  try {
    const port = await listen(gate), mixed = await free(), ctl = await free();
    // Isolate the saved selector so every run starts on DIRECT.
    cwd = fs.mkdtempSync(path.join(cwd, 'session-'));
    const cfg = path.join(cwd,'fixture.yaml');
    const node = {name:'Node',type,server:local,port,tls:true,'skip-cert-verify':true,
      ...(vless ? {uuid:id,servername:'localhost'} : {password:'fixture',sni:'localhost'})};
    fs.writeFileSync(cfg, JSON.stringify({'mixed-port':mixed,'external-controller':local+':'+ctl,
      'unified-delay':true,proxies:[node],'proxy-groups':[{name:'Pick',type:'select',proxies:['DIRECT','Node']}],
      rules:['MATCH,Pick'],tun:{enable:false}}));
    child = spawn(path.resolve(dir,'meow.exe'),['-f',cfg],{cwd,windowsHide:true,
      env:{...process.env,MEOW_VISION_PRECONNECT:enabled?'1':'0'}});
    for (const stream of [child.stdout,child.stderr]) stream.on('data',b=>{logs=(logs+b).slice(-1500);});
    async function api(route, init) {
      return fetch('http://'+local+':'+ctl+route,{signal:AbortSignal.timeout(3500),...init});
    }
    for (let i=0;i<80;i++) {
      if (child.exitCode!==null) throw Error(logs);
      try {if ((await api('/version')).ok) break;} catch {}
      await sleep(50);
    }
    const pick = await api('/proxies/Pick',{method:'PUT',headers:{'content-type':'application/json'},body:JSON.stringify({name:'Node'})});
    assert.ok(pick.ok,await pick.text());
    await sleep(170);
    assert.equal(used.size,0,'no proxy header before request');
    assert.equal(count,Number(expectSpare),'selection handshake count');
    const before = count;
    const delay = await api('/proxies/Node/delay?timeout=2500&url='+encodeURIComponent('http://test.invalid/test'));
    const measurement = await delay.json();
    assert.ok(delay.ok && measurement.delay>0,JSON.stringify(measurement));
    assert.equal(requests,2,'both unified-delay HEADs reached fixture');
    assert.equal(count,before+1,'probe must open an independent socket');
    if(headers){
      const samples=[];
      for(let round=0;round<3;round++){
        const sent=requests,start=performance.now();
        for(let i=0;i<12;i++)await Promise.all(Array.from({length:8},async()=>{
          const res=await api('/proxies/Node/delay?timeout=2500&expected=204&url='+encodeURIComponent('http://test.invalid/test'));
          assert(res.ok&&(await res.json()).delay>0);
        }));
        samples.push(Math.round(performance.now()-start));
        assert.equal(requests-sent,192,'each unified test used two HEADs');
      }
      console.log(type,control?'baseline':'current','96 probes with 12 KiB header',{samples,median:median(samples)});
      return;
    }
    if(recovery){
      closeProbe=true;
      const start=performance.now();
      const check=await api('/proxies/Node/delay?timeout=1200&expected=204&url='+encodeURIComponent('http://test.invalid/test'));
      const sample=await check.json(),elapsed=Math.round(performance.now()-start);
      closeProbe=false;
      const heads=requests-2;
      assert(check.ok&&sample.delay>0);
      const sent=requests;
      slowNext=true;
      await request(mixed);
      assert.equal(slowNext,false);
      rejectNext=true;
      const rescued=await request(mixed).then(()=>true,()=>false);
      assert.equal(rejectNext,false);
      console.log(type,control?'baseline':'current',{elapsed,heads,rescued,delivered:requests-sent});
      if(control){
        assert.equal(heads,2);
        assert.equal(rescued,false);
        assert.equal(requests-sent,1);
        return elapsed;
      }
      assert.equal(heads,1,'close response triggered a second HEAD');
      assert(elapsed<600,'waited for a response on a closing connection');
      assert(rescued,'failed foreground dial discarded a working spare');
      assert.equal(requests-sent,2,'requests must arrive exactly once');
      await request(mixed);
      await sleep(120);
      holdNext=true;
      await request(mixed);
      assert(held&&!held.destroyed);
      rejectNext=true;
      const failedAt=performance.now();
      await assert.rejects(request(mixed));
      const failedMs=Math.round(performance.now()-failedAt);
      assert(failedMs<650,'failed foreground waited for the full spare timeout');
      assert.equal(requests-sent,4,'failed dial must not replay an application request');
      held.destroy();
      await sleep(100);
      await request(mixed);
      assert.equal(requests-sent,5,'subsequent request recovered');
      console.log('PASS stalled spare plus failed foreground, bounded wait in ms',failedMs);
      return elapsed;
    }
    if (burst) {
      const samples=[];
      for(let round=0;round<3;round++){
        const initial=count, sent=requests, sessions=used.size;
        const start=performance.now();
        for(let i=0;i<12;i++) await request(mixed);
        const elapsed=Math.round(performance.now()-start);
        await sleep(150);
        assert.equal(requests-sent,12,'each request reached the server exactly once');
        assert.equal(used.size-sessions,12,'each authenticated dial used a unique connection');
        assert.equal([...peers].filter(s=>!used.has(s)).length,1,'only one spare after a burst');
        samples.push({elapsed,dials:count-initial});
      }
      const stats={elapsed:median(samples.map(s=>s.elapsed)),dials:median(samples.map(s=>s.dials))};
      console.log(type,path.resolve(dir),{samples,median:stats});
      // Hold the next refill before TLS. The foreground must still be able
      // to establish a new connection and deliver exactly one request.
      holdNext=true;
      const sent=requests;
      await request(mixed);
      assert(held&&!held.destroyed);
      const fallback=await request(mixed);
      assert(fallback<1500,'request waited for the stalled background handshake');
      assert.equal(requests,sent+2);
      held.destroy();
      await sleep(100);
      await request(mixed);
      assert.equal(requests,sent+3,'replacement survived the failed background handshake');
      console.log('PASS stalled spare, independent fallback and recovery',Math.round(fallback),'ms');
      return stats;
    }
    const times = [];
    for (let i=0;i<9;i++) {
      times.push(await request(mixed));
      await sleep(125);
    }
    assert.equal(requests,11);
    assert.equal(used.size,10,'one authenticated connection per real dial, plus probe');
    const idle = [...peers].filter(s=>!used.has(s));
    assert.equal(idle.length, Number(expectSpare),'at most one unused TLS connection');
    for (const s of idle) s.destroy();
    await sleep(80);
    const cold = await request(mixed);
    assert.equal(requests,12,'closed spare fell back to a fresh dial');
    if (expectSpare) {
      await sleep(150);
      await Promise.all(Array.from({length:6},()=>request(mixed)));
      await sleep(150);
      assert.equal(requests,18,'parallel requests are neither lost nor duplicated');
      assert.equal(used.size,17,'parallel requests use distinct authenticated sessions');
      assert.equal([...peers].filter(s=>!used.has(s)).length,1,'concurrent refill coalesced');
      const lastDial=count;
      await sleep(4350);
      assert.equal([...peers].filter(s=>!used.has(s)).length,0,'idle spare closed after four seconds');
      assert.equal(count,lastDial,'no periodic background dials while idle');
      await request(mixed);
      assert.equal(requests,19,'fresh dial after idle expiry');
    }
    console.log(type,enabled?'on':'off',
      {afterPick:Math.round(times[0]),medianMs:median(times),coldMs:Math.round(cold),probeMs:measurement.delay});
    return median(times);
  } catch (e) { console.error(logs); throw fixtureError || e; }
  finally {
    if (child?.exitCode===null) {const done=once(child,'exit');child.kill();await done;}
    gate.close(); peer.close();
    for (const s of clients) s.destroy();
  }
}
(async () => {
  const cwd = fs.mkdtempSync(path.join(os.tmpdir(),'meow-preconnect-'));
  try {
    const git = path.join(process.env.ProgramFiles||'','Git','usr','bin','openssl.exe');
    execFileSync(fs.existsSync(git)?git:'openssl',['req','-x509','-newkey','rsa:2048','-nodes',
      '-subj','/CN=localhost','-days','1','-keyout','key.pem','-out','cert.pem'],{cwd,windowsHide:true,stdio:'pipe'});
    const credentials = {key:fs.readFileSync(path.join(cwd,'key.pem')),cert:fs.readFileSync(path.join(cwd,'cert.pem'))};
    const [current='clash-meow-windows-x64',baseline] = process.argv.slice(2).filter(x=>!x.startsWith('--'));
    for (const type of ['vless','trojan']) {
      const test = (dir,on,warm) => run(dir,type,on,warm,credentials,cwd);
      if(headers){
        if(baseline)await run(baseline,type,true,true,credentials,cwd,true);
        await test(current,true,true);
        continue;
      }
      if(recovery){
        const before=baseline&&await run(baseline,type,true,true,credentials,cwd,true);
        const after=await test(current,true,true);
        if(before)assert(after<before/2,'probe did not finish promptly');
        continue;
      }
      if(burst){
        const before=baseline&&await test(baseline,true,true);
        const after=await test(current,true,true);
        if(before){
          assert(after.dials<before.dials,'redundant dials were not reduced');
          assert(after.elapsed<before.elapsed*0.85,'no reduction in burst time');
        }
        continue;
      }
      if (baseline) { console.log('baseline',path.resolve(baseline)); await test(baseline,true,false); }
      console.log('current',path.resolve(current));
      const off = await test(current,false,false);
      const on = await test(current,true,true);
      assert.ok(off-on>30,'preconnect did not save the delayed handshake');
    }
  } finally { fs.rmSync(cwd,{recursive:true,force:true}); }
})().catch(e=>{console.error(e);process.exitCode=1;});
