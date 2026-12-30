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
 const cwd=fs.mkdtempSync(path.join(os.tmpdir(),'meow-load-'));
 const mixed=await free(),controller=await free(),manager=await free(),origin='http://127.0.0.1:'+manager;
 const fixture={'mixed-port':mixed,'external-controller':'127.0.0.1:'+controller,mode:'rule','allow-lan':false,proxies:[],
  'proxy-groups':[],rules:['MATCH,DIRECT']};
 const file=path.join(cwd,'config.yaml');fs.writeFileSync(file,JSON.stringify(fixture));
 const child=spawn(path.join(dir,'clash-meow.exe'),['--headless','--api-port',String(manager),'--config',file],{cwd,windowsHide:true,stdio:'ignore',env:{...process.env,LOCALAPPDATA:cwd}});
 const api=async(route,method='GET')=>{const r=await fetch(origin+'/api/'+route,{method,signal:AbortSignal.timeout(10000)});assert(r.ok);return r.json()};
 const baseline=process.argv.includes('--baseline');
 const names=Array.from({length:3000},(_,i)=>['Tokyo','Singapore','HK','Los Angeles','Frankfurt','London'][i%6]+' '+i);
 const proxies=Object.fromEntries(names.map(name=>[name,{name,type:'Vless',history:[]}]));
 proxies.Pick={name:'Pick',type:'Selector',all:names,now:names.at(-1)};
 let owned=false,browser;
 try{
  for(let i=0;i<90;i++){try{if((await api('clash-info')).mixed_port===mixed){owned=true;break}}catch{}await sleep(100)}
  assert(owned);
  browser=await chromium.launch({channel:'msedge',headless:true});
  const p=await browser.newPage({viewport:{width:1080,height:740},reducedMotion:'reduce'}),errors=[];
  p.on('pageerror',e=>errors.push(e.message));p.setDefaultTimeout(12000);
  await p.route('**/api/updates/check',r=>r.fulfill({json:{available:false,current:'0.1.5',latest:'0.1.5'}}));
  await p.route('**/api/core/proxies',r=>r.fulfill({json:{proxies}}));
  await p.route('**/api/core/groups/Pick/select',r=>{
   const {name,unfix}=r.request().postDataJSON();
   proxies.Pick.now=unfix?names[2499]:name;proxies.Pick.fixed=unfix?null:name;
   return r.fulfill({status:204})
  });
  await p.route('**/api/core/groups/Pick/selection',r=>r.fulfill({json:{now:proxies.Pick.now,fixed:proxies.Pick.fixed}}));
  const idle=()=>p.waitForSelector('body:not(.pending):not(.switching)',{state:'attached'});
  const go=async a=>{await p.locator('[data-action="'+a+'"]:visible').first().click();await idle()};
  await p.goto(origin);await idle();await p.waitForSelector('.node.selected');
  if(process.argv.includes('--rules')){
   let dataset=Array.from({length:50000},(_,i)=>({
    type:i%2?'DomainSuffix':'Domain',payload:(i%4?'service-':'edge-')+i+'.example.invalid',proxy:i%3?'DIRECT':'Pick'
   }));
   await p.route('**/api/core/rules',r=>r.fulfill({json:{rules:dataset}}));
   await go('rules');await p.waitForSelector('#list .rule:nth-child(201)');
   const report=await p.evaluate(()=>{
    const list=document.querySelector('#list'),search=document.querySelector('#search');
    const measure=fn=>{const start=performance.now();fn();void list.offsetHeight;return +(performance.now()-start).toFixed(1)};
    const filter=q=>measure(()=>{search.value=q;search.dispatchEvent(new Event('input',{bubbles:true}))});
    const first=filter('EDGE-'),times=[];
    for(let i=0;i<3;i++)for(const q of ['edge-2','edge-24','service-','service-34','example.invalid pick','edge-'])times.push(filter(q));
    const initial=list.querySelector('.rule:nth-child(2)'),counts=[],pages=[];
    const caption=list.querySelector('[data-action=more]')?.textContent;
    for(let i=0;i<7;i++){
     const more=list.querySelector('[data-action=more]');
     pages.push(measure(()=>more.click()));counts.push(list.querySelectorAll('.rule').length-1);
    }
    const retained=initial===list.querySelector('.rule:nth-child(2)');
    const ordered=[...list.querySelectorAll('.rule')].slice(1).every((r,i)=>r.firstElementChild.textContent===String(4*i+1)&&r.children[2].textContent==='edge-'+(4*i)+'.example.invalid');
    filter('  DOmainsUFFIX sErvice-49999  ');
    const last=[...list.querySelectorAll('.rule:last-child span')].map(s=>s.textContent);
    filter('match-nothing');const empty=list.querySelectorAll('.rule').length;
    filter('edge-24');const button=list.querySelector('[data-action=more]');
    const partial=[list.querySelectorAll('.rule').length-1,!!button];
    button.click();
    const tail=[list.querySelectorAll('.rule').length-1,!!list.querySelector('[data-action=more]'),list.querySelector('.rule:last-child span').textContent];
    filter('');const reset=list.querySelectorAll('.rule').length-1;
    return {first,times,pages,counts,caption,retained,ordered,last,empty,partial,tail,reset};
   });
   console.log('50000 rules, search and page layout ms',JSON.stringify(report));
   assert.match(report.caption,/12500/);assert(report.ordered);
   assert.deepEqual(report.counts,[400,600,800,1000,1200,1400,1600]);
   assert.deepEqual(report.last,['50000','DomainSuffix','service-49999.example.invalid','DIRECT']);
   assert.equal(report.empty,1);assert.deepEqual(report.partial,[200,true]);assert.equal(report.reset,200);
   const subset=dataset.filter(r=>r.payload.startsWith('edge-24'));
   assert.deepEqual(report.tail,[subset.length,false,String(dataset.indexOf(subset.at(-1))+1)]);
   if(!baseline)assert(report.retained,'pagination replaced the first rule');
   await p.fill('#search','edge-');
   dataset=[{type:'Domain',payload:'edge-replaced.invalid',proxy:'REJECT'}];
   await go('refresh');assert.equal(await p.locator('#list .rule').count(),2);
   assert.match(await p.innerText('#list'),/edge-replaced\.invalid/);
   assert.equal(await p.locator('#list [data-action=more]').count(),0);
   assert.deepEqual(errors,[]);return;
  }
  const stats=await p.evaluate(async()=>{
   const start=performance.now();
   document.querySelector('nav [data-action=nodes]').click();
   while(!document.querySelector('#search')||document.body.classList.contains('pending'))await new Promise(r=>setTimeout(r,5));
   const initial=document.querySelectorAll('.pick').length;
   const read=()=>{void document.body.offsetHeight;return performance.now()};
   const ready=read();
   const filter=value=>{const s=document.querySelector('#search');s.value=value;s.dispatchEvent(new Event('input',{bubbles:true}))};
   const times=[];
   for(const q of ['日','日本','日本 ','','JP','']){const t=performance.now();filter(q);times.push(Math.round(read()-t))}
   return {initial,open:Math.round(ready-start),filters:times};
  });
  console.log('3000-node group, visible cards and elapsed ms',stats);
  if(process.argv.includes('--large')){
   // More names than the region lookup cache. A single user search should
   // not have to detect every country again on each additional keystroke.
   const many=Array.from({length:12000},(_,i)=>['Tokyo','Singapore','HK','Los Angeles','Frankfurt','London'][i%6]+' West '+i);
   for(const name of many)proxies[name]={name,type:'Trojan',history:[]};
   proxies.Pick.all=many;proxies.Pick.now=many[999];
   await go('refresh');
   const results=await p.evaluate(async()=>{
    const list=document.querySelector('#list'),input=document.querySelector('#search');
    const measure=fn=>{const t=performance.now();fn();void list.offsetHeight;return +(performance.now()-t).toFixed(1)};
    const filter=q=>measure(()=>{input.value=q;input.dispatchEvent(new Event('input',{bubbles:true}))});
    const first=filter('日本'),times=[];
    for(let i=0;i<3;i++)for(const q of ['新加坡','英国','香港','德国','日本'])times.push(filter(q));
    const matches=list.querySelectorAll('.pick').length;
    filter('');
    const original=list.querySelector('.pick[data-value="Tokyo West 0"]');
    const firstHeight=original.parentElement.getBoundingClientRect().height;
    const placeholderHeight=list.querySelector('.grid').lastElementChild.getBoundingClientRect().height;
    const pages=[],counts=[],selected=[];
    for(let i=0;i<7;i++){
     const more=list.querySelector('[data-action=more]');
     pages.push(measure(()=>more.click()));
     while(document.body.classList.contains('pending'))await new Promise(r=>setTimeout(r,0));
     counts.push(list.querySelectorAll('.pick').length);
     selected.push(list.querySelectorAll('.node.selected').length);
    }
    const names=[...list.querySelectorAll('.pick')].map(b=>b.dataset.value);
    return {first,median:times.sort((a,b)=>a-b)[7],pages,matches,counts,selected,firstHeight,placeholderHeight,retained:original.isConnected,names};
   });
   const {names:rendered,...report}=results;
   console.log('12000 nodes, search and page layout ms',JSON.stringify(report));
   assert.equal(report.matches,200);
   assert.deepEqual(report.counts,[400,600,800,1000,1200,1400,1600]);
   assert(report.selected.every(n=>n===1));
   assert.deepEqual(rendered,many.slice(0,1600));
   if(!baseline)assert(report.retained,'loading more should preserve existing cards');
   const endCard=p.locator('.pick').last();
   await endCard.focus();
   await p.waitForFunction(()=>{const r=document.activeElement.getBoundingClientRect();return r.width>0&&r.height>0&&r.bottom>0&&r.top<innerHeight});
   await p.keyboard.press('Enter');await idle();
   assert.equal(proxies.Pick.now,many[1599]);
   assert.equal(await p.locator('.node.selected .pick').getAttribute('data-value'),many[1599]);
   await p.fill('#search','Tokyo West 1199');
   const subset=many.filter(n=>n.includes('Tokyo West 1199'));
   assert.deepEqual(await p.locator('.pick').evaluateAll(items=>items.map(el=>el.dataset.value)),subset);
   assert.equal(await p.locator('.node.selected').count(),0);
   assert.equal(await p.locator('[data-action=more]').count(),0);
   await p.fill('#search','');await go('more');
   assert.equal(await p.locator('.pick').count(),400);
   assert.equal(await p.locator('.node.selected .pick').getAttribute('data-value'),many[1599]);
   console.log('PASS offscreen keyboard selection, filtering and pinned pagination');
   assert.deepEqual(errors,[]);
   return;
  }
  if(!baseline){
   assert(stats.initial<=201);assert.equal(await p.locator('[data-action=more]').count(),1);
   await go('more');assert.equal(await p.locator('.pick').count(),400);
  }
  await p.fill('#search','日本');assert((await p.locator('.pick').count())>0);
  await p.fill('#search','Tokyo 2994');assert.equal(await p.locator('.pick').count(),1);
  await go('pick');assert.equal(proxies.Pick.now,'Tokyo 2994');
  assert.equal(await p.inputValue('#search'),'Tokyo 2994');
  assert.equal(await p.locator('.node.selected .pick').count(),1);
  await p.fill('#search','');
  if(!baseline){
   assert.equal(await p.locator('.node.selected .pick').count(),1);
   await go('auto');assert.equal(await p.locator('[data-action=auto]').count(),0);
   assert.equal(await p.locator('.node.selected .pick').getAttribute('data-value'),names[2499]);
   const calls=await p.evaluate(async()=>{
    const original=window.fetch;let calls=0,requests=0;
    window.fetch=(u,opts)=>{
     if(!String(u).endsWith('/api/ui/delays'))return original(u,opts);
     const names=JSON.parse(opts.body);
     if(names.length>512||new Set(names).size!==names.length)throw Error('Invalid batch');
     calls+=names.length; requests++;
     const text=names.map((_,i)=>JSON.stringify([i,36])+'\n').reverse().join('');
     const bytes=new TextEncoder().encode(text);
     return Promise.resolve(new Response(new ReadableStream({start(c){
      c.enqueue(bytes.slice(0,3));c.enqueue(bytes.slice(3));c.close();
     }})));
    };
    document.querySelector('#actions [data-action=batch]').click();
    const deadline=performance.now()+12000;
    while((calls<3000||document.querySelector('[data-action=batch]').textContent.includes('停止'))&&performance.now()<deadline)await new Promise(r=>setTimeout(r,10));
    window.fetch=original;return {calls,requests};
   });
   assert.deepEqual(calls,{calls:3000,requests:6});
   await p.fill('#search','Frankfurt 2998');assert.equal(await p.innerText('.delay'),'36 ms');
   console.log('PASS paging, preserved selection, all 3000 delay results including unrendered nodes');
   await p.fill('#search','');
   const overlap=await p.evaluate(async()=>{
    const original=window.fetch,encoder=new TextEncoder();
    let requests=0,open=0,maxOpen=0,firstDone=false,overlapped=false;
    const seen=new Set(),start=performance.now();
    window.fetch=(url,opts)=>{
     if(!String(url).endsWith('/api/ui/delays'))return original(url,opts);
     const names=JSON.parse(opts.body),id=++requests;
     for(const name of names)seen.add(name);
     maxOpen=Math.max(maxOpen,++open);
     if(id===2)overlapped=!firstDone;
     return Promise.resolve(new Response(new ReadableStream({start(c){
      const send=(i,ms)=>JSON.stringify([i,ms])+'\n';
      const rows=names.map((n,i)=>send(i,36));
      if(id===1){
       c.enqueue(encoder.encode(rows.slice(1).join('')));
       setTimeout(()=>{firstDone=true;open--;c.enqueue(encoder.encode(send(0,36)));c.close()},300);
      }else{
       open--;c.enqueue(encoder.encode(rows.join('')));c.close();
      }
     }})));
    };
    try{
     document.querySelector('#actions [data-action=batch]').click();
     while(document.querySelector('#actions [data-action=batch]').textContent.includes('停止')&&performance.now()-start<5000)await new Promise(r=>setTimeout(r,10));
     return {requests,maxOpen,overlapped,seen:seen.size,firstDone};
    }finally{window.fetch=original}
   });
   assert.deepEqual(overlap,{requests:6,maxOpen:2,overlapped:true,seen:3000,firstDone:true});
   assert.equal(await p.locator('.delay').filter({hasText:'测速中'}).count(),0);
   console.log('PASS slow tail overlaps next page with two streams and no duplicate nodes');
   // The pinned selection is at position 2500 in batch order. Manually
   // measure it before its page starts, then let the batch catch up.
   const manual=await p.evaluate(async()=>{
    const original=window.fetch,chosen=document.querySelector('.node.selected .delay');
    let unblock,duplicates=0,calls=0;
    const gate=new Promise(r=>unblock=r);
    window.fetch=async(url,opts)=>{
     if(String(url).includes('/delay?'))return Response.json({delay:17});
     if(!String(url).endsWith('/api/ui/delays'))return original(url,opts);
     const names=JSON.parse(opts.body);
     if(names.includes(chosen.dataset.value))duplicates++;
     if(++calls===1)await gate;
     return new Response(names.map((_,i)=>JSON.stringify([i,36])+'\n').join(''));
    };
    try{
     const batch=document.querySelector('#actions [data-action=batch]');
     batch.click();chosen.click();
     const end=performance.now()+5000;
     while(chosen.textContent!=='17 ms'&&performance.now()<end)await new Promise(r=>setTimeout(r,5));
     unblock();
     while(batch.textContent.includes('停止')&&performance.now()<end)await new Promise(r=>setTimeout(r,5));
     return {calls,duplicates,result:chosen.textContent};
    }finally{unblock();window.fetch=original}
   });
   assert.deepEqual(manual,{calls:6,duplicates:0,result:'17 ms'});
   console.log('PASS manually tested queued node keeps its result without a duplicate request');
   await p.evaluate(()=>{
    const original=window.fetch;
    window.fetch=(url,opts)=>{
     if(!String(url).endsWith('/api/ui/delays'))return original(url,opts);
     window.fetch=original;
     return Promise.resolve(new Response('[0,0]\n[1,0,"failed"]\n[2,99'));
    };
   });
   await go('batch');
   await p.waitForFunction(()=>document.querySelector('#toast').textContent.includes('测速中断'));
   for(const [i,label] of ['超时','测试失败','36 ms'].entries()){
    assert.equal(await p.locator('.delay[data-value="'+names[i]+'"]').innerText(),label);
   }
   await p.fill('#search','Tokyo 0');assert.equal(await p.innerText('.delay'),'超时');
   await p.fill('#search','Singapore 1');
   assert.equal(await p.locator('.delay[data-value="Singapore 1"]').innerText(),'测试失败');
   await p.fill('#search','');
   assert.equal(await p.locator('.delay').filter({hasText:'测速中'}).count(),0);
   console.log('PASS truncated stream preserves received results and rolls back incomplete rows');
  }
  await go('profiles');await go('import');
  let release,started;const gate=new Promise(r=>release=r),inFlight=new Promise(r=>started=r);
  await p.route('**/api/profiles',async r=>{
   if(r.request().method()==='GET')return r.continue();
   started(r.request().postDataJSON());await gate;await r.fulfill({json:{status:'success'}});
  });
  await p.fill('#content input[name=url]','https://example.test/test');
  if(!baseline)await p.check('#content input[name=selfProxy]');
  await p.locator('#confirm').click();const payload=await inFlight;
  if(!baseline)assert.equal(payload.option.self_proxy,true);
  const blocked=await p.locator('body').evaluate(el=>el.classList.contains('pending'));
  try{
   console.log('Sidebar blocked during slow import:',blocked);
   if(!baseline){assert(!blocked);await p.locator('nav [data-action=logs]').click({timeout:1500});await p.waitForSelector('nav [data-action=logs].active',{timeout:1500})}
  }finally{release()}
  await idle();
  if(!baseline){
   await go('apps');await p.locator('[data-action=appMode][data-value=blacklist]').click();await idle();
   let finish,ready,requests=0;
   const held=new Promise(r=>finish=r),saving=new Promise(r=>ready=r);
   await p.route('**/api/app-routing',async r=>{
    if(r.request().method()!=='PUT')return r.continue();
    requests++;ready();await held;await r.continue();
   });
   await p.locator('[data-action=saveApps]').click();await saving;
   try{
    await p.locator('[data-action=saveApps]').click({timeout:1500});
    await p.locator('nav [data-action=logs]').click({timeout:1500});
    await p.waitForSelector('nav [data-action=logs].active',{timeout:1500});assert.equal(requests,1);
   }finally{finish()}
   await idle();await go('apps');
   assert.equal(await p.locator('[data-action=appMode][aria-pressed=true]').getAttribute('data-value'),'blacklist');
   assert(await p.isDisabled('[data-action=saveApps]'));
   await go('nodes');
   await p.evaluate(()=>{
    const original=window.fetch;
    window.batchCalls=0;window.cancelled=0;
    window.restoreFetch=()=>{window.fetch=original};
    window.fetch=(url,opts)=>{
     if(!String(url).endsWith('/api/ui/delays'))return original(url,opts);
     window.batchCalls++;
     return Promise.resolve(new Response(new ReadableStream({start(c){
      const write=line=>c.enqueue(new TextEncoder().encode(line));
      write('[0,19]\n');
      opts.signal.addEventListener('abort',()=>{
       window.cancelled++; write('[1,999]\n'); c.close();
      },{once:true});
     }})));
    };
   });
   await go('batch');await p.waitForFunction(()=>window.batchCalls===1&&document.querySelector('.delay[data-value="Tokyo 0"]')?.textContent==='19 ms');
   assert.match(await p.innerText('[data-action=batch]'),/停止测速/);
   await go('batch');await p.waitForFunction(()=>window.cancelled===1);
   assert.equal(await p.evaluate(()=>window.batchCalls),1);
   // The selected card is pinned above the subscription's original order.
   assert.equal(await p.locator('.delay[data-value="'+names[0]+'"]').innerText(),'19 ms');
   assert.equal(await p.locator('.delay[data-value="'+names[1]+'"]').innerText(),'测试失败');
   assert.equal(await p.locator('.delay').filter({hasText:/测速中|999 ms/}).count(),0);
   await p.evaluate(()=>window.restoreFetch());
   console.log('PASS cancel queued probes, preserve completed and previous samples, ignore late replies');
   await p.evaluate(()=>{
    const original=window.fetch;window.aborted=0;window.probes=0;
    window.fetch=(url,opts)=>{
     if(String(url).includes('/delay?')){
      if(++window.probes===1)return new Promise(resolve=>opts.signal.addEventListener('abort',()=>{
       window.aborted++;resolve(Response.json({delay:999}));
      },{once:true}));
      return Promise.resolve(Response.json({delay:17}));
     }
     if(!String(url).endsWith('/api/ui/delays'))return original(url,opts);
     window.probes++;
     return new Promise((resolve,reject)=>opts.signal.addEventListener('abort',()=>{window.aborted++;reject(opts.signal.reason)},{once:true}));
    };
   });
   await p.locator('.delay').first().click();
   await go('batch');await p.waitForFunction(()=>window.probes===2);
   await go('settings');await go('restart');
   await p.waitForFunction(()=>window.aborted===2);await go('nodes');
   assert.equal(await p.locator('.delay').filter({hasText:/测速中|999 ms/}).count(),0);
   await p.locator('.delay').first().click();
   await p.waitForFunction(()=>document.querySelector('.delay')?.textContent==='17 ms'&&window.probes===3);
   console.log('PASS navigation during routing save, duplicate suppression and cancellation of old batch on restart');
  }
  await go('settings');
  await api('core/stop','POST');
  await go('nodes');
  const stopped=await p.locator('#list .empty').isVisible();
  console.log('Stopped core renders empty state:',stopped);
  if(!baseline){assert(stopped);assert.deepEqual(errors,[])}
 }finally{
  await browser?.close();
  if(owned)await api('core/stop','POST').catch(()=>{});
  if(child.exitCode===null){const end=once(child,'exit');child.kill();await end}
  assert.equal(path.dirname(cwd),path.resolve(os.tmpdir()));assert.match(path.basename(cwd),/^meow-load-[a-z0-9]+$/i);
  fs.rmSync(cwd,{recursive:true,force:true,maxRetries:3});
 }
})().catch(e=>{console.error(e);process.exitCode=1});
