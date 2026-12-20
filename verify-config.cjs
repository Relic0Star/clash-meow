// Exercise failed profile changes with an isolated manager and loopback-only Meow.
'use strict';
const assert=require('node:assert/strict'),net=require('node:net'),http=require('node:http');
const fs=require('node:fs'),os=require('node:os'),path=require('node:path');
const {spawn}=require('node:child_process'),{once}=require('node:events'),sleep=require('node:timers/promises').setTimeout;
async function listen(s){s.listen(0,'127.0.0.1');await once(s,'listening');return s.address().port}
async function unused(){const s=net.createServer(),p=await listen(s);await new Promise(r=>s.close(r));return p}
(async()=>{
 const dir=path.resolve(process.argv[2]||'clash-meow-windows-x64');
 const cwd=fs.mkdtempSync(path.join(os.tmpdir(),'meow-config-test-')),file=path.join(cwd,'config.yaml');
 const mixed=await unused(),ctl=await unused(),manager=await unused(),origin='http://127.0.0.1:'+manager;
 const conf='mode: Rule\nmixed-port: '+mixed+'\nexternal-controller: 127.0.0.1:'+ctl+'\nallow-lan: false\ndns:\n  enable: false\n  default-nameserver: [1.1.1.1]\n  fallback-filter: {geoip: false}\nproxies:\n  - {name: Test, type: http, server: 127.0.0.1, port: 1}\nproxy-groups:\n  - {name: Pick, type: select, proxies: [DIRECT, Test], hidden: true}\nrules: ["MATCH,DIRECT"]\n';
 const invalid=conf.replace('MATCH,DIRECT','INVALID-RULE-TYPE,example.test,DIRECT');
 let remote=conf,agent='',owned=false,blockNext=null;
 let usage='upload=0; download=1073741824; total=4294967296; expire=1950000000';
 const source=http.createServer((req,res)=>{
  agent=req.headers['user-agent'];
  res.setHeader('Content-Disposition',"attachment; filename*=UTF-8''Example%20Network.yaml");
  if(usage)res.setHeader('Subscription-Userinfo',usage);
  if(remote.startsWith('<html>'))res.setHeader('Content-Type','text/html; charset=utf-8');
  if(blockNext){const hold=blockNext;blockNext=null;hold(res,remote);return}
  res.end(remote)
 });
 const url='http://127.0.0.1:'+await listen(source)+'/profile';
 const occupied=net.createServer(s=>s.destroy()),busyPort=await listen(occupied);
 fs.writeFileSync(file,conf);
 const child=spawn(path.join(dir,'clash-meow.exe'),['--headless','--config',file,'--api-port',String(manager)],{cwd,env:{...process.env,LOCALAPPDATA:cwd},windowsHide:true,stdio:'ignore'});
 const api=async(route,method='GET',body)=>{
  const r=await fetch(origin+route,{method,headers:{'content-type':'application/json'},body:body===undefined?undefined:JSON.stringify(body),signal:AbortSignal.timeout(40000)});
  const t=await r.text();if(!r.ok)throw Error(r.status+' '+t.slice(0,160));return t?JSON.parse(t):null;
 };
 const profiles=()=>api('/api/profiles'),boot=()=>api('/api/core/start','POST');
 const patch=body=>api('/api/ui/settings','PATCH',body);
 const check=async id=>{
  assert.equal((await profiles()).current,id);
  assert.equal((await api('/api/clash-info')).mixed_port,mixed);
  assert.equal((await api('/api/ui/runtime?overview=true')).healthy,true);
  assert.equal((await api('/api/core/rules')).rules.at(-1).proxy,'DIRECT');
 };
 try{
  for(let i=0;i<80;i++){try{if((await api('/api/clash-info')).mixed_port===mixed){owned=true;break}}catch{}if(child.exitCode!==null)break;await sleep(100)}
  assert(owned,'manager did not start');await boot();
  const first=(await profiles()).current,base=fs.readFileSync(file,'utf8');
  const c=await api('/v1/config');
  assert.equal(c.mode,'rule');assert.equal(c.dns.enable,false);
  assert.equal(c.dns['fallback-filter'].geoip,false);assert.deepEqual(c.dns['default-nameserver'],['1.1.1.1']);
  assert.equal(c['proxy-groups'][0].hidden,true);
  assert.equal((await patch({mode:'RULE','mixed-port':mixed})).reloaded,false);
  await assert.rejects(patch({port:mixed}),/400/);
  await assert.rejects(api('/api/profiles/'+first,'DELETE'),/400/);
  await check(first);console.log('PASS DNS and group fields, no-op changes, duplicate ports, active profile protection');
  const bad=(await api('/api/profiles','POST',{name:'Broken',content:invalid})).id.id;
  await assert.rejects(api('/api/profiles/'+bad+'/activate','POST'),/恢复/);
  await check(first);assert.equal(fs.readFileSync(file,'utf8'),base);
  await assert.rejects(api('/api/profiles/save','POST',{uid:first,file_data:invalid}),/恢复/);
  await check(first);assert.equal(fs.readFileSync(file,'utf8'),base);
  const content=async id=>(await fetch(origin+'/api/profiles/'+id+'/content')).text();
  assert.equal(await content(first),base);
  console.log('PASS failed activation and edit restore runtime and saved source');
  await assert.rejects(patch({'mixed-port':busyPort}),/恢复|占用/);
  await check(first);assert.equal(fs.readFileSync(file,'utf8'),base);
  console.log('PASS occupied listener recovery');
  const large=conf+'#'+'x'.repeat(2200000)+'\n';
  const largeResult=await api('/api/profiles','POST',{name:'Large inline',content:large}).catch(e=>e.message.slice(0,3));
  if(!process.argv.includes('--baseline'))assert(largeResult.id,'inline import: '+largeResult);
  console.log('2.2 MB inline YAML',largeResult.id?'accepted':largeResult);
  if(largeResult.id){
   await api('/api/profiles/save','POST',{uid:largeResult.id.id,file_data:large+'# edit\n'});
   assert.equal((await content(largeResult.id.id)).length,large.length+7);
   await api('/api/profiles/'+largeResult.id.id,'DELETE');
  }
  remote=Buffer.from(conf+'# encoded\n').toString('base64url').match(/.{1,50}/g).join('\r\n');
  const encoded=await api('/api/profiles','POST',{name:'Encoded',url}).catch(e=>e.message.slice(0,3));
  if(!process.argv.includes('--baseline'))assert(encoded.id,'wrapped Base64 import: '+encoded);
  console.log('Wrapped Base64 subscription',encoded.id?'accepted':encoded);
  if(encoded.id){assert.equal(await content(encoded.id.id),conf+'# encoded\n');await api('/api/profiles/'+encoded.id.id,'DELETE')}
  remote=conf;
  const second=(await api('/api/profiles','POST',{name:'Remote',url,option:{user_agent:'MeowConfigTest'}})).id.id;
  await api('/api/profiles/'+second+'/activate','POST');await check(second);
  const account=async()=>(await profiles()).items.find(p=>p.uid===second).usage;
  const initial=await account();
  assert.equal(initial.provider,'Example Network');assert.equal(initial.upload,0);assert.equal(initial.download,1073741824);
  assert.equal(initial.total,4294967296);assert.equal(initial.expire,1950000000);
  if(!process.argv.includes('--baseline')){
   remote='<html>Sign in</html>';usage='';
   await assert.rejects(api('/api/profiles/'+second+'/usage','POST',null),/502/);
   assert.deepEqual(await account(),initial);remote=conf;
   console.log('PASS HTML response preserves saved account usage');
  }
  usage='upload=64;download=1;total=0;expire=0';
  const unchanged=await api('/api/profiles/'+second+'/update','POST',{});
  assert.equal(unchanged.reloaded,false);assert.equal((await account()).total,0);
  const saved=fs.readFileSync(file,'utf8');
  remote=invalid;usage='';
  const snapshot=await api('/api/profiles/'+second+'/usage','POST',null);
  assert.equal(snapshot.provider,'Example Network');assert.equal(snapshot.total,null);assert.equal(snapshot.expire,null);
  assert.equal(await content(second),conf);assert.equal(fs.readFileSync(file,'utf8'),saved);
  await check(second);console.log('PASS provider, usage, zero limits, missing headers and metadata-only refresh');
  usage='upload=123; download=67; total=1234; expire=0';agent='';
  await assert.rejects(api('/api/profiles/'+second+'/update','POST',{}),/恢复/);
  assert.equal(agent,'MeowConfigTest');await check(second);assert.equal(await content(second),conf);
  assert.deepEqual(await account(),snapshot);
  remote=conf.replace('Pick','Refreshed');
  agent='';await api('/api/profiles/'+second+'/update','POST',{option:{timeout_seconds:5}});await check(second);
  assert.equal(agent,'MeowConfigTest');
  assert.equal(await content(second),remote);assert.equal((await api('/v1/config'))['proxy-groups'][0].name,'Refreshed');
  assert.equal((await account()).upload,123);
  await patch({mode:'global'});
  await api('/api/profiles/'+second,'PATCH',{name:'Renamed',option:{user_agent:'Changed'}});
  assert.equal((await api('/api/clash-info')).mode,'global');
  assert.equal((await profiles()).items.find(p=>p.uid===second).name,'Renamed');
  // Complete an older usage query after a manual update within the same second.
  const waitForResponse=()=>new Promise(resolve=>{blockNext=(res,body)=>resolve(()=>res.end(body))});
  const pending=waitForResponse();
  usage='upload=77;download=0;total=2345';
  const stale=api('/api/profiles/'+second+'/usage','POST',null);
  const finish=await pending;
  usage='upload=321;download=0;total=2345';
  await api('/api/profiles/'+second+'/update','POST',{});
  finish();await stale;
  const last=(await account()).upload;
  console.log('Manual usage preserved after slower background request:',last===321);
  if(!process.argv.includes('--baseline'))assert.equal(last,321);
  const waiting=waitForResponse();
  const old=api('/api/profiles/'+second+'/usage','POST',null);
  const unblock=await waiting;
  await api('/api/profiles/'+second,'PATCH',{url:''});
  unblock();await assert.rejects(old,/409/);
  const local=(await profiles()).items.find(p=>p.uid===second);
  assert.equal(local.type,'local');assert(!local.url);assert.equal(local.usage,null);
  console.log('PASS failed and successful remote refresh, saved network options, metadata isolation and URL removal');
 }finally{
  if(owned)await api('/api/core/stop','POST').catch(()=>{});
  if(child.exitCode===null){const end=once(child,'exit');child.kill();await end}
  source.close();occupied.close();
  assert.equal(path.dirname(cwd),path.resolve(os.tmpdir()));assert.match(path.basename(cwd),/^meow-config-test-[a-z0-9]+$/i);
  fs.rmSync(cwd,{recursive:true,force:true,maxRetries:3});
 }
})().catch(e=>{console.error(e.stack);process.exitCode=1});
