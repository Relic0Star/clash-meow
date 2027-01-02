(() => {
'use strict';
const {tr,languages,known}=window.MeowLanguages;
const {invoke,get,send}=window.__MEOW__, $=id=>document.getElementById(id);
const esc=v=>String(v??'').replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
const clean=v=>String(v??'').replace(/https?:\/\/\S+/gi,tr('[链接已隐藏]')).replace(/(token|password|secret)\s*[:=]\s*\S+/gi,'$1=***');
const pageTitles=()=>({home:tr('概览'),nodes:tr('代理节点'),chain:tr('链式代理'),profiles:tr('订阅'),apps:tr('应用分流'),security:tr('安全'),connections:tr('连接'),rules:tr('规则'),logs:tr('日志'),settings:tr('设置')});
let names=pageTitles();
const paths={
 security:'M12 2 3.5 5.5v6c0 5 4 8.5 8.5 10.5 4.5-2 8.5-5.5 8.5-10.5v-6L12 2ZM9 11h6v5H9zM10 11V9a2 2 0 0 1 4 0v2',
 game:'M7 6h10c2 0 3 2 3.5 4l1.3 7c.4 2.4-2 3.4-3.5 1.8L15 15H9l-3.3 3.8C4.2 20.4 1.8 19.4 2.2 17l1.3-7C4 8 5 6 7 6ZM6 10.5h4M8 8.5v4m7-1h.1m2-2h.1',
 external:'M14 4h6v6M20 4 10 14M10 5H5a1 1 0 0 0-1 1v13a1 1 0 0 0 1 1h13a1 1 0 0 0 1-1v-5',
 globe:'M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0ZM2 12h20M12 2c-5 5-5 15 0 20 5-5 5-15 0-20Z',
 download:'M12 3v12m-5-5 5 5 5-5M4 16v4h16v-4',
 moon:'M20.8 14A9 9 0 0 1 10 3.2 9 9 0 1 0 20.8 14Z',
 sun:'M17 12a5 5 0 1 1-10 0 5 5 0 0 1 10 0ZM12 2v2m0 16v2M2 12h2m16 0h2M5 5l1.5 1.5m11 11L19 19M5 19l1.5-1.5m11-11L19 5',
 home:'M3 10 12 3 21 10V21H15V14H9V21H3Z',
 chain:'M5 3a2.5 2.5 0 1 0 0 5 2.5 2.5 0 1 0 0-5ZM19 16a2.5 2.5 0 1 0 0 5 2.5 2.5 0 1 0 0-5ZM8 5.5h8.5a3.25 3.25 0 0 1 0 6.5h-9a3.25 3.25 0 0 0 0 6.5H16',
 nodes:'M3 6h18v5H3zM3 15h18v5H3zM7 8.5h1M7 17.5h1',
 apps:'M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM17 14v6M14 17h6',
 profiles:'M4 5a15 15 0 0 1 15 15M4 11a9 9 0 0 1 9 9M6 18a1 1 0 1 0 0 .1',
 connections:'M9 15l6-6M6 12l-2 2a4.2 4.2 0 0 0 6 6l4-4M18 12l2-2a4.2 4.2 0 0 0-6-6l-4 4',
 rules:'M4 5h16M4 12h16M4 19h16M8 3v4M16 10v4M10 17v4',
 logs:'M5 3h10l4 4v14H5zM9 10h6M9 14h6M9 18h3',
 settings:'M10 2h4l.6 2.5 1.9.8L18.7 4l2.8 3-1.4 2.1.7 1.7L23 11v3l-2.5.6-.8 1.9 1.3 2.1-2.8 2.7-2.1-1.3-1.7.6L14 23h-4l-.5-2.5-1.8-.7-2.1 1.3-2.8-2.8 1.4-2.1-.7-1.8L1 14v-3l2.5-.6.7-1.9L3 6.4l2.8-2.7 2.1 1.4 1.6-.7L10 2ZM15.6 12.3a3.6 3.6 0 1 1-7.2 0 3.6 3.6 0 1 1 7.2 0',
 power:'M12 3v9M7 6a8 8 0 1 0 10 0',tun:'M12 2 3 6v5q0 7 9 11 9-4 9-11V6Z M8 12l3 3 5-6',
 speed:'M3 18a10 10 0 1 1 18 0H3ZM12 14l5-6',more:'M9 6l6 6-6 6',refresh:'M20 10a8 8 0 1 0-1 7M20 4v6h-6',add:'M12 4v16M4 12h16'
};
const icon=k=>`<svg class="ico" aria-hidden="true" viewBox="0 0 24 24"><path d="${paths[k]}"/></svg>`;
const art=`<svg class="art" viewBox="0 0 540 230" preserveAspectRatio="xMaxYMax slice" aria-hidden="true">
<circle cx="438" cy="72" r="37" fill="#ffdbac"/>
<g class="moonlight" fill="#ffe7b6"><path d="M450 39a35 35 0 1 0 21 53 31 31 0 0 1-21-53Z"/>
<path d="M357 38l2 6 6 2-6 2-2 6-2-6-6-2 6-2zM495 21l1.5 4.5 4.5 1.5-4.5 1.5-1.5 4.5-1.5-4.5-4.5-1.5 4.5-1.5z"/>
<circle cx="313" cy="30" r="1.6"/><circle cx="385" cy="68" r="1.5"/><circle cx="405" cy="20" r="1.8"/><circle cx="270" cy="73" r="1.4"/></g>
<path fill="#fff" opacity=".5" d="M348 84q12-9 25-8 16-20 37-3 21-4 34 11z"/>
<path fill="#a5d9d2" d="M113 215 300 108l35 13 45-25 40 18 93-60 32 13v166H92Z"/>
<path fill="#70bab3" d="M130 230 319 144 366 158 446 110 476 118 540 86v144Z"/>
<path fill="#419990" d="M222 230Q320 190 380 187T540 117v113Z"/>
<path stroke="#39736f" stroke-width="2" fill="none" stroke-linecap="round" d="M301 63q6-2 11 3 2-7 9-8m16-19q7 0 10 6 6-6 12-4"/>
<g fill="#17494a"><path d="M292 230q59-13 100-37 35-17 73-14t75-15v66"/>
<path d="M405 185q-3-21 5-37-9-6-8-17l1-16 12 8 11-1 10-10 2 21q1 6-4 13 21 18 15 37Z"/>
<path d="M440 178q17 15 30-2c10-13 23-6 18 3" fill="none" stroke="#17494a" stroke-linecap="round" stroke-width="8"/>
<path d="M493 188l14-36-8 3 13-28-7 4 13-34 13 35-7-4 13 29-9-5 13 35"/></g></svg>`;
const btn=(a,label,val='',cls='')=>`<button data-action="${a}" data-value="${esc(val)}" class="${cls}">${label}</button>`;
const empty=t=>`<div class="card empty">${esc(t)}</div>`;
let page='home',info={},sys={},tun={},runtime={},model={},groups=[],groupName='',profiles={},rules=[],connections=[],logs=[],cfg={},query='',busy=false,polling=false,timer,batch=null;
const delays=new Map(), group=()=>groups.find(g=>g.name===groupName)||groups[0];
const notice=(t,source='')=>{clearTimeout(timer);$('toast').dataset.source=source;$('toast').textContent=clean(t);$('toast').hidden=false;$('toast').classList.remove('leaving');
 timer=setTimeout(()=>{$('toast').classList.add('leaving');timer=setTimeout(()=>$('toast').hidden=true,165)},4250)};
const searching=s=>String(s).toLowerCase().includes(query.trim().toLowerCase());
function paintNight(){
 const night=document.documentElement.classList.contains('night'),shortcut=$('nightShortcut');
 shortcut.innerHTML=icon(night?'sun':'moon');
 shortcut.title=tr(night?'切换到浅色模式':'切换到夜间模式');
 shortcut.setAttribute('aria-label',tr('夜间模式'));
 shortcut.setAttribute('aria-pressed',String(night));
 document.querySelector('[data-action=nightMode]')?.setAttribute('aria-checked',String(night));
}
function translateShell(){
 names=pageTitles();
 $('nav').innerHTML=Object.keys(names).slice(0,-1).map(k=>btn(k,icon(k)+names[k])).join('');
 $('settings').innerHTML=icon('settings')+names.settings;
 paintNight();
 for(const b of document.querySelectorAll('aside button[data-action]'))if(names[b.dataset.action])b.title=names[b.dataset.action];
 $('languageShortcut').innerHTML=icon('globe');
 $('languageShortcut').title=tr('界面语言')+' · Language';
 $('languageShortcut').setAttribute('aria-label',$('languageShortcut').title);
 document.querySelector('#modal [data-action=cancel]').textContent=tr('取消');
 $('heading').textContent=names[page];
 $('core').textContent=tr('正在连接');
}
translateShell();

function chooseLanguage(){
 const options=Object.entries(languages).map(([code,label])=>
  `<label lang="${code}"><input type="radio" name="language" value="${code}" ${document.documentElement.lang===code?'checked':''}><span>${label}</span><b aria-hidden="true">✓</b></label>`
 ).join('');
 dialog(tr('选择语言'),`<div class="languages">${options}</div>`,tr('确定'),async data=>{
  const next=data.get('language');
  if(!Object.hasOwn(languages,next)||next===document.documentElement.lang)return;
  try{await send('/api/language','PUT',next)}catch{return notice(tr('无法保存语言设置'))}
  document.documentElement.lang=next;
  appModes=modeTitles();
  translateShell();status();render();paintChange();
  notice(tr('语言已切换'));
 });
}

const currentVersion=document.querySelector('meta[name="clash-meow-version"]').content;
/* GitHub Octicons, mark-github-16.svg
MIT License

Copyright (c) 2026 GitHub Inc.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

*/
const githubMark='<svg aria-hidden="true" width="21" height="21" viewBox="0 0 16 16" fill="currentColor"><path d="M6.766 11.328c-2.063-.25-3.516-1.734-3.516-3.656 0-.781.281-1.625.75-2.188-.203-.515-.172-1.609.063-2.062.625-.078 1.468.25 1.968.703.594-.187 1.219-.281 1.985-.281.765 0 1.39.094 1.953.265.484-.437 1.344-.765 1.969-.687.218.422.25 1.515.046 2.047.5.593.766 1.39.766 2.203 0 1.922-1.453 3.375-3.547 3.64.531.344.89 1.094.89 1.954v1.625c0 .468.391.734.86.547C13.781 14.359 16 11.53 16 8.03 16 3.61 12.406 0 7.984 0 3.563 0 0 3.61 0 8.031a7.88 7.88 0 0 0 5.172 7.422c.422.156.828-.125.828-.547v-1.25c-.219.094-.5.156-.75.156-1.031 0-1.64-.562-2.078-1.609-.172-.422-.36-.672-.719-.719-.187-.015-.25-.093-.25-.187 0-.188.313-.328.625-.328.453 0 .844.281 1.25.86.313.452.64.655 1.031.655s.641-.14 1-.5c.266-.265.47-.5.657-.656"/></svg>';
const updates={checking:false,latest:'',error:'',checked:0,snoozed:false,timer:0,downloadable:false,phase:'idle',progress:0,poll:0};
const updating=()=>['downloading','verifying','ready','installing'].includes(updates.phase);
function updatePanel(){
 return `<div class="table preferences"><div class="line">
  <div class="tools"><span class="tile">${icon('download')}</span><div><div class="versionTitle"><strong>Clash Meow</strong> <span class="pill">v${esc(currentVersion)}</span></div>
  <small id="checkStatus" role="status"></small><progress id="updateProgress" max="100" hidden></progress></div></div>
  <div class="tools"><button id="manualRelease" data-action="manualRelease" hidden>GitHub ↗</button>
  <button data-action="release" class="primary" hidden></button>
  <button data-action="checkVersion">${icon('refresh')}${tr('检查更新')}</button></div></div>
  <div class="line"><div class="tools"><span class="tile">${icon('globe')}</span>${tr('界面语言')}</div>
  ${btn('language',languages[document.documentElement.lang]+icon('more'))}</div>
  <div class="line"><div class="tools"><span class="tile">${icon('moon')}</span>${tr('夜间模式')}</div>
  <button role="switch" class="switch" data-action="nightMode" aria-label="${tr('夜间模式')}" aria-checked="${document.documentElement.classList.contains('night')}"></button></div>
  <div class="line"><div class="tools"><span class="tile">${icon('power')}</span><div>${tr('开机自启动')}<small>${tr(cfg.autostart==null?'无法读取开机自启动设置':'登录 Windows 后自动启动到系统托盘')}</small></div></div>
  <button role="switch" class="switch" data-action="autostart" aria-label="${tr('开机自启动')}" aria-checked="${!!cfg.autostart}" ${cfg.autostart==null?'disabled':''}></button></div>
  <div class="line repoRow"><div class="tools"><span class="tile">${icon('external')}</span><div><strong>GitHub</strong><small>Relic0Star/clash-meow</small></div></div>
  ${btn('repository',githubMark+tr('前往github仓库'))}</div></div>`;
}
function paintUpdates(){
 const available=!!updates.latest,phase=updates.phase;
 const downloading=phase==='downloading',waiting=downloading||phase==='verifying'||phase==='installing';
 const label=phase==='ready'?tr('重启并更新'):phase==='failed'?tr('重新下载'):waiting?tr('更新中…'):updates.downloadable?tr('下载更新'):tr('前往下载');
 const headline=downloading?tr('正在下载更新 · {0}%',updates.progress):phase==='verifying'?tr('正在校验更新包…'):phase==='ready'?tr('版本 {0} 已就绪','v'+updates.latest):phase==='installing'?tr('正在重启…'):tr('发现新版本 {0}','v'+updates.latest);
 $('settings').classList.toggle('hasUpdate',available);
 const banner=$('updateBanner');
 const show=available&&!updates.snoozed&&page!=='settings';
 banner.hidden=!show;
 if(show){
  banner.innerHTML=`<div class="tools">${icon('download')}<strong>${esc(phase==='failed'?tr(updates.error):headline)}</strong></div><div class="tools">${btn('snooze',tr('稍后提醒'),'','flat')}${btn('release',label,'','primary')}</div>`;
  banner.querySelector('[data-action=release]').disabled=waiting||updates.checking;
 }
 const status=$('checkStatus');
 if(!status)return;
 if($('toast').dataset.source==='updates')$('toast').hidden=true;
 const check=document.querySelector('[data-action=checkVersion]');
 check.disabled=updates.checking||updating();
 check.setAttribute('aria-busy',String(updates.checking));
 const action=document.querySelector('.preferences [data-action=release]');
 const manual=$('manualRelease');
 manual.hidden=!updates.error||updates.checking||waiting||(available&&!updates.downloadable);
 manual.title=manual.ariaLabel=tr('前往下载')+' · GitHub';
 action.hidden=!available;action.textContent=label;action.disabled=waiting||updates.checking;
 const progress=$('updateProgress');progress.hidden=!downloading;progress.value=updates.progress;
 const time=updates.checked?new Date(updates.checked).toLocaleTimeString(document.documentElement.lang,{hour:'2-digit',minute:'2-digit'}):'';
 status.textContent=updates.checking?tr('正在检查更新…'):updates.error?tr(updates.error):available?headline:
  time?tr('已是最新版本')+' · '+time:tr('启动时自动检查正式版');
 status.className=updates.error?'checkError':available?'newVersion':'';
}
// A reopened WebView can receive the startup status, a manual version check
// and a new download out of order. Only the current transfer owns the poll.
let transferRevision=0;
function acceptTransfer(job,poll=true){
 if(!job||!job.version||job.phase==='idle')return;
 transferRevision++;
 clearTimeout(updates.poll);
 updates.phase=job.phase;updates.latest=job.version;updates.downloadable=true;
 updates.error=job.error||'';
 updates.progress=job.total?Math.min(100,Math.floor(100*job.received/job.total)):0;
 if(poll&&(job.phase==='downloading'||job.phase==='verifying'))updates.poll=setTimeout(readTransfer,450);
 if(job.phase==='ready'||job.phase==='failed')updates.snoozed=false;
 paintUpdates();
}
async function readTransfer(){
 const revision=transferRevision;
 try{
  const job=await get('/api/updates/status');
  if(revision===transferRevision)acceptTransfer(job);
 }catch{
  if(revision===transferRevision&&['downloading','verifying'].includes(updates.phase))updates.poll=setTimeout(readTransfer,1300);
 }
}
async function downloadUpdate(){
 if(updating()||updates.checking)return;
 const version=updates.latest;
 // Wait for the manager to acknowledge the new job before polling it.
 acceptTransfer({phase:'downloading',version},false);
 try{acceptTransfer(await send('/api/updates/download','POST',{version}))}
 catch(e){
  acceptTransfer({phase:'failed',version,error:known(e.message)?e.message:'下载失败，请检查网络后重试'});
  await readTransfer();
 }
}
function restartUpdate(){
 if(tunBusy()||changing)return notice(tr('正在应用配置，请稍后再操作'));
 const version=updates.latest;
 dialog(tr('重启并更新'),'<p>'+esc(tr('将安装 {0} 并重启。现有连接会短暂中断，订阅和设置将保留。','v'+version))+'</p>',tr('重启并更新'),async()=>{
  updates.phase='installing';paintUpdates();
  try{await send('/api/updates/install','POST',{version})}
  catch(e){updates.phase='ready';notice(known(e.message)?tr(e.message):tr('请在桌面客户端中安装更新'));paintUpdates()}
 });
}

async function checkVersion(manual=false){
 if(updates.checking||updating())return;
 const revision=transferRevision;
 clearTimeout(updates.timer);
 updates.checking=true;updates.error='';paintUpdates();
 try{
  const result=await send('/api/updates/check','POST',null);
  if(revision!==transferRevision)return;
  if(result?.current!==currentVersion||typeof result.available!=='boolean'||!result.latest)throw Error();
  updates.latest=result.available?result.latest:'';
  updates.downloadable=result.available&&result.downloadable===true;updates.phase='idle';
  updates.snoozed=false;
  updates.checked=Date.now();
  if(manual&&!updates.latest&&page!=='settings')notice(tr('已是最新版本'),'updates');
 }catch(e){
  if(revision!==transferRevision)return;
  updates.error=known(e.message)?e.message:'检查更新失败，请检查网络后重试';
  if(manual&&page!=='settings')notice(tr(updates.error),'updates');
 }finally{
  updates.checking=false;paintUpdates();
  updates.timer=setTimeout(()=>checkVersion(),updates.error?30*60*1000:6*60*60*1000);
 }
}
async function openRelease(action){
 if(action==='release'){
  if(updates.phase==='ready')return restartUpdate();
  if(updates.downloadable)return downloadUpdate();
 }
 try{await send(action==='repository'?'/api/updates/repository':'/api/updates/open','POST',null)}
 catch{notice(tr('无法打开默认浏览器，请在 GitHub 查看发布页'))}
}
function status(){
 $('core').textContent=runtime.coreHealthy?tr('Meow 内核运行中'):tr('内核未就绪');
 $('dot').className=runtime.coreHealthy?'online':'';
 $('warning').hidden=runtime.coreHealthy&&!runtime.restoreError&&!runtime.disconnected&&!runtime.compatWarning;
 if(runtime.disconnected){$('warning').textContent=tr('TUN 服务已断开，系统阻断已解除');return}
 if(runtime.restoreError){$('warning').textContent=tr('网络保护未恢复，请前往安全页检查')+' · '+clean(tr(runtime.restoreError));return}
 if(runtime.coreHealthy&&runtime.compatWarning){$('warning').textContent=tr(runtime.compatWarning);return}
 $('warning').textContent=runtime.protected?tr('内核未就绪 · 系统阻断仍开启'):clean(tr(runtime.coreFailure?.detail)||tr('内核未启动，请检查端口或在设置中重新启动。'));
}
function syncWarning(compatWarning){
 // A healthy primary core can still have an unavailable companion. Also
 // restore the persistent warning after a transient polling error.
 if(runtime.compatWarning===compatWarning&&$('warning').hidden)return;
 runtime.compatWarning=compatWarning;
 status();
}
async function readNodes(){
 model=await invoke('get_proxy_view');
 groups=model.groups.filter(g=>!g.hidden);
 if(savedApps.mode==='games'&&savedApps.exit!=='driver')for(const g of [...groups,model.global])if(g)g.members=g.members.filter(m=>m.name!=='MEOW-GAME');
 if(model.global) info.mode==='global'?groups.unshift(model.global):groups.push(model.global);
 groupName=group()?.name||'';
 model.hasNodes=groups.some(item=>item.members.some(m=>m.kind==='node'&&canLocate(m.name)));
}
function control(){
 const other=!sys.managed&&(sys.enabled||sys.pac);
 return art+`<div><div class="eyebrow"><i class="dot ${sys.managed?'online':''}"></i>${tr('系统代理')}</div>
 <h2>${sys.managed?tr('系统代理已开启'):other?tr('其他代理正在运行'):tr('系统代理已关闭')}</h2>
 <p>${other?tr('接管前会请求确认'):tr('127.0.0.1 · 端口 ')+(info.mixed_port||info.port||tr('未配置'))}</p></div>
 ${btn('proxy',icon('power')+(sys.managed?tr('关闭代理'):other?tr('接管代理'):tr('开启代理')),'',sys.managed?'on':'')}`;
}
let last,history=[],connectionCount=0,logRevision,connectionRevision;
let viewRevision=0;
let listMarkup='';
const delayButtons=new Map();
function indexDelayButtons(){
 delayButtons.clear();
 if(page==='nodes'||page==='home'){
  for(const button of document.querySelectorAll('#list [data-action=delay]')){
   const name=button.dataset.value;
   if(!delayButtons.has(name))delayButtons.set(name,[]);
   delayButtons.get(name).push(button);
  }
 }
}
function traffic(data){
 const now=performance.now(),d=data.downloadTotal||0,u=data.uploadTotal||0;
 const elapsed=last?now-last.time:0;
 // Preserve the previous counters if two refreshes share a clock tick.
 if(!last||elapsed>0){
  const rate=(x,y)=>elapsed?Math.max(0,(x-y)*1000/elapsed):0;
  history.push([rate(d,last?.d),rate(u,last?.u)]);
  if(history.length>45)history.shift();
  last={time:now,d,u};
 }
 connectionCount=data.connectionCount??data.connections?.length??0;
 if(page==='connections'){
  if(data.connections)connections=data.connections;
  connectionRevision=data.revision;
 }
}
function stats(){
 const root=$('stats');
 if(!root.firstChild){
  const metrics=[tr('下载'),tr('上传')].map((t,i)=>
   '<div class="metric"><small><b class="'+(i?'up':'down')+'">'+(i?'↑':'↓')+'</b>'+t+'</small>0.0 <span>KB/s</span></div>').join('');
  const lines=['#129b86','#e9a056'].map(color=>'<polyline fill="none" stroke="'+color+'" stroke-width="2" vector-effect="non-scaling-stroke"/>').join('');
  root.innerHTML='<div class="row"><h3>'+tr('实时流量')+'</h3>'+btn('connections','','','num')+'</div><div class="split">'+metrics+'</div><svg class="chart" viewBox="0 0 440 67" preserveAspectRatio="none"><path d="M0 10H440M0 36H440M0 61H440" stroke="#e2ecea" stroke-dasharray="4 4"/>'+lines+'</svg>';
 }
 const num=root.querySelector('.num'),caption=connectionCount+tr(' 个连接');
 if(num.textContent!==caption)num.textContent=caption;
 const values=history.at(-1)||[0,0];
 let peak=1024,flat=true;
 for(const [down,up] of history){
  if(down||up)flat=false;
  peak=Math.max(peak,down,up);
 }
 const lines=root.querySelectorAll('polyline');
 root.querySelectorAll('.metric').forEach((metric,i)=>{
  const v=values[i]/1024,number=(v>=1024?v/1024:v).toFixed(1)+' ',unit=v>=1024?'MB/s':'KB/s';
  const text=metric.firstElementChild.nextSibling;
  if(text.data!==number)text.data=number;
  if(metric.lastElementChild.textContent!==unit)metric.lastElementChild.textContent=unit;
  let points=flat?'0,61 440,61':'0,61';
  if(!flat)for(let j=0;j<history.length;j++)points+=' '+(45-history.length+j)*10+','+(61-history[j][i]/peak*55).toFixed(2);
  if(lines[i].getAttribute('points')!==points)lines[i].setAttribute('points',points);
 });
}
const infoNode=n=>/流量|到期|过期|重置|官网|剩余|有效期|套餐/.test(n);
const builtin=new Set(['DIRECT','REJECT','REJECT-DROP','PASS','COMPATIBLE','GLOBAL','DNS','MATCH']);
const canLocate=n=>!!n&&!builtin.has(n)&&!infoNode(n);
const hint=n=>Object.hasOwn(info.regions||{},n)?info.regions[n]:null;
function locationOf(n,eligible=true){
 return eligible&&canLocate(n)?window.MeowRegions.describe(n,hint(n)):{name:n,label:'',badge:''};
}
function nodeMatches(entry,needle,eligible=true){
 const n=entry.name;
 return eligible&&canLocate(n)?window.MeowRegions.matches(n,hint(n),needle,entry):n.toLowerCase().includes(needle);
}
function nodeCaption(n,eligible=true){
 const place=locationOf(n,eligible);
 return place.badge+esc(place.name);
}
function flagTile(place){
 return '<span class="flag">'+(place.badge||icon('nodes'))+'</span>';
}
const routeCaption=hops=>hops.map(n=>nodeCaption(n)).join(' → ');

function members(){
 const g=group(),list=g?.members||[];
 if(page!=='home'){
  const needle=query.trim().toLowerCase();
  return needle?list.filter(m=>nodeMatches(m,needle,m.kind==='node')):list;
 }
 // Find the selected member without sorting the entire subscription.
 const quick=[];
 for(const m of list){
  if(m.name==='REJECT'||m.name==='REJECT-DROP'||infoNode(m.name))continue;
  if(m.name===g.now)quick.unshift(m);
  else if(quick.length<6)quick.push(m);
  if(quick.length>=6&&quick[0].name===g.now)break;
 }
 return quick.slice(0,6);
}
const FAILED_DELAY=-2;
const delayClass=ms=>'delay '+(ms===0||ms===FAILED_DELAY?'bad':ms>300?'slow':'');
const delayLabel=ms=>ms===-1?tr('测速中'):ms===FAILED_DELAY?tr('测试失败'):ms===0?tr('超时'):ms+' ms';
function showDelay(name,ms){
 if(ms===undefined){
  delays.delete(name);
  ms=model.records?.[name]?.history?.at(-1)?.delay;
 }else delays.set(name,ms);
 for(const button of delayButtons.get(name)||[]){
  button.className=delayClass(ms);
  if(ms==null)button.innerHTML=icon('speed')+tr('测速');
  else button.textContent=delayLabel(ms);
 }
}
function selectionCaption(){
 const name=group()?.now;
 return tr('当前选择 · ')+nodeCaption(name||tr('无'),!!model.records?.[name]);
}
function paintSelection(g){
 // Keep the clicked card, focus, scroll position and live delay buttons intact.
 if(page==='home')return renderList();
 const filter=document.querySelector('.filter');
 filter.querySelector('.muted').innerHTML=selectionCaption();
 const auto=filter.querySelector('[data-action=auto]');
 if(!g.fixed)auto?.remove();
 else if(!auto)filter.insertAdjacentHTML('beforeend',btn('auto',tr('恢复自动选择')));
 let found=false;
 for(const pick of $('list').querySelectorAll('.pick')){
  const selected=pick.dataset.value===g.now;
  pick.parentElement.classList.toggle('selected',selected);
  found||=selected;
 }
 listMarkup='';
 // An automatic group can move to a member beyond the visible page.
 if(!found)renderList();
}
function nodeWindow(list,g){
 // Keep the active node visible even when it falls outside the first page.
 // Search and batch tests use members() and always cover the complete result.
 const visible=list.slice(0,limit);
 if(list.length>limit&&!visible.some(m=>m.name===g.now)){
  const current=list.find(m=>m.name===g.now);
  if(current){visible.pop();visible.unshift(current)}
 }
 return visible;
}
function nodeCards(visible,g){
 return visible.map(m=>{
  const n=m.name,r=model.records[n],selected=g.now===n,ms=delays.has(n)?delays.get(n):r?.history?.at(-1)?.delay;
  const place=locationOf(n,m.kind==='node');
  const label=ms==null?icon('speed')+tr('测速'):delayLabel(ms);
  return `<div class="node ${selected?'selected':''}"><button class="pick" data-action="pick" data-value="${esc(n)}" title="${esc(n)}">${flagTile(place)}<div><strong>${esc(place.name)}</strong><small class="ellipsis"><span class="picked">${tr('✓ 已选 · ')}</span>${place.label?esc(place.label)+' · ':''}${esc(r?.type||tr('策略组'))}</small></div></button>${canLocate(n)&&m.kind!=='unresolved'?btn('delay',label,n,delayClass(ms)):''}</div>`;
 }).join('');
}
function nodes(){
 const g=group(),list=members();
 if(!g||!model.hasNodes)return `<div class="card empty">${tr('暂无可用节点，请先导入并启用订阅或本地配置。')}<br>`+btn('profiles',tr('管理订阅'),'','flat')+'</div>';
 if(!list.length)return empty(tr('没有匹配的节点'));
 return '<div class="grid">'+nodeCards(nodeWindow(list,g),g)+'</div>'+(list.length>limit?btn('more',tr('加载更多 · 共 {0} 条',list.length),'','flat'):'');
}
function appendNodes(){
 const grid=$('list').querySelector('.grid'),g=group(),list=members();
 if(!grid||!g||!list.length)return renderList();
 const visible=nodeWindow(list,g);
 // Only the pinned selection can move when extending an unchanged result.
 // Drop that extra card once its natural position is on the visible page.
 const first=()=>grid.firstElementChild?.querySelector('.pick').dataset.value;
 if(first()!==visible[0].name)grid.firstElementChild.remove();
 if(first()!==visible[0].name)return renderList();
 grid.insertAdjacentHTML('beforeend',nodeCards(visible.slice(grid.childElementCount),g));
 if(list.length<=limit)$('list').querySelector('[data-action=more]')?.remove();
 listMarkup='';indexDelayButtons();
}

const reducedMotion=matchMedia('(prefers-reduced-motion: reduce)');
let paintedPage='',tunRequest=false,tunTimer=0,tunRevision=0;
const tunBusy=()=>typeof tun.pending==='boolean';
function enter(el,frames,ms=220,delay=0){
 if(!el||reducedMotion.matches||!el.animate)return;
 el.animate(frames,{duration:ms,delay,easing:'cubic-bezier(.2,.75,.3,1)',fill:'backwards'});
}
function animateView(){
 if(paintedPage===page)return;
 paintedPage=page;
 const appear=[{opacity:0,transform:'translateY(8px)'},{opacity:1,transform:'translateY(0)'}];
 enter($('heading'),appear,185);enter($('actions'),appear,190,25);
 const blocks=[...$('view').children];
 blocks.forEach((el,i)=>enter(el,appear,245,Math.min(i,4)*28));
}
function acceleratorCard(){
 const {mode='off',active,error}=tun.accelerator||{};
 if(savedApps.mode==='games')return `<div id="acceleratorCard" class="card row"><div class="tools"><span class="tile">${icon('game')}</span><div><h3>${tr('游戏分流')}</h3><small>${esc(savedApps.exit==='driver'?tr('无网卡兼容'):savedApps.exit.adapter||'127.0.0.1:'+savedApps.exit.socks)} · ${savedApps.games.length}${tr(' 个应用')}</small></div></div>${btn('apps',tr('应用分流'))}</div>`;
 const text=error?tr(error):active?tr('正在避让 · TUN 和本软件的系统代理已暂停，本地代理端口可用'):mode==='auto'?tr('监测中 · 检测到其他虚拟网卡接管公网路由后自动暂停代理'):tr('与游戏加速器同时使用时，可让 Clash 暂停接管网络');
 const options=[['off',tr('关闭')],['auto',tr('自动避让')],['always',tr('始终避让')]];
 return `<div id="acceleratorCard" class="card row ${active?'yielding':''}"><div class="tools"><span class="tile">${icon('game')}</span><div><h3><label for="acceleratorMode">${tr('加速器优先')}</label></h3><small id="acceleratorHint" role="status" class="${error?'danger':''}">${esc(text)}</small></div></div>
 <div class="tools">${mode==='off'?btn('gameSetup',tr('游戏分流')):''}<select id="acceleratorMode" aria-describedby="acceleratorHint" ${tunBusy()||changing?'disabled':''}>${options.map(([key,label])=>`<option value="${key}" ${mode===key?'selected':''}>${label}</option>`).join('')}</select></div></div>`;
}
function changeAccelerator(input){
 const mode=input.value,previous=tun.accelerator?.mode||'off';
 input.value=previous;
 if(changing||busy||tunBusy()||mode===previous)return;
 const apply=()=>startChange('accelerator',()=>send('/api/core/accelerator','PUT',{mode}));
 if(mode==='off')return apply();
 const hint=mode==='auto'?tr('其他虚拟网卡接管公网路由时自动避让，冲突消失后恢复。未检测到加速器时请选「始终避让」。'):tr('立即避让，直到手动关闭。重新启动后依然有效。');
 confirmAction(tr('加速器优先'),hint+' '+tr('避让会暂停所有应用的 TUN 和 Clash 系统代理，部分连接可能中断或改为直连。手动指定本地代理端口的应用仍可走 Clash。'),apply);
}
function tunLabel(){
 if(runtime.protected)return tr('网络保护');
 if(tun.accelerator?.active&&!tun.enable)return tun.saved?tr('已暂停 · 避让结束后恢复'):tr('已暂停 · 加速器优先');
 if(tunBusy())return tun.pending?tr('正在启动虚拟网卡…'):tr('正在关闭虚拟网卡…');
 if(tun.enable)return tr('已启用 · 下次启动自动恢复');
 if(tun.saved)return tr('恢复失败，请重试或取消自动恢复');
 return tun.admin||tun.service?tr('开启后下次启动自动恢复'):tr('点击齿轮安装或修复服务');
}
function paintTun(){
 const el=$('tunSwitch');
 if(!el)return;
 const pending=tunBusy();
 el.setAttribute('aria-busy',String(pending));
 el.setAttribute('aria-checked',String(!!tun.enable));
 el.dataset.target=String(pending?tun.pending:tun.enable);
 el.disabled=pending||!!tun.accelerator?.active||runtime.protected;
 $('tunGear').disabled=pending||!!changing;
 const pick=$('acceleratorMode');
 if(pick)pick.disabled=pending||!!changing;
 const proxy=$('proxy')?.querySelector('[data-action=proxy]');
 if(proxy)proxy.disabled=!!tun.accelerator?.active&&!sys.managed;
 $('tunLabel').textContent=tunLabel();
 $('tunForget').hidden=!tun.saved||tun.enable||pending;
 $('tunCard').classList.toggle('tuning',pending);
 $('tunCard').classList.toggle('tunOn',!!tun.enable&&!pending);
 $('tunCard').title=tun.error?clean(tr(tun.error)):'';
}
function updateTun(data){
 const wasPending=tunBusy();
 tun=data;tunRevision++;paintTun();
 clearTimeout(tunTimer);
 if(tunBusy()&&!tunRequest){
  const revision=tunRevision;
  const check=async()=>{
   if(revision!==tunRevision||tunRequest)return;
   try{
    const result=await get('/api/core/tun');
    if(revision!==tunRevision||tunRequest)return;
    updateTun(result);
   }catch{if(revision===tunRevision)tunTimer=setTimeout(check,1100)}
  };
  tunTimer=setTimeout(check,120);
 }
 if(!tunBusy()&&tun.error&&(wasPending||tun.saved))notice(tr(tun.error));
}
async function switchTun(enable){
 if(tunBusy()||tunRequest)return;
 cancelProbes();
 const previous=tun;
 tunRequest=true;tunRevision++;
 tun={...tun,pending:enable,error:null};paintTun();
 try{
  const data=await send('/api/core/tun','PUT',{enable,background:true});
  tunRequest=false;updateTun(data);
  if(tunBusy())return;
  if(data.enable!==enable)throw Error(tr('TUN 状态与设置不一致'));
  if(!enable&&!previous.enable)notice(tr('已取消启动时恢复 TUN'));
 }catch(e){
  tunRequest=false;
  try{updateTun(await get('/api/core/tun'))}catch{updateTun(previous)}
  notice(tr(e.message));
 }
}

let chain={enabled:false,hops:[],candidates:[]},draftHops=null,chainQuery='',chainDelay=null;
const chainDirty=()=>draftHops!==null&&JSON.stringify(draftHops)!==JSON.stringify(chain.hops);
function chainSummary(){
 const route=[tr('本机'),...info.chain,tr('目标')].join(' → ');
 return `<div class="card chainSummary row"><div class="tools"><span class="tile">${icon('chain')}</span><div class="ellipsis"><h3>${tr('链式代理')} · ${tr('{0} 跳',info.chain.length)}</h3><small class="ellipsis" title="${esc(route)}">${tr('本机')} → ${routeCaption(info.chain)} → ${tr('目标')}</small></div></div>${btn('chain',tr('管理链路')+icon('more'),'','flat')}</div>`;
}
let previewController=null;
function resetPreview(){
 if(previewController){previewController.abort();previewController=null}
}
async function previewDraft(){
 const button=$('previewPair'),out=$('previewResult');
 if(!button||!out||previewController||changing||draftHops?.length!==2||runtime.protected)return;
 const controller=previewController=new AbortController();
 const current=()=>previewController===controller&&out===$('previewResult');
 button.disabled=true;out.textContent=tr('正在测速');
 const ms=value=>Number.isFinite(value)&&value>0?value+' ms':tr('测试失败');
 try{
  const data=await send('/api/proxy-chain/preview','POST',{hops:[...draftHops]},controller.signal);
  if(!current())return;
  out.textContent=tr('出口单跳 {0} · 加密双跳 {1}',ms(data.single),ms(data.chain));
  if(data.single&&(!data.chain||data.chain>data.single))out.textContent+=' · '+tr('速度优先建议单跳');
 }catch(e){if(current())out.textContent=tr(e.message)}
 finally{if(previewController===controller){previewController=null;button.disabled=false}}
}
const move=(action,i,label,sign,disabled=false)=>`<button class="chainMove" data-action="${action}" data-value="${i}" title="${label}" aria-label="${label}" ${disabled?'disabled':''}>${sign}</button>`;
function chainView(){
 const dirty=chainDirty(),selected=new Map(chain.candidates.map(p=>[p.name,p.kind]));
 const valid=draftHops.length>=2&&draftHops.every(n=>selected.has(n));
 const pair=valid&&draftHops.length===2&&draftHops.every(n=>chain.encrypted?.includes(n));
 const current=chain.enabled?(runtime.coreHealthy?tr('链路已加载'):tr('内核未就绪')):tr('未启用');
 const hops=draftHops.map((n,i)=>{
  const kind=selected.get(n),role=i===0?tr('入口'):i===draftHops.length-1?tr('出口'):tr('中继');
  return `<li><span class="hopNum">${i+1}</span><div class="hopName"><strong class="ellipsis" title="${esc(n)}">${nodeCaption(n)}</strong><small class="${kind?'':'danger'}">${role} · ${kind?esc(kind.toUpperCase()):tr('节点已失效')}</small></div><div class="hopActions">${move('hopUp',i,tr('上移'),'↑',i===0)}${move('hopDown',i,tr('下移'),'↓',i===draftHops.length-1)}${move('hopRemove',i,tr('移除节点'),'×')}</div></li>`;
 }).join('');
 const probe=chainDelay===-1?tr('测速中'):chainDelay===0?tr('链路测试失败'):chainDelay?chainDelay+' ms':tr('测试链路');
 return `<div class="chainIntro card"><div class="row"><div class="tools"><span class="tile">${icon('chain')}</span><div><h2>${tr('链式代理')}</h2><small>${tr('选择至少两个节点，按从本机到目标的顺序连接。')}</small></div></div><span class="pill ${!chain.enabled||!runtime.coreHealthy?'inactive':''}">${current}</span></div>
 <p>${tr('开启后，链路接管 Meow 的 TCP 流量，暂停原代理模式和订阅规则。应用分流仍优先，需代理的 UDP 会被拦截。')}</p>
 ${!sys.managed&&!tun.enable?`<small class="chainWarning">${tr('当前未开启系统代理或 TUN。只有手动接入 Meow 的流量会经过链路。')}</small>`:''}
 ${savedApps.mode!=='off'?`<small class="chainWarning">${tr('应用分流 · ')}${appModes[savedApps.mode][0]} · ${savedApps.mode==='games'?(savedApps.exit==='driver'?tr('游戏和加速器进程不经过链路。'):tr('游戏走加速器，其他应用沿用 Clash 策略')):tr('设为直连的应用不会经过链路。')}</small>`:''}
 ${chain.enabled?`<div class="chainLive"><span class="ellipsis" title="${esc(chain.hops.join(' → '))}">${tr('已应用')} · ${routeCaption(chain.hops)}</span><button class="flat" data-action="probeChain" ${!runtime.coreHealthy||chainDelay===-1?'disabled':''}>${icon('speed')}${probe}</button></div>`:''}</div>
 <div class="chainLayout"><section class="card chainRoute"><div class="row"><h3>${tr('连接顺序')}</h3><span class="muted">${tr('{0} 跳',draftHops.length)}</span></div>
 <ol class="hopList"><li class="hopEnd"><span class="hopNum">${icon('home')}</span>${tr('本机')}</li>
 ${hops||`<li class="hopBlank">${tr('从可用节点中添加入口和出口')}</li>`}
 <li class="hopEnd"><span class="hopNum">${icon('globe')}</span>${tr('目标')}</li></ol>
 ${pair?'<div class="pairCheck"><button id="previewPair" data-action="previewPair">'+icon('speed')+tr('试测加密双跳')+'</button><small role="status" id="previewResult">'+tr('分别测试出口单跳和完整双跳，当前连接不变。')+'</small></div>':''}
 <div class="chainSave"><small>${dirty?tr('尚未应用 · 保存后会切换链路'):tr('增加跳数通常会提高延迟。')}</small>
 <div class="tools">${dirty?btn('resetChain',tr('撤销'),'','flat'):''}<button data-action="applyChain" class="primary" ${!valid||(chain.enabled&&!dirty)?'disabled':''}>${chain.enabled?tr('保存并应用'):tr('启用链路')}</button></div></div></section>
 <section class="card chainPicker"><div class="row"><h3>${tr('可用节点')}</h3><span id="chainCount" class="muted"></span></div><input id="chainSearch" type="search" placeholder="${tr('搜索节点')}" value="${esc(chainQuery)}"><div id="chainChoices"></div>
 <small>${tr('仅显示可串联的静态节点。切换订阅前请关闭链式代理。')}</small></section></div>`;
}
let chainLimit=100;
function paintChainChoices(){
 const used=new Set(draftHops),needle=chainQuery.trim().toLowerCase();
 const available=chain.candidates.filter(p=>!used.has(p.name)&&!infoNode(p.name)&&(!needle||nodeMatches(p,needle)||p.kind.includes(needle)));
 $('chainCount').textContent=available.length;
 $('chainChoices').innerHTML=available.slice(0,chainLimit).map(p=>{
  const place=locationOf(p.name);
  return btn('hopAdd',`${flagTile(place)}<span class="hopName"><strong class="ellipsis" title="${esc(p.name)}">${esc(place.name)}</strong><small>${place.label?esc(place.label)+' · ':''}${esc(p.kind.toUpperCase())}</small></span>${icon('add')}`,p.name,'chainChoice')
 }).join('')+(available.length>chainLimit?btn('moreHops',tr('加载更多 · 共 {0} 条',available.length),'','flat'):'')||`<div class="empty">${tr('没有匹配的节点')}</div>`;
}
async function saveChain(enabled){
 const next={enabled,hops:enabled?draftHops:chain.hops};
 chain=await send('/api/proxy-chain','PUT',next);draftHops=page==='chain'?[...chain.hops]:null;chainDelay=null;
 resetTests();groupName='';info.chain=enabled?chain.hops:null;
 if(!runtime.coreHealthy&&enabled)await send('/api/core/start');
 notice(enabled?tr('链路已加载'):tr('已恢复原代理模式'));
}
async function probeChain(){
 if(page!=='chain'||chainDelay===-1||!chain.enabled)return;
 const revision=viewRevision,button=document.querySelector('[data-action=probeChain]');
 chainDelay=-1;button.disabled=true;button.textContent=tr('测速中');
 let ms=0;
 try{
  const result=await invoke('plugin:mihomo|delay_proxy_by_name',{proxyName:chain.target,testUrl:'https://www.gstatic.com/generate_204',timeout:12000});
  ms=Number(result.delay)||0;
 }catch{}
 if(revision!==viewRevision||page!=='chain')return;
 chainDelay=ms;
 const current=document.querySelector('[data-action=probeChain]');
 if(current){current.disabled=false;current.innerHTML=icon('speed')+(ms?ms+' ms':tr('链路测试失败'))}
}
async function chainAction(a,v){
 if(a==='moreHops'){chainLimit+=100;return paintChainChoices()}
 if(a==='applyChain'){
  if(previewController)return notice(tr('正在测速'));
  return startChange('chain',()=>saveChain(true));
 }
 if(a==='stopChain')return confirmAction(tr('关闭链式代理'),tr('将恢复原代理模式和订阅规则，并保留上次使用的链路。'),()=>startChange('chain',()=>saveChain(false)));

 const i=Number(v),scroll=$('chainChoices').scrollTop;
 if(a==='resetChain')draftHops=[...chain.hops];
 else if(a==='hopAdd'){if(!draftHops.includes(v))draftHops.push(v)}
 else if(a==='hopRemove')draftHops.splice(i,1);
 else if(a==='hopUp'||a==='hopDown'){
  const j=i+(a==='hopUp'?-1:1);
  if(j>=0&&j<draftHops.length)[draftHops[i],draftHops[j]]=[draftHops[j],draftHops[i]];
 }else return;
 render();$('chainChoices').scrollTop=scroll;
 const row=document.querySelectorAll('.hopList li:not(.hopEnd)')[a==='hopAdd'?draftHops.length-1:a==='hopUp'?i-1:a==='hopDown'?i+1:i];
 enter(row,[{opacity:.5,transform:'translateY(4px)'},{opacity:1,transform:'translateY(0)'}],170);
}

function home(){
 return `<div class="hero"><div class="card scene" id="proxy">${control()}</div><div class="card stats" id="stats"></div></div>
 <div class="controls"><div class="card row"><div class="tools"><span class="tile">${icon('rules')}</span><h3>${tr('代理模式')}</h3></div>${info.chain?btn('chain',tr('链式代理')+icon('more'),'','flat'):`<div class="seg">${['rule','global','direct'].map((m,i)=>btn('mode',[tr('规则'),tr('全局'),tr('直连')][i],m,m===info.mode?'active':'')).join('')}</div>`}</div>
 <div class="card row" id="tunCard"><div class="tools"><span class="tile">${icon('tun')}</span><div><h3>${tr('TUN 模式')}</h3><small id="tunLabel" role="status">${tunLabel()}</small><button hidden id="tunForget" class="flat" data-action="forgetTun">${tr('取消自动恢复')}</button></div></div>
 <div class="tunActions"><button type="button" id="tunGear" data-action="tunService" aria-haspopup="dialog" aria-label="${tr('TUN 服务')}" title="${tr('TUN 服务')}">${icon('settings')}</button><button id="tunSwitch" class="switch" role="switch" aria-label="${tr('TUN 模式')}" aria-checked="${!!tun.enable}" data-action="tun"></button></div></div>${acceleratorCard()}</div>
 ${info.chain?chainSummary():`<div class="row section"><div class="tools"><h2>${tr('快捷节点')}</h2><span class="pill ellipsis">${esc(group()?.name||tr('暂无策略组'))}</span></div><div class="tools">${btn('batch',icon('speed')+tr('测速'))}${btn('nodes',tr('全部节点')+icon('more'),'','flat')}</div></div><div id="list">${nodes()}</div>`}`;
}
// Rule snapshots are immutable. Keep only one filtered index per snapshot,
// and let it go with the snapshot on refresh or when leaving this page.
const ruleIndexes=new WeakMap();
const ruleFields=(r,i)=>[i+1,r.type,r.payload||'—',r.proxy];
function matchingRules(needle){
 if(!needle)return null;
 let index=ruleIndexes.get(rules);
 if(!index){
  index={keys:rules.map((r,i)=>ruleFields(r,i).join(' ').toLowerCase()),query:'',matches:null};
  ruleIndexes.set(rules,index);
 }
 if(index.query===needle)return index.matches;
 const previous=needle.includes(index.query)?index.matches:null,matches=[];
 const n=previous?previous.length:rules.length;
 for(let i=0;i<n;i++){
  const id=previous?previous[i]:i;
  if(index.keys[id].includes(needle))matches.push(id);
 }
 index.query=needle;index.matches=matches;return matches;
}
const ruleRow=row=>'<div class="rule">'+row.map(v=>'<span>'+esc(v)+'</span>').join('')+'</div>';
const connectionFields=c=>[c.metadata?.host||c.metadata?.destinationIP||tr('未知地址'),c.metadata?.destinationPort,c.metadata?.network,c.chains?.join(' → '),c.rule,c.metadata?.process||c.process||''];
function tableRows(start=0){
 const rows=[],needle=query.trim().toLowerCase();
 if(page==='rules'){
  const matches=matchingRules(needle),count=matches?matches.length:rules.length;
  for(let i=start;i<Math.min(limit,count);i++){
   const id=matches?matches[i]:i;
   rows.push(ruleRow(ruleFields(rules[id],id)));
  }
  return {html:rows.join(''),count};
 }
 // Connection snapshots can change on every poll. Format only visible
 // connections unless a filter needs to count matches beyond this page.
 let count=needle?0:connections.length;
 const end=needle?connections.length:Math.min(limit,count);
 for(let i=needle?0:start;i<end;i++){
  const row=connectionFields(connections[i]);
  if(needle){
   if(!row.join(' ').toLowerCase().includes(needle))continue;
   count++;
   if(count<=start||count>limit)continue;
  }
  const [host,port,net,chain,rule,process]=row;
  rows.push(`<div class="line"><div><p>${esc(host)}:${esc(port)}</p><small>${process?esc(process)+' · ':''}${esc(net)} · ${esc(rule)}</small></div><div class="ellipsis">${esc(chain)}</div></div>`);
 }
 return {html:rows.join(''),count};
}
function appendTable(){
 const list=$('list'),table=list?.querySelector('.table'),start=limit-200;
 if(!table||table.childElementCount!==start+(page==='rules'?1:0))return renderList();
 const {html,count}=tableRows(start);
 table.insertAdjacentHTML('beforeend',html);
 if(count<=limit)list.querySelector('[data-action=more]')?.remove();
 listMarkup='';
}
let custom={rules:[],targets:[]};
const ruleTypes={
 'DOMAIN':['完整域名','www.example.com'],'DOMAIN-SUFFIX':['域名后缀','example.com'],
 'DOMAIN-KEYWORD':['域名关键词','example'],'PROCESS-NAME':['进程名','chrome.exe'],
 'IP-CIDR':['IP 地址或网段','192.168.1.0/24 · 2001:db8::/32'],'DST-PORT':['目标端口','443'],'NETWORK':['网络协议','TCP']
};
function targetName(target){
 if(target==='DIRECT')return tr('直连');
 if(target==='REJECT')return tr('拦截');
 if(target==='GLOBAL')return tr('全局策略组');
 return target;
}
function customView(){
 const available=new Set(custom.targets);
 const rows=custom.rules.map(({kind,value,target,enabled},i)=>{
  const missing=!available.has(target),label=esc(targetName(target));
  return `<div class="line customRule">
   <span class="hopNum">${i+1}</span><div><strong class="ellipsis" title="${esc(value)}">${esc(value)}</strong><small>${tr(ruleTypes[kind][0])}</small></div>
   <div><span class="ellipsis" title="${label}">→ ${label}</span>${missing?'<small class="danger">'+tr('目标不存在，已跳过')+'</small>':''}</div>
   <div class="tools">${move('ruleUp',i,tr('上移'),'↑',!i)}${move('ruleDown',i,tr('下移'),'↓',i===custom.rules.length-1)}
    ${btn('ruleEdit',tr('编辑'),i)}${btn('ruleDelete',tr('删除'),i,'danger')}
    <button role="switch" class="switch" data-action="ruleToggle" data-value="${i}" aria-label="${tr('启用')} ${esc(value)}" aria-checked="${enabled}"></button></div></div>`;
 }).join('');
 return `<section class="table localRules"><div class="line"><div><h3>${tr('自定义规则')} · ${custom.rules.length}</h3>
  <small>${tr('从上到下匹配，优先于订阅规则，应用分流优先。')}</small>
  ${custom.active?'':'<small class="danger">'+tr('当前已暂停。关闭链式代理并切换至规则模式后生效。')+'</small>'}</div></div>${rows}</section>
  <h3>${tr('内核规则')}</h3>`;
}
function ruleAction(a,i){
 const next=custom.rules.slice(),row=next[i];
 const save=error=>startChange('apps',async()=>{
  try{await send('/api/custom-rules','PUT',next)}
  catch(e){
   if(!error?.isConnected||page!=='rules'||$('modal').open)throw e;
   error.textContent=clean(tr(e.message));$('modal').showModal();
  }
 });
 if(a==='ruleDelete')return confirmAction(tr('删除规则？'),row.value+' → '+targetName(row.target),()=>{next.splice(i,1);save()});
 if(a==='ruleToggle'){next[i]={...row,enabled:!row.enabled};return save()}
 if(a==='ruleUp'||a==='ruleDown'){const j=i+(a==='ruleUp'?-1:1);if(!next[j])return;[next[i],next[j]]=[next[j],next[i]];return save()}
 const editing=a==='ruleEdit',current=editing?row:{kind:'DOMAIN-SUFFIX',target:'DIRECT',value:'',enabled:true};
 const choices=custom.targets.map(t=>`<option value="${esc(t)}">${esc(targetName(t))}</option>`).join('');
 dialog(tr(editing?'编辑规则':'添加规则'),`<div class="ruleEditor">
  <label>${tr('类型')}<select id="ruleKind" name="kind">${Object.entries(ruleTypes).map(([k,[name]])=>`<option value="${k}">${tr(name)}</option>`).join('')}</select></label>
  <label>${tr('匹配内容')}<span id="ruleInput"></span></label>
  <label>${tr('目标')}<select id="ruleTarget" name="target" required>${choices}</select></label>
  <small id="ruleError" class="danger" role="alert"></small></div>`,tr('保存'),data=>{
   next[editing?i:custom.rules.length]={...Object.fromEntries(data),enabled:current.enabled};save($('ruleError'));
  });
 const kind=$('ruleKind');kind.value=current.kind;$('ruleTarget').value=current.target;
 kind.onchange=async()=>{
  const k=kind.value,value=k===current.kind?current.value:'';
  const process=k==='PROCESS-NAME';
  $('ruleInput').innerHTML=k==='NETWORK'?`<select name="value"><option>TCP</option><option ${value==='UDP'?'selected':''}>UDP</option></select>`:
   `<input name="value" required maxlength="1024" autocomplete="off" ${k==='DST-PORT'?'type="number" min="1" max="65535"':''} ${process?'list="ruleApps"':''} placeholder="${ruleTypes[k][1]}" value="${esc(value)}">${process?'<datalist id="ruleApps"></datalist>':''}`;
  if(process){const list=$('ruleApps');await loadRunningApps();list.innerHTML=runningApps.map(n=>`<option value="${esc(n)}"></option>`).join('')}
 };
 kind.onchange();
}
function listing(){
 if(page==='nodes'||page==='home')return nodes();
 if(page==='logs')return '<div class="card log">'+esc((query.trim()?logs.filter(searching):logs).slice(-400).reverse().join('\n')||tr('暂无日志'))+'</div>';
 if(page==='rules'||page==='connections'){
  const {html,count}=tableRows();
  if(page==='connections'&&!count)return empty(tr('暂无匹配的连接'));
  const header=page==='rules'?ruleRow([tr('序号'),tr('类型'),tr('匹配内容'),tr('目标')]):'';
  const more=page==='rules'?tr('加载更多 · 共 {0} 条',count):tr('加载更多');
  return '<div class="table">'+header+html+'</div>'+(count>limit?btn('more',more,'','flat'):'');
 }
}
let limit=200;
function renderList(){
 if(!$('list'))return;
 const html=listing();
 if(html===listMarkup)return;
 $('list').innerHTML=html;listMarkup=html;indexDelayButtons();
}
const field=(key,name,value)=>`<label>${name}<input type="number" min="0" max="65535" required name="${key}" value="${Number(value)||0}"></label>`;

const modeTitles=()=>({
 off:[tr('关闭'),tr('所有应用沿用当前代理模式')],
 whitelist:[tr('白名单'),tr('仅选中的应用使用 Clash，其他应用直连')],
 blacklist:[tr('黑名单'),tr('选中的应用直连，其他应用使用 Clash')],
 games:[tr('游戏分流'),tr('游戏走加速器，其他应用沿用 Clash 策略')]
});
let appModes=modeTitles();
let savedApps={mode:'off',whitelist:[],blacklist:[]},draftApps=null,runningApps=[],appSearch='';
const appDirty=()=>draftApps&&JSON.stringify(savedApps)!==JSON.stringify(draftApps);
let editHelpers=false;
const listKey=()=>draftApps.mode==='games'&&editHelpers?'accelerators':draftApps.mode;
const activeNames=()=>draftApps[listKey()]||[];
let adapters=[],exitDrafts={};
function selectGameExit(type){
 const current=draftApps.exit;
 if(current&&current!=='driver')Object.assign(exitDrafts,current);
 draftApps.exit=type==='driver'?'driver':type==='socks'?{socks:exitDrafts.socks??0}:{adapter:exitDrafts.adapter??''};
}
async function loadAdapters(){
 try{adapters=await get('/api/game-adapters')}catch{adapters=[];notice(tr('无法读取网卡'))}
}
function gamePanel(){
 const exit=draftApps.exit||{},driver=exit==='driver',socks=Object.hasOwn(exit,'socks'),name=exit.adapter||'';
 const missing=name&&!adapters.includes(name);
 return `<div class="card gamePanel"><div class="tools"><strong>${tr('加速器出口')}</strong>
 <select id="gameType" aria-label="${tr('加速器出口')}"><option value="driver" ${driver?'selected':''}>${tr('无网卡兼容')}</option><option value="adapter" ${!socks&&!driver?'selected':''}>${tr('虚拟网卡')}</option><option value="socks" ${socks?'selected':''}>SOCKS5</option></select>
 ${driver?'':socks?`<label>127.0.0.1 <input id="gamePort" type="number" min="1" max="65535" placeholder="${tr('端口')}" value="${exit.socks||''}"></label>`:
 `<select id="gameAdapter" aria-label="${tr('虚拟网卡')}"><option value="">${tr('选择加速器网卡')}</option>${[...adapters,...(missing?[name]:[])].map(n=>`<option value="${esc(n)}" ${n===name?'selected':''}>${esc(n)}</option>`).join('')}</select>${btn('refreshAdapters',icon('refresh')+tr('刷新'))}`}</div>
 <small>${driver?tr('先在加速器中启动加速，再启动游戏。选中的游戏和加速器进程不走 Clash 节点，其他应用保持原策略。'):socks?tr('填写加速器提供的本机免认证端口。游戏使用 UDP 时需支持 UDP 转发。'):tr('先启动加速，再选择对应的虚拟网卡。仅支持驱动拦截的加速器无法指定出口。')}</small>
 ${!driver&&!socks&&(missing||!adapters.length)?`<small class="danger">${tr('未找到可用的加速器网卡，请启动加速后刷新。')}</small>`:''}
 <small>${driver?tr('驱动未接管的游戏连接会直连。请在加速器中确认流量。若仍冲突，可关闭 TUN 并开启系统代理，仅支持系统代理的应用会继续走 Clash。'):tr('只对识别到的游戏进程生效。出口不可用时游戏可能断网，其他应用不受影响。')}</small>
 <div class="tools gameTabs">${btn('gameList',tr('游戏进程'),'games',editHelpers?'':'primary')}${btn('gameList',tr('加速器进程（可选）'),'accelerators',editHelpers?'primary':'')}</div></div>`;
}
function appHint(){
 if(draftApps.mode==='games')return tun.accelerator?.mode&&tun.accelerator.mode!=='off'?tr('请先在概览关闭加速器优先'):draftApps.exit==='driver'?tr('保存后请重新连接游戏。只有能识别进程的新连接才会匹配名单。'):tr('请开启 TUN，保存后重新连接游戏，并在加速器中确认流量。');
 if(info.chain)return tr('使用 Clash 的应用将通过链式代理连接。');
 if(info.mode==='direct')return tr('当前为直连模式，所有应用均直连。请在概览切换到规则或全局模式。');
 if(!sys.managed&&!tun.enable)return tr('当前未开启系统代理或 TUN。名单仅作用于已接入 Meow 的连接。');
 return info.mode==='global'?tr('使用 Clash 的应用会通过全局策略组选定的出口连接。'):tr('使用 Clash 的应用会继续按订阅规则分流。');
}
function appsView(){
 const mode=draftApps.mode;
 const cards=Object.entries(appModes).map(([key,[title,desc]])=>
  `<button data-action="appMode" data-value="${key}" class="appMode" aria-pressed="${key===mode}"><span class="row"><strong>${title}</strong><i></i></span><small>${desc}</small></button>`).join('');
 const help=`<div class="routeHint">${appHint()}<small>${tr('按实际联网的 .exe 文件名匹配，同名进程共用一条规则。没有使用系统代理的应用可通过 TUN 接入。')}</small></div>`;
 if(mode==='off')return `<div class="appModes">${cards}</div><div class="card appIntro"><div class="tile">${icon('apps')}</div><h2>${tr('选择一种分流模式')}</h2><p>${tr('关闭应用分流会保留各模式的名单。')}</p></div>${help}`;
 return `<div class="appModes">${cards}</div>
 ${mode==='games'?gamePanel():''}
 <div class="card appSelected"><div class="row"><div class="tools"><h3>${mode==='games'?(editHelpers?tr('加速器进程（可选）'):tr('游戏进程')):appModes[mode][0]}</h3><span class="pill" id="appCount"></span></div>
 <div class="tools">${btn('clearApps',tr('清空'),'','flat')}${btn('manualApp',tr('手动输入'))}${btn('chooseApps',icon('add')+tr('选择程序'))}</div></div>
 <input id="appFiles" type="file" multiple accept=".exe" hidden><div id="pickedApps"></div></div>
 <div class="row section"><h2>${tr('正在运行的应用')}</h2><div class="tools"><input id="appSearch" type="search" placeholder="${tr('搜索进程名')}" value="${esc(appSearch)}">${btn('reloadApps',icon('refresh')+tr('刷新'))}</div></div>
 <div id="runningApps"></div>${help}`;
}
function updateAppList(){
 if(page!=='apps'||!draftApps)return;
 const dirty=!!appDirty();
 $('actions').innerHTML=`<span class="muted">${dirty?tr('尚未应用 · 请保存分流设置'):tr('当前 · ')+appModes[savedApps.mode][0]}</span>`+
  (dirty?btn('resetApps',tr('撤销')):'')+`<button class="primary" data-action="saveApps" ${dirty?'':'disabled'}>${tr('保存并应用')}</button>`;
 if(!$('pickedApps'))return;
 const names=activeNames(),chosen=new Set(names);
 $('appCount').textContent=names.length+tr(' 个应用');
 $('pickedApps').innerHTML=names.length?names.map(n=>btn('toggleApp',`<span class="ellipsis">${esc(n)}</span><b>×</b>`,n,'appChip')).join(''):
  `<small>${draftApps.mode==='games'?(editHelpers?tr('仅添加加速器的联网进程，让它直连，避免二次代理。'):tr('请选择实际联网的游戏进程')):draftApps.mode==='whitelist'?tr('白名单为空，应用后所有应用都将直连。'):tr('黑名单为空，所有应用沿用当前代理模式。')}</small>`;
 const visible=runningApps.filter(n=>n.includes(appSearch.trim().toLowerCase()));
 $('runningApps').innerHTML=visible.length?'<div class="appGrid">'+visible.map(n=>
  `<button title="${esc(n)}" data-action="toggleApp" data-value="${esc(n)}" aria-pressed="${chosen.has(n)}"><i>${chosen.has(n)?'✓':''}</i><span class="ellipsis">${esc(n)}</span></button>`).join('')+'</div>':empty(tr('未找到应用，可以手动输入进程名或选择程序文件。'));
}
function addApps(values){
 const next=new Set(activeNames());
 for(const raw of values){
  const name=raw.trim().toLowerCase();
  if(name.length<=4||name.length>255||!name.endsWith('.exe')||/[\\/:*?"<>|\x00-\x1f]/.test(name)){
   notice(tr('请输入有效的 .exe 文件名，例如 chrome.exe'));return;
  }
  next.add(name);
 }
 if(next.size>512)return notice(tr('每份名单最多选择 512 个应用'));
 draftApps[listKey()]=[...next].sort();updateAppList();
}
async function loadRunningApps(){
 try{runningApps=await get('/api/running-apps')}
 catch{runningApps=[];notice(tr('无法获取进程列表，仍可手动添加应用'))}
}
async function saveApps(){
 if(draftApps.mode==='games'){
  const exit=draftApps.exit||{};
  if(!draftApps.games?.length||(exit!=='driver'&&!exit.adapter&&!exit.socks))return notice(tr('请选择游戏进程和加速器出口'));
  if(exit.socks&&(!Number.isInteger(exit.socks)||exit.socks<1||exit.socks>65535))return notice(tr('请输入有效的加速器端口'));
 }
 const payload=structuredClone(draftApps);
 if(payload.mode!=='games'&&payload.exit&&payload.exit!=='driver'){
  const port=payload.exit.socks;
  if(!payload.exit.adapter&&!(Number.isInteger(port)&&port>0&&port<=65535)){
   if(savedApps.exit)payload.exit=savedApps.exit;else delete payload.exit;
  }
 }
 const save=()=>startChange('apps',async()=>{
  savedApps=await send('/api/app-routing','PUT',payload);
  exitDrafts={};
  draftApps=page==='apps'?structuredClone(savedApps):null;
  notice(tr('已应用 · ')+appModes[savedApps.mode][0]);
 });
 if(draftApps.mode==='whitelist'&&!activeNames().length)
  return confirmAction(tr('白名单为空'),tr('保存后所有应用都将直连。确定继续？'),save);
 await save();
}
function routingAction(a,v){
 switch(a){
  case 'gameList': editHelpers=v==='accelerators';appSearch='';return render();
  case 'refreshAdapters': return loadAdapters().then(render);
  case 'appMode': editHelpers=false;draftApps.mode=v;appSearch='';if(v==='games'){draftApps.exit??='driver';if(draftApps.exit.adapter)return loadAdapters().then(render)}return render();
  case 'reloadApps': return loadRunningApps().then(updateAppList);
  case 'toggleApp': {
   const names=activeNames(),idx=names.indexOf(v);
   if(idx===-1)return addApps([v]);
   names.splice(idx,1);return updateAppList();
  }
  case 'clearApps': draftApps[listKey()]=[];return updateAppList();
  case 'chooseApps': return $('appFiles').click();
  case 'manualApp': return dialog(tr('手动添加应用'),`<label>${tr('进程文件名')}<input name="exe" placeholder="${tr('例如 chrome.exe')}" required maxlength="255" autocomplete="off"></label><small>${tr('应用未启动时也可以添加，按文件名匹配。')}</small>`,tr('添加'),data=>addApps([data.get('exe')]));
  case 'resetApps': exitDrafts={};draftApps=structuredClone(savedApps);appSearch='';return render();
  case 'saveApps': return saveApps();
 }
}
document.addEventListener('input',e=>{
 if(e.target.id==='gamePort'&&!changing){draftApps.exit={socks:Number(e.target.value)};return updateAppList()}
 if(e.target.id==='appSearch'){appSearch=e.target.value;updateAppList()}
});
document.addEventListener('change',e=>{
 if(e.target.id==='gameType'&&!changing){selectGameExit(e.target.value);if(e.target.value==='adapter')return run(()=>loadAdapters().then(render));return render()}
 if(e.target.id==='gameAdapter'&&!changing){draftApps.exit={adapter:e.target.value};return updateAppList()}
 if(e.target.id==='appFiles'&&!busy&&changing!=='apps'&&draftApps&&draftApps.mode!=='off'){
  addApps([...e.target.files].map(file=>file.name));e.target.value='';
 }
});

let privacy=null;
const privacyDraft={node:'',deny:'',blockHttp:false};
function privacyRow(){
 return '<div class="table privacy"><div class="line"><div class="tools"><span class="tile">'+icon('security')+'</span><div><strong>'+tr('网络保护')+'</strong><small>'+
  tr(runtime.disconnected?'TUN 服务已断开，系统阻断已解除':runtime.coreHealthy?'系统阻断已启用 · 查看保护详情':'内核未就绪 · 系统阻断仍开启')+
  '</small></div></div>'+btn('security',tr('查看与解除')+icon('more'),'','flat')+'</div></div>';
}
let secureScan=null;
function stopSecureScan(){
 const job=secureScan;
 if(!job)return;
 secureScan=null;
 job.controller.abort();
 if($('securePick'))$('securePick').textContent=tr('优选低延迟');
 if($('secureResult'))$('secureResult').textContent=tr('仅测试加密节点，不会切换当前连接。');
 paintPrivacy();
}
async function pickSecure(){
 if(secureScan)return stopSecureScan();
 if(page!=='security'||!privacy||privacy.active||changing||!runtime.coreHealthy)return;
 const candidates=[...new Set(privacy.nodes.map(n=>n.name))];
 const job=secureScan={controller:new AbortController()};
 const button=$('securePick'),result=$('secureResult');
 const current=()=>secureScan===job&&page==='security'&&$('secureResult')===result;
 const measure=async name=>{
  try{
   const r=await invoke('plugin:mihomo|delay_proxy_by_name',{proxyName:name,testUrl:'https://cp.cloudflare.com/generate_204',timeout:2800,expected:'204',signal:job.controller.signal});
   return Number.isFinite(r.delay)&&r.delay>0?r.delay:0;
  }catch{return 0}
 };
 const hits=[];
 let index=0,done=0;
 const deadline=performance.now()+9000;
 button.textContent=tr('停止测速');paintPrivacy();
 const progress=()=>{result.textContent=tr('正在测速')+' · '+done+' / '+candidates.length};
 progress();
 try{
  await Promise.all(Array.from({length:Math.min(4,candidates.length)},async()=>{
   while(current()&&index<candidates.length&&performance.now()<deadline){
    const name=candidates[index++],ms=await measure(name);
    if(!current())return;
    if(ms)hits.push({name,ms});
    done++;progress();
   }
  }));
  if(!current())return;
  result.textContent=tr('正在复测候选节点…');
  const best=hits.sort((a,b)=>a.ms-b.ms).slice(0,3);
  await Promise.all(best.map(async item=>{
   const again=await measure(item.name);
   item.score=again?Math.max(item.ms,again):Infinity;
  }));
  if(!current())return;
  const choice=best.filter(n=>Number.isFinite(n.score)).sort((a,b)=>a.score-b.score)[0];
  if(!choice){result.textContent=tr('没有节点连续通过两次测试，已保留原选择。');return}
  privacyDraft.node=choice.name;$('privacyNode').value=choice.name;
  result.textContent=tr('已预选 · {0} ms · 已测 {1}/{2}，开启保护后生效',choice.score,done,candidates.length);
 }finally{
  if(secureScan===job){secureScan=null;button.textContent=tr('优选低延迟');paintPrivacy()}
 }
}
const dnsLabel=entry=>(entry.provider==='AliDNS'?tr('阿里云'):entry.provider==='DNSPod'?tr('腾讯 DNSPod'):entry.provider)+' · '+entry.ip;
function dnsRow(s,audit){
 const choices=s.dnsOptions||[],selected=choices.find(x=>x.ip===s.dns);
 const title='<strong id="dnsLabel">'+tr('加密 DNS')+' · DoH</strong>';
 if(s.active)return '<div class="line"><div>'+title+'<small>'+tr('解除保护后可更换服务器')+'</small></div><span class="secureValue" id="activeDns">'+esc(selected?dnsLabel(selected):s.dns)+'</span></div>';
 const options=[true,false].map(mainland=>'<optgroup label="'+tr(mainland?'中国大陆':'海外')+'">'+choices.filter(x=>x.mainland===mainland).map(x=>'<option value="'+esc(x.ip)+'"'+(x.ip===s.dns?' selected':'')+'>'+esc(dnsLabel(x))+'</option>').join('')+'</optgroup>').join('');
 return '<div class="line dnsChoice"><div>'+title+'<small>'+tr('用于网络保护和双跳试测，普通模式沿用订阅 DNS。')+'</small><small>'+audit+'</small></div>'+
  '<div class="dnsControls"><select id="privacyDns" aria-labelledby="dnsLabel">'+options+'</select>'+
  '<button id="dnsTest" data-action="dnsTest" aria-describedby="dnsResult">'+tr('测试')+'</button>'+
  '<small id="dnsResult" role="status">'+tr('测试仅查询 example.com')+'</small></div></div>';
}
let dnsProbe=null;
async function testDns(){
 if(changing||dnsProbe||!privacy||privacy.active||page!=='security')return;
 const dns=privacy.dns,result=$('dnsResult'),job=dnsProbe=new AbortController();
 const current=()=>dnsProbe===job&&$('dnsResult')===result&&privacy?.dns===dns;
 result.textContent=tr('正在测试加密 DNS');paintPrivacy();
 try{
  const res=await send('/api/privacy/dns/test','POST',{dns},job.signal);
  if(current()&&res.dns===dns)result.textContent=tr('解析成功 · {0} ms',res.delay);
 }catch(e){if(current()&&!job.signal.aborted)result.textContent=tr(e.message)}
 finally{if(dnsProbe===job){dnsProbe=null;paintPrivacy()}}
}
function chooseDns(el){
 const s=privacy,dns=el.value;
 if(!s||s.active||busy||changing||dnsProbe){el.value=s?.dns||'';return}
 if(dns===s.dns)return;
 void run(async()=>{
  el.disabled=true;
  try{
   await send('/api/privacy/dns','PUT',{dns});
   s.dns=dns;
   $('dnsResult').textContent=tr('已保存 · 测试仅查询 example.com');
  }finally{el.value=s.dns;paintPrivacy()}
 });
}
function securityView(){
 const s=privacy;
 if(!s)return empty(tr('正在连接'));
 const on=s.active,unavailable=on&&(!s.ready||!runtime.coreHealthy);
 const canProtect=s.admin||s.service;
 const state=on?tr(s.disconnected?'TUN 服务已断开，系统阻断已解除':unavailable?'内核未就绪 · 系统阻断仍开启':'双栈 TUN 已就绪'):tr(!canProtect?'请点击 TUN 旁的齿轮安装或修复服务':!s.nodes.length?'没有可用的加密节点':'未开启');
 const blockHttp=on?!!s.blockHttp:privacyDraft.blockHttp;
 const httpPorts=s.httpPorts||[];
 const ports=esc(s.ports.join(', '));
 const intro='<section class="card securityHero '+(on?unavailable?'blocked':'enabled':'')+'"><div class="row"><div class="tools"><span class="tile">'+icon('security')+'</span><div><h2 id="privacyTitle">'+tr('网络保护')+'</h2><small role="status">'+state+'</small></div></div>'+
  '<button id="privacySwitch" class="switch" role="switch" aria-checked="'+on+'" aria-labelledby="privacyTitle" aria-describedby="privacyHelp" data-action="privacy"></button></div>'+
  '<p id="privacyHelp">'+tr('加密节点 · 加密 DNS · 双栈故障阻断')+'</p></section>';
 const dnsCheck=on?'':s.resolvers?tr('原配置的 {0} 项 DNS 上游中，{1} 项未确认加密',s.resolvers,s.unverified):tr('原配置未指定可核验的 DNS 上游');
 let node,deny,help='<p class="securityHint">'+tr(s.saved===false?'本次保护未保存，退出后不会自动恢复。':'完全退出时解除保护，下次启动自动恢复。手动关闭可取消恢复。')+'</p>';
 if(on){
  node='<strong class="secureValue">'+esc(s.node)+'</strong>';
  deny='<strong>'+tr('已应用 {0} 条',s.blocked)+'</strong>';
 }else{
  const choices=s.nodes.map(n=>'<option value="'+esc(n.name)+'"'+(n.name===privacyDraft.node?' selected':'')+'>'+esc(n.name)+' · '+esc(n.type.toUpperCase())+(n.reality?' · REALITY':'')+'</option>').join('');
  node='<select id="privacyNode" name="node" aria-labelledby="nodeLabel" required><option value="">'+tr(s.nodes.length?'选择节点':'没有可用的加密节点')+'</option>'+choices+'</select>';
  deny='<textarea name="deny" id="privacyDeny" aria-labelledby="denyLabel" rows="3" maxlength="65536" spellcheck="false" placeholder="example.org&#10;192.0.2.0/24&#10;2001:db8::/32">'+esc(privacyDraft.deny)+'</textarea>';
  help='<p class="securityHint">'+tr('自动开启 TUN。请先关闭应用分流、链式代理和加速器优先。')+'</p>';
  if(!canProtect)help+=btn('settings',tr('前往设置')+icon('more'),'','flat');
  if(s.saved)help+='<div class="table"><div class="line"><div><strong>'+tr('网络保护未恢复，请前往安全页检查')+'</strong><small>'+esc(clean(tr(s.restoreError||'')))+'</small></div><div class="tools">'+btn('retryPrivacy',tr('重试'))+btn('forgetPrivacy',tr('取消自动恢复'),'','flat')+'</div></div></div>';
 }
 return '<div class="stack securityPage">'+intro+help+
  '<section class="table"><div class="line"><div><strong id="nodeLabel">'+tr('加密节点')+'</strong>'+(on?'':'<small>'+tr('可选 {0} 个，已排除 {1} 个。域名节点仅在确认后解析并固定 IP。',s.nodes.length,s.excluded)+'</small>')+'</div>'+node+'</div>'+
  (on?'':'<div class="line secureSpeed"><div><strong>'+tr('速度优先')+'</strong><small id="secureResult" role="status">'+tr('仅测试加密节点，不会切换当前连接。')+'</small></div><button id="securePick" data-action="securePick">'+tr('优选低延迟')+'</button></div>')+
  dnsRow(s,dnsCheck)+
  '<div class="line"><div><strong>'+tr('故障阻断')+'</strong><small>'+tr('内核异常退出时阻止直连，直到关闭保护或退出客户端。')+'</small></div><span class="secureValue">IPv4 / IPv6</span></div></section>'+
  '<section class="table"><div class="line"><div><strong id="blockHttpLabel">'+tr('阻断常见 HTTP 端口')+'</strong><small id="blockHttpHelp">'+tr('随本次保护生效。按端口阻断，可能影响其他服务。')+' '+esc(httpPorts.join(', '))+'</small></div>'+
  '<button id="blockHttp" class="switch" role="switch" aria-labelledby="blockHttpLabel" aria-describedby="blockHttpHelp" aria-checked="'+blockHttp+'" data-action="blockHttp"></button></div>'+
  '<div class="line"><strong>'+tr('阻断端口')+'</strong><span class="secureValue">'+ports+'</span></div>'+
  '<div class="line'+(on?'':' denyEditor')+'"><div><strong id="denyLabel">'+tr('自定义阻断规则')+'</strong>'+(on?'':'<small>'+tr('阻断名单最多 256 条，每行填写一个 IP、CIDR 或域名')+'</small>')+'</div>'+deny+'</div></section></div>';
}
function paintPrivacy(){
 const el=$('privacySwitch');
 if(!el||!privacy)return;
 const pending=changing==='privacy';
 if($('privacyDns'))$('privacyDns').disabled=!!changing||!!dnsProbe||!privacy.dnsOptions?.length;
 if($('dnsTest'))$('dnsTest').disabled=!!changing||!!dnsProbe||!privacy.dnsOptions?.length;
 el.setAttribute('aria-busy',String(pending));
 el.disabled=!!changing||!!secureScan||!!dnsProbe||(!privacy.active&&((!privacy.admin&&!privacy.service)||!privacy.nodes.length));
 $('blockHttp').disabled=pending||privacy.active||!privacy.httpPorts?.length;
 if($('privacyNode'))$('privacyNode').disabled=pending||!!secureScan||!privacy.nodes.length;
 if($('securePick'))$('securePick').disabled=!!changing||!runtime.coreHealthy||!privacy.nodes.length;
 if($('privacyDeny'))$('privacyDeny').disabled=pending;
}
function privacyDialog(){
 if(page!=='security'||!privacy)return;
 const change=body=>startChange('privacy',async()=>{
  await send('/api/privacy','PUT',{...body,confirm:true});
  resetTests();last=null;history=[];groupName='';connections=[];connectionRevision=undefined;
  notice(tr(body.enable?'已启用网络保护':'已解除网络保护'));
 });
 if(privacy.active){
  return dialog(tr('解除保护'),'<p>'+tr('解除后会取消自动恢复，重启内核并恢复原订阅和网络策略。')+'</p>',tr('解除保护'),()=>change({enable:false}));
 }
 if(!$('privacyNode').reportValidity())return;
 const node=$('privacyNode').value,deny=$('privacyDeny').value,blockHttp=privacyDraft.blockHttp,dns=privacy.dns;
 const selected=privacy.dnsOptions.find(x=>x.ip===dns);
 if(!selected)return notice(tr('请选择列表中的加密 DNS'));
 const form='<div class="privacyForm"><strong>'+esc(node)+'</strong>'+(blockHttp?'<small>'+tr('阻断常见 HTTP 端口')+' · '+esc(privacy.httpPorts.join(', '))+'</small>':'')+'<p>'+tr('将重启内核，使用 {0} 加密 DNS，并临时接管系统 DNS。其他应用只能通过此节点外连，局域网和现有连接可能中断。',esc(dnsLabel(selected)))+'</p>'+
  '<label class="ack"><input required type="checkbox" name="ack">'+tr('我了解内核故障时会阻断外连。完全退出后解除，下次启动自动恢复。')+'</label></div>';
 dialog(tr('网络保护'),form,tr('确认启用'),data=>{
  if(data.get('ack')&&node)change({enable:true,node,deny,blockHttp,dns});
 });
}
let tunService={};
const serviceState=s=>tr(s.running?'正在运行 · 支持普通权限':s.installed?'服务已停止':'未安装');
async function serviceDialog(){
 const s=tunService=await get('/api/tun-service');
 const locked=tun.enable||tunBusy()||runtime.protected;
 const status='<div class="serviceStatus"><span class="tile">'+icon('tun')+'</span><strong role="status">'+serviceState(s)+'</strong>'+
  (s.installed&&!locked?'<button type="button" class="flat" data-action="serviceRemove">'+tr('卸载服务')+'</button>':'')+'</div>';
 const message=locked?tr('请先关闭 TUN 和网络保护'):tr('安装时需要 Windows 管理员授权。之后可用普通权限开启 TUN 和网络保护。');
 dialog(tr('TUN 服务'),status+'<p>'+message+'</p>'+(locked?'':'<small>'+tr('将为当前账户安装随 Windows 启动的服务。仅在客户端请求时接管网络。')+'</small>'),
  locked?tr('关闭'):tr(s.installed?'修复服务':'安装服务'),()=>{if(!locked)applyService(true)});
}
function servicePanel(){
 const s=tunService;
 return '<section class="table" id="servicePanel"><div class="line"><div class="tools"><span class="tile">'+icon('tun')+'</span><div><strong>'+tr('TUN 服务')+'</strong><small role="status">'+serviceState(s)+'</small></div></div><div class="tools">'+
  btn('serviceInstall',tr(s.installed?'修复服务':'安装服务'))+(s.installed?btn('serviceRemove',tr('卸载服务'),'','flat'):'')+'</div></div><div class="line"><small>'+tr('安装时需要 Windows 管理员授权。之后可用普通权限开启 TUN 和网络保护。')+'</small></div></section>';
}
function changeService(install){
 if($('modal').open)$('modal').close();
 const title=tr(install?tunService.installed?'修复服务':'安装服务':'卸载服务');
 confirmAction(title,tr(install?'将为当前账户安装随 Windows 启动的服务。仅在客户端请求时接管网络。':'卸载后，开启 TUN 和网络保护需要管理员权限。'),()=>applyService(install));
}
function applyService(install){
 startChange('service',async()=>{
  await send('/api/tun-service','PUT',{install,confirm:true});
  notice(tr(install?'TUN 服务已启动':'TUN 服务已卸载'));
 });
}
function settings(){
 return '<div class="stack">'+updatePanel()+servicePanel()+'<div class="table">'+[['port',tr('HTTP 端口')],['socks-port',tr('SOCKS 端口')],['mixed-port',tr('混合端口')]].map(([k,t])=>`<div class="line">${t}<strong>${cfg[k]||tr('关闭')}</strong></div>`).join('')+
 `<div class="line">${tr('本地监听端口')}${btn('ports',tr('修改端口'))}</div></div><div class="table">`+
 [['unified-delay',tr('统一延迟'),tr('预热连接后再测量响应时间')],['tcp-concurrent',tr('TCP 并发连接'),tr('同时尝试多个解析地址')],['vision-preconnect',tr('节点预连接'),tr('为 VLESS 和 Trojan 的 TCP + TLS 连接提前握手，稍增流量')]].map(([k,t,s])=>`<div class="line"><div>${t}<small>${s}</small></div><button role="switch" class="switch" data-action="option" data-value="${k}" aria-label="${t}" aria-checked="${!!cfg[k]}"></button></div>`).join('')+
 `<div class="line">${tr('TUN 协议栈')}<select id="stack">${['system','gvisor','mixed'].map(s=>`<option ${cfg.tun?.stack===s?'selected':''}>${s}</option>`).join('')}</select></div></div><small>${tr('更改配置会重启内核，现有连接可能中断。')}</small></div>`;
}
const usageRequests=new Set(),usageFailures=new Map();
function quotaBytes(n){
 if(!Number.isFinite(n))return tr('未提供');
 const units=['B','KiB','MiB','GiB','TiB','PiB','EiB'];
 let i=0;while(n>=1024&&i<units.length-1){i++;n/=1024}
 return Number(n.toFixed(2))+' '+units[i];
}
function quotaDate(seconds){
 const d=new Date(seconds*1000);
 if(!seconds||!Number.isFinite(d.getTime()))return tr('未提供');
 return d.toLocaleString(document.documentElement.lang,{year:'numeric',month:'2-digit',day:'2-digit',hour:'2-digit',minute:'2-digit',hour12:false});
}
function usageView(p){
 const u=p.usage||{},failed=usageFailures.has(p.uid);
 const edit=p.plan||u.total==null||u.expire==null?btn('plan',tr(p.plan?'编辑套餐':'补填套餐'),p.uid):'';
 const status=failed?tr('获取失败，请点击更新'):!p.usage&&p.option?.allow_auto_update!==false?tr('正在获取订阅信息…'):'';
 if(!p.usage&&!p.plan)return `<small class="usageDetails">${status||tr('未提供')}${edit}</small>`;
 const total=u.total??p.plan?.total,expire=u.expire??p.plan?.expire;
 const manual=key=>u[key]==null&&p.plan?.[key]!=null?' · '+tr('手动'):'';
 const noTraffic=u.upload==null&&u.download==null;
 const noPlan=noTraffic&&total==null&&expire==null;
 const traffic=noTraffic?tr(noPlan?'服务商未提供套餐信息':'用量暂不可用'):`${tr('上传')} ${quotaBytes(u.upload)}　${tr('下载')} ${quotaBytes(u.download)}`;
 const checked=[status,u.checked&&tr('上次查询')+' '+quotaDate(u.checked)].filter(Boolean).join(' · ');
 const details=`<small class="usageDetails"><span>${traffic}</span><span>${checked}</span>${edit}</small>`;
 if(noPlan)return details;
 const used=u.upload!=null&&u.download!=null?u.upload+u.download:null;
 const ratio=used!=null&&total>0?100*used/total:null;
 const expired=expire>0&&expire*1000<Date.now();
 const expiry=expire===0?tr('未设到期时间'):quotaDate(expire);
 return `<div class="usageStats">
  <div><small>${used==null?'':tr('已用流量')+' / '}${tr('流量上限')}${manual('total')}</small>
   <strong>${used==null?quotaBytes(total):`${quotaBytes(used)} <span>/ ${quotaBytes(total)}</span>`}</strong></div>
  ${ratio==null?'':`<div><small>${tr('剩余流量')}</small><strong class="${ratio>=100?'danger':''}">${quotaBytes(Math.max(0,total-used))}</strong></div>`}
  <div><small>${tr('到期时间')}${manual('expire')}</small><strong class="${expired?'danger':''}">${expiry}${expired?' · '+tr('已到期'):''}</strong></div>
 </div>${ratio==null?'':`<div class="quotaBar ${ratio>=100?'full':''}" role="progressbar" aria-label="${tr('已用流量')}" aria-valuenow="${Math.min(100,Math.round(ratio))}"><i style="width:${Math.min(100,ratio)}%"></i></div>`}
 ${details}`;
}
function editPlan(p){
 const gib=1024**3,plan=p.plan||{};
 const date=new Date(plan.expire*1000);
 const local=plan.expire?new Date(date.getTime()-date.getTimezoneOffset()*60000).toISOString().slice(0,16):'';
 dialog(tr(p.plan?'编辑套餐':'补填套餐'),`<small>${tr('仅保存在本机，订阅未提供时才显示。留空并保存可清除对应项。')}</small>
  <label>${tr('流量上限')} (GiB)<input name="total" type="number" min="0.01" max="8388607" step="0.01" value="${plan.total?Number((plan.total/gib).toFixed(2)):''}"></label>
  <label>${tr('到期时间')} · ${tr('本机时间')}<input name="expire" type="datetime-local" min="1970-01-02T00:00" max="9999-12-31T23:59" value="${local}"></label>`,tr('保存'),async data=>{
   const total=data.get('total'),expire=data.get('expire');
   await send(profilePath(p.uid),'PATCH',{plan:{total:total?Math.round(Number(total)*gib):null,expire:expire?new Date(expire).getTime()/1000:null}});
   await refresh();
 });
}
function profileCard(p){
 const active=p.uid===profiles.current,remote=p.type==='remote';
 const provider=p.usage?.provider;
 const label=remote?(provider?tr('提供商')+' · '+esc(clean(provider)):tr('远程订阅')):tr('本地配置');
 return `<div class="card profileCard" id="profile-${esc(p.uid)}"><div class="row">
 <div class="tools"><span class="tile">${icon('profiles')}</span><div class="ellipsis"><strong>${esc(clean(p.name))}</strong><small class="provider ellipsis" title="${label}">${label}</small></div></div>
 <div class="tools">${active?`<span class="pill">${tr('使用中')}</span>`:btn('activate',tr('启用'),p.uid)}${remote?btn('update',tr('更新'),p.uid):''}${active?'':btn('delete',tr('删除'),p.uid,'danger')}</div></div>
 ${remote?`<div class="usage">${usageView(p)}</div>`:''}</div>`;
}
// Recheck stale account data on page visits without delaying rendering or changing the active YAML.
const snapshotTime=u=>u?.checked_micros||(u?.checked||0)*1000000;
function refreshUsage(){
 if(page!=='profiles'||!profiles.items)return;
 for(const p of profiles.items){
  if(usageRequests.size>=2)break;
  if(p.type!=='remote'||p.option?.allow_auto_update===false||usageRequests.has(p.uid))continue;
  if(Date.now()-(p.usage?.checked||0)*1000<15*60000||Date.now()-(usageFailures.get(p.uid)||0)<60000)continue;
  usageRequests.add(p.uid);
  const previous=snapshotTime(p.usage);
  const current=()=>profiles.items?.find(item=>item.uid===p.uid&&item.type===p.type);
  send(profilePath(p.uid)+'/usage','POST',null).then(u=>{
   if(!u?.checked)throw Error();
   const item=current();
   if(item&&snapshotTime(item.usage)<=snapshotTime(u))item.usage=u;
   usageFailures.delete(p.uid);
  }).catch(()=>{
   if(snapshotTime(current()?.usage)<=previous)usageFailures.set(p.uid,Date.now());
  }).finally(()=>{
   usageRequests.delete(p.uid);
   if(page!=='profiles')return;
   const card=$('profile-'+p.uid),item=current();
   if(card&&item){
    if(item.usage?.provider){
     const label=card.querySelector('.provider');
     label.title=label.textContent=tr('提供商')+' · '+clean(item.usage.provider);
    }
    card.querySelector('.usage').innerHTML=usageView(item);
   }
   refreshUsage();
  });
 }
}
function render(){
 resetPreview();stopSecureScan();
 $('heading').textContent=names[page];
 document.querySelectorAll('aside button').forEach(b=>b.classList.toggle('active',b.dataset.action===page));
 let actions='',html='';
 listMarkup='';
 if(page==='home'){html=runtime.protected?privacyRow()+'<div class="hero"><div class="card scene" id="proxy">'+control()+'</div><div class="card stats" id="stats"></div></div>':home();actions=btn('apps',icon('apps')+tr('应用分流 · ')+appModes[savedApps.mode][0],'','routeLink')+btn('refresh',icon('refresh')+tr('刷新状态'))}
 else if(runtime.protected&&['nodes','apps','chain'].includes(page)){html=privacyRow()+empty(tr('请先在「安全」中关闭本次网络保护'))}
 else if(page==='chain'){
  actions=chain.enabled?btn('stopChain',tr('关闭链式代理'),'','danger'):btn('profiles',tr('管理订阅'));
  html=chainView();
 }
 else if(page==='security'){actions=btn('refresh',icon('refresh')+tr('刷新状态'));html=securityView()}
 else if(page==='nodes'&&info.chain){html=chainSummary()}
 else if(page==='apps'){html=appsView()}
 else if(page==='settings'){actions=btn('restart',icon('refresh')+tr('重启内核'));html=settings()}
 else if(page==='profiles'){
  actions=btn('local',tr('本地配置'))+btn('import',icon('add')+tr('添加订阅'),'','primary');
  html='<div class="stack">'+profiles.items.map(profileCard).join('')+'</div>';
  if(!profiles.items.length)html=empty(tr('请添加订阅或导入本地配置'));
 }else{
  actions=btn('refresh',icon('refresh')+tr('刷新'));
  if(page==='nodes'){
   actions+=btn('batch',icon('speed')+tr('批量测速'),'','primary');
   html='<div class="groups">'+groups.map(g=>btn('group','<span class="ellipsis">'+esc(g.name)+'</span>',g.name,g===group()?'active':'')).join('')+'</div>';
  }
  if(page==='connections')actions+=btn('close',tr('断开全部'));
  if(page==='logs')actions+=btn('clear',tr('清空日志'));
  if(page==='rules'){
   if(runtime.protected)html=privacyRow()+empty(tr('请先在「安全」中关闭本次网络保护'));
   else{html=customView();actions+=btn('ruleAdd',icon('add')+tr('添加规则'),'','primary')}
  }
  listMarkup=listing();
  html+=`<div class="filter"><input type="search" id="search" placeholder="${tr('搜索')}${names[page]}" value="${esc(query)}"><span class="muted">${page==='nodes'?selectionCaption():page==='rules'?rules.length+tr(' 条规则'):''}</span>${page==='nodes'&&group()?.fixed?btn('auto',tr('恢复自动选择')):''}</div><div id="list">${listMarkup}</div>`;
 }
 $('actions').innerHTML=actions;$('view').innerHTML=html;indexDelayButtons();
 if(page==='apps'&&!runtime.protected)updateAppList();
 if(page==='chain'&&!runtime.protected)paintChainChoices();
 if($('stats'))stats();
 if(batch)paintBatch();
 paintTun();paintPrivacy();paintUpdates();animateView();
}
function runtimeOptions(){
 return {overview:page==='home',logs:page==='logs',since:logRevision};
}
function acceptLogs(state){
 if(!state.logs)return false;
 logRevision=state.revision;
 const incoming=state.logs.map(clean);
 logs=state.append?logs.concat(incoming).slice(-state.retained):incoming;
 state.logs=undefined;
 return true;
}
async function refresh(){
 dnsProbe?.abort();dnsProbe=null;
 resetPreview();stopSecureScan();
 viewRevision++;
 const ready=invoke('get_runtime_state',runtimeOptions());
 const revision=tunRevision,needsTun=page==='home'||page==='apps'||page==='chain';
 if(needsTun||page==='nodes'){
  // Read local preferences while the bridge waits for core startup. Only
  // query the live adapter after startup has finished restoring its state.
  const [state,nextInfo,nextSys,nextTun,routing,selection]=await Promise.all([
   ready,get('/api/clash-info'+(page==='apps'?'':'?regions=true')),
   page==='home'?ready.then(s=>s.proxy):page==='nodes'?null:get('/api/system-proxy'),
   !needsTun||tunRequest?null:ready.then(s=>s.protected||s.core==='starting'?null:get('/api/core/tun')),
   get('/api/app-routing'),page==='chain'?get('/api/proxy-chain'):null,
   page==='apps'?loadRunningApps():null
  ]);
  runtime=state;status();
  if(routing)savedApps=routing;
  if(selection)chain=selection;
  info=nextInfo;if(nextSys)sys=nextSys;
  if(nextTun&&!tunRequest&&revision===tunRevision)updateTun(nextTun);
 }else if(page==='security'){
  [runtime,privacy]=await Promise.all([ready,get('/api/privacy')]);
  runtime.protected=privacy.active;status();
 }else{runtime=await ready;status()}
 if(runtime.protected&&['nodes','apps','chain'].includes(page)){draftApps=null;draftHops=null;return render()}
 if(page==='apps'){
  if(!draftApps){draftApps=structuredClone(savedApps);exitDrafts={}}
  if(draftApps.mode==='games'&&draftApps.exit?.adapter)await loadAdapters();
 }
 if(page==='chain'){
  if(chainDelay===-1)chainDelay=null;
  if(!draftHops)draftHops=[...chain.hops];
 }
 if(page==='home'||page==='nodes'){
  if(runtime.coreHealthy&&!info.chain&&!runtime.protected){
   try{await readNodes()}catch(e){model={};groups=[];notice(tr('节点加载失败，请刷新重试'))}
  }else{model={};groups=[]}
 }
 if(page==='profiles')profiles=await invoke('get_profiles');
 if(page==='rules'){
  const [live,local]=await Promise.all([runtime.coreHealthy?get('/api/core/rules'):null,runtime.protected?null:get('/api/custom-rules')]);
  rules=live?.rules||[];custom=local;
 }
 if(page==='home')traffic(runtime.traffic||{});
 if(page==='connections'){
  connections=[];connectionRevision=undefined;
  if(runtime.coreHealthy)traffic(await get('/api/ui/connections'));
 }
 if(page==='logs')acceptLogs(runtime);
 if(page==='settings')[cfg,tunService]=await Promise.all([get('/api/ui/settings'),get('/api/tun-service')]);
 render();
 if(page==='profiles')refreshUsage();
}
function dialog(title,content,ok,fn){
 $('confirm').disabled=false;$('dialogTitle').textContent=title;$('content').innerHTML=content;$('confirm').textContent=ok;
 $('form').onsubmit=e=>{e.preventDefault();const data=new FormData(e.target);$('modal').close();run(()=>fn(data))};
 $('modal').showModal();
}
const confirmAction=(title,msg,fn)=>dialog(title,'<p>'+esc(msg)+'</p>',tr('确定'),fn);
// Configuration changes can wait for providers or the Windows adapter.
// Keep navigation independent while serializing conflicting writes.
let changing='',refreshQueued=false;
const writes=new Set(['serviceInstall','serviceRemove','retryPrivacy','forgetPrivacy','privacy','tun','forgetTun','mode','proxy','restart','saveApps','applyChain','stopChain','activate','update','delete','import','local','ports','option','pick','auto','probeChain','batch','delay']);
function paintChange(){
 const progress=$('switchProgress');
 progress.hidden=!changing;
 const labels={service:'正在配置 TUN 服务…',privacy:'正在切换网络保护…',accelerator:'正在切换加速器优先模式…',chain:'正在应用链路…',activate:'正在切换订阅…',update:'正在更新订阅…',import:'正在导入配置…',apps:'正在应用分流设置…'};
 progress.textContent=changing?tr(labels[changing]):'';
 document.body.classList.toggle('switching',!!changing);
 if($('tunGear'))$('tunGear').disabled=!!changing||tunBusy();
 paintPrivacy();
 if($('acceleratorMode'))$('acceleratorMode').disabled=!!changing||tunBusy();
}
function startChange(kind,fn){
 if(changing)return;
 if(['activate','chain','privacy','apps','accelerator'].includes(kind))cancelProbes();
 changing=kind;paintChange();
 void (async()=>{
  try{await fn()}catch(e){notice(tr(e.message))}
  finally{
   changing='';paintChange();
   if(busy)refreshQueued=true;else void run(refresh);
  }
 })();
}
async function run(fn){
 if(busy)return;
 busy=true;document.body.classList.add('pending');
 try{await fn()}catch(e){
  const portError=/^端口 (\d+) 已被占用或无法监听$/.exec(e.message);
  notice(portError?tr('端口 {0} 已被占用或无法监听',portError[1]):tr(e.message));
  try{await refresh()}catch{ $('warning').hidden=false;$('warning').textContent=clean(tr(e.message)) }
 }finally{
  busy=false;document.body.classList.remove('pending');
  if(refreshQueued){refreshQueued=false;void run(refresh)}
 }
}
let probeSession=new AbortController();
const singles=new Map();
function paintBatch(){
 const button=document.querySelector('[data-action=batch]');
 if(button)button.innerHTML=icon('speed')+tr(batch?'停止测速':page==='home'?'测速':'批量测速');
}
function stopBatch(){
 if(!batch)return;
 const previous=batch;
 batch=null;
 previous.controller.abort();
 for(const [name,ms] of previous.pending)showDelay(name,ms);
 paintBatch();
}
function cancelProbes(){
 stopBatch();
 probeSession.abort();probeSession=new AbortController();
 for(const [name,ms] of singles)showDelay(name,ms);
 singles.clear();
}
function resetTests(){
 cancelProbes();
 delays.clear();
}
async function test(n){
 if(delays.get(n)===-1)return;
 // A manual test takes ownership even when its page is still queued.
 // Do not retest it when the batch catches up after the manual test ends.
 batch?.queued.delete(n);
 const signal=probeSession.signal;
 singles.set(n,delays.get(n));
 showDelay(n,-1);
 let ms=FAILED_DELAY;
 try{
  const result=await invoke('plugin:mihomo|delay_proxy_by_name',{proxyName:n,testUrl:'https://cp.cloudflare.com/generate_204',timeout:8000,signal});
  if(Number.isSafeInteger(result.delay)&&result.delay>=0)ms=result.delay;
 }catch(error){
  if(error.status===409)ms=singles.get(n);
 }
 if(!signal.aborted){singles.delete(n);showDelay(n,ms)}
}
async function testPage(job,names,refill){
 const signal=job.controller.signal;
 let remaining=names.length;
 for(const n of names){
  job.pending.set(n,delays.get(n));
  showDelay(n,-1);
 }
 const response=await fetch('/api/ui/delays',{method:'POST',signal,
  headers:{'content-type':'application/json'},body:JSON.stringify(names)});
 if(!response.ok||!response.body)throw Error();
 const reader=response.body.getReader(),decoder=new TextDecoder();
 let rest='';
 try{
  while(batch===job){
   const {done,value}=await reader.read();
   if(batch!==job)return;
   if(done)break;
   const lines=(rest+decoder.decode(value,{stream:true})).split('\n');
   rest=lines.pop();
   for(const line of lines){
    const [i,ms,reason]=JSON.parse(line);
    if(!Number.isInteger(i)||i<0||i>=names.length||!job.pending.has(names[i])||!Number.isSafeInteger(ms)||ms<0)throw Error();
    job.pending.delete(names[i]);
    remaining--;
    showDelay(names[i],reason==='failed'?FAILED_DELAY:ms);
   }
   if(remaining>0&&job.pending.size<8)refill();
  }
  if(rest||remaining)throw Error();
 }finally{reader.releaseLock()}
}
function testAll(){
 if(batch)return stopBatch();
 const queued=new Set();
 for(const m of members()){
  if(m.kind!=='unresolved'&&canLocate(m.name)&&!singles.has(m.name))queued.add(m.name);
 }
 if(!queued.size)return notice(tr('没有可测速的节点'));
 const job=batch={controller:new AbortController(),pending:new Map(),queued};
 paintBatch();
 let active=0,total=0;
 // Allow two slow pages plus one draining the queue. Keep browser
 // connections free for navigation and the stop/reload controls.
 function refill(){
  if(batch!==job||active>=3||job.pending.size>=8)return;
  if(queued.size){
   const names=[];
   for(const name of queued){
    names.push(name);queued.delete(name);
    if(names.length===512)break;
   }
   total+=names.length;active++;
   testPage(job,names,refill).then(()=>{
    active--;refill();
   },()=>{
    if(batch===job){stopBatch();notice(tr('测速中断，已保留完成的结果'))}
   });
   return;
  }
  if(!active){batch=null;paintBatch();notice(tr("已完成 {0} 个节点的测速",total))}
 }
 refill();
}
async function patch(payload){
 if(!payload.mode)cancelProbes();
 await send('/api/ui/settings','PATCH',payload);
 if(!payload.mode)resetTests();
 await refresh();notice(tr('配置已保存'));
}
const importNotice=(message,n)=>notice(n?message+' · '+tr('已跳过 {0} 个无效或不兼容的节点',n):message);
const profilePath=id=>'/api/profiles/'+encodeURIComponent(id);
async function profileAction(a,id){
 const path=profilePath(id),wasActive=id===profiles.current;
 if(a==='update'&&wasActive)cancelProbes();
 let changed=a==='activate',skipped=0;
 if(a==='delete')await send(path,'DELETE');
 else if(a==='activate')await send(path+'/activate');
 else {const result=await send(path+'/update','POST',{});changed=result?.reloaded!==false&&wasActive;skipped=result?.skipped}
 if(a!=='activate')usageFailures.delete(id);
 if(changed){resetTests();groupName=''}
 if(a==='delete')await refresh();
 importNotice(({delete:tr('配置已删除'),activate:tr('配置已启用'),update:tr('配置已更新')})[a],skipped);
}
async function action(a,v){
 // Handle the sidebar shortcut before the page-specific editor dispatchers.
 if(a==='nightMode'||a==='nightShortcut'){
  const night=document.documentElement.classList.toggle('night');
  paintNight();
  try{await send('/api/night-mode','PUT',night)}
  catch{
   document.documentElement.classList.toggle('night',!night);
   paintNight();
   notice(tr('无法保存夜间模式设置'));
  }
  return;
 }
 if(a==='gameSetup'){if(runtime.protected)return action('security');await action('apps');return routingAction('appMode','games')}
 if(page==='chain'&&!runtime.protected&&Object.hasOwn(names,a)){
  if(a===page)return;
  if(changing!=='chain'&&chainDirty())return confirmAction(tr('放弃未保存的修改？'),tr('离开后将保留上次应用的链路。'),()=>{draftHops=null;return action(a,v)});
  draftHops=null;chainQuery='';chainDelay=null;chainLimit=100;
 }
 if(page==='apps'&&!runtime.protected&&Object.hasOwn(names,a)){
  if(a===page)return;
  if(changing!=='apps'&&appDirty())return confirmAction(tr('放弃未保存的修改？'),tr('离开后将保留上次应用的名单。'),()=>{draftApps=null;return action(a,v)});
  draftApps=null;exitDrafts={};editHelpers=false;appSearch='';
 }
 if(Object.hasOwn(names,a)){if(a==='home'&&info.mode==='global')groupName='GLOBAL';page=a;query='';limit=200;
  if(page!=='security')privacy=null;
  if(page!=='profiles')profiles={};
  if(page!=='connections'){connections=[];connectionRevision=undefined}
  if(page!=='rules'){rules=[];custom=null}
  if(page!=='logs'){logs=[];logRevision=undefined}
  if(page!=='home'&&page!=='nodes'){model={};groups=[]}
  document.querySelector('main').scrollTop=0;return refresh()}
 if(a==='cancel')return $('modal').close();
 if(a.startsWith('rule')&&page==='rules'&&!runtime.protected&&custom)return ruleAction(a,Number(v));
 if(a==='serviceInstall'||a==='serviceRemove')return changeService(a==='serviceInstall');
 if(a==='retryPrivacy')return startChange('privacy',()=>send('/api/privacy/restore','POST',{confirm:true}));
 if(a==='forgetPrivacy')return confirmAction(tr('取消自动恢复'),tr('解除后会取消自动恢复，重启内核并恢复原订阅和网络策略。'),()=>startChange('privacy',()=>send('/api/privacy','PUT',{enable:false,confirm:true})));
 if(a==='privacy')return privacyDialog();
 if(a==='blockHttp'&&page==='security'&&!privacy.active&&!changing){
  privacyDraft.blockHttp=!privacyDraft.blockHttp;
  $('blockHttp').setAttribute('aria-checked',String(privacyDraft.blockHttp));return;
 }
 if(page==='apps'&&changing==='apps')return notice(tr('正在应用配置，请稍后再操作'));
 if(page==='apps')return routingAction(a,v);
 if(page==='chain')return chainAction(a,v);
 if(a==='refresh')return refresh();
 if(a==='proxy'){
  const before=await get('/api/system-proxy');
  if(before.managed!==sys.managed){await refresh();return notice(tr('系统代理状态已变化，请重新操作'))}
  const toggle=async()=>{
   if(!before.managed&&!runtime.coreHealthy)await send('/api/core/start');
   const result=await send('/api/system-proxy',before.managed?'DELETE':'POST');
   await refresh();
   if(sys.managed===before.managed)throw Error(tr('系统代理状态未改变，请检查其他代理程序'));
   notice(result.managed?tr('系统代理已开启'):tr('已恢复原系统代理设置'));
  };
  if(!before.managed&&(before.pac||before.enabled))return confirmAction(tr('接管系统代理'),tr('Windows 已启用其他代理或 PAC。接管后，关闭时会恢复之前的设置。'),toggle);
  return toggle();
 }
 if(a==='mode'){
  if(info.mode===v)return;
  const buttons=[...document.querySelectorAll('.seg button')];
  const active=buttons.find(b=>b.classList.contains('active')),next=buttons.find(b=>b.dataset.value===v);
  if(active&&next){
   const offset=active.getBoundingClientRect().left-next.getBoundingClientRect().left;
   active.classList.remove('active');next.classList.add('active');
   next.parentElement.style.setProperty('--from',offset+'px');next.parentElement.classList.add('sliding');
  }
  groupName='';return patch({mode:v});
 }
 if(a==='group'){groupName=v;query='';limit=200;render();enter($('list'),[{opacity:.3,transform:'translateY(5px)'},{opacity:1,transform:'translateY(0)'}]);return}
 if(a==='pick'||a==='auto'){
  const g=group();await invoke('switch_proxy_node',{groupName:g.name,proxyName:v||g.now,unfix:a==='auto'});
  try{
   const choice=await get('/api/core/groups/'+encodeURIComponent(g.name)+'/selection');
   if(!choice.now||!g.members.some(m=>m.name===choice.now))throw Error();
   g.now=choice.now;g.fixed=choice.fixed||null;
  }catch{await readNodes()}
  if(group()===g)paintSelection(g);else render();
  enter(document.querySelector('.node.selected'),[{transform:'scale(.975)'},{transform:'scale(1)'}],200);if(a==='pick'&&group()?.now!==v)notice(tr('内核当前选择为 ')+group()?.now);return;
 }
 if(a==='restart'){cancelProbes();await invoke('restart_core');resetTests();return refresh()}
 if(a==='autostart'){
  cfg.autostart=await send('/api/autostart','PUT',!cfg.autostart);
  document.querySelector('[data-action=autostart]')?.setAttribute('aria-checked',String(cfg.autostart));
  return;
 }
 if(a==='option'){
  const next=!cfg[v];
  document.querySelector('[data-action=option][data-value="'+v+'"]')?.setAttribute('aria-checked',String(next));
  return patch({[v]:next});
 }
 if(a==='ports')return dialog(tr('监听端口'),field('port','HTTP',cfg.port)+field('socks-port','SOCKS',cfg['socks-port'])+field('mixed-port',tr('混合端口'),cfg['mixed-port'])+`<small>${tr('填 0 可关闭对应端口。')}</small>`,tr('保存'),async data=>{
  const ports=Object.fromEntries([...data].map(([k,x])=>[k,Number(x)])),used=Object.values(ports).filter(Boolean);
  if(!ports.port&&!ports['mixed-port'])throw Error(tr('请保留 HTTP 或混合端口'));
  if(used.includes(9090)||used.includes(Number(location.port))||new Set(used).size!==used.length)throw Error(tr('端口重复或与管理端口冲突'));
  await patch(ports);
 });
 if(a==='close'||a==='clear')return confirmAction(names[page],a==='close'?tr('断开全部活动连接？'):tr('清空当前内核日志？'),async()=>{
  if(a==='close')await send('/api/core/connections/close','DELETE');else await send('/api/logs/clear');await refresh();
 });
 if(a==='plan')return editPlan(profiles.items.find(p=>p.uid===v));
 if(a==='delete')return confirmAction(tr('删除配置'),tr('删除后无法恢复，确定继续？'),()=>profileAction(a,v));
 if(a==='activate'||a==='update')return startChange(a,()=>profileAction(a,v));
 if(a==='import'||a==='local'){
  const remote=a==='import';
  return dialog(remote?tr('添加订阅'):tr('本地配置'),`<label>${tr('名称')}<input name="name" placeholder="${tr('选填')}"></label>`+(remote?`<label>${tr('订阅链接')}<input name="url" type="url" required autocomplete="off" spellcheck="false" placeholder="https://"></label><small>${tr('外部订阅必须使用 HTTPS，仅本机回环地址允许 HTTP')}</small><label class="subscriptionProxy"><input type="checkbox" name="selfProxy">${tr('通过本机 Meow 下载和更新')}</label><small>${tr('遵循当前分流规则，代理不可用时停止下载。')}</small>`:`<label>${tr('选择配置文件')}<input name="file" type="file" accept=".yml,.yaml,.txt,.conf,.json,.b64"></label><label>${tr('或粘贴配置和节点链接')}<textarea name="content" autocomplete="off" spellcheck="false"></textarea></label><small>${tr('支持 Clash YAML、Base64、节点链接和 SIP008。sing-box JSON 仅导入兼容的节点，不导入路由、DNS 和监听设置。')}</small>`),tr('导入'),async data=>{
   const payload={name:data.get('name').trim(),option:{with_proxy:false}};
   if(remote){const url=new URL(data.get('url'));if(!/^https?:$/.test(url.protocol))throw Error(tr('需要 HTTP 或 HTTPS 链接'));payload.url=url.href;payload.name||=url.hostname;if(data.get('selfProxy'))payload.option.self_proxy=true}
   else{const f=data.get('file');payload.content=f.size?await f.text():data.get('content').trim();if(!payload.content)throw Error(tr('请选择文件或粘贴配置'));payload.name||=f.name||tr('本地配置')}
   startChange('import',async()=>{
    const result=await send('/api/profiles','POST',payload);
    importNotice(tr('已导入，请选择要启用的配置'),result?.skipped);
   });
  });
 }
}
document.addEventListener('click',e=>{
 const b=e.target.closest('[data-action]');if(!b||busy)return;
 const {action:a,value:v}=b.dataset;
 if(changing&&(writes.has(a)||/^(hop|resetChain|rule[A-Z])/.test(a)))return notice(tr('正在应用配置，请稍后再操作'));
 if(tunBusy()&&/^rule[A-Z]/.test(a))return notice(tr('TUN 正在切换，请稍后再更改内核配置'));
 if(runtime.protected&&['tun','forgetTun','mode','restart','saveApps','applyChain','stopChain','activate','ports','option','pick','auto','batch','delay','release'].includes(a))return notice(tr('请先在「安全」中关闭本次网络保护'));
 if(a==='language')return chooseLanguage();
 // Paging is local and synchronous. A global pending state would restyle
 // every button on the page, including the cards that were just retained.
 if(a==='more'){limit+=200;return page==='nodes'?appendNodes():appendTable()}
 if(a==='checkVersion')return void checkVersion(true);
 if(['repository','release','manualRelease'].includes(a))return void openRelease(a);
 if(a==='snooze'){updates.snoozed=true;return paintUpdates()}
 if(a==='tunService'||(a==='tun'&&!tun.enable&&tun.admin===false&&!tun.service)){
  if(!changing&&!tunBusy())return void run(serviceDialog);
  return notice(tr('正在应用配置，请稍后再操作'));
 }
 if(a==='tun'||a==='forgetTun')return void switchTun(a==='tun'&&!tun.enable);
 if(tunBusy()&&['privacy','mode','restart','saveApps','applyChain','stopChain','activate','update','ports','option','delete','import','local','proxy'].includes(a))return notice(tr('TUN 正在切换，请稍后再更改内核配置'));
 if(a==='dnsTest')return void testDns();
 if(a==='securePick')return void pickSecure();
 if(a==='previewPair')return void previewDraft();
 if(a==='probeChain')return void probeChain();
 if(a==='delay')return void test(v);
 if(a==='batch')return void testAll();
 run(()=>action(a,v));
});
document.addEventListener('input',e=>{
 if(e.target.id==='privacyDeny')privacyDraft.deny=e.target.value;
 if(e.target.id==='chainSearch'){chainQuery=e.target.value;chainLimit=100;paintChainChoices()}if(e.target.id==='search'){query=e.target.value;limit=200;renderList()}});
document.addEventListener('change',e=>{
 if(e.target.id==='privacyDns')return chooseDns(e.target);
 if(e.target.id==='privacyNode'){
  privacyDraft.node=e.target.value;
  if($('secureResult'))$('secureResult').textContent=tr('仅测试加密节点，不会切换当前连接。');
 }
 if(e.target.id==='acceleratorMode')return changeAccelerator(e.target);
 if(e.target.id==='stack'){
 if(runtime.protected){e.target.value=cfg.tun?.stack||'system';return notice(tr('请先在「安全」中关闭本次网络保护'))}
 if(changing){e.target.value=cfg.tun?.stack||'system';return notice(tr('正在应用配置，请稍后再操作'))}
 if(tunBusy()){e.target.value=cfg.tun?.stack||'system';return notice(tr('TUN 正在切换，请稍后再更改协议栈'))}
 run(()=>patch({tun:{stack:e.target.value}}));
}});
$('view').innerHTML=empty(tr('正在启动 Meow 内核…'));
run(refresh);
void readTransfer();
updates.timer=setTimeout(()=>checkVersion(),1800);
window.addEventListener('online',()=>{if(updates.error)void checkVersion()});
async function poll(){
 if(busy||changing||polling||document.hidden||$('modal').open)return;
 polling=true;
 const current=page,revision=viewRevision;
 const stale=()=>busy||changing||current!==page||revision!==viewRevision||document.hidden;
 try{
  if(current==='connections'&&runtime.coreHealthy){
   const suffix=connectionRevision?'?revision='+encodeURIComponent(connectionRevision):'';
   const data=await get('/api/ui/connections'+suffix);
   if(stale())return;
   syncWarning(data.compatWarning);
   traffic(data);
   if(data.connections)renderList();
   return;
  }
  const state=await invoke('get_runtime_state',{...runtimeOptions(),sample:true});
  if(stale())return;
  if(state.core!==runtime.core||state.coreHealthy!==runtime.coreHealthy||state.protected!==runtime.protected||state.restoreError!==runtime.restoreError||state.disconnected!==runtime.disconnected)return void run(refresh);
  syncWarning(state.compatWarning);
  if(page==='home'){
   if(!runtime.protected&&!tunRequest&&!tunBusy()&&tun.accelerator&&['active','mode','error'].some(k=>state.accelerator[k]!==tun.accelerator[k]))return void run(refresh);
   if(state.proxy&&['managed','enabled','pac','server'].some(k=>state.proxy[k]!==sys[k])){
    sys=state.proxy;$('proxy').innerHTML=control();paintTun();
   }
   if(state.traffic){traffic(state.traffic);stats()}
  }else if(page==='logs'&&acceptLogs(state))renderList();
 }catch(e){
  if(stale())return;
  if(current==='connections'&&runtime.coreHealthy)return void run(refresh);
  $('warning').hidden=false;$('warning').textContent=clean(tr(e.message));
 }
 finally{polling=false}
}
let pollTimer;
function schedulePoll(){
 clearInterval(pollTimer);
 if(!document.hidden)pollTimer=setInterval(poll,2500);
}
schedulePoll();
document.addEventListener('visibilitychange',()=>{
 schedulePoll();
 if(!document.hidden){last=null;void poll()}
});
})();
