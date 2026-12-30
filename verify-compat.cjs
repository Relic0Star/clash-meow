// Isolated end-to-end test. All clients/servers run on ephemeral loopback ports.
'use strict';
const assert=require('node:assert/strict'),http=require('node:http'),net=require('node:net'),udp=require('node:dgram');
const fs=require('node:fs'),os=require('node:os'),path=require('node:path'),crypto=require('node:crypto');
const {execFileSync,spawn,execFile}=require('node:child_process'),{once}=require('node:events');
const sleep=require('node:timers/promises').setTimeout,run=require('node:util').promisify(execFile);
async function datagram(mixed,port){
 const socket=net.createConnection(mixed,local),client=udp.createSocket('udp4');
 const event=(s,name)=>once(s,name,{signal:AbortSignal.timeout(4500)});
 try{
  await event(socket,'connect');socket.write(Buffer.from([5,1,0]));
  assert.deepEqual((await event(socket,'data'))[0],Buffer.from([5,0]));
  socket.write(Buffer.from([5,3,0,1,0,0,0,0,0,0]));const [reply]=await event(socket,'data');
  assert.equal(reply[1],0,'SOCKS UDP ASSOCIATE');
  const nonce=crypto.randomBytes(16),packet=Buffer.concat([Buffer.from([0,0,0,1,127,0,0,1,port>>8,port&255]),nonce]);
  client.send(packet,reply.readUInt16BE(reply.length-2),local);
  const [data]=await event(client,'message');assert.deepEqual(data.subarray(10),nonce);
 }finally{socket.destroy();client.close()}
}
const env=process.env,local='127.0.0.1',dir=path.resolve(process.argv[2]||'clash-meow-windows-x64');
const b64=s=>Buffer.from(s).toString('base64url'),children=[];
async function listen(s){s.listen(0,local);await once(s,'listening');return s.address().port}
async function free(datagram=false){
 const s=datagram?udp.createSocket('udp4'):net.createServer();
 if(datagram)s.bind(0,local);else s.listen(0,local);
 await once(s,'listening');const p=s.address().port;await new Promise(r=>s.close(r));return p;
}
(async()=>{
 for(const k of ['MEOW_HY1_SERVER','MEOW_TEST_MIHOMO','MEOW_TEST_OPENSSL'])assert(fs.existsSync(env[k]),k);
 const cwd=fs.mkdtempSync(path.join(os.tmpdir(),'meow-compat-'));
 const scratch=path.join(cwd,'scratch');fs.mkdirSync(scratch);
 const opts={cwd,windowsHide:true,env:{...env,LOCALAPPDATA:cwd,TEMP:scratch,TMP:scratch}};
 const baseline=process.argv.includes('--baseline');
 function start(exe,args,data){
  const log=process.argv.includes('--debug')?'inherit':'ignore';
  const p=spawn(exe,args,{...opts,stdio:[data?'pipe':'ignore',log,log]});children.push(p);
  if(data)p.stdin.end(JSON.stringify(data));return p;
 }
 let hits=0,owned=false;
 const dest=http.createServer((req,res)=>{hits++;res.writeHead(204);res.end()});
 const target=await listen(dest),endpoint='http://'+local+':'+target+'/test';
 let nativeHits=0;
 const native=http.createServer((req,res)=>{
  if(req.url!==endpoint){res.writeHead(403).end();return}
  nativeHits++;res.writeHead(204).end();
 });
 native.on('connect',(req,s,head)=>{
  if(req.url!==local+':'+target){s.destroy();return}
  const upstream=net.createConnection(target,local,()=>{
   nativeHits++;s.write('HTTP/1.1 200 Connection Established\r\n\r\n');
   if(head.length)upstream.write(head);
   upstream.pipe(s);s.pipe(upstream);
  });
  s.on('error',()=>upstream.destroy());upstream.on('error',()=>s.destroy());
 });
 const nativeNode={type:'http',server:local,port:await listen(native),name:'Native'};
 const echo=udp.createSocket('udp4');echo.bind(0,local);await once(echo,'listening');
 const port=echo.address().port;echo.on('message',(b,r)=>echo.send(b,r.port,local));
 const mixed=await free(),ctl=await free(),manager=await free(),hy=await free(true),tu=await free(true),ss=await free();
 const config=path.join(cwd,'config.yaml'),id=crypto.randomUUID();
 async function api(route,method='GET',body){
  const r=await fetch('http://'+local+':'+manager+'/api/'+route,{method,headers:{'content-type':'application/json'},body:body&&JSON.stringify(body),signal:AbortSignal.timeout(25000)});
  const t=await r.text();if(!r.ok)throw Error(route+' '+r.status+' '+t.slice(0,200));return t?JSON.parse(t):null;
 }
 async function activate(content,skipped=0){
  const a=await api('profiles','POST',{name:'Compat',content});assert.equal(a.skipped||0,skipped);
  await api('profiles/'+a.id.id+'/activate','POST');
  return (await api('core/proxies')).proxies;
 }
 const select=name=>api('core/groups/MEOW-SELECT/select','PUT',{name});
 const delay=name=>api('core/proxies/'+name+'/delay?timeout=4000&url='+encodeURIComponent(endpoint));
 const request=()=>run('curl.exe',['--disable','--silent','--fail','--max-time','5','--noproxy','','--proxy','http://'+local+':'+mixed,endpoint],{windowsHide:true});
 try{
  fs.writeFileSync(path.join(cwd,'openssl.cnf'),'[req]\ndistinguished_name=dn\n[dn]\n');
  execFileSync(env.MEOW_TEST_OPENSSL,['req','-config','openssl.cnf','-x509','-newkey','rsa:2048','-nodes','-keyout','key.pem','-out','cert.pem','-days','1','-subj','/CN=localhost','-addext','subjectAltName=DNS:localhost,IP:127.0.0.1'],{...opts,stdio:'ignore'});
  const pin=new crypto.X509Certificate(fs.readFileSync(path.join(cwd,'cert.pem'))).fingerprint256.replaceAll(':','');
  fs.writeFileSync(path.join(cwd,'server.json'),JSON.stringify({listen:local+':'+hy,cert:'cert.pem',key:'key.pem',auth:{mode:'password',config:['test-only']},up_mbps:100,down_mbps:100}));
  start(env.MEOW_HY1_SERVER,['--no-check','-c','server.json','server']);
  start(env.MEOW_TEST_MIHOMO,['-d',cwd,'-f','-'],{listeners:[
   {name:'tuic',type:'tuic',listen:local,port:tu,users:{[id]:'test-only'},token:['test-token'],certificate:'cert.pem','private-key':'key.pem',alpn:['h3']},
   {name:'ss',type:'shadowsocks',listen:local,port:ss,cipher:'aes-256-cfb',password:'test-only',udp:true}
  ],rules:['DST-PORT,'+target+',DIRECT','DST-PORT,'+port+',DIRECT','MATCH,REJECT']});
  fs.writeFileSync(config,JSON.stringify({'mixed-port':mixed,'external-controller':local+':'+ctl,mode:'rule',tun:{enable:false,'auto-route':false},rules:['MATCH,REJECT']}));
  const app=start(path.join(dir,'clash-meow.exe'),['--headless','--config',config,'--api-port',String(manager)]);
  const childPids=name=>execFileSync('powershell.exe',['-NoProfile','-Command',
   'Get-CimInstance Win32_Process -Filter "Name=\''+name+'\' AND ParentProcessId='+app.pid+'" | Select-Object -ExpandProperty ProcessId'],{windowsHide:true}).toString().trim().split(/\s+/).filter(Boolean);
  const helpers=()=>childPids('meow-compat.exe');
  const count=()=>helpers().length;
  function terminateFixture(pid){
   assert(/^\d+$/.test(pid));
   // Both the executable name and parent PID must match this disposable manager.
   execFileSync('powershell.exe',['-NoProfile','-Command',
    '$p=Get-CimInstance Win32_Process -Filter "Name=\'meow-compat.exe\' AND ParentProcessId='+app.pid+' AND ProcessId='+pid+'";if(!$p){throw "missing fixture"};Stop-Process -Id $p.ProcessId -Force'],{windowsHide:true});
  }
  for(let i=0;i<100;i++){try{if((await api('clash-info')).mixed_port===mixed){owned=true;break}}catch{}await sleep(100)}
  assert(owned);await api('core/start','POST');assert.equal(count(),0);
  for(const p of children)assert.equal(p.exitCode,null,'test server stopped');
  const tls='?sni=localhost&alpn=h3&pinSHA256='+pin;
  const lines=['tuic://'+id+':test-only@'+local+':'+tu+tls+'#TUIC5',
   'tuic-v4://test-token@'+local+':'+tu+tls+'#TUIC4',
   'hysteria://'+local+':'+hy+'?auth=test-only&upmbps=20&downmbps=80&peer=localhost&pinSHA256='+pin+'#HY1',
   'ssr://'+b64(local+':'+ss+':origin:aes-256-cfb:plain:'+b64('test-only')+'/?remarks='+b64('SSR')),
   'tuic://'+id+':test-only@'+local+':'+tu+tls.replace(pin,'01'.repeat(32))+'#BAD',
   'http://127.0.0.1:1#Native','tuic://invalid','hy://127.0.0.1:443?insecure=1','ssr://invalid'];
  const cold=performance.now();
  const proxies=await activate(lines.join('\n'),3);
  console.log('Cold import, activation and first snapshot (ms)',Math.round(performance.now()-cold));
  const initial=helpers();assert.equal(initial.length,1);
  for(const mode of ['global','rule'])await api('ui/settings','PATCH',{mode});
  assert.deepEqual(helpers(),initial);
  console.log('PASS mode change keeps shared helper running');
  for(const [name,type] of Object.entries({TUIC5:'TUIC',TUIC4:'TUIC',HY1:'Hysteria',SSR:'ShadowsocksR'})){
   assert.equal(proxies[name]?.type,type);await select(name);
   let before=hits;const sample=await delay(name);assert(Number.isFinite(sample.delay)&&hits>before,name+' delay');
   before=hits;await request();assert(hits>before,name+' request');
   console.log('PASS',name,'selection, loopback delay and proxy HTTP 204',sample.delay,'ms');
   await datagram(mixed,port);console.log('PASS',name,'UDP echo');
  }
  await select('BAD');const before=hits;await assert.rejects(request());assert.equal(hits,before);
  console.log('PASS wrong certificate pin rejected without direct fallback');
  const yaml=[
   {name:'YamlHY',type:'hysteria',server:local,port:hy,auth:Buffer.from('test-only').toString('base64'),up:20,down:'80 Mbps',sni:'localhost',fingerprint:pin},
   {name:'YamlTU',type:'tuic',server:local,port:tu,uuid:id,password:'test-only',sni:'localhost',alpn:baseline?['h3']:'h3',fingerprint:baseline?pin:pin.match(/../g).join(':')},
   {name:'YamlSSR',type:'ssr',server:local,port:ss,cipher:'aes-256-cfb',protocol:'origin',obfs:'plain',password:'test-only'},
   {name:'BadSSR',type:'ssr',server:local,port:ss,cipher:'wrong',protocol:'origin',obfs:'plain',password:'test-only'}];
  await activate('proxies:\n'+yaml.map(n=>'  - '+JSON.stringify(n)).join('\n'),1);
  for(const n of yaml.slice(0,3)){await select(n.name);const old=hits;await request();assert(hits>old)}
  assert.equal(count(),1);console.log('PASS mixed YAML, three real outbounds, invalid SSR skipped');
  if(process.argv.includes('--reorder')){
   const source=[yaml[0],yaml[1],{...yaml[1],name:'Duplicate'},yaml[2],{...yaml[1],name:'WrongPinTU',fingerprint:'01'.repeat(32)}];
   const create=async nodes=>(await api('profiles','POST',{name:'Ordering',content:JSON.stringify(nodes)})).id.id;
   const original=await create(source),reversed=await create(source.slice().reverse());
   const change=async key=>{const start=performance.now();await api('profiles/'+key+'/activate','POST');return Math.round(performance.now()-start)};
   await change(original);
   const pid=helpers(),times=[];assert.equal(pid.length,1);
   for(let i=0;i<5;i++){
    times.push(await change(i%2?original:reversed));
    const names=(await api('core/proxies')).proxies['MEOW-SELECT'].all;
    for(const name of ['YamlHY','YamlTU','Duplicate','YamlSSR','WrongPinTU']){
     assert(names.includes(name),name+' missing from '+JSON.stringify(names));
     await select(name);const n=hits;
     if(name==='WrongPinTU'){await assert.rejects(request());assert.equal(hits,n)}
     else{await request();assert(hits>n,name+' after reorder')}
    }
   }
   const after=helpers();assert.equal(after.length,1);
   console.log(JSON.stringify({reorderedMs:times,sameHelper:after[0]===pid[0]}));
   if(!baseline)assert.deepEqual(after,pid,'reordering equivalent outbounds should keep the helper');
   await activate(JSON.stringify(yaml.slice(0,3)));
  }
  if(process.argv.includes('--scale')){
   const sizes=[500,2000];
   for(const size of sizes){
    const list=Array.from({length:size},(_,n)=>({...yaml[n%3],name:'Mix'+n}));
    const add=async ns=>(await api('profiles','POST',{name:'Large',content:JSON.stringify(ns)})).id.id;
    const key=await add(list),second=await add(list.map((n,i)=>({...n,name:'Node'+i})));
    const activate=async id=>{const start=performance.now();await api('profiles/'+id+'/activate','POST');return Math.round(performance.now()-start)};
    const first=await activate(key),read=[];
    for(let i=0;i<9;i++){
     const start=performance.now(),{proxies:p}=await api('core/proxies');read.push(performance.now()-start);
     assert.equal(p['MEOW-SELECT'].all.length,size);
     for(const k of [0,1,2,size-1])assert.equal(p['Mix'+k].type,['Hysteria','TUIC','ShadowsocksR'][k%3]);
    }
    const n=hits;
    for(let i=0;i<48;i+=8){
     const results=await Promise.all(Array.from({length:8},(_,j)=>delay('Mix'+(size-1-i-j))));
     assert(results.every(r=>Number.isFinite(r.delay)));
    }
    assert(hits>=n+48);
    const rename=await activate(second);
    for(let i=size-3;i<size;i++){await select('Node'+i);await request()}
    console.log(JSON.stringify({size,first,rename,medianSnapshotMs:+read.sort((a,b)=>a-b)[4].toFixed(2),hits:hits-n}));
   }
   await activate(JSON.stringify(yaml.slice(0,3)));
  }
  const endurance=process.argv.find(v=>v==='--endurance'||v.startsWith('--endurance='));
  if(process.argv.includes('--lifecycle')||process.argv.includes('--faults')||process.argv.includes('--soak')||endurance){
   const create=async nodes=>(await api('profiles','POST',{name:'Switch',content:JSON.stringify(nodes)})).id.id;
   const repeat=[await create(yaml.slice(0,3)),await create([...yaml.slice(0,3),{type:'http',server:local,port:1,name:'Extra'}])];
   const changed=[await create([{...yaml[1],name:'Same',fingerprint:pin},nativeNode]),await create([{...yaml[1],name:'Same',fingerprint:'01'.repeat(32)},nativeNode])];
   const switchTo=async key=>{const t=performance.now();await api('profiles/'+key+'/activate','POST');return Math.round(performance.now()-t)};
   const core=()=>childPids('meow.exe');
   const initialCore=core(),initialHelper=helpers(),times=[],changes=[];
   assert.equal(initialCore.length,1);assert.equal(initialHelper.length,1);
   let probing=true,refused=0,samples=0;
   const probe=(async()=>{while(probing){
    await new Promise(resolve=>{const s=net.createConnection(mixed,local);s.on('connect',()=>s.destroy());s.on('error',()=>{refused++});s.setTimeout(150,()=>s.destroy());s.on('close',()=>{samples++;resolve()})});
    await sleep(10);
   }})();
   try{
    for(let i=0;i<6;i++){
     times.push(await switchTo(repeat[i%2]));await select('YamlTU');await request();
    }
   }finally{probing=false;await probe}
   const sameCore=core()[0]===initialCore[0],sameHelper=helpers()[0]===initialHelper[0];
   console.log(JSON.stringify({sameOutboundsMs:times,sameCore,sameHelper,refused,samples}));
   if(!baseline){assert(sameCore&&sameHelper);assert.equal(refused,0)}
   for(let i=0;i<5;i++){
    changes.push(await switchTo(changed[i%2]));await select('Same');
    const n=hits;if(i%2){await assert.rejects(request());assert.equal(hits,n)}else{await request();assert(hits>n)}
   }
   console.log(JSON.stringify({changedOutboundsMs:changes,sameCore:core()[0]===initialCore[0]}));
   if(!baseline)assert.deepEqual(core(),initialCore);
   if(!baseline){
    const active=helpers(),saved=fs.readFileSync(config,'utf8');
    const broken=await create([yaml[2],{name:'broken',type:'ss',server:local,port:ss,cipher:'invalid',password:'test'}]);
    await assert.rejects(switchTo(broken),/恢复|未生效/);
    assert.equal(fs.readFileSync(config,'utf8'),saved);assert.deepEqual(helpers(),active);assert.deepEqual(core(),initialCore);
    const before=hits;await request();assert(hits>before);
    console.log('PASS invalid replacement keeps original process, profile and working route');
   }
   const victim=helpers();assert.equal(victim.length,1);
   terminateFixture(victim[0]);
   const died=performance.now();let recovered=false;
   while(performance.now()-died<5000){
    try{const n=hits;await request();if(hits>n){recovered=true;break}}catch{}
    await sleep(75);
   }
   const recoveredMs=recovered?Math.round(performance.now()-died):null;
   console.log(JSON.stringify({recovered,recoveredMs,withoutUI:true}));
   if(!baseline){assert(recovered);assert.equal(count(),1);assert.notDeepEqual(helpers(),victim);assert.deepEqual(core(),initialCore)}
   if(!baseline&&process.argv.includes('--faults')){
    await select('Native');const preflight=nativeHits;await request();assert(nativeHits>preflight);
    await select('Same');console.log('PASS native route preflight');
    // One restart already succeeded. Exhaust the bounded retry budget and
    // verify the independent native route even while the companion is down.
    for(let i=0;i<6;i++){
     const previous=helpers();assert.equal(previous.length,1);terminateFixture(previous[0]);
     const until=performance.now()+14500;
     for(;;){
      const state=await api('ui/runtime');
      assert.equal(state.healthy,true);
      if(i<5?!state.compatWarning:state.compatWarning?.includes('未能恢复'))break;
      assert(performance.now()<until,'helper restart deadline');await sleep(120);
     }
     if(i<5){const n=hits;await request();assert(hits>n);console.log('PASS automatic recovery',i+2)}
    }
    assert.equal(count(),0);
    assert.match((await api('ui/connections')).compatWarning,/未能恢复/);
    await select('Native');const oldHits=nativeHits;await request();assert(nativeHits>oldHits);
    assert.deepEqual(core(),initialCore);await switchTo(repeat[0]);await select('YamlTU');
    const n=hits;await request();assert(hits>n);assert(!(await api('ui/runtime')).compatWarning);
    assert(!(await api('ui/connections')).compatWarning);
    console.log('PASS bounded retries, visible failure, healthy native route and profile recovery');
   }
   if(!baseline&&(endurance||process.argv.includes('--soak'))){
    const samples=[];
    const rounds=endurance?Number(endurance.split('=')[1]??200):40;
    assert(Number.isInteger(rounds)&&rounds>=40&&rounds<=2000&&rounds%40===0,'Use a multiple of 40, up to 2000');
    let revision=0;
    for(let i=0;i<rounds;i++){
     samples.push(await switchTo(i%4===0?changed[0]:repeat[i%2]));
     await select(i%4===0?'Same':'YamlTU');
     const n=hits;await request();assert(hits>n);
     if((i+1)%40===0){
      assert.deepEqual(core(),initialCore);assert.equal(count(),1);
      const files=fs.readdirSync(scratch,{recursive:true});
      assert.equal(files.filter(n=>path.basename(n)==='meow-compat.exe').length,1);
      if(endurance){
       assert(/^\d+$/.test(initialCore[0]));
       const stats=JSON.parse(execFileSync('powershell.exe',['-NoProfile','-NonInteractive','-Command',
        'Get-Process -Id '+app.pid+','+initialCore[0]+' | Select-Object ProcessName,HandleCount,PrivateMemorySize64,@{n="Threads";e={$_.Threads.Count}} | ConvertTo-Json -Compress'
       ],{windowsHide:true,encoding:'utf8'}));
       assert.equal(stats.length,2);
       const runtime=await api('ui/runtime?logs=true&since='+revision);
       assert(runtime.healthy&&!runtime.compatWarning);
       revision=runtime.revision;
       console.log(JSON.stringify({completed:i+1,stats,revision,retained:runtime.retained}));
      }
     }
    }
    console.log('PASS',rounds,'consecutive changes, one core, one helper and one extracted binary, max ms',Math.max(...samples));
   }
  }
  await activate('http://127.0.0.1:1#Native');assert.equal(count(),0);
  if(!baseline)assert(!fs.readdirSync(scratch,{recursive:true}).some(n=>path.basename(n)==='meow-compat.exe'));
  console.log('PASS one shared process and automatic shutdown on profile switch');
 }finally{
  if(owned)await api('core/stop','POST').catch(()=>{});
  for(const p of children.reverse())if(p.exitCode===null&&p.signalCode===null){const done=once(p,'exit');p.kill();await done}
  echo.close();native.close();dest.close();fs.rmSync(cwd,{force:true,recursive:true,maxRetries:8,retryDelay:150});
 }
})().catch(e=>{console.error(e);process.exitCode=1});
