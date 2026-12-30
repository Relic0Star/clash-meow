// Windows Administrator integration test. Dedicated Wintun adapter, no default
// routes, no DNS interception, no system proxy, no access to user profiles.
'use strict';
const fs=require('node:fs'),os=require('node:os'),net=require('node:net'),path=require('node:path'),assert=require('node:assert/strict');
const {once}=require('node:events'),{spawn,execFileSync}=require('node:child_process'),sleep=require('node:timers/promises').setTimeout;
async function free(){const s=net.createServer().listen(0,'127.0.0.1');await once(s,'listening');const p=s.address().port;await new Promise(r=>s.close(r));return p}
(async()=>{
 const dir=path.resolve(process.argv[2]||'clash-meow-windows-x64');
 const cwd=fs.mkdtempSync(path.join(os.tmpdir(),'meow-isolated-tun-'));
 const mixed=await free(),controller=await free(),manager=await free(),file=path.join(cwd,'config.yaml');
 const name='MeowTest'+process.pid;
 const large=process.argv.includes('--large');
 const rules=large?Array.from({length:24000},(_,i)=>'  - DOMAIN,domain'+i+'.downloads.edges.example.application.services.internal.invalid,REJECT\n').join(''):'';
 const fixture='mixed-port: '+mixed+'\nexternal-controller: 127.0.0.1:'+controller+'\nmode: rule\nallow-lan: false\ntun:\n  enable: false\n  device: '+name+'\n  auto-route: false\n  auto-detect-interface: false\n  dns-hijack: []\n  inet4-address: 198.19.232.1/30\nproxies: []\nproxy-groups: []\nrules:\n'+rules+'  - MATCH,REJECT\n';
 if(large)assert(Buffer.byteLength(fixture)>1.5*1024*1024);
 const other=fixture+'dns:\n  enable: true\n  enhanced-mode: fake-ip\n  fake-ip-range: 198.19.232.1/24\n  nameserver: [1.1.1.1]\n';
 fs.writeFileSync(file,fixture);
 const env={...process.env,LOCALAPPDATA:cwd};delete env.HOME;delete env.XDG_CONFIG_HOME;
 const child=spawn(path.join(dir,'clash-meow.exe'),['--headless','--api-port',String(manager),'--config',file],{cwd,stdio:'ignore',windowsHide:true,env});
 const api=async(route,method='GET',body)=>{
  const r=await fetch('http://127.0.0.1:'+manager+'/api/'+route,{method,body:body&&JSON.stringify(body),headers:{'content-type':'application/json'},signal:AbortSignal.timeout(55000)});
  if(!r.ok)throw Error(route+' '+r.status+' '+(await r.text()).slice(0,200));return r.json()
 };
 let owned=false;
 try{
  for(let i=0;i<80;i++){try{if((await api('clash-info')).mixed_port===mixed){owned=true;break}}catch{}await sleep(100)}
  assert(owned);await api('core/start','POST');
  const service=process.argv.includes('--service'),rights=await api('core/tun');
  if(service){assert.equal(rights.admin,false);assert.equal(rights.service,true)}else assert(rights.admin);
  const initial=(await api('profiles')).current,second=(await api('profiles','POST',{name:'Fake',content:other})).id.id;
  const toggle=async enable=>{const t=performance.now();assert.equal((await api('core/tun','PUT',{enable})).enable,enable);return +(performance.now()-t).toFixed(1)};
  async function backgroundStart(){
   const start=performance.now();
   const pending=await api('core/tun','PUT',{enable:true,background:true});
   const accepted=performance.now()-start;
   assert.equal(pending.pending,true);assert.equal(pending.enable,false);
   const reads=[];
   for(;;){
    const t=performance.now();
    const [state]=await Promise.all([api('core/tun'),api('ui/runtime?overview=true')]);
    reads.push(performance.now()-t);
    if(state.pending===null){
     assert(!state.error&&state.enable&&state.saved,'TUN did not finish enabling');
     break;
    }
    assert.equal(state.pending,true);assert.equal(state.enable,false);
    assert(performance.now()-start<45000,'TUN enable timed out');
    await sleep(40);
   }
   const cold=performance.now()-start,maxRead=Math.max(...reads);
   console.log('Background TUN',JSON.stringify({accepted:+accepted.toFixed(1),reads:reads.length,maxRead:+maxRead.toFixed(1)}));
   assert(accepted<500&&maxRead<500,'desktop blocked while enabling TUN');
   return +cold.toFixed(1);
  }
  const cold=process.argv.includes('--background')?await backgroundStart():await toggle(true),switches=[];
  const identity=()=>execFileSync('powershell.exe',['-NoProfile','-NonInteractive','-Command',
   "$a=Get-NetAdapter -IncludeHidden -Name '"+name+"' -ErrorAction Stop;"+
   "$p=(Get-CimInstance Win32_Process -Filter \"Name='meow.exe' AND ParentProcessId="+child.pid+"\").ProcessId;"+
   "if(!$a.InterfaceGuid"+(service?'':' -or !$p')+"){exit 1};[string]$a.InterfaceGuid+' '+$p"
  ],{encoding:'utf8',windowsHide:true}).trim();
  const startIdentity=large?identity():null;
  for(const id of [second,initial,second,initial]){
   const t=performance.now();await api('profiles/'+id+'/activate','POST');switches.push(+(performance.now()-t).toFixed(1));
   assert.equal((await api('core/tun')).enable,true);assert.equal((await api('profiles')).current,id);
  }
  const modes=[],routing=[];
  const confirmTun=async()=>{
   const tun=await api('core/tun');
   assert.equal(tun.enable,true);assert.equal(tun.saved,true);
   assert.equal((await api('profiles')).current,initial);
  };
  for(const mode of ['direct','global','rule']){
   const t=performance.now();await api('ui/settings','PATCH',{mode});modes.push(+(performance.now()-t).toFixed(1));
   assert.equal((await api('clash-info')).mode,mode);await confirmTun();
  }
  for(const mode of ['whitelist','blacklist','off']){
   const setting={mode,whitelist:['node.exe'],blacklist:['curl.exe']};
   const t=performance.now();await api('app-routing','PUT',setting);routing.push(+(performance.now()-t).toFixed(1));
   assert.deepEqual(await api('app-routing'),setting);await confirmTun();
  }
  if(large){
   assert.equal(identity(),startIdentity,'TUN interface or core was replaced');
   assert.equal((await api('core/rules')).rules.length,24001);
   const home=path.join(cwd,'meow');
   if(fs.existsSync(home))assert(!fs.readdirSync(home).some(f=>f.startsWith('.meow-reload-')));
   console.log('PASS 24000 rules, same adapter and core after profile, mode and routing changes');
  }
  if(!process.argv.includes('--baseline')){
   const guard=mode=>api('core/accelerator','PUT',{mode});
   const status=()=>api('core/tun');
   const before=fs.readFileSync(file,'utf8');
   assert.equal((await status()).accelerator.mode,'off');
   await assert.rejects(guard('unknown'),/422/);
   const auto=await guard('auto');
   console.log('Another virtual adapter has public routes:',auto.active);
   if(process.argv.includes('--expect-conflict'))assert.equal(auto.active,true);
   assert.equal((await status()).enable,!auto.active);
   const held=await guard('always');
   assert.deepEqual(held,{mode:'always',active:true,error:null});
   assert.equal((await status()).enable,false);assert.equal((await status()).saved,true);
   await assert.rejects(toggle(true),/409/);
   assert.equal(fs.readFileSync(file,'utf8'),before);
   assert.equal(JSON.parse(fs.readFileSync(path.join(cwd,'data','accelerator.json'),'utf8')),'always');
   for(const id of [second,initial]){
    await api('profiles/'+id+'/activate','POST');
    assert.equal((await status()).enable,false);
   }
   await api('core/reload','POST');assert.equal((await status()).enable,false);
   await api('core/stop','POST');await api('core/start','POST');
   const after=await status();
   assert.equal(after.enable,false);assert.equal(after.saved,true);assert.equal(after.pending,null);
   assert.equal(after.accelerator.active,true);
   assert.equal((await guard('off')).active,false);await confirmTun();
   console.log('PASS accelerator priority, activation and restart while paused, saved TUN resume');
  }
  const off=await toggle(false),warm=await toggle(true);await toggle(false);
  if(process.argv.includes('--cycles')){
   // Only measure the direct child. A system service has a separate lifetime.
   const resources=()=>service?null:JSON.parse(execFileSync('powershell.exe',['-NoProfile','-NonInteractive','-Command',
    "$p=(Get-CimInstance Win32_Process -Filter \"Name='meow.exe' AND ParentProcessId="+child.pid+"\").ProcessId;"+
    "if(@($p).Count -ne 1){exit 1};Get-Process -Id $p|Select-Object Id,HandleCount,@{n='Threads';e={$_.Threads.Count}}|ConvertTo-Json -Compress"
   ],{encoding:'utf8',windowsHide:true}));
   const before=resources();
   const timings=[];
   for(let i=0;i<20;i++){
    const on=await toggle(true);await confirmTun();
    const off=await toggle(false),state=await api('core/tun');
    assert(!state.enable&&!state.saved);
    timings.push({on,off});
   }
   const maxOn=Math.max(...timings.map(t=>t.on)),maxOff=Math.max(...timings.map(t=>t.off));
   const after=resources();
   console.log('TUN cycles',JSON.stringify({cycles:timings.length,maxOn,maxOff,before,after}));
   if(before){
    assert.equal(after.Id,before.Id,'inner core restarted');
    assert(after.HandleCount-before.HandleCount<timings.length,'possible handle leak on TUN teardown');
    assert(after.Threads-before.Threads<timings.length,'possible reader leak on TUN teardown');
   }
   assert(maxOn<1000&&maxOff<1000,'slow TUN cycle');
  }
  if(!process.argv.includes('--baseline')){
   for(const mode of ['always','off'])await api('core/accelerator','PUT',{mode});
   const tun=await api('core/tun');assert(!tun.enable&&!tun.saved);
  }
  console.log({cold,switches,modes,routing,off,warm});
  const status=execFileSync('powershell.exe',['-NoProfile','-NonInteractive','-Command',"(Get-NetAdapter -IncludeHidden -Name '"+name+"' -ErrorAction SilentlyContinue).Status;exit 0"],{encoding:'utf8',windowsHide:true}).trim();
  console.log('Inactive adapter:',status||'removed');assert(!status||status==='Disconnected'||status==='Disabled');
  if(!process.argv.includes('--baseline')){assert(warm<1000,'adapter was recreated');assert(Math.max(...switches)<1300,'slow profile reload');assert(Math.max(...modes,...routing)<500,'mode or routing restarted the core')}
 }catch(e){
  if(owned)console.log((await api('logs')).logs.filter(l=>/TUN|Wintun|adapter|error/i.test(l)).slice(-9).map(l=>l.slice(-190)));
  throw e;
 }finally{
  if(owned)await api('core/stop','POST').catch(()=>{});
  if(child.exitCode===null){const end=once(child,'exit');child.kill();await end}
  assert.equal(path.dirname(cwd),path.resolve(os.tmpdir()));assert.match(path.basename(cwd),/^meow-isolated-tun-[a-z0-9]+$/i);
  fs.rmSync(cwd,{recursive:true,force:true,maxRetries:3});
 }
})().catch(e=>{console.error(e.message);process.exitCode=1});
