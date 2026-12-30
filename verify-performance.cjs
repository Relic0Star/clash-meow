// Node 20+, Playwright and Edge. Real loopback Meow connections, synthetic delay results.
// Run with a clean packaged directory. No subscription or system proxy changes.
'use strict';
const assert = require('node:assert/strict');
const {spawn,execFileSync}=require('node:child_process');
const {once}=require('node:events');
const net=require('node:net'), fs=require('node:fs'), path=require('node:path'), os=require('node:os');
const {setTimeout:sleep}=require('node:timers/promises');
const {chromium}=require('playwright');

async function freePort(){
 const s=net.createServer().listen(0,'127.0.0.1'); await once(s,'listening');
 const port=s.address().port; await new Promise(resolve=>s.close(resolve)); return port;
}

(async()=>{
 const dir=path.resolve(process.argv[2]||'clash-meow-windows-x64');
 const cwd=fs.mkdtempSync(path.join(os.tmpdir(),'meow-performance-'));
 const port=await freePort(),mixed=await freePort(),controller=await freePort();
 const origin='http://127.0.0.1:'+port, config=path.join(cwd,'config.yaml');
 const names=Array.from({length:180},(_,i)=>'Test-'+i);
 const rules=Array.from({length:3000},(_,i)=>'DOMAIN,host'+i+'.invalid,DIRECT');
 const fixture='mixed-port: '+mixed+'\nallow-lan: false\nmode: rule\nexternal-controller: 127.0.0.1:'+controller+
  '\nlog-level: info\nproxies:\n'+names.map(n=>'  - {name: '+n+', type: socks5, server: 127.0.0.1, port: 10001}').join('\n')+
  '\nproxy-groups:\n  - {name: Pick, type: select, proxies: ['+names.join(', ')+']}\nrules:\n'+rules.map(r=>'  - '+r).join('\n')+'\n  - MATCH,DIRECT\n';
 const sockets=new Set(),server=net.createServer(s=>{sockets.add(s);s.on('error',()=>{});s.on('data',()=>{})});
 server.listen(0,'127.0.0.1');await once(server,'listening');
 fs.writeFileSync(config,fixture);
 const api=(url,body)=>fetch(origin+url,{method:body===undefined?'GET':'POST',headers:{'content-type':'application/json'},body:JSON.stringify(body),signal:AbortSignal.timeout(16000)});
 let proc,owned=false,browser,p;
 const start=async()=>{
  proc=spawn(path.join(dir,'clash-meow.exe'),['--headless','--api-port',String(port),'--config',config],
    {cwd,windowsHide:true,stdio:'ignore',env:{...process.env,LOCALAPPDATA:cwd}});
  for(let i=0;i<80;i++){
   if(proc.exitCode!==null)throw Error('Test manager exited');
   try{if((await (await api('/api/clash-info')).json()).mixed_port===mixed){owned=true;return}}catch{}
   await sleep(120);
  }
  throw Error('Isolated manager did not start');
 };
 const stop=async()=>{
  if(owned){await api('/api/core/stop',null).catch(()=>{});owned=false}
  if(proc&&proc.exitCode===null){const end=once(proc,'exit');proc.kill();await end}
 };
 try{
  await start();
  browser=await chromium.launch({channel:'msedge',headless:true});
  p=await browser.newPage({viewport:{width:1100,height:720},reducedMotion:'reduce'});
  p.setDefaultTimeout(30000);
  const errors=[];p.on('pageerror',e=>errors.push(e.message));
  await p.addInitScript(fresh=>{
   const orig=window.setInterval;
   window.setInterval=(fn,t,...args)=>{if(t===2500){window.tick=fn;return 0}return orig(fn,t,...args)};
   const realFetch=window.fetch;
   window.fetch=(url,opts)=>{
      // Exercise unshared controller reads with the same page and workload.
      if(fresh&&typeof url==='string'&&url.includes('/api/ui/runtime?')){
        const request=new URL(url,location.href);
        request.searchParams.delete('sample');
        url=request.href;
      }
    if(String(url).endsWith('/api/ui/delays')){
     const body=JSON.parse(opts.body).map((_,i)=>JSON.stringify([i,42])+'\n').reverse().join('');
     return Promise.resolve(new Response(body));
    }
    if(String(url).includes('/delay?'))return Promise.resolve(Response.json({delay:42}));
    if(String(url).endsWith('/api/updates/check')){
     const current=document.querySelector('meta[name="clash-meow-version"]').content;
     return Promise.resolve(Response.json({available:false,latest:current,current}));
    }
    return realFetch(url,opts);
   };
   performance.setResourceTimingBufferSize(2000);
  },process.argv.includes('--fresh'));
  const wait=()=>p.waitForSelector('body:not(.pending)',{state:'attached'});
  const go=async a=>{await p.locator('[data-action="'+a+'"]:visible').first().click();await wait()};
  await p.goto(origin);await wait();await p.waitForSelector('#stats');
  const poll=async label=>{
   const result=await p.evaluate(async()=>{
    await window.tick();
    performance.clearResourceTimings();
    const times=[];
    for(let i=0;i<15;i++){
     const start=performance.now();await window.tick();times.push(performance.now()-start);
    }
    await new Promise(r=>setTimeout(r,60));
    const entries=performance.getEntriesByType('resource').filter(e=>e.initiatorType==='fetch');
    return {requests:entries.length/15,bytes:Math.round(entries.reduce((n,e)=>n+e.decodedBodySize,0)/15),medianMs:Math.round(times.sort((a,b)=>a-b)[7]*100)/100};
   });
   console.log(label,result);
  };
  await p.evaluate(()=>{window.chart=document.querySelector('#stats .chart');window.counter=document.querySelector('#stats .num')});
  await poll('overview idle');
  const checkWarnings=async route=>{
   const phases=await p.evaluate(async route=>{
    const orig=window.fetch,warning=document.querySelector('#warning'),seen=[];
    let message,requests=0;
    window.fetch=async(url,options)=>{
     const response=await orig(url,options);
     if(!String(url).includes('/api/ui/'+route))return response;
     requests++;
     const data=await response.json();
     if(message)data.compatWarning=message;
     return Response.json(data);
    };
    try{
     for(message of ['正在恢复 TUIC、SSR 和 Hysteria 1 节点','兼容进程未能恢复，请重启内核','兼容进程未能恢复，请重启内核',null]){
      await window.tick();seen.push(warning.hidden?'':warning.textContent);
     }
     return {seen,requests};
    }finally{window.fetch=orig}
   },route);
   assert.deepEqual(phases,{seen:['正在恢复 TUIC、SSR 和 Hysteria 1 节点','兼容进程未能恢复，请重启内核','兼容进程未能恢复，请重启内核',''],requests:4});
   console.log('PASS compatibility retry, persistent failure and recovery on',route);
  };
  if(process.argv.includes('--check'))await checkWarnings('runtime');
  const clients=[];
  const connect=async()=>{

   const client=net.connect(mixed,'127.0.0.1');sockets.add(client);client.on('error',()=>{});
   await once(client,'connect');
   const addr='127.0.0.1:'+server.address().port;
   client.write('CONNECT '+addr+' HTTP/1.1\r\nHost: '+addr+'\r\n\r\n');
   const [buf]=await once(client,'data',{signal:AbortSignal.timeout(5000)});
   assert.match(buf.toString(),/200/);client.write('test');clients.push(client);
  };
  const count=process.argv.includes('--large')?240:48;
  for(let i=0;i<count;i+=24)await Promise.all(Array.from({length:24},connect));
  await sleep(200);await poll('overview busy');
  if(process.argv.includes('--retained')){
   assert(await p.evaluate(()=>window.chart===document.querySelector('#stats .chart')&&window.counter===document.querySelector('#stats .num')));
   assert(!/NaN|Infinity/.test(await p.innerHTML('#stats')));
   console.log('PASS retained traffic chart and connection button');
  }
  if(process.argv.includes('--resources')){
   // Restrict sampling to the test manager and its own Meow child.
   const kernelPid=Number(execFileSync('powershell.exe',['-NoProfile','-NonInteractive','-Command',
    '(Get-CimInstance Win32_Process -Filter "Name=\'meow.exe\' AND ParentProcessId='+proc.pid+'").ProcessId'
   ],{windowsHide:true,encoding:'utf8'}).trim());
   assert.ok(Number.isSafeInteger(kernelPid)&&kernelPid>0);
   const sample=()=>JSON.parse(execFileSync('powershell.exe',['-NoProfile','-NonInteractive','-Command',
    '$p=Get-Process -Id '+proc.pid+'; $k=Get-Process -Id '+kernelPid+'; [pscustomobject]@{cpu=$p.TotalProcessorTime.TotalMilliseconds;kernel=$k.TotalProcessorTime.TotalMilliseconds;threads=$p.Threads.Count;private=$p.PrivateMemorySize64;rss=$p.WorkingSet64}|ConvertTo-Json -Compress'
   ],{windowsHide:true,encoding:'utf8'}));
   const rounds=process.argv.includes('--long')?1000:200;
   const start=sample();
   await p.evaluate(async n=>{for(let i=0;i<n;i++)await window.tick()},rounds);
   const end=sample();
   console.log(rounds+' overview polls',{managerMs:Math.round(end.cpu-start.cpu),kernelMs:Math.round(end.kernel-start.kernel),totalMs:Math.round(end.cpu-start.cpu+end.kernel-start.kernel),threads:end.threads,
    privateMiB:+(end.private/1048576).toFixed(2),workingSetMiB:+(end.rss/1048576).toFixed(2)});
  }
  const active=(await (await api('/api/core/connections')).json()).connections.length;
  assert.equal(active,count);assert.match(await p.innerText('#stats .num'),new RegExp('^'+active+'\\D'));
  await go('connections');assert.equal(await p.locator('#list .line').count(),Math.min(200,active));
  if(active>200){await go('more');assert.equal(await p.locator('#list .line').count(),active)}
  await poll('connections');
  if(process.argv.includes('--check'))await checkWarnings('connections');
  if(process.argv.includes('--snapshot')){
   const read=async revision=>{
    const r=await api('/api/ui/connections'+(revision?'?revision='+revision:''));
    assert.ok(r.ok);return r.json();
   };
   const full=await read();
   assert.equal(full.connectionCount,count);assert.equal(full.connections.length,count);
   const wire=Buffer.byteLength(JSON.stringify(full));
   console.log('connection snapshot',{count,bytes:wire});
   if(process.argv.includes('--compact')){
    assert(wire<300*count);
    const original=(await (await api('/api/core/connections')).json()).connections;
    const publicRows=new Map(original.map(row=>[row.id,row]));
    for(const row of full.connections){
     const source=publicRows.get(row.id);
     assert.ok(source&&Object.hasOwn(source,'upload'));
     for(const key of ['host','destinationIP','destinationPort','network','process'])assert.deepEqual(row.metadata[key],source.metadata[key]);
     assert.deepEqual(row.chains,source.chains);assert.equal(row.rule,source.rule);
    }
   }
   assert.match(full.revision,/^[a-f0-9]{16}$/);
   assert.equal((await read(full.revision)).connections,undefined);
   const before=full.uploadTotal;
   clients[1].write(Buffer.alloc(32768,65));await sleep(180);
   const changed=await read(full.revision);
   assert.ok(changed.uploadTotal>before);assert.equal(changed.connections,undefined);
   clients[0].destroy();await connect();
   let replacement;
   for(let i=0;i<40;i++){
    await sleep(75);replacement=await read(full.revision);
    if(replacement.connectionCount===count&&replacement.revision!==full.revision)break;
   }
   assert.equal(replacement.connectionCount,count);
   assert.notEqual(replacement.revision,full.revision);
   assert.equal(replacement.connections.length,count);
   await p.evaluate(()=>window.tick());
   assert.equal(await p.locator('#list .line').count(),count);
   await p.fill('#search','127.0.0.1');
   assert.equal(await p.locator('#list .line').count(),Math.min(count,200));
   if(count>200){
    const first=await p.locator('#list .line').first().elementHandle();
    await go('more');
    assert.equal(await p.locator('#list .line').count(),count);
    assert.equal(await p.locator('#list [data-action=more]').count(),0);
    if(process.argv.includes('--retained'))assert(await first.evaluate(el=>el.isConnected));
    await first.dispose();
    await p.fill('#search','not-a-loopback-connection.invalid');
    assert.equal(await p.locator('#list .line').count(),0);
   }
   await p.fill('#search','');
   assert.equal(await p.locator('#list .line').count(),Math.min(count,200));
   console.log('PASS stable list, live traffic and equal-count replacement');
  }
  await go('logs');await poll('logs');
  await p.evaluate(()=>performance.clearResourceTimings());await go('settings');await sleep(60);
  console.log('settings bytes',await p.evaluate(()=>performance.getEntriesByType('resource').reduce((n,e)=>n+e.decodedBodySize,0)));
  await go('rules');assert.equal(await p.locator('#list .rule').count(),201);
  await go('more');assert.equal(await p.locator('#list .rule').count(),401);
  await p.fill('#search','host2999.invalid');assert.equal(await p.locator('#list .rule').count(),2);
  await go('chain');assert.equal(await p.locator('.chainChoice').count(),100);
  await go('moreHops');assert.equal(await p.locator('.chainChoice').count(),names.length);
  await p.fill('#chainSearch','Test-179');assert.equal(await p.locator('.chainChoice').count(),1);
  await go('nodes');assert.equal(await p.locator('.delay').count(),names.length);
  const batch=await p.evaluate(async()=>{
   const list=document.querySelector('#list'),first=list.querySelector('.node');
   let replacements=0;
   const observer=new MutationObserver(records=>replacements+=records.length);
   observer.observe(list,{childList:true});
   const t=performance.now();
   document.querySelector('[data-action=batch]').click();
   const done=()=>Array.from(list.querySelectorAll('.delay')).every(b=>b.textContent==='42 ms');
   while(!done()&&performance.now()-t<30000)await new Promise(r=>setTimeout(r,5));
   observer.disconnect();
   return {done:done(),ms:Math.round(performance.now()-t),replacements,retained:first===list.querySelector('.node')};
  });
  console.log('batch UI',batch);assert.ok(batch.done);assert.deepEqual(errors,[]);
  if(process.argv.includes('--check')){
   assert.equal(batch.replacements,0);assert.ok(batch.retained);
   const json=async route=>(await api(route)).json();
   const summary=await json('/api/ui/runtime?overview=true');
   assert.equal(summary.traffic.connectionCount,active);
   assert.equal(summary.logs,undefined);assert.equal(summary.traffic.connections,undefined);
   const settings=await json('/api/ui/settings');
   for(const key of ['rules','proxies','secret','proxy-groups'])assert.equal(settings[key],undefined);
   const snapshot=await json('/api/ui/runtime?logs=true');
   assert.ok(Array.isArray(snapshot.logs));
   const endpoint='/api/ui/runtime?logs=true&since='+snapshot.revision;
   const same=await json(endpoint);
   if(same.revision===snapshot.revision)assert.equal(same.logs,undefined);
   assert.ok((await api('/api/logs/clear',null)).ok);
   const cleared=await json(endpoint);
   assert.ok(cleared.revision>snapshot.revision);assert.ok(Array.isArray(cleared.logs));
   const initial=await json('/v1/config');
   const patch=body=>fetch(origin+'/api/ui/settings',{method:'PATCH',headers:{'content-type':'application/json'},body:JSON.stringify(body)});
   assert.equal((await patch({proxies:[]})).status,422);
   assert.equal((await patch({tun:{enable:true}})).status,422);
   assert.equal((await patch({mode:'invalid'})).status,400);
   await p.evaluate(()=>{window.beforePick=document.querySelector('.node');performance.clearResourceTimings()});
   await p.locator('.pick').last().click();await wait();
   const selected=await p.evaluate(()=>({
    retained:window.beforePick===document.querySelector('.node'),
    reads:performance.getEntriesByType('resource').filter(e=>e.name.includes('/api/core/')).map(e=>[new URL(e.name).pathname,e.decodedBodySize]),
   }));
   console.log('Node selection',selected);
   assert(selected.retained);assert.equal(await p.locator('.node.selected .pick').getAttribute('data-value'),names.at(-1));
   assert(!selected.reads.some(([path])=>path==='/api/core/proxies'));
   assert(selected.reads.some(([path,size])=>path.endsWith('/selection')&&size>0&&size<100));
   await go('home');
   assert.equal(await p.locator('#list .node').count(),6);
   assert.equal(await p.locator('#list .pick').first().getAttribute('data-value'),names.at(-1));
   await go('settings');await go('option');
   const changed=await json('/v1/config');
   assert.equal(changed['unified-delay'],!initial['unified-delay']);
   assert.deepEqual(changed.proxies,initial.proxies);assert.deepEqual(changed.rules,initial.rules);
   assert.equal(changed['mixed-port'],mixed);assert.equal(changed.tun.enable,false);
   assert.equal((await patch({mode:'direct',tun:{stack:'mixed'}})).status,200);
   const updated=await json('/v1/config');
   assert.equal(updated.mode,'direct');assert.equal(updated.tun.stack,'mixed');
   assert.deepEqual(updated['proxy-groups'],initial['proxy-groups']);
   assert.equal(updated.tun.enable,false);
   await go('home');assert.equal(await p.locator('.seg .active').getAttribute('data-value'),'direct');
   const hiddenRequests=await p.evaluate(async()=>{
    Object.defineProperty(document,'hidden',{configurable:true,value:true});
    document.dispatchEvent(new Event('visibilitychange'));
    performance.clearResourceTimings();await window.tick();await new Promise(r=>setTimeout(r,50));
    const calls=performance.getEntriesByType('resource').length;
    delete document.hidden;document.dispatchEvent(new Event('visibilitychange'));return calls;
   });
   assert.equal(hiddenRequests,0);assert.deepEqual(errors,[]);
  }
  console.log('PASS');
 } finally {
  for(const s of sockets)s.destroy();server.close();
  await browser?.close();await stop();
  const parent=fs.realpathSync(os.tmpdir()),target=fs.realpathSync(cwd);
  if(path.dirname(target)===parent&&path.basename(target).startsWith('meow-performance-'))fs.rmSync(target,{recursive:true,force:true,maxRetries:3});
 }
})().catch(e=>{console.error(e);process.exitCode=1});
