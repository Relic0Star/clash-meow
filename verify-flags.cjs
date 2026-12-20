// Edge + packaged manager. Uses isolated ports and never enables TUN or the system proxy.
'use strict';
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path'),os=require('node:os');
const net=require('node:net'),{once}=require('node:events'),{spawn}=require('node:child_process');
const {chromium}=require('playwright'),sleep=require('node:timers/promises').setTimeout;
async function free(){
 const server=net.createServer().listen(0,'127.0.0.1');await once(server,'listening');
 const port=server.address().port;await new Promise(r=>server.close(r));return port;
}
(async()=>{
 const dir=path.resolve(process.argv[2]||'clash-meow-windows-x64');
 const cwd=fs.mkdtempSync(path.join(os.tmpdir(),'meow-flags-'));
 const mixed=await free(),controller=await free(),manager=await free(),origin='http://127.0.0.1:'+manager;
 const names=['香港 01','🇯🇵 Tokyo 02','SG03','Los Angeles 04','臺北 05','London 06','KR-07','法兰克福 08','Sydney 09','Toronto 10','Paris 11','Amsterdam 12','线路 13','线路 14','普通线路','剩余流量 1 GB'];
 const expected=['HK','JP','SG','US','TW','GB','KR','DE','AU','CA','FR','NL','BR','AE',null,null];
 const nodes=names.map((name,i)=>({name,type:'http',port:1,server:i===12?'br01.example.test':i===13?'dubai.example.test':'127.0.0.1',...(i===13?{country:'AE'}:{})}));
 if(process.env.MEOW_TEST_MMDB){
  fs.mkdirSync(path.join(cwd,'meow'));fs.copyFileSync(process.env.MEOW_TEST_MMDB,path.join(cwd,'meow/Country.mmdb'));
  nodes.push({name:'线路 15',type:'http',server:'89.160.20.128',port:1});
 }
 const fixture={'mixed-port':mixed,'external-controller':'127.0.0.1:'+controller,mode:'rule','allow-lan':false,proxies:nodes,
  'proxy-groups':[{name:'选择节点',type:'select',proxies:[...names,'DIRECT','日本自动']},{name:'日本自动',type:'select',proxies:[names[1],'DIRECT']}],rules:['MATCH,DIRECT']};
 const file=path.join(cwd,'config.yaml');fs.writeFileSync(file,JSON.stringify(fixture));
 const child=spawn(path.join(dir,'clash-meow.exe'),['--headless','--api-port',String(manager),'--config',file],{cwd,windowsHide:true,stdio:'ignore',env:{...process.env,LOCALAPPDATA:cwd}});
 const api=async(route,method='GET')=>{const r=await fetch(origin+'/api/'+route,{method,signal:AbortSignal.timeout(10000)});assert(r.ok);return r.json()};
 let owned=false,browser;
 try{
  for(let i=0;i<90;i++){try{if((await api('clash-info')).mixed_port===mixed){owned=true;break}}catch{}await sleep(100)}
  assert(owned);
  const display=await api('clash-info?regions=true'),{regions}=display;
  assert(!('secret' in display));assert(!('external_controller' in display));
  assert.equal(regions[names[12]],'BR');assert.equal(regions[names[13]],'AE');
  if(process.env.MEOW_TEST_MMDB)assert.equal(regions['线路 15'],'SE');
  browser=await chromium.launch({channel:'msedge',headless:true});
  const p=await browser.newPage({viewport:{width:1280,height:850}}),errors=[];
  p.on('pageerror',e=>errors.push(e.message));p.setDefaultTimeout(13000);
  await p.route('**/api/updates/check',r=>r.fulfill({json:{available:false}}));
  const idle=()=>p.waitForSelector('body:not(.pending)');
  const go=async selector=>{await p.locator(selector).first().click();await idle()};
  await p.goto(origin);await idle();await p.waitForSelector('#list .pick');
  await go('nav [data-action=nodes]');await go('.groups [data-value="选择节点"]');
  const byValue=(action,n)=>'[data-action="'+action+'"][data-value="'+n+'"]';
  const flags=await p.locator('#list .pick').evaluateAll(items=>Object.fromEntries(items.map(x=>[x.dataset.value,x.querySelector('.countryFlag')?.dataset.region||null])));
  names.forEach((n,i)=>assert.equal(flags[n],expected[i],n));
  assert.equal(flags.DIRECT,null);assert.equal(flags['日本自动'],null);
  assert.equal(await p.locator(byValue('pick',names[1])+' strong').innerText(),'Tokyo 02');
  const detect=await p.evaluate(()=>{
   const r=window.MeowRegions;
   return ['US 1GB','🇫🇷 Japan','東京','骨干线路','SS WS TLS','HK→JP','臺灣','India','印度尼西亚','英国','HKG-2','🇧🇷','Premium','英国伦敦','中国香港','SG01','美国纽约','DE 04','A','B','VIP','JP_03','Dubai','Hanoi','英国 | US','Sign in here','Try it now','my tunnel','IN-02','us01'].map(n=>r.identify(n));
  });
  assert.deepEqual(detect,['US','FR','JP','','','JP','TW','IN','ID','GB','HK','BR','','GB','HK','SG','US','DE','','','','JP','AE','VN','GB','','','','IN','US']);
  const sheet=await p.evaluate(async()=>{const img=new Image();img.src='/flags.webp';await img.decode();return [img.naturalWidth,img.naturalHeight]});
  assert.deepEqual(sheet,[1152,864]);
  await go(byValue('pick',names[1]));
  assert.equal((await api('core/proxies')).proxies['选择节点'].now,names[1]);
  await p.waitForSelector('.node.selected .countryFlag[data-region=JP]');
  const capture=async key=>{if(process.env.MEOW_TEST_SCREENSHOTS){await sleep(350);await p.screenshot({path:path.join(process.env.MEOW_TEST_SCREENSHOTS,key+'.png')})}};
  await capture('flags');
  await p.fill('#search','美国');assert.equal(await p.locator('#list .pick').count(),1);
  await p.fill('#search','JP');assert.equal(await p.locator('#list .pick .countryFlag[data-region=JP]').count(),1);
  await go('nav [data-action=home]');await p.waitForSelector('.node.selected .countryFlag[data-region=JP]');
  await go('nav [data-action=chain]');await p.fill('#chainSearch','英国');assert.equal(await p.locator('.chainChoice').count(),1);
  await p.fill('#chainSearch','');await go(byValue('hopAdd',names[1]));await go(byValue('hopAdd',names[0]));
  assert.deepEqual(await p.locator('.hopList .countryFlag').evaluateAll(els=>els.map(e=>e.dataset.region)),['JP','HK']);
  await p.setViewportSize({width:980,height:640});await capture('chain-flags');
  assert(await p.locator('main').evaluate(el=>el.scrollWidth<=el.clientWidth+1));
  assert.deepEqual(errors,[]);console.log('PASS offline flags, location hints, name preservation, country search, selection, overview and chain hops');
 }finally{
  await browser?.close();
  if(owned)await api('core/stop','POST').catch(()=>{});
  if(child.exitCode===null){const end=once(child,'exit');child.kill();await end}
  assert.equal(path.dirname(cwd),path.resolve(os.tmpdir()));assert.match(path.basename(cwd),/^meow-flags-[a-z0-9]+$/i);
  fs.rmSync(cwd,{recursive:true,force:true,maxRetries:3});
 }
})().catch(e=>{console.error(e);process.exitCode=1});
