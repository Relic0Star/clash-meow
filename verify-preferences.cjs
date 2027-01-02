// Node 20+, Playwright and Microsoft Edge. Uses isolated ports, a temporary
// profile and mocked release responses. Pass --live to also check GitHub.
'use strict';
const assert = require('node:assert/strict');
const {spawn}=require('node:child_process');
const {once}=require('node:events');
const net=require('node:net'), fs=require('node:fs'), path=require('node:path'), os=require('node:os');
const {setTimeout:sleep}=require('node:timers/promises');
const {chromium}=require('playwright');

async function freePort(){
 const s=net.createServer().listen(0,'127.0.0.1'); await once(s,'listening');
 const port=s.address().port; await new Promise(resolve=>s.close(resolve)); return port;
}

(async()=>{
 const dir=path.resolve(process.argv[2]||'clash-meow-windows-x64');
 const cwd=fs.mkdtempSync(path.join(os.tmpdir(),'meow-preferences-'));
 const port=await freePort(),mixed=await freePort(),controller=await freePort();
 const origin='http://127.0.0.1:'+port, config=path.join(cwd,'config.yaml');
 const fixture='mixed-port: '+mixed+'\nallow-lan: false\nmode: rule\nexternal-controller: 127.0.0.1:'+controller+'\nproxies: []\nproxy-groups: []\nrules: ["MATCH,DIRECT"]\n';
 fs.writeFileSync(config,fixture);
 const api=(url,body)=>fetch(origin+url,{method:body===undefined?'GET':'POST',headers:{'content-type':'application/json'},body:JSON.stringify(body),signal:AbortSignal.timeout(16000)});
 let proc,owned=false,browser,p;
 const start=async()=>{
  proc=spawn(path.join(dir,'clash-meow.exe'),['--headless','--api-port',String(port),'--config',config],
    {cwd,windowsHide:true,stdio:'ignore',env:{...process.env,LOCALAPPDATA:cwd}});
  for(let i=0;i<80;i++){
   if(proc.exitCode!==null)throw Error('Test manager exited');
   try{if((await (await api('/api/clash-info')).json()).mixed_port===mixed){owned=true;return}}catch{}
   await sleep(120);
  }
  throw Error('Isolated manager did not start');
 };
 const stop=async()=>{
  if(owned){await api('/api/core/stop',null).catch(()=>{});owned=false}
  if(proc&&proc.exitCode===null){const end=once(proc,'exit');proc.kill();await end}
 };
 try{
  await start();
  const invalid=await fetch(origin+'/api/language',{method:'PUT',headers:{'content-type':'application/json'},body:JSON.stringify('invalid')});
  assert.equal(invalid.status,422);
  const startupUrl=origin+'/api/autostart';
  const nightUrl=origin+'/api/night-mode';
  assert.equal((await fetch(nightUrl,{method:'PUT',headers:{'content-type':'application/json',origin:'https://example.invalid'},body:'true'})).status,403);
  assert.equal((await fetch(nightUrl,{method:'PUT',headers:{'content-type':'application/json',origin},body:'"true"'})).status,422);
  const rejected=await fetch(startupUrl,{method:'PUT',headers:{'content-type':'application/json',origin:'https://example.invalid'},body:'false'});
  assert.equal(rejected.status,403);
  assert.equal((await fetch(startupUrl,{method:'PUT',headers:{'content-type':'application/json',origin},body:'{"path":"other.exe"}'})).status,422);
  if(process.argv.includes('--live')){
   const response=await api('/api/updates/check',null);
   const raw=await response.text();console.log('GitHub response',response.status,raw.slice(0,150));
   assert.ok(response.ok);const result=JSON.parse(raw);assert.equal(typeof result.available,'boolean');
  }
  browser=await chromium.launch({channel:'msedge',headless:true});
  p=await browser.newPage({viewport:{width:980,height:640}});p.setDefaultTimeout(11000);
  const errors=[];p.on('pageerror',e=>{errors.push(e.message); console.log('Page error:',e.message)});
  let mode='new',calls=0,opens=0,repo=0,downloads=0,installs=0,phase='idle';
  const wait=async()=>p.waitForSelector('body:not(.pending)',{state:'attached'});
  const go=async a=>{await p.locator('[data-action="'+a+'"]:visible').first().click();await wait()};
  const screenshot=async name=>{if(process.env.MEOW_TEST_SCREENSHOTS){await sleep(380);await p.screenshot({path:path.join(process.env.MEOW_TEST_SCREENSHOTS,name+'.png')})}};
  await p.route('**/api/updates/check',async route=>{
    calls++;assert.equal(route.request().method(),'POST');
    const current=await p.locator('meta[name="clash-meow-version"]').getAttribute('content');
    if(mode==='offline')return route.fulfill({status:502,body:'无法连接 GitHub，请检查网络后重试'});
    if(mode==='slow')await sleep(900);
    const available=mode==='new'||mode==='download';
    await route.fulfill({json:{current,latest:available?'9.9.9':current,available,downloadable:mode==='download'}});
  });
  await p.route('**/api/updates/repository',r=>{repo++;assert.equal(r.request().postData(),'null');return r.fulfill({status:204})});
  const progress=()=>({phase,version:phase==='idle'?'':'9.9.9',total:100,received:phase==='downloading'?35:100,error:phase==='failed'?'更新包校验失败，未更改现有版本':null});
  await p.route('**/api/updates/download',r=>{
    downloads++;assert.deepEqual(r.request().postDataJSON(),{version:'9.9.9'});
    phase='downloading';return r.fulfill({json:progress()});
  });
  await p.route('**/api/updates/status',r=>r.fulfill({json:progress()}));
  await p.route('**/api/updates/install',r=>{
    installs++;assert.deepEqual(r.request().postDataJSON(),{version:'9.9.9'});return r.fulfill({status:202});
  });
  await p.route('**/api/updates/open',async r=>{opens++;assert.equal(r.request().postData(),'null');await r.fulfill({status:204})});
  await p.goto(origin);await wait();
  await p.waitForSelector('#updateBanner:not([hidden])');assert.equal(calls,1);
  assert.match(await p.innerText('#updateBanner'),/9\.9\.9/);
  await screenshot('new-version');
  await go('snooze');assert.ok(await p.locator('#updateBanner').isHidden());
  await go('settings');assert.equal(await p.locator('.preferences [data-action=release]').isVisible(),true);
  const startup=p.locator('[data-action=autostart]');
  const night=p.locator('[data-action=nightMode]');
  const shortcut=p.locator('#nightShortcut');
  const dark=()=>p.evaluate(()=>getComputedStyle(document.documentElement).colorScheme==='dark');
  assert.equal(await dark(),false);
  assert.equal(await night.getAttribute('aria-checked'),'false');
  assert.equal(await shortcut.getAttribute('title'),'切换到夜间模式');
  await night.focus();await p.keyboard.press('Space');await wait();
  assert.equal(await dark(),true);assert.equal(await night.getAttribute('aria-checked'),'true');
  assert.equal(await shortcut.getAttribute('title'),'切换到浅色模式');
  await go('nightShortcut');assert.equal(await night.getAttribute('aria-checked'),'false');
  await go('nightShortcut');assert.equal(await night.getAttribute('aria-checked'),'true');
  assert.match(await (await api('/')).text(),/<html lang="zh-CN" class="night">/);
  await screenshot('night-settings');
  await p.route('**/api/night-mode',r=>r.fulfill({status:500}),{times:1});
  await go('nightMode');assert.equal(await dark(),true);assert.equal(await night.getAttribute('aria-checked'),'true');
  assert.equal(await shortcut.getAttribute('aria-pressed'),'true');
  assert.equal(await p.innerText('#toast'),'无法保存夜间模式设置');
  const initial=(await (await api('/api/ui/settings')).json()).autostart;
  assert.equal(typeof initial,'boolean');
  assert.equal(await startup.getAttribute('aria-checked'),String(initial));
  let toggles=0;
  await p.route('**/api/autostart',async route=>{
   assert.equal(route.request().method(),'PUT');
   assert.equal(route.request().headers().origin,origin);
   const enabled=route.request().postDataJSON();
   assert.equal(enabled,++toggles===1?!initial:initial);
   return route.fulfill({json:enabled});
  });
  await go('autostart');assert.equal(await startup.getAttribute('aria-checked'),String(!initial));
  await go('autostart');assert.equal(await startup.getAttribute('aria-checked'),String(initial));
  assert.equal(toggles,2);
  console.log('PASS startup setting, local origin, strict input and simulated toggles');
  await go('release');await p.waitForTimeout(150);assert.equal(opens,1);
  assert.equal(await p.innerText('[data-action=repository]'),'前往github仓库');
  assert.equal(await p.locator('[data-action=repository] svg path').count(),1);
  await go('repository');await p.waitForTimeout(120);assert.equal(repo,1);
  const lang=async code=>{
    await p.locator('#languageShortcut').click();
    await p.locator('dialog[open] input[value="'+code+'"]').check();
    await p.locator('#confirm').click();await wait();
    await p.waitForFunction(c=>document.documentElement.lang===c,code);
  };
  await p.locator('#languageShortcut').click();await screenshot('languages');await go('cancel');
  await lang('en');assert.equal(await p.innerText('#heading'),'Settings');
  assert.match(await p.innerText('#checkStatus'),/9\.9\.9/);
  mode='offline';await go('checkVersion');await p.waitForFunction(()=>document.querySelector('#checkStatus').innerText.includes('GitHub'));
  assert.equal(await p.locator('.preferences [data-action=release]').isVisible(),true);
  mode='slow';await go('checkVersion');assert.equal(await p.locator('[data-action=checkVersion]').isDisabled(),true);
  await go('home');await p.waitForTimeout(1100);await go('settings');
  assert.match(await p.innerText('#checkStatus'),/Up to date/);assert.equal(calls,3);
  assert.equal(await p.locator('.preferences [data-action=release]').isVisible(),false);
  mode='new';await go('checkVersion');await p.waitForFunction(()=>document.querySelector('#checkStatus').innerText.includes('9.9.9'));
  assert.equal(await p.locator('#toast').isVisible(),false,'No stale status after a check completed on another page');
  await screenshot('en-settings');
  const checked=Math.floor(Date.now()/1000);
  const missing={uid:'missing',name:'HY2',type:'remote',usage:{checked,provider:'example.test'}};
  await p.route('**/api/profiles/missing',r=>{
   assert.equal(r.request().method(),'PATCH');
   missing.plan=r.request().postDataJSON().plan;
   return r.fulfill({status:204});
  });
  await p.route('**/api/profiles',r=>r.fulfill({json:{current:'local',items:[
   {uid:'local',name:'Local',type:'local'},
   {uid:'sub',name:'Work',type:'remote',usage:{provider:'Example Network',checked,upload:1073741824,download:2147483648,total:4294967296,expire:1950000000}},
   {uid:'expired',name:'Travel',type:'remote',usage:{provider:'Metro',checked,upload:1,download:5000,total:4300,expire:1500000000}},
   missing
  ]}}));
  for(const [code,title] of [['en','Overview'],['ja','概要'],['zh-TW','概覽'],['zh-CN','概览']]){
   if(code!=='en')await lang(code);
   assert(await p.locator('.footNav').evaluate(e=>[...e.children].every(b=>b.scrollWidth<=b.clientWidth+1&&b.getBoundingClientRect().right<=e.getBoundingClientRect().right+1)),code+' sidebar fit');
   for(const a of ['home','nodes','chain','profiles','apps','security','connections','rules','logs','settings']){
    await go(a);if(a==='home'){assert.equal(await p.innerText('#heading'),title);await screenshot(code+'-home')}
    assert.equal(await p.locator('main').evaluate(e=>e.scrollWidth<=e.clientWidth+1),true,code+' layout '+a);
    assert(await dark(),code+' night mode '+a);
    if(code==='en'&&['chain','apps'].includes(a)){
     // These pages dispatch their own editor actions. The sidebar still applies
     // globally and must leave the editor (including unsaved changes) in place.
     const editor=await p.locator('#view > *').first().elementHandle();
     await go('nightShortcut');
     assert.equal(await dark(),false,'sidebar toggles light on '+a);
     assert.equal(await shortcut.getAttribute('aria-pressed'),'false');
     await go('nightShortcut');
     assert.equal(await dark(),true,'sidebar toggles dark on '+a);
     assert(await editor.evaluate(el=>el.isConnected),'preserve '+a+' editor');
     await editor.dispose();
    }
    if(a==='settings')assert.equal(await night.evaluate(b=>getComputedStyle(b).paddingInlineStart),'3px',code+' switch thumb fit');
    if(code==='zh-CN'&&['security','chain','settings'].includes(a))await screenshot('night-'+a);
    if(code==='en'){
     const interfaceText=await p.locator('body').innerText();
     const residual=interfaceText.replaceAll('默认配置','').replaceAll('自动选择','').replaceAll('节点选择','').match(/[\u4e00-\u9fff]{2,}/g);
     assert.equal(residual,null,'Untranslated text on '+a);
    }
    if(a==='profiles'){
     assert.match(await p.innerText('#profile-sub'),/Example Network/);
     assert.match(await p.innerText('#profile-sub'),/3 GiB/);
     assert.equal(await p.getAttribute('#profile-sub .quotaBar','aria-valuenow'),'75');
     assert.equal(await p.getAttribute('#profile-expired .quotaBar','aria-valuenow'),'100');
     assert.equal(await p.locator('#profile-expired .usage .danger').count(),2);
     assert.equal(await p.locator('#profile-missing .quotaBar,#profile-local .usage').count(),0);
     assert.equal(await p.locator('#profile-sub [data-action=plan],#profile-local [data-action=plan]').count(),0);
     if(code==='en')assert.match(await p.innerText('#profile-missing'),/No plan details from the provider/);
     await go('plan');
     assert.equal(await p.locator('#modal[open] input[type=datetime-local]').count(),1);
     if(code==='en'){
      assert.doesNotMatch(await p.innerText('#modal'),/[\u4e00-\u9fff]/);
      await p.fill('#modal input[name=total]','-1');await p.click('#confirm');
      assert.equal(await p.locator('#modal').isVisible(),true);
      await p.fill('#modal input[name=total]','1.5');
      await p.fill('#modal input[name=expire]','2031-06-09T21:05');
      await p.click('#confirm');await wait();
      assert.deepEqual(missing.plan,{total:1610612736,expire:new Date(2031,5,9,21,5).getTime()/1000});
      assert.match(await p.innerText('#profile-missing'),/1\.5 GiB/);
      assert.doesNotMatch(await p.innerText('#profile-missing'),/Not provided/);
      assert.match(await p.innerText('#profile-missing'),/Usage unavailable/);
      assert.equal(await p.locator('#profile-missing .quotaBar').count(),0);
      Object.assign(missing.usage,{upload:0,download:805306368,expire:0});
      await go('profiles');
      assert.match(await p.innerText('#profile-missing'),/No expiry set/);
      assert.equal(await p.getAttribute('#profile-missing .quotaBar','aria-valuenow'),'50');
      await go('plan');
      assert.equal(await p.inputValue('#modal input[name=expire]'),'2031-06-09T21:05');
      await p.fill('#modal input[name=total]','');await p.fill('#modal input[name=expire]','');
      await p.click('#confirm');await wait();
      assert.deepEqual(missing.plan,{total:null,expire:null});
      assert.doesNotMatch(await p.innerText('#profile-missing'),/1\.5 GiB/);
      console.log('PASS manual limits and local expiry, missing usage, provider priority, clearing and input validation');
     }else await go('cancel');
     await screenshot(code+'-profiles');await go('import');await go('cancel')
    }
    if(a==='apps'){await go('appMode');await screenshot(code+'-apps')}
    if(a==='rules'&&code==='en'){
     const values=()=>p.locator('.customRule strong').allTextContents();
     const saved=async()=>{await p.waitForSelector('body:not(.switching):not(.pending)',{state:'attached'});await wait()};
     const submit=async()=>{await p.locator('#confirm').click();await saved()};
     await go('ruleAdd');await p.fill('#ruleInput input','bad,DIRECT');await submit();
     await p.waitForSelector('#modal[open] #ruleError:not(:empty)');
     assert.equal(await p.inputValue('#ruleInput input'),'bad,DIRECT');assert.deepEqual(await values(),[]);
     await p.fill('#ruleInput input','*.Example.com');await submit();
     assert.deepEqual(await values(),['example.com']);
     await go('ruleAdd');await p.selectOption('#ruleKind','PROCESS-NAME');
     await p.waitForSelector('#ruleApps option',{state:'attached'});
     await p.fill('#ruleInput input','CURL.exe');await p.selectOption('#ruleTarget','REJECT');await submit();
     assert.deepEqual(await values(),['example.com','curl.exe']);
     await go('ruleDown');await saved();assert.deepEqual(await values(),['curl.exe','example.com']);
     await go('ruleToggle');await saved();assert.equal(await p.locator('[data-action=ruleToggle]').first().getAttribute('aria-checked'),'false');
     await go('ruleEdit');await p.fill('#ruleInput input','node.exe');await submit();
     assert.deepEqual(await values(),['node.exe','example.com']);await screenshot('rules');
     await go('ruleDelete');await submit();await go('ruleDelete');await submit();assert.deepEqual(await values(),[]);
    }
    if(a==='rules'&&code==='zh-CN'){
     await go('ruleAdd');await p.fill('#ruleInput input','example.org');await p.selectOption('#ruleTarget','REJECT');
     await p.locator('#confirm').click();await p.waitForSelector('.customRule');
     await p.waitForSelector('body:not(.pending):not(.switching)',{state:'attached'});
    }
   }
  }
  // An old startup status response must not cancel a newer download's poll.
  let releaseIdle,seenIdle;
  const oldIdle=new Promise(r=>releaseIdle=r),startedIdle=new Promise(r=>seenIdle=r);
  await p.route('**/api/updates/status',async r=>{
   const json=progress();seenIdle();await oldIdle;await r.fulfill({json});
  },{times:1});
  mode='download';await p.reload();await wait();await startedIdle;await go('settings');await go('checkVersion');
  await p.waitForFunction(()=>document.querySelector('.preferences [data-action=release]').textContent==='下载更新');
  await go('release');await p.waitForFunction(()=>document.querySelector('#updateProgress').value===35);
  releaseIdle();
  assert(await p.isDisabled('[data-action=checkVersion]'));await screenshot('download');
  await go('home');assert.match(await p.innerText('#updateBanner'),/35%/);
  phase='failed';await p.waitForFunction(()=>document.querySelector('#updateBanner').textContent.includes('校验失败'),null,{timeout:3500});
  console.log('PASS delayed idle response cannot stop download progress');
  await go('settings');await go('manualRelease');await p.waitForTimeout(120);
  assert.equal(opens,2);assert.equal(downloads,1);
  await go('release');await p.waitForFunction(()=>document.querySelector('#manualRelease').hidden);
  assert.equal(downloads,2);
  phase='verifying';await p.waitForFunction(()=>document.querySelector('#checkStatus').innerText.includes('正在校验'));
  phase='ready';await p.waitForFunction(()=>document.querySelector('#checkStatus').innerText.includes('已就绪'));
  // Reopening the window can restore a verified download during a slow
  // version check. Its ready state takes priority over the older check.
  let releaseReady,seenReady;
  const delayedReady=new Promise(r=>releaseReady=r),startedReady=new Promise(r=>seenReady=r);
  await p.route('**/api/updates/status',async r=>{
   seenReady();await delayedReady;await r.fulfill({json:progress()});
  },{times:1});
  mode='slow';await p.reload();await wait();await startedReady;await go('settings');
  await go('checkVersion');assert.equal(await p.getAttribute('[data-action=checkVersion]','aria-busy'),'true');
  releaseReady();
  assert(await dark());assert.equal(await night.getAttribute('aria-checked'),'true');
  await p.waitForFunction(()=>document.querySelector('.preferences [data-action=release]').textContent==='重启并更新');
  await p.waitForFunction(()=>document.querySelector('[data-action=checkVersion]').getAttribute('aria-busy')==='false');
  assert.equal(await p.innerText('.preferences [data-action=release]'),'重启并更新');
  assert(await p.isVisible('.preferences [data-action=release]'));
  console.log('PASS restored ready update survives an earlier version check');
  await go('release');await go('cancel');assert.equal(installs,0);
  await go('release');await p.locator('#confirm').click();await wait();
  assert.equal(installs,1);assert.equal(opens,2);
  phase='idle';mode='new';
  await go('home');
  const priority=async (value,confirm=true)=>{
   await p.selectOption('#acceleratorMode',value);
   if(value!=='off'){
    await p.waitForSelector('#modal[open]');
    if(!confirm){await go('cancel');return}
    await p.locator('#confirm').click();
   }
   await p.waitForFunction(v=>document.querySelector('#acceleratorMode')?.value===v&&!document.body.matches('.pending,.switching'),value);
  };
  await priority('always',false);assert.equal(await p.inputValue('#acceleratorMode'),'off');
  await priority('always');
  assert(await p.isDisabled('#tunSwitch'));assert(await p.isDisabled('[data-action=proxy]'));
  assert.match(await p.innerText('#acceleratorHint'),/本地代理端口/);await screenshot('priority');
  await lang('ja');await p.goto('about:blank');await stop();await start();
  await p.goto(origin);await wait();
  assert.equal((await (await api('/api/custom-rules')).json()).rules[0].value,'example.org');
  await p.waitForFunction(async()=>{const r=await fetch('/api/core/rules');return r.ok&&(await r.json()).rules.some(x=>x.payload==='example.org'&&x.proxy==='REJECT')});
  console.log('PASS custom rule editor, reorder, switch, delete and cold restart');
  assert.equal(await p.inputValue('#acceleratorMode'),'always');
  assert(await p.isDisabled('#tunSwitch'));
  await priority('off');assert(!await p.isDisabled('#tunSwitch'));
  assert(!await p.isDisabled('[data-action=proxy]'));
  console.log('PASS accelerator priority confirmation, cancellation, restart persistence and release');
  await go('settings');
  assert.equal(await p.getAttribute('html','lang'),'ja');assert.equal(await p.innerText('#heading'),'設定');
  assert.ok((await p.innerText('.preferences')).includes('更新を確認'));
  assert(await dark());assert.equal(await night.getAttribute('aria-label'),'夜間モード');
  await go('home');const chart=await p.locator('.chart').elementHandle();
  await go('nightShortcut');assert.equal(await dark(),false);
  assert(await chart.evaluate(e=>e.isConnected),'theme change rebuilt the overview');
  await go('nightShortcut');await go('settings');assert.equal(await night.getAttribute('aria-checked'),'true');
  await go('nightMode');assert.equal(await dark(),false);
  await p.reload();await wait();assert.equal(await dark(),false);
  console.log('PASS night mode, keyboard, failed save rollback, all pages, restart and light mode restore');
  assert.deepEqual(errors,[]);console.log('PASS repository, in-app download, verification, retry, restart confirmation, automatic and manual checks, offline, navigation, update notice, language picker, four locales, restart persistence');
 } finally {
  await browser?.close();await stop();
  const parent=fs.realpathSync(os.tmpdir()),target=fs.realpathSync(cwd);
  if(path.dirname(target)===parent&&path.basename(target).startsWith('meow-preferences-'))fs.rmSync(target,{recursive:true,force:true,maxRetries:3});
 }
})().catch(e=>{console.error(e);process.exitCode=1});
