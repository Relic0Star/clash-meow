// Windows + Edge. The test fixture has no TUN or global routes. All UI writes
// to /api/privacy are intercepted. Never activate a workstation-wide filter.
'use strict';
const assert=require('node:assert/strict'),fs=require('node:fs'),os=require('node:os'),path=require('node:path'),net=require('node:net');
const {spawn}=require('node:child_process'),{once}=require('node:events'),{chromium}=require('playwright'),sleep=require('node:timers/promises').setTimeout;
async function port(){const server=net.createServer().listen(0,'127.0.0.1');await once(server,'listening');const p=server.address().port;await new Promise(r=>server.close(r));return p}
// Exercise the packaged binary's actual -f /configs representation and local
// Fake-IP pools. TUN is disabled and the only upstream is a local refusal.
async function coldProfile(dir,cwd,controller){
 const dgram=require('node:dgram'),dns=require('node:dns').promises;
 const probe=dgram.createSocket('udp4');
 probe.bind(0,'127.0.0.1');await once(probe,'listening');
 const listen='127.0.0.1:'+probe.address().port;
 probe.close();await once(probe,'close');
 const tun={enable:false,device:'MeowOffline',stack:'system','auto-route':true,'inet4-address':'198.18.0.1/30','inet6-address':'fd42:6d65:6f77:1::1/126','dns-hijack':['any:53']};
 const file=path.join(cwd,'offline.yaml');
 fs.writeFileSync(file,JSON.stringify({mode:'rule',ipv6:true,'allow-lan':false,'external-controller':'127.0.0.1:'+controller,tun,
  dns:{enable:true,listen,ipv6:true,'enhanced-mode':'fake-ip','fake-ip-range':'198.18.0.1/16','fake-ip-range6':'fd42:6d65:6f77:2::1/64',nameserver:['rcode://refused']},rules:['MATCH,REJECT']}));
 const proc=spawn(path.join(dir,'meow.exe'),['-f',file],{cwd,windowsHide:true,stdio:'ignore'});
 try{
  let c;
  for(let i=0;i<50&&proc.exitCode===null;i++){
   try{c=await (await fetch('http://127.0.0.1:'+controller+'/configs',{signal:AbortSignal.timeout(500)})).json();break}catch{await sleep(80)}
  }
  assert(c,'offline controller not ready');
  assert.equal(c.ipv6,true);assert.equal(c['allow-lan'],false);assert.equal(c.mode.toLowerCase(),'rule');
  for(const [k,v] of Object.entries(tun))assert.deepEqual(c.tun[k],v);
  const resolver=new dns.Resolver({timeout:800,tries:2});
  resolver.setServers([listen]);
  assert.match((await resolver.resolve4('offline.meow.test'))[0],/^198\.18\./);
  assert.match((await resolver.resolve6('offline.meow.test'))[0],/^fd42:6d65:6f77:2:/i);
  console.log('PASS cold controller fields and local Fake-IP A / AAAA with TUN off');
 }finally{
  if(proc.exitCode===null){const end=once(proc,'exit');proc.kill();await end}
 }
}
(async()=>{
 const dir=path.resolve(process.argv[2]||'clash-meow-windows-x64'),cwd=fs.mkdtempSync(path.join(os.tmpdir(),'meow-private-'));
 const mixed=await port(),controller=await port(),manager=await port(),origin='http://127.0.0.1:'+manager;
 const file=path.join(cwd,'config.yaml');
 const tls={name:'Verified',type:'trojan',server:'192.0.2.21',port:443,password:'fixture-pass',sni:'test.invalid'};
 const fixture={'mixed-port':mixed,'external-controller':'127.0.0.1:'+controller,mode:'rule',tun:{enable:false,'auto-route':false},
  proxies:[tls,{...tls,name:'NoVerify','skip-cert-verify':true},{name:'Plain',type:'socks5',server:'127.0.0.1',port:12345}],
  dns:{enable:true,nameserver:['https://1.1.1.1/dns-query'],fallback:['192.0.2.1']},rules:['MATCH,REJECT']};
 fs.writeFileSync(file,JSON.stringify(fixture));
 const proc=spawn(path.join(dir,'clash-meow.exe'),['--headless','--api-port',String(manager),'--config',file],{cwd,windowsHide:true,stdio:'ignore',env:{...process.env,LOCALAPPDATA:cwd}});
 const api=(name,opts={})=>fetch(origin+'/api/'+name,{...opts,signal:AbortSignal.timeout(10000)});
 let owned=false,browser;
 try{
  for(let i=0;i<80;i++){try{if((await (await api('clash-info')).json()).mixed_port===mixed){owned=true;break}}catch{}await sleep(100)}
  assert(owned);
  await coldProfile(dir,cwd,await port());
  const before=fs.readFileSync(file,'utf8'),info=await (await api('privacy')).json();
  assert.deepEqual(info.nodes,[{name:'Verified',type:'trojan'}]);assert.equal(info.excluded,2);
  assert.deepEqual(info.httpPorts,[80,8000,8080,8888]);assert.equal(info.resolvers,2);assert.equal(info.unverified,1);
  assert(!JSON.stringify(info).includes('fixture-pass'));assert(!JSON.stringify(info).includes('192.0.2.21'));
  for(const [from,confirm,code] of [['https://example.invalid',true,403],[origin,false,403],[origin,true,400]]){
   // No running child, no adapter, auto-route disabled, no saved TUN.
   const r=await api('privacy',{method:'PUT',headers:{origin:from,'content-type':'application/json'},body:JSON.stringify({confirm,enable:true,node:'Verified'})});
   assert.equal(r.status,code);
  }
  assert.equal((await (await api('privacy')).json()).active,false);
  console.log('PASS eligible nodes, DNS audit, metadata isolation, origin, confirmation and TUN prerequisites');
  browser=await chromium.launch({channel:'msedge',headless:true});
  const page=await browser.newPage({viewport:{width:980,height:640}}),errors=[],writes=[];
  page.setDefaultTimeout(12000);page.on('pageerror',e=>errors.push(e.message));
  await page.route('**/api/updates/check',r=>r.fulfill({json:{available:false}}));
  let active=false,healthy=true,admin=true,nodes=info.nodes;
  await page.route('**/api/privacy',async r=>{
   if(r.request().method()==='PUT'){
    writes.push(r.request().postDataJSON());await sleep(350);active=writes.at(-1).enable;
    return r.fulfill({status:204});
   }
   return r.fulfill({json:active?{active:true,ready:healthy,blocked:1,node:'Verified',ports:info.ports,httpPorts:info.httpPorts,blockHttp:writes.at(-1).blockHttp,dns:info.dns}:{...info,admin,nodes}});
  });
  await page.route('**/api/ui/runtime*',async r=>{
   const response=await r.fetch(),body=await response.json();
   if(active){body.protected=true;body.healthy=healthy;body.core=healthy?'running':'error'}
   return r.fulfill({response,json:body});
  });
  const idle=()=>page.waitForSelector('body:not(.pending,.switching)',{state:'attached'});
  const go=async a=>{await page.locator('[data-action="'+a+'"]:visible').first().click();await idle()};
  const toggle=page.locator('#privacySwitch');
  const verifyLayout=async()=>assert(await page.evaluate(()=>['aside','main','#view','.securityPage'].every(k=>{
   const el=document.querySelector(k);return el.scrollWidth<=el.clientWidth+1;
  })), 'security page or navigation overflow');
  const shot=async name=>{
   if(!process.env.MEOW_SECURITY_SHOTS)return;
   await page.evaluate(()=>document.querySelector('main').scrollTop=0);await sleep(350);
   await page.screenshot({path:path.join(process.env.MEOW_SECURITY_SHOTS,name+'.png')});
  };
  await page.goto(origin);await idle();await go('settings');
  assert.equal(await page.locator('#view [data-action=privacy]').count(),0);
  await go('security');
  assert.equal(await page.innerText('#heading'),'安全');
  assert.equal(await toggle.getAttribute('aria-checked'),'false');
  assert.equal(await page.locator('select[name=node] option').count(),2);
  await toggle.click();await idle();assert.equal(await page.locator('#modal[open]').count(),0);
  assert.equal(writes.length,0);
  assert.equal(await page.getAttribute('#blockHttp','aria-checked'),'false');
  await go('blockHttp');assert.equal(await page.getAttribute('#blockHttp','aria-checked'),'true');
  assert.equal(writes.length,0);
  await page.selectOption('select[name=node]','Verified');
  await page.fill('textarea[name=deny]','example.org');
  await page.setViewportSize({width:1160,height:800});await verifyLayout();await shot('security');
  await page.setViewportSize({width:760,height:600});
  for(const [lang,label] of [['en','Security'],['ja','セキュリティ'],['zh-TW','安全'],['zh-CN','安全']]){
   await page.click('#languageShortcut');await page.click('.languages label[lang="'+lang+'"]');
   await page.click('#confirm');await idle();
   assert.equal(await page.innerText('#heading'),label);
   assert.equal(await page.inputValue('#privacyNode'),'Verified');
   assert.equal(await page.inputValue('#privacyDeny'),'example.org');
   await verifyLayout();
  }
  await page.setViewportSize({width:980,height:640});
  admin=false;await go('refresh');assert(await toggle.isDisabled());
  admin=true;nodes=[];await go('refresh');assert(await toggle.isDisabled());
  nodes=info.nodes;await go('refresh');assert(await toggle.isEnabled());
  await toggle.click();await page.click('#confirm');assert.equal(writes.length,0);
  await go('cancel');assert.equal(await toggle.getAttribute('aria-checked'),'false');
  await toggle.click();await page.check('input[name=ack]');await page.click('#confirm');
  await page.waitForSelector('#privacySwitch[aria-busy=true]:disabled');await idle();
  assert.deepEqual(writes,[{enable:true,node:'Verified',deny:'example.org',blockHttp:true,confirm:true}]);
  assert.equal(await toggle.getAttribute('aria-checked'),'true');
  assert(await page.isDisabled('#blockHttp'));assert.equal(await page.getAttribute('#blockHttp','aria-checked'),'true');
  assert.match(await page.innerText('.securityHero'),/双栈 TUN 已就绪/);await shot('security-on');
  healthy=false;await go('refresh');
  assert.match(await page.innerText('.securityHero'),/系统阻断仍开启/);
  assert(await toggle.isEnabled());
  await go('home');assert.match(await page.innerText('.privacy'),/系统阻断仍开启/);
  for(const view of ['apps','nodes','chain']){
   await go(view);assert.equal(await page.locator('.privacy [data-action=security]').count(),1);
  }
  await page.click('.privacy [data-action=security]');await idle();
  await toggle.click();await go('cancel');assert.equal(writes.length,1);
  await toggle.click();await page.click('#confirm');await idle();
  assert.deepEqual(writes[1],{enable:false,confirm:true});
  assert.equal(await toggle.getAttribute('aria-checked'),'false');
  assert.equal(await page.inputValue('#privacyDeny'),'example.org');
  console.log('PASS Security sidebar, switch, cancellation, draft, four languages, narrow layout, interlocks and recovery');
  assert.deepEqual(errors,[]);assert.equal(fs.readFileSync(file,'utf8'),before);
  assert.equal((await (await api('privacy')).json()).active,false);
  console.log('PASS simulated protection, outage, navigation and release in Edge. No live filtering changes.');
 }finally{
  await browser?.close();if(owned)await api('core/stop',{method:'POST'}).catch(()=>{});
  if(proc.exitCode===null){const end=once(proc,'exit');proc.kill();await end}
  assert.equal(path.dirname(cwd),path.resolve(os.tmpdir()));assert.match(path.basename(cwd),/^meow-private-[a-z0-9]+$/i);
  fs.rmSync(cwd,{recursive:true,force:true,maxRetries:3});
 }
})().catch(e=>{console.error(e);process.exitCode=1});
