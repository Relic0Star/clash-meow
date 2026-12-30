// Windows administrator. A test-only /29, no default routes or system proxy changes.
'use strict';
const fs=require('node:fs'),os=require('node:os'),net=require('node:net'),path=require('node:path'),assert=require('node:assert/strict');
const {once}=require('node:events'),{spawn,execFileSync,execFile}=require('node:child_process'),sleep=require('node:timers/promises').setTimeout;
const dgram=require('node:dgram'),http=require('node:http');
const listen=async s=>{s.listen(0,'127.0.0.1');await once(s,'listening');return s.address().port};
async function free(){const s=net.createServer(),p=await listen(s);await new Promise(r=>s.close(r));return p}
const ps=command=>execFileSync('powershell.exe',['-NoProfile','-NonInteractive','-Command',command],{encoding:'utf8',windowsHide:true}).trim();
async function upstream(label){
 const udp=dgram.createSocket('udp4'),sockets=new Set(),arrived=new Map();let echoed=0;
 udp.bind(0,'127.0.0.1');await once(udp,'listening');
 udp.on('message',(msg,r)=>{if(msg.length>=26){echoed++;arrived.set(msg.readUInt32BE(10),performance.now())}udp.send(Buffer.concat([msg.subarray(0,10),msg.length>=26?msg.subarray(10):Buffer.from(label)]),r.port,r.address)});
 const tcp=net.createServer(s=>{
  sockets.add(s);s.on('close',()=>sockets.delete(s));s.on('error',()=>{});
  s.once('data',()=>{
   s.write(Buffer.from([5,0]));
   s.once('data',req=>{
    const port=udp.address().port;
    s.write(Buffer.from([5,0,0,1,127,0,0,1,port>>8,port&255]));
    if(req[1]===1&&req.readUInt16BE(req.length-2)===18891){s.write('READY');s.once('data',data=>s.end(data));return}
    if(req[1]===1)s.once('data',()=>s.end('HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: '+label.length+'\r\n\r\n'+label));
   });
  });
 });
 return {port:await listen(tcp),echoed:()=>echoed,arrived,close(){for(const s of sockets)s.destroy();tcp.close();udp.close()}};
}
(async()=>{
 assert.equal(ps("Get-NetIPAddress -AddressFamily IPv4 | Where-Object IPAddress -like '192.0.2.*'"),'');
 const dir=path.resolve(process.argv[2]||'clash-meow-windows-x64');
 const cwd=fs.mkdtempSync(path.join(os.tmpdir(),'meow-game-'));
 const mixed=await free(),controller=await free(),manager=await free(),file=path.join(cwd,'config.yaml');
 const name='MeowGame'+process.pid,game=await upstream('GAME'),normal=await upstream('CLASH');
 const fixture='mixed-port: '+mixed+'\nexternal-controller: 127.0.0.1:'+controller+'\nlog-level: debug\nmode: rule\nallow-lan: false\ntun:\n  enable: false\n  device: '+name+'\n  auto-route: false\n  auto-detect-interface: false\n  dns-hijack: []\n  inet4-address: 192.0.2.1/29\nproxies:\n  - {name: Regular, type: socks5, server: 127.0.0.1, port: '+normal.port+', udp: true}\nrules: ["MATCH,Regular"]\n';
 fs.writeFileSync(file,fixture);
 const child=spawn(path.join(dir,'clash-meow.exe'),['--headless','--api-port',String(manager),'--config',file],{cwd,stdio:'ignore',windowsHide:true,env:{...process.env,LOCALAPPDATA:cwd}});
 const origin='http://127.0.0.1:'+manager;
 const api=async(route,method='GET',body)=>{
  const r=await fetch(origin+'/api/'+route,{method,body:body&&JSON.stringify(body),headers:{'content-type':'application/json'},signal:AbortSignal.timeout(35000)});
  const text=await r.text();if(!r.ok)throw Error(route+' '+r.status+' '+text.slice(0,200));return text&&JSON.parse(text)
 };
 const host='192.0.2.55',url='http://'+host+':18888/';
 const curl=()=>require('node:util').promisify(execFile)('curl.exe',['--max-time','4','--noproxy','*','-fsS',url],{windowsHide:true}).then(v=>v.stdout);
 const node=()=>new Promise((yes,no)=>http.get(url,{agent:false,signal:AbortSignal.timeout(4000)},r=>{
  let data='';r.on('data',d=>data+=d);r.on('end',()=>yes(data));
 }).on('error',no));
 async function udp(){
  const s=dgram.createSocket('udp4');
  try{const reply=once(s,'message',{signal:AbortSignal.timeout(4000)});s.send('hello',18889,host);return (await reply)[0].toString()}finally{s.close()}
 }
 function measureKernel(){
  if(!process.argv.includes('--resources'))return ()=>{};
  const pid=Number(ps('(Get-CimInstance Win32_Process -Filter "Name=\'meow.exe\' AND ParentProcessId='+child.pid+'").ProcessId'));
  assert(Number.isSafeInteger(pid)&&pid>0);
  const sample=()=>Number(ps('(Get-Process -Id '+pid+').TotalProcessorTime.Ticks'))/10000;
  const cpu=sample(),start=performance.now();
  return packets=>{
   const wall=performance.now()-start,ms=sample()-cpu;
   console.log(JSON.stringify({kernel:{packets,cpuMs:+ms.toFixed(2),wallMs:+wall.toFixed(2),cpuUsPerPacket:+(ms*1000/packets).toFixed(2)}}));
  };
 }
 async function playback(){
  // Send at a fixed cadence independently of replies, as games do.
  const flows=process.argv.includes('--parallel')?8:1;
  const sockets=Array.from({length:flows},()=>dgram.createSocket('udp4')),sent=new Map(),samples=[];
  const rounds=process.argv.includes('--long')?10200:1500,count=rounds*flows,period=8;
  const before=game.echoed(),other=normal.echoed();
  let unexpected=0,malformed=0;
  const packet=seq=>{
   const data=Buffer.alloc(flows===1?160:[72,160,512,1280][seq%4],0x7b);
   data.writeUInt32BE(seq);return data;
  };
  try{
   sockets.forEach((s,flow)=>s.on('message',data=>{
    const at=performance.now();
    if(data.length<4){malformed++;return}
    const seq=data.readUInt32BE(),start=sent.get(seq);
    if(start===undefined||seq%flows!==flow){unexpected++;return}
    if(!data.equals(packet(seq)))malformed++;
    samples.push(at-start);sent.delete(seq);
   }));
   const finishSample=measureKernel(),start=performance.now();
   for(let i=0;i<rounds;i++){
    const wait=start+i*period-performance.now();
    if(wait>0)await sleep(wait);
    for(let flow=0;flow<flows;flow++){
     const seq=i*flows+flow,data=packet(seq);
     sent.set(seq,performance.now());sockets[flow].send(data,18894,host);
    }
   }
   await sleep(250);samples.sort((a,b)=>a-b);
   finishSample(count);
   assert(samples.length,'no game datagrams returned');
   const p=f=>+samples[Math.floor((samples.length-1)*f)].toFixed(3);
   const overdue=samples.filter(ms=>ms>=250).length;
   console.log(JSON.stringify({gameRate:{flows,sent:count,received:samples.length,overdue,unexpected,malformed,median:p(.5),p95:p(.95),p99:p(.99),max:p(1)}}));
   assert.equal(unexpected,0);assert.equal(malformed,0);
   assert.equal(game.echoed()-before,count);assert.equal(normal.echoed(),other);
   assert.equal(sent.size,0);assert.equal(overdue,0);
  }finally{for(const s of sockets)s.close()}
 }
 async function benchmark(){
  const stats=times=>{
   times.sort((a,b)=>a-b);
   const percentile=p=>+times[Math.floor((times.length-1)*p)].toFixed(3);
   return {samples:times.length,median:percentile(.5),p95:percentile(.95),p99:percentile(.99),max:percentile(1)};
  };
  const first=[],steady=[],burst=[],greeting=[];
  console.log('TCP greeting');for(let i=0;i<12;i++){
   const start=performance.now(),s=net.connect(18891,host);
   try{
    const read=()=>once(s,'data',{signal:AbortSignal.timeout(3000)}).then(([data])=>data.toString());
    assert.equal(await read(),'READY');greeting.push(performance.now()-start);
    s.write('delayed payload');assert.equal(await read(),'delayed payload');
   }finally{s.destroy()}
  }
  let lost=0;
  const payload=Buffer.alloc(160,0x5a);
  console.log('UDP first');for(let i=0;i<100;i++){
   const t=performance.now();assert.equal(await udp(),'GAME');first.push(performance.now()-t);
  }
  const sock=dgram.createSocket('udp4');
  try{
   // A single lost datagram must be counted, not abort the entire run.
   // Discard late replies by sequence so they can't improve the next RTT.
   const stress=process.argv.includes('--stress'),long=process.argv.includes('--long');
   const count=process.argv.includes('--paced')?1200:stress?(long?500000:80000):long?10200:2200;
   const before=game.echoed();
   let steadyLost=0,late=0;
   const paced=process.argv.includes('--paced');
   const spacing=()=>sleep(8);
   const lateReplies=new Map();
   sock.on('message',data=>{
    const seq=data.readUInt32BE(),start=lateReplies.get(seq);
    if(start===undefined)return;
    lateReplies.delete(seq);late++;
    console.log('recovered UDP sequence',seq,'RTT ms',(performance.now()-start).toFixed(3));
   });
   const receive=seq=>new Promise((resolve,reject)=>{
    payload.writeUInt32BE(seq);
    const finish=value=>{clearTimeout(timer);sock.off('message',onReply);resolve(value)};
    const onReply=data=>{
     if(data.readUInt32BE()!==seq)return;
     const ms=performance.now()-start;
     if(!data.equals(payload))reject(Error('corrupt UDP echo'));
     finish(ms);
    };
    const timer=setTimeout(()=>{
     lateReplies.set(seq,start);
     const seen=game.arrived.get(seq);
     console.log('late UDP sequence',seq,'outbound ms',seen?(seen-start).toFixed(3):'pending');
     finish(null);
    },250);
    sock.on('message',onReply);
    const start=performance.now();sock.send(payload,18890,host,e=>{if(e)reject(e)});
   });
   const finishSample=measureKernel();
   console.log('UDP steady');for(let n=0;n<count;n++){
    const ms=await receive(n);
    if(ms===null){steadyLost++;if(steadyLost>10)throw Error('repeated UDP loss at '+n)}
    else if(n>=200)steady.push(ms);
    if(paced)await spacing();
   }
   finishSample(count);
   const upstreamLost=count-(game.echoed()-before);
   console.log('UDP bursts');for(let round=0;round<80;round++){
    const sent=new Map();
    await new Promise((resolve,reject)=>{
     const finish=()=>{clearTimeout(timer);sock.off('message',onReply);lost+=sent.size;resolve()};
     const onReply=msg=>{
      const id=msg.readUInt32BE();if(!sent.has(id))return;
      burst.push(performance.now()-sent.get(id));sent.delete(id);if(!sent.size)finish();
     };
     const timer=setTimeout(finish,150);
     sock.on('message',onReply);
     for(let j=0;j<24;j++){
      const id=count+round*24+j,packet=Buffer.from(payload);packet.writeUInt32BE(id);sent.set(id,performance.now());
      sock.send(packet,18890,host,e=>{if(e)reject(e)});
     }
    });
   }
   console.log(JSON.stringify({greeting:stats(greeting),first:stats(first),steady:stats(steady),burst:stats(burst),lost,steadyLost,upstreamLost,late,unreturned:lateReplies.size}));
   assert.equal(lost,0);assert.equal(steadyLost,0);assert.equal(upstreamLost,0);
  }finally{sock.close()}
 }
 function ensureTestRoute(){
  const route=ps("$ErrorActionPreference='Stop'; $nic=Get-NetIPAddress -IPAddress 192.0.2.1 -InterfaceAlias '"+name+"'; if(!$nic){throw 'Missing test device'}; $dst='"+host+"/32'; if(!(Get-NetRoute -DestinationPrefix $dst -ErrorAction SilentlyContinue)){New-NetRoute -InterfaceIndex $nic.InterfaceIndex -DestinationPrefix $dst -NextHop 0.0.0.0 -PolicyStore ActiveStore -ValidLifetime ([TimeSpan]::FromMinutes(2)) -PreferredLifetime ([TimeSpan]::FromMinutes(2)) | Out-Null}; (Get-NetRoute -DestinationPrefix $dst).InterfaceAlias");
  assert.equal(route,name);
 }
 async function check(label,a,b){
  const results=await Promise.all([node(),curl(),udp()].map(v=>v.catch(e=>e.message)));console.log(label,results);assert.deepEqual(results,[a,b,a]);
  assert.equal((await api('core/tun')).enable,true);
 }
 // A second manager uses only its local mixed listener. Its selected exit is
 // the first manager's isolated Wintun device. No second TUN is started.
 async function checkAdapter(){
  const work=path.join(cwd,'adapter');fs.mkdirSync(work);
  const local=await free(),control=await free(),admin=await free(),config=path.join(work,'config.yaml');
  fs.writeFileSync(config,'mixed-port: '+local+'\nexternal-controller: 127.0.0.1:'+control+'\nmode: rule\nrules: ["MATCH,REJECT"]\n');
  const peer=spawn(path.join(dir,'clash-meow.exe'),['--headless','--api-port',String(admin),'--config',config],{cwd:work,stdio:'ignore',windowsHide:true,env:{...process.env,LOCALAPPDATA:work}});
  const request=async(route,method='GET',body)=>{
   const r=await fetch('http://127.0.0.1:'+admin+'/api/'+route,{method,headers:{'content-type':'application/json'},body:body&&JSON.stringify(body),signal:AbortSignal.timeout(18000)});
   const data=await r.text();assert(r.ok,data);return JSON.parse(data);
  };
  const get=()=>require('node:util').promisify(execFile)('curl.exe',['--max-time','5','--noproxy','','--proxy','http://127.0.0.1:'+local,'-fsS',url],{windowsHide:true}).then(r=>r.stdout);
  let ours=false;
  try{
   for(let i=0;i<80;i++){try{if((await request('clash-info')).mixed_port===local){ours=true;break}}catch{}await sleep(100)}
   assert(ours);await request('core/start','POST');
   assert((await request('game-adapters')).includes(name));
   await assert.rejects(get());
   await request('app-routing','PUT',{...setting,games:['curl.exe'],exit:{adapter:name}});
   assert.equal(await get(),'CLASH');
   console.log('PASS adapter handoff to isolated Wintun');
  }finally{
   if(ours)await request('core/stop','POST').catch(()=>{});
   if(peer.exitCode===null){const end=once(peer,'exit');peer.kill();await end}
  }
 }
 const setting={mode:'games',whitelist:[],blacklist:[],games:['node.exe'],exit:{socks:game.port}};
 const set=value=>api('app-routing','PUT',value);
 let owned=false,closed=false,browser;
 try{
  for(let i=0;i<80;i++){try{if((await api('clash-info')).mixed_port===mixed){owned=true;break}}catch{}await sleep(100)}
  assert(owned);await api('core/start','POST');assert((await api('core/tun')).admin);
  await api('core/tun','PUT',{enable:true});
  assert.equal(ps("(Get-NetRoute -DestinationPrefix '192.0.2.0/29').InterfaceAlias"),name);
  assert(!(await api('game-adapters')).includes(name));
  ensureTestRoute();await check('baseline','CLASH','CLASH');
  if(process.argv.includes('--playback')){await set(setting);await check('game rate','GAME','CLASH');await playback();return}
  if(process.argv.includes('--bench')){
   await set(setting);await check('benchmark route','GAME','CLASH');await benchmark();return;
  }
  await checkAdapter();
  await assert.rejects(set({...setting,accelerators:['NODE.EXE']}),/400/);
  await assert.rejects(set({...setting,exit:{socks:mixed}}),/400/);
  await assert.rejects(set({...setting,exit:{adapter:name}}),/400/);
  await assert.rejects(set({...setting,games:[]}),/400/);
  if(process.argv.includes('--ui')){
   browser=await require('playwright').chromium.launch({channel:'msedge',headless:true});
   const p=await browser.newPage({viewport:{width:980,height:680}});p.setDefaultTimeout(7000);
   p.on('pageerror',e=>console.error(e.message));
   await p.route('**/api/updates/check',r=>r.fulfill({json:{available:false}}));
   await p.goto(origin);await p.click('[data-action=gameSetup]');
   assert.equal(await p.inputValue('#gameType'),'driver');
   assert.equal(await p.locator('#gamePort,#gameAdapter').count(),0);
   await p.click('[data-action=toggleApp][data-value="node.exe"]');
   await p.click('[data-action=gameList][data-value=accelerators]');
   assert.equal(await p.locator('#pickedApps .appChip').count(),0);
   await p.click('[data-action=gameList][data-value=games]');
   assert.equal(await p.locator('#pickedApps .appChip').count(),1);
   await p.click('[data-action=saveApps]');await p.waitForSelector('body:not(.pending,.switching) [data-action=saveApps]:disabled');
   assert.equal(await p.evaluate(()=>document.body.scrollWidth>innerWidth),false);
   await p.click('aside [data-action=home]');await p.waitForSelector('#acceleratorCard [data-action=apps]');
   assert.match(await p.innerText('#acceleratorCard'),/无网卡兼容/);
   assert.equal((await api('app-routing')).exit,'driver');
   assert.equal((await api('core/tun')).enable,true);
   assert.equal(await curl(),'CLASH');
   await p.click('#acceleratorCard [data-action=apps]');
   await p.selectOption('#gameType','socks');await p.fill('#gamePort',String(game.port));
   await p.selectOption('#gameType','driver');await p.selectOption('#gameType','socks');
   assert.equal(await p.inputValue('#gamePort'),String(game.port));
   await p.click('[data-action=saveApps]');await p.waitForSelector('body:not(.pending,.switching) [data-action=saveApps]:disabled');
   // Turning filtering off while a replacement port is incomplete must
   // preserve the last working game exit, even after the editor reopens.
   await p.fill('#gamePort','');
   await p.click('[data-action=appMode][data-value=off]');
   await p.click('[data-action=saveApps]');await p.waitForSelector('body:not(.pending,.switching) [data-action=saveApps]:disabled');
   assert.deepEqual((await api('app-routing')).exit,setting.exit);
   await p.click('[data-action=appMode][data-value=games]');
   assert.equal(await p.inputValue('#gamePort'),String(game.port));
   await p.click('[data-action=saveApps]');await p.waitForSelector('body:not(.pending,.switching) [data-action=saveApps]:disabled');
   await browser.close();browser=null;
  }else await set(setting);
  assert.deepEqual(await api('app-routing'),setting);
  await check('game selected','GAME','CLASH');
  const sizeProbe=dgram.createSocket('udp4');
  try{
   for(const size of [16,127,512,1200,1400,1472,64]){
    const packet=Buffer.alloc(size,size&255);
    const reply=once(sizeProbe,'message',{signal:AbortSignal.timeout(2000)});
    sizeProbe.send(packet,18892,host);
    assert.deepEqual((await reply)[0],packet);
   }
   console.log('PASS variable UDP payloads up to 1472 bytes');
  }finally{sizeProbe.close()}
  await assert.rejects(api('core/accelerator','PUT',{mode:'always'}),/409/);
  await set({...setting,games:['curl.exe']});await check('swap','CLASH','GAME');
  await set(setting);
  const second=(await api('profiles','POST',{name:'Other',content:fixture.replaceAll('Regular','Other')})).id.id;
  await api('profiles/'+second+'/activate','POST');await check('profile','GAME','CLASH');
  await api('ui/settings','PATCH',{mode:'global'});await check('global','GAME','CLASH');
  await api('core/reload','POST');ensureTestRoute();await check('restart','GAME','CLASH');
  assert(!fs.readFileSync(file,'utf8').includes('MEOW-GAME'));
  game.close();closed=true;
  await assert.rejects(node());assert.equal(await curl(),'CLASH');console.log('PASS unavailable exit');
  await set({...setting,mode:'off'});await check('off','CLASH','CLASH');
 }catch(e){
  if(owned)console.log((await api('logs')).logs.filter(l=>!l.includes('not supported')).slice(-5).map(l=>l.slice(-220)));
  throw e;
 }finally{
  if(browser)await browser.close();
  if(owned)ps("Get-NetRoute -InterfaceAlias '"+name+"' -DestinationPrefix '"+host+"/32' -ErrorAction SilentlyContinue | Remove-NetRoute -Confirm:$false -ErrorAction SilentlyContinue;exit 0");
  if(owned)await api('core/stop','POST').catch(()=>{});
  if(child.exitCode===null){const end=once(child,'exit');child.kill();await end}
  if(!closed)game.close();normal.close();
  assert.equal(path.dirname(cwd),path.resolve(os.tmpdir()));assert.match(path.basename(cwd),/^meow-game-[a-z0-9]+$/i);
  fs.rmSync(cwd,{recursive:true,force:true,maxRetries:3});
 }
})().catch(e=>{console.error(e);process.exitCode=1});
