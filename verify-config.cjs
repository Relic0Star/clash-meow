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
 let referrer,following=0,loopCount=0;
 const target=http.createServer((req,res)=>{following++;res.end(conf)});
 const other='http://127.0.0.1:'+await listen(target)+'/other';
 let usage='upload=0; download=1073741824; total=4294967296; expire=1950000000';
 const source=http.createServer((req,res)=>{
  if(req.url.startsWith('/jump?')){res.writeHead(302,{Location:'/profile'});res.end();return}
  if(req.url==='/cross'){res.writeHead(302,{Location:other});res.end();return}
  if(req.url==='/loop'){loopCount++;res.writeHead(302,{Location:'/loop'});res.end();return}
  if(req.url==='/big'){res.writeHead(200,{'Content-Length':33554433});res.flushHeaders();res.end();return}
  referrer=req.headers.referer;
  agent=req.headers['user-agent'];
  res.setHeader('Content-Disposition',"attachment; filename*=UTF-8''Example%20Network.yaml");
  if(usage)res.setHeader('Subscription-Userinfo',usage);
  if(remote.startsWith('<html>'))res.setHeader('Content-Type','text/html; charset=utf-8');
  if(blockNext){const hold=blockNext;blockNext=null;hold(res,remote);return}
  res.end(remote)
 });
 const url='http://127.0.0.1:'+await listen(source)+'/profile';
 const occupied=net.createServer(s=>s.destroy()),busyPort=await listen(occupied);
 let firstHop='';
 target.on('connect',(req,s)=>{firstHop=req.url;s.on('error',e=>{if(e.code!=='ECONNRESET')throw e});s.end('HTTP/1.1 502 Rejected\r\nConnection: close\r\n\r\n')});
 const startup=conf.replace('port: 1}', 'port: '+target.address().port+'}').replace('["MATCH,DIRECT"]','["DOMAIN,fixture.invalid,Test","MATCH,DIRECT"]');
 fs.writeFileSync(file,startup);
 const child=spawn(path.join(dir,'clash-meow.exe'),['--headless','--config',file,'--api-port',String(manager)],{cwd,env:{...process.env,LOCALAPPDATA:cwd},windowsHide:true,stdio:'ignore'});
 const api=async(route,method='GET',body)=>{
  const r=await fetch(origin+route,{method,headers:{'content-type':'application/json',origin},body:body===undefined?undefined:JSON.stringify(body),signal:AbortSignal.timeout(40000)});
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
  assert(owned,'manager did not start');
  const viaMeow=()=>api('/api/profiles','POST',{url:'https://fixture.invalid/sub?token=fixture-only-secret',option:{self_proxy:true,timeout_seconds:3}});
  if(!process.argv.includes('--baseline'))await assert.rejects(viaMeow(),/503.*代理/);
  await boot();
  if(!process.argv.includes('--baseline')){
   await assert.rejects(viaMeow(),/502/);
   assert.equal(firstHop,'fixture.invalid:443');
   console.log('PASS self proxy requires a live core and follows its configured transport');
  }
  const first=(await profiles()).current,base=fs.readFileSync(file,'utf8');
  if(!process.argv.includes('--baseline')){
   const fetchProfile=(link,option={})=>api('/api/profiles','POST',{name:link,url:link,option});
   const baseUrl=new URL(url).origin;
   const inline=baseUrl+'/jump?token=fixture-only-secret';
   const imported=await fetchProfile(inline,{user_agent:'fixture-only-agent',proxy_url:'fixture-only-proxy'});
   assert.equal(referrer,undefined);
   for(const body of [imported,await profiles()])assert(!JSON.stringify(body).includes('fixture-only-'));
   const entry=imported.id.id;
   await api('/api/profiles/'+entry+'/update','POST',{});
   assert.equal(agent,'fixture-only-agent');
   assert.equal(referrer,undefined);
   await assert.rejects(api('/api/profiles/'+entry,'PATCH',{url:'http://192.0.2.2/sub'}),/400.*HTTPS/);
   await api('/api/profiles/'+entry,'DELETE');
   await assert.rejects(fetchProfile('http://192.0.2.2/sub?token=fixture-only-secret'),/400.*HTTPS/);
   await assert.rejects(fetchProfile(baseUrl+'/cross'),/502.*跳转/);assert.equal(following,0);
   await assert.rejects(fetchProfile(baseUrl+'/loop'),/502.*跳转/);assert.equal(loopCount,6);
   await assert.rejects(fetchProfile(baseUrl+'/big'),/413/);
   await assert.rejects(api('/api/core/proxies/DIRECT/delay?url='+encodeURIComponent('http://192.0.2.2/test')),/400.*HTTPS/);
   console.log('PASS redacted subscriptions, no Referer, HTTPS policy, redirect boundaries and size limit');
   if(process.argv.includes('--tls')){
    const https=require('node:https'),{execFileSync}=require('node:child_process');
    const openssl=process.env.OPENSSL||path.join(process.env.ProgramFiles,'Git','usr','bin','openssl.exe');
    execFileSync(openssl,['req','-x509','-newkey','rsa:2048','-nodes','-days','1','-subj','/CN=127.0.0.1','-addext','subjectAltName=IP:127.0.0.1','-keyout','test.key','-out','test.crt'],{cwd,windowsHide:true,stdio:'ignore'});
    let reads=0,handshakes=0;
    const tls=https.createServer({cert:fs.readFileSync(path.join(cwd,'test.crt')),key:fs.readFileSync(path.join(cwd,'test.key'))},(req,res)=>{reads++;res.end(conf)});
    tls.on('connection',()=>handshakes++);
    try{
     const testUrl='https://127.0.0.1:'+await listen(tls)+'/sub?token=fixture-only-secret';
     for(const skip of [false,true]){
      await assert.rejects(fetchProfile(testUrl,{danger_accept_invalid_certs:skip}),e=>e.message.startsWith('502')&&!e.message.includes('fixture-only'));
     }
     assert(handshakes>=2);assert.equal(reads,0);
    }finally{tls.close()}
    let connect='';
    const proxy=http.createServer();proxy.on('connect',(req,s)=>{connect=req.url;s.end('HTTP/1.1 502 Rejected\r\nConnection: close\r\n\r\n')});
    try{
     const proxy_url='http://127.0.0.1:'+await listen(proxy);
     await assert.rejects(fetchProfile('https://fixture.invalid/sub?token=fixture-only-secret',{with_proxy:true,proxy_url}),/502/);
     assert.equal(connect,'fixture.invalid:443');
    }finally{proxy.close()}
    console.log('PASS untrusted TLS refused before HTTP, legacy bypass ignored, explicit CONNECT destination');
   }
  }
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
  if(!process.argv.includes('--baseline')){
   remote=conf.replace('type: http, server: 127.0.0.1, port: 1','type: hysteria2, server: 127.0.0.1, port: 443, password: test, up: 20, down: 100');
   usage='';
   const hy=(await api('/api/profiles','POST',{name:'HY2',url})).id.id;
   const route='/api/profiles/'+hy,entry=async()=>(await profiles()).items.find(p=>p.uid===hy);
   const plan={total:1610612736,expire:1950000000};
   const original=await content(hy);
   assert.match(original,/hysteria2/);
   assert.equal((await entry()).usage.total,null);assert.equal((await entry()).usage.expire,null);
   const cross=await fetch(origin+route,{method:'PATCH',headers:{'content-type':'application/json',origin:'https://example.invalid'},body:JSON.stringify({plan})});
   assert.equal(cross.status,403);assert.equal((await entry()).plan,null);
   await api(route,'PATCH',{plan});
   assert.deepEqual((await entry()).plan,plan);
   await assert.rejects(api(route,'PATCH',{plan:{total:0}}),/400/);
   await assert.rejects(api(route,'PATCH',{plan:{expire:1950000000000}}),/400/);
   await assert.rejects(api(route,'PATCH',{plan:{upload:128}}),/422/);
   await assert.rejects(api('/api/profiles/'+second,'PATCH',{plan}),/400/);
   usage='upload=3; download=2; expire=0';
   await api(route+'/usage','POST',null);
   const partial=await entry();
   assert.equal(partial.usage.total,null);assert.equal(partial.usage.expire,0);assert.deepEqual(partial.plan,plan);
   usage='total=4294967296; expire=1960000000';
   await api(route+'/update','POST',{});
   const full=await entry();
   assert.equal(full.usage.total,4294967296);assert.equal(full.usage.expire,1960000000);assert.deepEqual(full.plan,plan);
   assert.equal(await content(hy),original);
   usage='';remote+='# renew\n';
   await api(route+'/update','POST',{});await api(route,'PATCH',{name:'HY2 renamed'});
   assert.deepEqual((await entry()).plan,plan);assert.equal((await entry()).usage.total,null);
   await api(route,'PATCH',{plan:{total:null,expire:null}});assert.equal((await entry()).plan,null);
   await api(route,'PATCH',{plan});await api(route,'PATCH',{url:url+'?new'});
   assert.equal((await entry()).plan,null);assert.equal((await entry()).usage,null);
   await check(second);
   console.log('PASS Hysteria 2 local plan, separate provider data, validation, refresh, clearing and URL isolation');
  }
 }finally{
  if(owned)await api('/api/core/stop','POST').catch(()=>{});
  if(child.exitCode===null){const end=once(child,'exit');child.kill();await end}
  target.close();source.close();occupied.close();
  assert.equal(path.dirname(cwd),path.resolve(os.tmpdir()));assert.match(path.basename(cwd),/^meow-config-test-[a-z0-9]+$/i);
  fs.rmSync(cwd,{recursive:true,force:true,maxRetries:3});
 }
})().catch(e=>{console.error(e.stack);process.exitCode=1});
