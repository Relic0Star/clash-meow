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
 const domain={name:'Domain',type:'vless',server:'node.example.com',port:443,tls:true,'skip-cert-verify':false,
  uuid:'0d93beef-fa11-4000-9abc-a0b1c2d3e4f5',servername:'test.invalid',flow:'xtls-rprx-vision','client-fingerprint':'chrome',
  'reality-opts':{'public-key':'hSDwCYkwp1R0i33ctD73Wg2_Og0mOBr066SpjqqbTmo','short-id':'1234','support-x25519mlkem768':true}};
 const fixture={'mixed-port':mixed,'external-controller':'127.0.0.1:'+controller,mode:'rule',tun:{enable:false,'auto-route':false},
  proxies:[tls,domain,{...domain,name:'UnverifiedDomain','skip-cert-verify':true},{...domain,name:'InvalidDomain',server:'host.local'},{...tls,name:'NoVerify','skip-cert-verify':true},{name:'Plain',type:'socks5',server:'127.0.0.1',port:12345}],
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
  assert.equal(info.saved,false);
  const serviceStatus=await (await api('tun-service')).json();
  assert.equal(typeof serviceStatus.installed,'boolean');
  const forbidden=(path,method,from,body)=>api(path,{method,headers:{origin:from,'content-type':'application/json'},body:JSON.stringify(body)});
  for(const [from,confirm] of [['https://example.invalid',true],[origin,false]]){
    assert.equal((await forbidden('tun-service','PUT',from,{install:true,confirm})).status,403);
    assert.equal((await forbidden('privacy/restore','POST',from,{confirm})).status,403);
  }
  assert.equal(fs.existsSync(path.join(cwd,'data','privacy-preference.json')),false);
  assert.equal(info.dns,'223.5.5.5');assert.equal(info.dnsOptions.length,8);
  const setDns=(dns,from=origin)=>api('privacy/dns',{method:'PUT',headers:{origin:from,'content-type':'application/json'},body:JSON.stringify({dns})});
  assert.equal((await setDns('1.1.1.1','https://example.invalid')).status,403);
  assert.equal((await setDns('127.0.0.1')).status,400);
  assert.equal((await setDns('8.8.8.8')).status,204);
  const stale=await api('privacy',{method:'PUT',headers:{origin,'content-type':'application/json'},body:JSON.stringify({confirm:true,enable:true,node:'Verified',dns:info.dns})});
  assert.equal(stale.status,400);assert.match(await stale.text(),/DNS/);
  assert.equal((await setDns(info.dns)).status,204);
  assert.deepEqual(info.nodes,[{name:'Verified',type:'trojan'},{name:'Domain',type:'vless',reality:true}]);assert.equal(info.excluded,4);
  for(const marker of [domain.server,domain.uuid,domain['reality-opts']['public-key']])assert(!JSON.stringify(info).includes(marker));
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
  let active=false,healthy=true,admin=true,nodes=info.nodes,service=false,saved=false,disconnected=false;
  const serviceWrites=[];
  await page.route('**/api/tun-service',async r=>{
    if(r.request().method()==='PUT'){
      const b=r.request().postDataJSON();assert.equal(b.confirm,true);service=b.install;serviceWrites.push(service);return r.fulfill({status:204});
    }
    return r.fulfill({json:{installed:service,running:service,admin:false}});
  });
  await page.route('**/api/privacy',async r=>{
   if(r.request().method()==='PUT'){
    writes.push(r.request().postDataJSON());await sleep(350);active=writes.at(-1).enable;
    return r.fulfill({status:204});
   }
   info.dns=(await (await api('privacy')).json()).dns;
   return r.fulfill({json:active?{active:true,saved:true,disconnected,ready:healthy,blocked:1,node:'Verified',ports:info.ports,httpPorts:info.httpPorts,blockHttp:writes.at(-1).blockHttp,dns:info.dns,dnsOptions:info.dnsOptions}:{...info,admin,nodes,service,saved,restoreError:saved?'节点配置已变化，请重新确认网络保护':null}});
  });
  await page.route('**/api/ui/runtime*',async r=>{
   const response=await r.fetch(),body=await response.json();
   if(active){body.protected=true;body.disconnected=disconnected;body.healthy=healthy;body.core=healthy?'running':'error'}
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
  const preview='proxy-chain/preview';
  const compare=(from,hops)=>api(preview,{method:'POST',headers:{origin:from,'content-type':'application/json'},body:JSON.stringify({hops})});
  assert.equal((await compare('https://example.invalid',['Verified','Domain'])).status,403);
  assert.equal((await compare(origin,['Verified','Plain'])).status,400);
  assert.equal((await compare(origin,['Verified','Verified'])).status,400);
  await page.goto(origin);await idle();await go('chain');
  await page.click('[data-action=hopAdd][data-value=Verified]');await page.click('[data-action=hopAdd][data-value=Domain]');
  let comparisons=0;
  await page.route('**/api/proxy-chain/preview',async r=>{
   assert.deepEqual(r.request().postDataJSON(),{hops:['Verified','Domain']});
   comparisons++;await sleep(100);await r.fulfill({json:comparisons===1?{single:45,chain:101}:{single:null,chain:null}});
  });
  await page.click('#previewPair');
  await page.waitForFunction(()=>document.querySelector('#previewResult').textContent.includes('101 ms'));
  assert.equal(comparisons,1);assert.match(await page.innerText('#previewResult'),/45 ms.*101 ms.*单跳/);
  await page.click('#previewPair');
  await page.waitForFunction(()=>document.querySelector('#previewResult').textContent.includes('测试失败'));
  assert.doesNotMatch(await page.innerText('#previewResult'),/建议单跳/);
  assert.equal((await (await api('proxy-chain')).json()).enabled,false);
  await page.click('[data-action=hopUp][data-value="1"]');assert.doesNotMatch(await page.innerText('#previewResult'),/101 ms/);
  await go('resetChain');assert.equal(await page.locator('#previewPair').count(),0);
  console.log('PASS preview origin, encrypted pair, hop edits invalidate old timings, unchanged live chain');
  await go('settings');
  assert.equal(await page.locator('#view [data-action=privacy]').count(),0);
  assert.match(await page.innerText('#servicePanel'),/未安装/);
  await go('serviceInstall');await go('cancel');assert.deepEqual(serviceWrites,[]);
  await go('serviceInstall');await page.click('#confirm');await idle();
  assert.match(await page.innerText('#servicePanel'),/正在运行/);
  await go('serviceInstall');await page.click('#confirm');await idle();
  await go('serviceRemove');await page.click('#confirm');await idle();
  assert.deepEqual(serviceWrites,[true,true,false]);
  console.log('PASS service install, repair, removal and cancellation UI without changing the system');
  let gearTun=false;
  await page.route('**/api/core/tun',async r=>{
    assert.equal(r.request().method(),'GET');
    return r.fulfill({json:{admin:false,service,enable:gearTun,saved:gearTun,pending:null}});
  });
  await go('home');
  const gear=page.locator('#tunCard #tunGear');
  assert.equal(await gear.getAttribute('aria-label'),'TUN 服务');
  assert.equal(await gear.locator('svg').count(),1);
  assert(await gear.evaluate(el=>el.nextElementSibling.id==='tunSwitch'&&el.offsetWidth<=34));
  if(process.env.MEOW_SECURITY_SHOTS)await page.locator('#toast').waitFor({state:'hidden'});
  await shot('tun-gear');
  await go('tunService');assert.match(await page.innerText('#modal'),/未安装/);
  await shot('tun-gear-dialog');
  await go('cancel');assert.equal(serviceWrites.length,3);
  await go('tun');assert.equal(await page.innerText('#confirm'),'安装服务');
  await page.click('#confirm');await idle();assert.equal(service,true);
  await go('tunService');assert.equal(await page.innerText('#confirm'),'修复服务');
  await page.click('#confirm');await idle();
  gearTun=true;await go('refresh');await go('tunService');
  assert.match(await page.innerText('#modal'),/请先关闭 TUN/);
  assert.equal(await page.locator('#modal [data-action=serviceRemove]').count(),0);
  await go('cancel');gearTun=false;await go('refresh');
  await go('tunService');await go('serviceRemove');await go('cancel');assert.equal(service,true);
  await go('tunService');await go('serviceRemove');await page.click('#confirm');await idle();
  assert.deepEqual(serviceWrites,[true,true,false,true,true,false]);
  await page.unroute('**/api/core/tun');
  console.log('PASS TUN gear, missing-service prompt, guarded repair/removal, cancellation and return to overview');
  await go('security');
  assert.equal(await page.innerText('#heading'),'安全');
  assert.equal(await page.inputValue('#privacyDns'),'223.5.5.5');
  await shot('dns-default');
  assert.equal(await page.locator('#privacyDns optgroup').count(),2);
  assert.equal(await page.locator('#privacyDns option').count(),8);
  await page.selectOption('#privacyDns','1.12.12.12');await idle();
  await go('refresh');assert.equal(await page.inputValue('#privacyDns'),'1.12.12.12');
  let probes=0;
  await page.route('**/api/privacy/dns/test',async r=>{
   assert.deepEqual(r.request().postDataJSON(),{dns:'1.12.12.12'});
   probes++;await sleep(180);
   return probes===1?r.fulfill({json:{dns:'1.12.12.12',delay:46}}):r.fulfill({status:502,body:'加密 DNS 测试失败，请重试或选择其他服务器'});
  });
  await page.click('#dnsTest');await page.waitForSelector('#privacyDns:disabled');
  assert(await toggle.isDisabled());await page.waitForFunction(()=>document.querySelector('#dnsResult').textContent.includes('46 ms'));
  await page.click('#dnsTest');await page.waitForFunction(()=>document.querySelector('#dnsResult').textContent.includes('测试失败'));
  assert(await page.isEnabled('#privacyDns'));assert.equal(probes,2);
  await page.selectOption('#privacyDns','8.8.4.4');await idle();await go('refresh');
  assert.equal(await page.inputValue('#privacyDns'),'8.8.4.4');
  assert.equal((await (await api('privacy')).json()).dns,'8.8.4.4');
  console.log('PASS grouped DoH choices, saved setting, origin checks, stale confirmation, probe success and failure');
  assert.equal(await toggle.getAttribute('aria-checked'),'false');
  assert.equal(await page.locator('select[name=node] option').count(),3);
  await toggle.click();await idle();assert.equal(await page.locator('#modal[open]').count(),0);
  assert.equal(writes.length,0);
  assert.equal(await page.getAttribute('#blockHttp','aria-checked'),'false');
  await go('blockHttp');assert.equal(await page.getAttribute('#blockHttp','aria-checked'),'true');
  assert.equal(writes.length,0);
  assert.match(await page.innerText('.securityPage'),/可选 2 个，已排除 4 个/);
  let mode='normal',hits=new Map(),calls=0;
  await page.route('**/api/core/proxies/*/delay?*',async r=>{
   const u=new URL(r.request().url()),name=decodeURIComponent(u.pathname.split('/').at(-2));
   assert(['Domain','Verified'].includes(name));assert.equal(u.searchParams.get('expected'),'204');
   assert.equal(u.searchParams.get('url'),'https://cp.cloudflare.com/generate_204');
   const count=(hits.get(name)||0)+1;hits.set(name,count);calls++;
   const delay=mode==='fail'?0:name==='Verified'?(count===1?8:122):35;
   await sleep(mode==='slow'?400:20);await r.fulfill({json:{delay}}).catch(()=>{});
  });
  await page.click('#securePick');await page.waitForFunction(()=>document.querySelector('#secureResult').textContent.includes('35 ms'));
  assert.equal(await page.inputValue('#privacyNode'),'Domain');assert.equal(calls,4);assert.equal(writes.length,0);
  mode='fail';await page.click('#securePick');await page.waitForFunction(()=>document.querySelector('#secureResult').textContent.includes('保留原选择'));
  assert.equal(await page.inputValue('#privacyNode'),'Domain');
  mode='slow';await page.click('#securePick');assert(await toggle.isDisabled());await page.click('#securePick');
  assert(await toggle.isEnabled());await page.selectOption('#privacyNode','Verified');await sleep(510);
  assert.equal(await page.inputValue('#privacyNode'),'Verified');assert.equal(writes.length,0);
  console.log('PASS encrypted candidates only, repeat check, no automatic activation, cancel and failure preserve selection');
  await page.selectOption('#privacyNode','Domain');
  assert.match(await page.locator('#privacyNode option:checked').innerText(),/REALITY/);
  await toggle.click();await page.waitForSelector('#modal[open]');await go('cancel');assert.equal(writes.length,0);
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
  service=true;await go('refresh');assert(await toggle.isEnabled());
  saved=true;await go('refresh');
  assert.equal(await page.locator('[data-action=retryPrivacy]').count(),1);
  assert.equal(await page.locator('[data-action=forgetPrivacy]').count(),1);
  saved=false;
  nodes=[];await go('refresh');assert(await toggle.isDisabled());
  nodes=info.nodes;await go('refresh');assert(await toggle.isEnabled());
  await toggle.click();assert.match(await page.innerText('#modal'),/Google · 8\.8\.4\.4/);await page.click('#confirm');assert.equal(writes.length,0);
  await go('cancel');assert.equal(await toggle.getAttribute('aria-checked'),'false');
  await toggle.click();await page.check('input[name=ack]');await page.click('#confirm');
  await page.waitForSelector('#privacySwitch[aria-busy=true]:disabled');await idle();
  assert.deepEqual(writes,[{enable:true,node:'Verified',deny:'example.org',blockHttp:true,dns:'8.8.4.4',confirm:true}]);
  assert.equal(await page.locator('#privacyDns').count(),0);assert.equal(await page.innerText('#activeDns'),'Google · 8.8.4.4');
  assert.equal(await toggle.getAttribute('aria-checked'),'true');
  assert(await page.isDisabled('#blockHttp'));assert.equal(await page.getAttribute('#blockHttp','aria-checked'),'true');
  assert.match(await page.innerText('.securityHero'),/双栈 TUN 已就绪/);await shot('security-on');
  assert.match(await page.innerText('.securityPage'),/下次启动自动恢复/);
  healthy=false;disconnected=true;await go('refresh');
  assert.match(await page.innerText('.securityHero'),/系统阻断已解除/);
  disconnected=false;await go('refresh');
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
