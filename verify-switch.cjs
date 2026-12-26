// Compare a packaged build with --baseline, or require live reload by default.
// Windows, loopback only. The fixture never changes the system proxy or driver.
'use strict';
const assert=require('node:assert/strict'),net=require('node:net'),fs=require('node:fs'),os=require('node:os'),path=require('node:path');
const {spawn,execFileSync}=require('node:child_process'),{once}=require('node:events'),sleep=require('node:timers/promises').setTimeout;
async function free(){
 const s=net.createServer().listen(0,'127.0.0.1');await once(s,'listening');
 const p=s.address().port;await new Promise(r=>s.close(r));return p;
}
(async()=>{
 const dir=path.resolve(process.argv[2]||'clash-meow-windows-x64');
 const mixed=await free(),ctl=await free(),manager=await free(),origin='http://127.0.0.1:'+manager;
 const cwd=fs.mkdtempSync(path.join(os.tmpdir(),'meow-switch-')),file=path.join(cwd,'config.yaml');
 const nodes=Array.from({length:180},(_,i)=>'  - {name: N'+i+', type: http, server: 127.0.0.1, port: 1}');
 const rules=Array.from({length:3000},(_,i)=>'  - DOMAIN,domain'+i+'.invalid,REJECT');
 const fixture='mixed-port: '+mixed+'\nexternal-controller: 127.0.0.1:'+ctl+'\nsecret: local-fixture\nallow-lan: false\nmode: rule\ntun: {enable: false}\nproxies:\n'+nodes.join('\n')+'\nproxy-groups:\n  - {name: Pick, type: select, proxies: [N1, N2]}\nrules:\n'+rules.join('\n')+'\n  - MATCH,DIRECT\n';
 fs.writeFileSync(file,fixture,{flag:'wx'});
 const child=spawn(path.join(dir,'clash-meow.exe'),['--headless','--api-port',String(manager),'--config',file],{cwd,stdio:'ignore',windowsHide:true,env:{...process.env,LOCALAPPDATA:cwd}});
 const pid=()=>Number(execFileSync('powershell.exe',['-NoProfile','-NonInteractive','-Command','(Get-CimInstance Win32_Process -Filter "Name=\'meow.exe\' AND ParentProcessId='+child.pid+'").ProcessId'],{windowsHide:true,encoding:'utf8'}).trim());
 async function api(route,method='GET',body){
  const r=await fetch(origin+route,{method,body:body&&JSON.stringify(body),headers:{'content-type':'application/json',origin},signal:AbortSignal.timeout(40000)});
  if(!r.ok)throw Error(route+' '+r.status);const text=await r.text();return text?JSON.parse(text):null;
 }
 let owned=false;
 try{
  for(let n=0;n<80;n++){try{if((await api('/api/clash-info')).mixed_port===mixed){owned=true;break}}catch{}await sleep(100)}
  assert(owned);await api('/api/core/start','POST');
  const first=(await api('/api/profiles')).current;
  const second=(await api('/api/profiles','POST',{name:'Other',content:fixture.replace('name: Pick','name: Other')})).id.id;
  const before=pid();assert(before>0);
  const times={profile:[],chain:[],mode:[],routing:[],missingTarget:[]};
  async function sample(key,fn){
   const start=performance.now();await fn();times[key].push(+(performance.now()-start).toFixed(1));
  }
  for(const id of [second,first,second,first]){
   await sample('profile',()=>api('/api/profiles/'+id+'/activate','POST'));
   assert.equal((await api('/api/profiles')).current,id);
   assert.equal((await api('/api/core/rules')).rules.length,3001);
   assert((await api('/api/core/proxies')).proxies[id===first?'Pick':'Other']);
  }
  // A busy DNS socket rejects a candidate before Meow publishes new routes.
  // Keep the active core and its adapter instead of restarting on HTTP 503.
  if(!process.argv.includes('--baseline')){
   const udp=require('node:dgram').createSocket('udp4');
   try{
    udp.bind(0,'127.0.0.1');await once(udp,'listening');
    const invalid=fixture+'dns:\n  enable: true\n  listen: 127.0.0.1:'+udp.address().port+'\n  nameserver: [1.1.1.1]\n';
    const bad=(await api('/api/profiles','POST',{name:'DNS conflict',content:invalid})).id.id;
    await assert.rejects(api('/api/profiles/'+bad+'/activate','POST'),/503/);
    assert.equal((await api('/api/profiles')).current,first);
    assert.equal((await api('/api/core/rules')).rules.length,3001);
   }finally{udp.close()}
  }
  const afterProfiles=pid();
  for(const hops of [['N1','N2'],['N2','N1'],['N0','N1','N2'],null]){
   await sample('chain',()=>api('/api/proxy-chain','PUT',{enabled:!!hops,hops:hops||['N0','N1','N2']}));
   assert.equal((await api('/api/proxy-chain')).enabled,!!hops);
   assert.equal((await api('/api/core/rules')).rules.length,hops?3:3001);
  }
  const afterChains=pid();
  const baseline=process.argv.includes('--baseline');
  const live=async()=>{const r=await fetch('http://127.0.0.1:'+ctl+'/configs',{headers:{authorization:'Bearer local-fixture'}});assert(r.ok);return r.json()};
  await api('/api/core/groups/Pick/select','PUT',{name:'N2'});
  const sockets=new Set(),echo=net.createServer(s=>{sockets.add(s);s.on('error',()=>{});s.pipe(s)});
  echo.listen(0,'127.0.0.1');await once(echo,'listening');
  const tunnel=net.connect(mixed,'127.0.0.1');tunnel.on('error',()=>{});
  try{
   await once(tunnel,'connect');
   const target='127.0.0.1:'+echo.address().port;
   tunnel.write('CONNECT '+target+' HTTP/1.1\r\nHost: '+target+'\r\n\r\n');
   assert.match((await once(tunnel,'data',{signal:AbortSignal.timeout(4000)}))[0].toString(),/200/);
   for(const mode of ['direct','global','direct','rule']){
    await sample('mode',()=>api('/api/ui/settings','PATCH',{mode}));
    assert.equal((await live()).mode.toLowerCase(),mode);
    assert.equal((await api('/api/clash-info')).mode,mode);
    assert.match(fs.readFileSync(file,'utf8'),new RegExp('^mode: '+mode+'$','m'));
    if(!baseline){
     assert(!tunnel.destroyed,'mode switch closed established TCP');
     tunnel.write('ping');
     assert.equal((await once(tunnel,'data',{signal:AbortSignal.timeout(3000)}))[0].toString(),'ping');
     assert.equal((await api('/api/core/proxies')).proxies.Pick.now,'N2');
    }
   }
   console.log('Established TCP after mode changes:',!tunnel.destroyed);
  }finally{tunnel.destroy();for(const s of sockets)s.destroy();echo.close()}
  const afterModes=pid();
  for(const mode of ['whitelist','blacklist','whitelist','off']){
   const routing={mode,whitelist:['node.exe'],blacklist:['curl.exe']};
   await sample('routing',()=>api('/api/app-routing','PUT',routing));
   assert.deepEqual(await api('/api/app-routing'),routing);
   assert.equal((await api('/api/core/rules')).rules.length,mode==='off'?3001:3002);
  }
  const custom=rules=>api('/api/custom-rules','PUT',rules);
  const local={kind:'DOMAIN',value:'custom.invalid',target:'Pick',enabled:true};
  await custom([local]);
  assert.equal((await api('/api/core/rules')).rules[0].payload,local.value);
  await api('/api/profiles/'+second+'/activate','POST');
  for(let i=0;i<10;i++){
   local.enabled=!local.enabled;
   await sample('missingTarget',()=>custom([local]));
   assert.equal((await api('/api/custom-rules')).rules[0].enabled,local.enabled);
  }
  assert.equal((await api('/api/core/rules')).rules.length,3001);
  await api('/api/profiles/'+first+'/activate','POST');
  assert.equal((await api('/api/core/rules')).rules[0].payload,local.value);
  await custom([]);
  const same=before===afterProfiles&&before===afterChains&&before===afterModes&&before===pid();
  console.log('180 nodes, 3000 domain rules, API elapsed ms',times,'same core PID:',same);
  if(!process.argv.includes('--baseline'))assert(same,'compatible switches restarted the core');
  assert.equal((await api('/api/core/tun')).enable,false);
  assert.equal((await api('/v1/config')).tun.enable,false);
 }finally{
  if(owned)await api('/api/core/stop','POST').catch(()=>{});
  if(child.exitCode===null){const exited=once(child,'exit');child.kill();await exited}
  assert.equal(path.dirname(cwd),path.resolve(os.tmpdir()));assert.match(path.basename(cwd),/^meow-switch-[a-z0-9]+$/i);
  fs.rmSync(cwd,{recursive:true,force:true,maxRetries:3});
 }
})().catch(e=>{console.error(e.stack);process.exitCode=1});
