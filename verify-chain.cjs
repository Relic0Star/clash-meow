// Integration test for the desktop manager and native Meow relay. All fixtures bind only to loopback.
'use strict';
const assert=require('node:assert/strict'),net=require('node:net'),http=require('node:http'),fs=require('node:fs'),os=require('node:os'),path=require('node:path');
const {spawn,execFile}=require('node:child_process'),{once}=require('node:events'),sleep=require('node:timers/promises').setTimeout;
const dir=path.resolve(process.argv[2]||'clash-meow-windows-x64');
async function listen(server){server.listen(0,'127.0.0.1');await once(server,'listening');return server.address().port}
async function free(){const s=net.createServer(),p=await listen(s);await new Promise(r=>s.close(r));return p}
(async()=>{
 const cwd=fs.mkdtempSync(path.join(os.tmpdir(),'meow-chain-')),file=path.join(cwd,'config.yaml');
 const trace=[],servers=[],allowed=new Set(),ports={};let fail='',browser;
 const dest=http.createServer((_,res)=>{trace.push('target');res.end('arrived')});
 const target=await listen(dest);servers.push(dest);allowed.add(target);
 for(const name of ['A','B','C']){
  const proxy=http.createServer();
  proxy.on('connect',(req,client,head)=>{
   client.on('error',()=>{});
   const [,p]=/^127\.0\.0\.1:(\d+)$/.exec(req.url)||[];
   trace.push(name);
   if(!allowed.has(+p)||fail===name){client.end('HTTP/1.1 502 Bad Gateway\r\nConnection: close\r\n\r\n');return}
   const out=net.connect(+p,'127.0.0.1',()=>{
    client.write('HTTP/1.1 200 Connection Established\r\n\r\n');
    if(head.length)out.write(head);
    client.pipe(out);out.pipe(client);
   });
   out.on('error',()=>client.destroy());client.on('close',()=>out.destroy());out.on('close',()=>client.destroy());
  });
  ports[name]=await listen(proxy);allowed.add(ports[name]);servers.push(proxy);
 }
 const mixed=await free(),ctl=await free(),manager=await free(),origin='http://127.0.0.1:'+manager;
 const fixture='mixed-port: '+mixed+'\nexternal-controller: 127.0.0.1:'+ctl+'\nmode: rule\nproxies:\n'+Object.entries(ports).map(([name,port])=>'  - {name: '+name+', type: http, server: 127.0.0.1, port: '+port+'}\n').join('')+'  - {name: Broken, type: ss, server: 127.0.0.1, port: 1, cipher: invalid, password: test}\nproxy-groups:\n  - {name: Pick, type: select, proxies: [A, B, C]}\nrules: ["MATCH,DIRECT"]\n';
 fs.writeFileSync(file,fixture);
 const proc=spawn(path.join(dir,'clash-meow.exe'),['--headless','--api-port',String(manager),'--config',file],{cwd,windowsHide:true,env:{...process.env,LOCALAPPDATA:cwd}});
 async function api(route,method='GET',body){
  const r=await fetch(origin+route,{method,body:body&&JSON.stringify(body),headers:{'content-type':'application/json',origin},signal:AbortSignal.timeout(35000)});
  const text=await r.text();if(!r.ok)throw Error(r.status+' '+text.slice(0,160));return text?JSON.parse(text):null
 }
 const apply=(hops,enabled=true)=>api('/api/proxy-chain','PUT',{enabled,hops});
 const visit=()=>new Promise(resolve=>execFile('curl.exe',['--disable','-fsS','--max-time','4','--noproxy','','--proxy','http://127.0.0.1:'+mixed,'http://127.0.0.1:'+target+'/'],{windowsHide:true},(e,out)=>resolve(!e&&out==='arrived')));
 async function expect(order,ok=true){trace.length=0;assert.equal(await visit(),ok);assert.deepEqual(trace,order.split(' '));console.log('PASS',order)}
 // Send a SOCKS5 UDP datagram to a local sink. The direct control confirms the harness works.
 async function udp(expected){
  const dgram=require('node:dgram'),sink=dgram.createSocket('udp4'),client=dgram.createSocket('udp4');
  const tcp=net.connect(mixed,'127.0.0.1');tcp.setTimeout(3500,()=>tcp.destroy(Error('SOCKS timeout')));
  try{
   await once(tcp,'connect');
   sink.bind(0,'127.0.0.1');await once(sink,'listening');
   const port=sink.address().port;
   const read=async size=>{const parts=[];let n=0;while(n<size){const [piece]=await once(tcp,'data');parts.push(piece);n+=piece.length}return Buffer.concat(parts)};
   tcp.write(Buffer.from([5,1,0]));assert.deepEqual([...await read(2)],[5,0]);
   tcp.write(Buffer.from([5,3,0,1,0,0,0,0,0,0]));const reply=await read(10);
   assert.equal(reply[1],0);assert.equal(reply[3],1);
   const packet=Buffer.from([0,0,0,1,127,0,0,1,port>>8,port&255,42]);
   const result=Promise.race([once(sink,'message').then(([b])=>b[0]===42),sleep(800,false)]);
   client.send(packet,reply.readUInt16BE(8),'127.0.0.1');
   assert.equal(await result,expected);console.log('PASS UDP',expected?'direct control':'blocked');
  }finally{tcp.destroy();sink.close();client.close()}
 }
 let owned=false;
 try{
  for(let n=0;n<80;n++){try{if((await api('/api/clash-info')).mixed_port===mixed){owned=true;break}}catch{}await sleep(100)}
  assert(owned);await api('/api/core/start','POST');const initial=fs.readFileSync(file,'utf8');
  const opts=await api('/api/proxy-chain');assert.equal(opts.enabled,false);assert.equal(opts.candidates.length,4);
  assert.deepEqual(Object.keys(opts.candidates[0]).sort(),['kind','name']);
  await expect('target');await udp(true);
  const block=value=>api('/api/custom-rules','PUT',[{kind:'NETWORK',value,target:'REJECT',enabled:true}]);
  await block('UDP');await expect('target');await udp(false);
  for(const invalid of [['A'],['B','B'],['A','unknown'],['DIRECT','C']])await assert.rejects(apply(invalid),/400/);
  await apply(['A','B']);await expect('A B target');
  await block('TCP');assert.equal((await api('/api/custom-rules')).active,false);
  await api('/api/core/reload','POST');await expect('A B target');
  // The normal profile tolerates the invalid cipher. Strict relay activation must roll back.
  await assert.rejects(apply(['A','Broken','B']),/恢复/);
  assert.deepEqual((await api('/api/proxy-chain')).hops,['A','B']);
  await expect('A B target');await udp(false);
  const driver={mode:'games',whitelist:[],blacklist:[],exit:'driver',games:['node.exe']};
  await api('/api/app-routing','PUT',driver);await expect('A B target');await udp(true);
  await api('/api/app-routing','PUT',{...driver,games:['curl.exe']});await expect('target');await udp(false);
  await api('/api/app-routing','PUT',{mode:'off',whitelist:[],blacklist:[]});
  await apply(['C','B','A']);await expect('C B A target');
  const rules=(await api('/api/core/rules')).rules;
  assert.equal(rules[0].proxy,'REJECT');assert.equal(rules[1].proxy,opts.target);assert.equal(rules.at(-1).proxy,'REJECT');
  fail='B';await expect('C B',false);fail='';
  await api('/api/core/reload','POST');await expect('C B A target');
  await api('/api/app-routing','PUT',{mode:'blacklist',whitelist:[],blacklist:['curl.exe']});await expect('target');
  await api('/api/app-routing','PUT',{mode:'whitelist',whitelist:['curl.exe'],blacklist:[]});await expect('C B A target');
  await api('/api/app-routing','PUT',{mode:'off',whitelist:[],blacklist:[]});
  await assert.rejects(api('/v1/config','POST',{...await api('/v1/config'),proxies:[]}),/400/);
  await expect('C B A target');
  const other=await api('/api/profiles','POST',{name:'Second',content:fixture.replaceAll('Pick','Other')});
  await assert.rejects(api('/api/profiles/'+encodeURIComponent(other.id.id)+'/activate','POST'),/409/);
  await apply(['C','B','A'],false);assert.equal(await visit(),false);
  await api('/api/custom-rules','PUT',[]);await expect('target');
  assert.equal(fs.readFileSync(file,'utf8'),initial);
  console.log('PASS relay order, rejection, restart, exceptions, profile validation and restoration');
  if(process.argv.includes('--ui')){
   const {chromium}=require('playwright'),errors=[];
   browser=await chromium.launch({channel:'msedge',headless:true});
   const page=await browser.newPage({viewport:{width:1080,height:740}});
   page.on('pageerror',e=>errors.push(e.message));
   page.setDefaultTimeout(12000);
   await page.route('**/api/updates/check',route=>route.fulfill({json:{current:'0.1.1',latest:'0.1.1',available:false}}));
   const idle=()=>page.waitForSelector('body:not(.pending):not(.switching)',{state:'attached'});
   // Hold a write open while navigating. A stalled controller must not lock the sidebar.
   async function whilePending(pattern,action,back,stub=false){
    let release;const gate=new Promise(r=>release=r);let sent=0;
    const handler=async r=>{
     if(stub){
      if(r.request().method()==='PUT'){
       assert.deepEqual(r.request().postDataJSON(),{enable:true,background:true});
       sent++;
       return r.fulfill({json:{enable:false,saved:false,admin:true,pending:true}});
      }
      await gate;
      return r.fulfill({json:{enable:true,saved:true,admin:true,pending:null}});
     }
     if(r.request().method()==='GET')return r.continue();
     sent++;await gate;
     return r.continue();
    };
    await page.route(pattern,handler);
    try{
     const button=page.locator('[data-action="'+action+'"]').first();
     await button.click();
     await page.waitForSelector(stub?'#tunSwitch[aria-busy=true]':'#switchProgress:not([hidden])');
     if(!stub)await button.click();
     await page.locator('nav [data-action=logs]').click({timeout:1800});
     await page.waitForSelector('nav [data-action=logs].active',{timeout:1800});
     assert.equal(sent,1);
    }finally{release()}
    await idle();
    if(stub){
     await go(back);
     await page.waitForSelector('#tunSwitch[aria-busy=false][aria-checked=true]');
     await page.unroute(pattern,handler);
     await go('refresh');
     await page.waitForSelector('#tunSwitch[aria-checked=false]');
    }else{
     await page.unroute(pattern,handler);
     await go(back);
    }
   }
   const go=async(a,v)=>{await page.locator('[data-action="'+a+'"]'+(v==null?'':'[data-value="'+v+'"]')).first().click();await idle()};
   const capture=async name=>{if(process.env.MEOW_TEST_SCREENSHOTS){await sleep(320);await page.screenshot({path:path.join(process.env.MEOW_TEST_SCREENSHOTS,name+'.png')})}};
   await page.goto(origin);await idle();
   await whilePending('**/api/core/tun','tun','home',true);
   await go('profiles');
   await whilePending('**/api/profiles/*/activate','activate','profiles');
   assert.equal((await api('/api/profiles')).current,other.id.id);
   await go('chain');
   await page.locator('#chainSearch').fill('zzzzz');assert.equal(await page.locator('.chainChoice').count(),0);
   await page.locator('#chainSearch').fill('');
   await go('hopRemove','2');await go('hopUp','1');await go('hopAdd','A');await go('hopDown','1');
   assert.deepEqual(await page.locator('.hopList strong').allTextContents(),['B','A','C']);
   await whilePending('**/api/proxy-chain','applyChain','chain');await expect('B A C target');
   console.log('PASS navigation during slow TUN, profile and chain changes, no duplicate writes');
   await capture('chain-active');
   await page.route('**/api/core/proxies/MEOW-CHAIN/delay?*',r=>r.fulfill({json:{delay:123}}));
   await go('probeChain');await page.waitForFunction(()=>document.querySelector('[data-action=probeChain]')?.textContent.includes('123 ms'));
   await go('home');await page.waitForSelector('.chainSummary');assert.equal(await page.locator('.pick').count(),0);
   await go('nodes');await page.waitForSelector('.chainSummary');await go('chain');
   await go('hopRemove','1');await go('hopRemove','0');assert(await page.locator('[data-action=applyChain]').isDisabled());
   await go('resetChain');await go('stopChain');await page.locator('#confirm').click();await idle();
   await expect('target');await capture('chain-off');
   await go('hopRemove','2');await go('hopRemove','1');await go('hopRemove','0');
   await go('home');await page.locator('#confirm').click();await idle();await go('chain');
   assert.deepEqual(await page.locator('.hopList strong').allTextContents(),['B','A','C']);
   await go('language');await page.locator('[name=language][value=en]').check();await page.locator('#confirm').click();await idle();
   assert.equal(await page.textContent('#heading'),'Proxy chain');
   await page.setViewportSize({width:900,height:610});await capture('chain-en');
   assert(await page.evaluate(()=>document.querySelector('main').scrollWidth<=document.querySelector('main').clientWidth));
   assert.deepEqual(errors,[]);console.log('PASS chain editor, search, reorder, apply, overview, restore, language and narrow layout');
  }
 }catch(e){
  if(owned)console.log((await api('/api/logs')).logs.slice(-16).map(l=>l.slice(0,220)).join('\n'));
  throw e;
 }finally{
  await browser?.close();
  if(owned)await api('/api/core/stop','POST').catch(()=>{});
  if(proc.exitCode===null){const exited=once(proc,'exit');proc.kill();await exited}
  for(const server of servers)server.close();
  assert.equal(path.dirname(cwd),path.resolve(os.tmpdir()));assert.match(path.basename(cwd),/^meow-chain-[a-z0-9]+$/i);
  assert(!fs.readdirSync(cwd).some(n=>n.startsWith('.meow-runtime-')));
  fs.rmSync(cwd,{recursive:true,force:true});
 }
})().catch(e=>{console.error(e.stack);process.exitCode=1});
