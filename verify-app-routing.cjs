// Node 20+, Windows, loopback only. No system proxy or adapter changes.
const http=require('node:http'),fs=require('node:fs'),path=require('node:path'),net=require('node:net');
const {spawn,execFile}=require('node:child_process'),{once}=require('node:events');
const assert=require('node:assert/strict'),sleep=require('node:timers/promises').setTimeout;
let origin;
const dir=path.resolve(process.argv[2]||'clash-meow-windows-x64');
const api=async(p,method='GET',v)=>{
 const r=await fetch(origin+p,{method,headers:v?{'Content-Type':'application/json'}:{},body:v&&JSON.stringify(v),signal:AbortSignal.timeout(35000)});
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
 const curl=()=>new Promise((yes,no)=>execFile('curl.exe',['--max-time','5','--noproxy','','--proxy','http://127.0.0.1:'+mixed,'-sS',url],{windowsHide:true},(err,out)=>err?no(err):yes(out)));
 const node=()=>new Promise((yes,no)=>http.get({host:'127.0.0.1',port:mixed,path:url,headers:{Host:'127.0.0.1:'+port},agent:false,signal:AbortSignal.timeout(5000)},r=>{
  let data='';r.on('data',d=>data+=d);r.on('end',()=>yes(data));
 }).on('error',no));
 async function expect(label,a,b){const actual=[await curl(),await node()];console.log(label,actual.join(' / '));assert.deepEqual(actual,[a,b])}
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
  const priority=mode=>api('/api/core/accelerator','PUT',{mode});
  await priority('always');
  await expect('explicit local port while yielding','PROXY','PROXY');
  await priority('off');
  await route('whitelist');await expect('whitelist','PROXY','DIRECT');
  await route('blacklist');await expect('blacklist','DIRECT','PROXY');
  assert.equal(fs.readFileSync(file,'utf8'),base);
  await api('/api/core/reload','POST');await expect('restart','DIRECT','PROXY');
  const other=await api('/api/profiles','POST',{name:'Second profile',content:fixture.replaceAll('Pick','Other')});
  await api('/api/profiles/'+encodeURIComponent(other.id.id)+'/activate','POST');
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

