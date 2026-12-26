// Node 20+, Windows, loopback only. No system proxy or adapter changes.
const http=require('node:http'),fs=require('node:fs'),path=require('node:path'),net=require('node:net');
const {spawn,execFile}=require('node:child_process'),{once}=require('node:events');
const assert=require('node:assert/strict'),sleep=require('node:timers/promises').setTimeout;
let origin;
const dir=path.resolve(process.argv[2]||'clash-meow-windows-x64');
const api=async(p,method='GET',v)=>{
 const r=await fetch(origin+p,{method,headers:v?{'Content-Type':'application/json',Origin:origin}:{},body:v&&JSON.stringify(v),signal:AbortSignal.timeout(35000)});
 const text=await r.text();if(!r.ok)throw Error(p+' '+r.status+' '+text.slice(0,320));return text?JSON.parse(text):null;
};
const listening=async server=>{server.listen(0,'127.0.0.1');await once(server,'listening');return server.address().port};
const unused=async()=>{const s=net.createServer(),p=await listening(s);await new Promise(r=>s.close(r));return p};
const route=(mode,whitelist=['CURL.exe'],blacklist=['curl.exe'])=>api('/api/app-routing','PUT',{mode,whitelist,blacklist});
(async()=>{
 const check=net.createServer();check.listen(Number(process.env.MEOW_TEST_PORT||0),'127.0.0.1');await once(check,'listening');
 const managerPort=check.address().port;
 origin='http://127.0.0.1:'+managerPort;
 await new Promise(r=>check.close(r));
 const cwd=fs.mkdtempSync(path.join(require('node:os').tmpdir(),'meow-apps-'));
 const direct=http.createServer((req,res)=>res.end('DIRECT')),proxy=http.createServer((req,res)=>res.end('PROXY'));
 proxy.on('connect',(_req,socket)=>{
  socket.write('HTTP/1.1 200 Connection Established\r\n\r\n');
  socket.once('data',()=>socket.end('HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 5\r\n\r\nPROXY'));
 });
 const port=await listening(direct), proxyPort=await listening(proxy), mixed=await unused(),controller=await unused();
 const fixture='mixed-port: '+mixed+'\nallow-lan: false\nmode: rule\nexternal-controller: 127.0.0.1:'+controller+'\nproxies:\n  - {name: LocalTest, type: http, server: 127.0.0.1, port: '+proxyPort+'}\nproxy-groups:\n  - {name: Pick, type: select, proxies: [LocalTest, DIRECT]}\nrules: ["MATCH,Pick"]\n';
 const file=path.join(cwd,'config.yaml');fs.writeFileSync(file,fixture);
 const proc=spawn(path.join(dir,'clash-meow.exe'),['--headless','--api-port',String(managerPort),'--config',file],{cwd,windowsHide:true,env:{...process.env,LOCALAPPDATA:cwd}});
 const url='http://127.0.0.1:'+port+'/';
 const curl=(dest=url)=>new Promise((yes,no)=>execFile('curl.exe',['--disable','--max-time','5','--noproxy','','--proxy','http://127.0.0.1:'+mixed,'-fsS',dest],{windowsHide:true},(err,out)=>err?no(err):yes(out)));
 const node=(dest=url)=>new Promise((yes,no)=>http.get({host:'127.0.0.1',port:mixed,path:dest,headers:{Host:new URL(dest).host},agent:false,signal:AbortSignal.timeout(5000)},r=>{
  let data='';r.on('data',d=>data+=d);r.on('end',()=>yes(data));
 }).on('error',no));
 async function expect(label,a,b){const actual=[await curl(),await node()];console.log(label,actual.join(' / '));assert.deepEqual(actual,[a,b])}
 async function benchmarkDriver(){
  // Exercise DIRECT over the local mixed listener, with real process lookup.
  // No TUN routes or remote traffic. Keep the UDP source stable for steady RTT.
  const dgram=require('node:dgram'),sink=dgram.createSocket('udp4'),client=dgram.createSocket('udp4');
  const tcp=net.connect(mixed,'127.0.0.1');
  const report=times=>{
   times.sort((a,b)=>a-b);
   const p=f=>+times[Math.floor((times.length-1)*f)].toFixed(3);
   return {samples:times.length,median:p(.5),p95:p(.95),p99:p(.99)};
  };
  try{
   const read=async size=>{
    const parts=[];let n=0;
    while(n<size){const [b]=await once(tcp,'data',{signal:AbortSignal.timeout(3000)});n+=b.length;parts.push(b)}
    return Buffer.concat(parts);
   };
   await once(tcp,'connect');sink.bind(0,'127.0.0.1');await once(sink,'listening');
   sink.on('message',(data,r)=>sink.send(data,r.port,r.address));
   const port=sink.address().port;
   tcp.write(Buffer.from([5,1,0]));assert.deepEqual([...await read(2)],[5,0]);
   tcp.write(Buffer.from([5,3,0,1,0,0,0,0,0,0]));const reply=await read(10);
   assert.equal(reply[1],0);assert.equal(reply[3],1);
   const packet=Buffer.concat([Buffer.from([0,0,0,1,127,0,0,1,port>>8,port&255]),Buffer.alloc(160)]);
   const steady=[],connect=[];
   for(let i=0;i<1100;i++){
    packet.writeUInt32BE(i,10);
    const read=once(client,'message',{signal:AbortSignal.timeout(2000)});
    const start=performance.now();client.send(packet,reply.readUInt16BE(8),'127.0.0.1');
    const [msg]=await read;const ms=performance.now()-start;assert.deepEqual(msg,packet);
    if(i>=100)steady.push(ms);
   }
   for(let i=0;i<120;i++){
    const start=performance.now();assert.equal(await node(),'DIRECT');
    if(i>=20)connect.push(performance.now()-start);
   }
   console.log(JSON.stringify({driverTcp:report(connect),driverUdp:report(steady)}));
  }finally{tcp.destroy();client.close();sink.close()}
 }
 let owned=false;
 try {
  for(let i=0;i<50;i++){
   if(proc.exitCode!==null)throw Error('Test process exited');
   try{const info=await api('/api/clash-info');if(info.mixed_port===mixed){owned=true;break}}catch{}await sleep(100)
  }
  assert.ok(owned);await api('/api/core/start','POST');
  assert.ok((await api('/api/running-apps')).includes('node.exe'));
  const base=fs.readFileSync(file,'utf8');
  await expect('off','PROXY','PROXY');
  const custom=(...rows)=>api('/api/custom-rules','PUT',rows);
  const rule=(kind,value,target='DIRECT')=>({kind,value,target,enabled:true});
  const processRule=rule('PROCESS-NAME','CURL.exe'),tcp=rule('NETWORK','tcp'),byPort=rule('DST-PORT',String(port),'LocalTest');
  assert.equal((await fetch(origin+'/api/custom-rules',{method:'PUT',headers:{'Content-Type':'application/json'},body:'[]'})).status,403);
  await custom(processRule);await expect('custom process','DIRECT','PROXY');
  await api('/api/core/reload','POST');await expect('custom reload','DIRECT','PROXY');
  await route('blacklist',[],['node.exe']);await expect('apps + custom','DIRECT','DIRECT');
  await route('off');await expect('preserve custom','DIRECT','PROXY');
  await api('/api/ui/settings','PATCH',{mode:'global'});
  await api('/api/core/groups/GLOBAL/select','PUT',{name:'LocalTest'});
  await expect('suspend in global','PROXY','PROXY');
  await api('/api/ui/settings','PATCH',{mode:'rule'});await expect('resume rules','DIRECT','PROXY');
  await custom(byPort,tcp);await expect('port before network','PROXY','PROXY');
  await custom(tcp,byPort);await expect('network before port','DIRECT','DIRECT');
  await custom({...tcp,enabled:false},byPort);await expect('disabled network','PROXY','PROXY');
  await custom(rule('IP-CIDR','127.0.0.1'));await expect('literal IP','DIRECT','DIRECT');
  await assert.rejects(custom(rule('DOMAIN','bad,DIRECT')),/400/);
  await assert.rejects(custom(rule('NETWORK','tcp','Unknown')),/400/);
  await expect('invalid edit rollback','DIRECT','DIRECT');
  await custom(rule('IP-CIDR','::1','LocalTest'),rule('NETWORK','TCP','REJECT'));
  assert.equal(await node('http://[::1]/'),'PROXY');
  await assert.rejects(curl());console.log('IPv6 + REJECT passed');
  for(const [type,value] of [['DOMAIN','www.fixture.invalid'],['DOMAIN-SUFFIX','*.fixture.invalid'],['DOMAIN-KEYWORD','fixture']]){
   await custom(rule(type,value,'Pick'),rule('NETWORK','TCP','REJECT'));
   assert.equal(await curl('http://www.fixture.invalid/'),'PROXY',type);
   await assert.rejects(curl());console.log(type,'+ REJECT passed');
  }
  await custom();await expect('clear custom','PROXY','PROXY');
  assert.equal(fs.readFileSync(file,'utf8'),base);
  const priority=mode=>api('/api/core/accelerator','PUT',{mode});
  await priority('always');
  await expect('explicit local port while yielding','PROXY','PROXY');
  await priority('off');
  const driver={mode:'games',games:['curl.exe'],accelerators:[],exit:'driver',whitelist:[],blacklist:[]};
  const applyDriver=overrides=>api('/api/app-routing','PUT',{...driver,...overrides});
  await applyDriver();await expect('no adapter','DIRECT','PROXY');
  await applyDriver({accelerators:['node.exe']});await expect('accelerator helper','DIRECT','DIRECT');
  await applyDriver({games:['node.exe']});await expect('no adapter swap','PROXY','DIRECT');
  if(process.argv.includes('--bench'))await benchmarkDriver();
  await api('/api/core/reload','POST');await expect('no adapter restart','PROXY','DIRECT');
  assert.equal((await api('/api/app-routing')).exit,'driver');
  await api('/api/ui/settings','PATCH',{mode:'global'});
  await api('/api/core/groups/GLOBAL/select','PUT',{name:'LocalTest'});
  await expect('no adapter global','PROXY','DIRECT');
  await api('/api/ui/settings','PATCH',{mode:'direct'});
  await expect('direct with driver','DIRECT','DIRECT');
  await applyDriver();await expect('edit driver in direct mode','DIRECT','DIRECT');
  await api('/api/ui/settings','PATCH',{mode:'rule'});
  await expect('restore driver after direct','DIRECT','PROXY');
  await route('whitelist');await expect('whitelist','PROXY','DIRECT');
  await route('blacklist');await expect('blacklist','DIRECT','PROXY');
  assert.equal(fs.readFileSync(file,'utf8'),base);
  await api('/api/core/reload','POST');await expect('restart','DIRECT','PROXY');
  const other=await api('/api/profiles','POST',{name:'Second profile',content:fixture.replaceAll('Pick','Other')});
  await custom(rule('NETWORK','TCP','Pick'),tcp);
  await expect('application overrides custom','DIRECT','PROXY');
  await api('/api/profiles/'+encodeURIComponent(other.id.id)+'/activate','POST');
  await expect('missing group skipped','DIRECT','DIRECT');
  assert.equal((await api('/api/custom-rules')).rules[0].target,'Pick');
  await custom();
  await expect('profile switch','DIRECT','PROXY');
  assert.deepEqual((await api('/v1/config')).rules,['MATCH,Other']);
  await route('whitelist',[]);await expect('empty whitelist','DIRECT','DIRECT');
  await route('blacklist',[],[]);await expect('empty blacklist','PROXY','PROXY');
  await route('whitelist',['node.exe','A (x),x.exe']);await expect('two names','DIRECT','PROXY');
  const change=async mode=>api('/api/ui/settings','PATCH',{mode});
  await change('direct');await expect('direct mode','DIRECT','DIRECT');
  await change('global');
  await api('/api/core/groups/GLOBAL/select','PUT',{name:'LocalTest'});
  await expect('global whitelist','DIRECT','PROXY');
  await route('blacklist');await api('/api/core/groups/GLOBAL/select','PUT',{name:'LocalTest'});
  await expect('global blacklist','DIRECT','PROXY');
  await change('rule');await route('off');await expect('restore','PROXY','PROXY');
  assert.deepEqual((await api('/v1/config')).rules,['MATCH,Other']);
  await assert.rejects(route('whitelist',['Invalid/path.exe']),/400/);
  console.log('PASS');
 }catch(e){
  if(owned){const logs=(await api('/api/logs')).logs;console.log(logs.slice(-5).join('\n').slice(-900))}
  throw e;
 }finally{
  if(owned)await api('/api/core/stop','POST').catch(()=>{});
  if(proc.exitCode===null){proc.kill();await once(proc,'exit')}
  direct.close();proxy.close();
  assert.equal(fs.readdirSync(cwd).some(n=>n.startsWith('.meow-runtime-')),false);
  assert.equal(path.dirname(cwd),path.resolve(require('node:os').tmpdir()));
  assert.match(path.basename(cwd),/^meow-apps-[a-z0-9]+$/i);
  fs.rmSync(cwd,{recursive:true,force:true});
 }
})().catch(e=>{console.error(e.message);process.exitCode=1});

