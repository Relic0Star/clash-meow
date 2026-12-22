// node verify-batch.cjs <new package> [0.1.21 package]
// Drive the real Edge UI, manager and kernel. Every CONNECT ends at our
// delayed loopback stub. Optional --live adds a separate check with two
// connections to the normal public HTTPS target after the local benchmark.
'use strict';
const assert=require('node:assert/strict'),fs=require('node:fs'),os=require('node:os'),path=require('node:path');
const net=require('node:net'),{spawn}=require('node:child_process'),{once}=require('node:events');
const {chromium}=require('playwright'), sleep=require('node:timers/promises').setTimeout;
const host='127.0.0.1';
async function listen(s){s.listen(0,host);await once(s,'listening');return s.address().port}
async function free(){const s=net.createServer(),n=await listen(s);await new Promise(r=>s.close(r));return n}
async function check(browser,dir,old){
 fs.accessSync(path.resolve(dir,'clash-meow.exe'));
 const cwd=fs.mkdtempSync(path.join(os.tmpdir(),'meow-batch-'));
 let active=0,peak=0,total=0,invalid=0,app,page,owned=false,live=false;
 const sockets=new Set();
 const stub=net.createServer(s=>{
  sockets.add(s);s.on('error',()=>{});s.on('close',()=>sockets.delete(s));
  s.once('data',data=>{
   if(!data.toString().startsWith('CONNECT cp.cloudflare.com:443 ')){invalid++;s.destroy();return}
   if(live){
    const remote=net.connect(443,'cp.cloudflare.com',()=>{
     s.write('HTTP/1.1 200 Connection Established\r\n\r\n');
     remote.pipe(s).pipe(remote);
    });
    remote.on('error',()=>s.destroy());s.on('close',()=>remote.destroy());
    return;
   }
   total++;peak=Math.max(peak,++active);
   setTimeout(()=>{active--;s.end('HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n')},90);
  });
 });
 const port=await listen(stub),mixed=await free(),ctl=await free(),manager=await free();
 const origin='http://'+host+':'+manager, config=path.join(cwd,'config.yaml');
 const names=Array.from({length:48},(_,i)=>'Node + 测试 '+i);
 const api=(route,opts)=>fetch(origin+'/api/'+route,{signal:AbortSignal.timeout(4000),...opts});
 try{
  fs.writeFileSync(config,JSON.stringify({'mixed-port':mixed,'external-controller':host+':'+ctl,mode:'rule',
   tun:{enable:false,'auto-route':false},'allow-lan':false,
   proxies:names.map(name=>({name,type:'http',server:host,port})),
   'proxy-groups':[{name:'Pick',type:'select',proxies:names}],rules:['MATCH,REJECT']}));
  app=spawn(path.resolve(dir,'clash-meow.exe'),['--headless','--config',config,'--api-port',String(manager)],
    {cwd,windowsHide:true,stdio:'ignore',env:{...process.env,LOCALAPPDATA:cwd}});
  for(let i=0;i<75;i++){
   try{if((await (await api('clash-info')).json()).mixed_port===mixed){owned=true;break}}catch{}
   await sleep(100);
  }
  assert(owned);
  page=await browser.newPage({reducedMotion:'reduce'});
  page.setDefaultTimeout(12000);
  await page.route('**/api/updates/check',r=>r.fulfill({json:{available:false}}));
  let calls=0;
  page.on('request',r=>{if(/\/api\/(ui\/delays|core\/proxies\/.*\/delay\?)/.test(r.url()))calls++});
  await page.goto(origin);await page.waitForSelector('.node.selected');
  await page.locator('nav [data-action=nodes]').click();
  await page.waitForFunction(n=>document.querySelectorAll('#list .delay').length===n,names.length);
  const button=page.locator('#actions [data-action=batch]');
  const times=[];
  for(let i=0;i<3;i++){
   const prior=total,start=performance.now();
   await button.click();
   await page.waitForFunction(()=>document.querySelector('#toast')?.textContent.includes('48')&&!document.querySelector('#toast').hidden&&
    !document.querySelector('#actions [data-action=batch]').textContent.includes('停止'));
   times.push(Math.round(performance.now()-start));
   assert.equal(total-prior,names.length);assert.equal(invalid,0);
   assert.equal(await page.locator('#list .delay').filter({hasText:'超时'}).count(),names.length);
   await page.evaluate(()=>document.querySelector('#toast').hidden=true);
  }
  const median=[...times].sort((a,b)=>a-b)[1];
  console.log(old?'baseline':'current',{times,median,peak,calls});
  assert.equal(calls,old?144:3);assert.equal(peak,old?4:8);
  if(!old){
   const post=(arr,originHeader=origin)=>api('ui/delays',{method:'POST',headers:{origin:originHeader,'content-type':'application/json'},body:JSON.stringify(arr)});
   assert.equal((await post(names,'https://example.invalid')).status,403);
   for(const arr of [[],['A','A'],['..'],Array.from({length:513},(_,i)=>String(i))])
    assert.equal((await post(arr)).status,400);
   const prior=total;
   await button.click();
   for(let i=0;i<100&&total===prior;i++)await sleep(5);
   assert(total>prior);
   await button.click();await sleep(250);
   const stopped=total;
   await sleep(400);
   assert.equal(total,stopped);assert(stopped-prior<names.length);
   assert.equal(await page.locator('#list .delay').filter({hasText:'测速中'}).count(),0);
   console.log('PASS cancellation, origin and size checks, stopped after',stopped-prior);
   if(process.argv.includes('--live')){
    live=true;
    const response=await post([names[0],'REJECT',names[1]]);
    assert.equal(response.status,200);
    const samples=new Map((await response.text()).trim().split('\n').map(line=>JSON.parse(line)));
    assert.equal(samples.size,3);assert.equal(samples.get(1),0);
    assert(samples.get(0)>0&&samples.get(2)>0);
    console.log('PASS HTTPS samples in ms with an isolated failed node',Object.fromEntries(samples));
   }
  }
  return median;
 }finally{
  await page?.close();
  if(owned)await api('core/stop',{method:'POST'}).catch(()=>{});
  if(app?.exitCode===null){const done=once(app,'exit');app.kill();await done}
  stub.close();for(const s of sockets)s.destroy();
  fs.rmSync(cwd,{recursive:true,force:true,maxRetries:5});
 }
}
(async()=>{
 const browser=await chromium.launch({channel:'msedge',headless:true});
 try{
  const [dir,baseline]=process.argv.slice(2).filter(a=>a!=='--live');
  const old=baseline&&await check(browser,baseline,true);
  const current=await check(browser,dir||'clash-meow-windows-x64',false);
  if(old)assert(current<old*0.8);
 }finally{await browser.close()}
})().catch(e=>{console.error(e);process.exitCode=1});
