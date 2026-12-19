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
  if(process.argv.includes('--live')){
   const response=await api('/api/updates/check',null);
   const raw=await response.text();console.log('GitHub response',response.status,raw.slice(0,150));
   assert.ok(response.ok);const result=JSON.parse(raw);assert.equal(typeof result.available,'boolean');
  }
  browser=await chromium.launch({channel:'msedge',headless:true});
  p=await browser.newPage({viewport:{width:980,height:640}});p.setDefaultTimeout(11000);
  const errors=[];p.on('pageerror',e=>{errors.push(e.message); console.log('Page error:',e.message)});
  let mode='new',calls=0,opens=0;
  const wait=async()=>p.waitForSelector('body:not(.pending)',{state:'attached'});
  const go=async a=>{await p.locator('[data-action="'+a+'"]:visible').first().click();await wait()};
  const screenshot=async name=>{if(process.env.MEOW_TEST_SCREENSHOTS){await sleep(380);await p.screenshot({path:path.join(process.env.MEOW_TEST_SCREENSHOTS,name+'.png')})}};
  await p.route('**/api/updates/check',async route=>{
    calls++;assert.equal(route.request().method(),'POST');
    const current=await p.locator('meta[name="clash-meow-version"]').getAttribute('content');
    if(mode==='offline')return route.fulfill({status:502,body:'无法连接 GitHub，请检查网络后重试'});
    if(mode==='slow')await sleep(900);
    await route.fulfill({json:{current,latest:mode==='new'?'9.9.9':current,available:mode==='new'}});
  });
  await p.route('**/api/updates/open',async r=>{opens++;assert.equal(r.request().postData(),'null');await r.fulfill({status:204})});
  await p.goto(origin);await wait();
  await p.waitForSelector('#updateBanner:not([hidden])');assert.equal(calls,1);
  assert.match(await p.innerText('#updateBanner'),/9\.9\.9/);
  await screenshot('new-version');
  await go('snooze');assert.ok(await p.locator('#updateBanner').isHidden());
  await go('settings');assert.equal(await p.locator('.preferences [data-action=release]').isVisible(),true);
  await go('release');await p.waitForTimeout(150);assert.equal(opens,1);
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
  for(const [code,title] of [['en','Overview'],['ja','概要'],['zh-TW','概覽'],['zh-CN','概览']]){
   if(code!=='en')await lang(code);
   for(const a of ['home','nodes','profiles','apps','connections','rules','logs','settings']){
    await go(a);if(a==='home'){assert.equal(await p.innerText('#heading'),title);await screenshot(code+'-home')}
    assert.equal(await p.locator('main').evaluate(e=>e.scrollWidth<=e.clientWidth+1),true,code+' layout '+a);
    if(code==='en'){
     const interfaceText=await p.locator('body').innerText();
     const residual=interfaceText.replaceAll('默认配置','').replaceAll('自动选择','').replaceAll('节点选择','').match(/[\u4e00-\u9fff]{2,}/g);
     assert.equal(residual,null,'Untranslated text on '+a);
    }
    if(a==='profiles'){await go('import');await go('cancel')}
    if(a==='apps'){await go('appMode');await screenshot(code+'-apps')}
   }
  }
  await lang('ja');await p.goto('about:blank');await stop();await start();
  await p.goto(origin);await wait();await go('settings');
  assert.equal(await p.getAttribute('html','lang'),'ja');assert.equal(await p.innerText('#heading'),'設定');
  assert.ok((await p.innerText('.preferences')).includes('更新を確認'));
  assert.deepEqual(errors,[]);console.log('PASS automatic and manual checks, offline, navigation, update notice, language picker, four locales, restart persistence');
 } finally {
  await browser?.close();await stop();
  const parent=fs.realpathSync(os.tmpdir()),target=fs.realpathSync(cwd);
  if(path.dirname(target)===parent&&path.basename(target).startsWith('meow-preferences-'))fs.rmSync(target,{recursive:true,force:true,maxRetries:3});
 }
})().catch(e=>{console.error(e);process.exitCode=1});
