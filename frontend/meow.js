(() => {
'use strict';
const {tr,languages,known}=window.MeowLanguages;
const {invoke,get,send}=window.__MEOW__, $=id=>document.getElementById(id);
const esc=v=>String(v??'').replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
const clean=v=>String(v??'').replace(/https?:\/\/\S+/gi,tr('[链接已隐藏]')).replace(/(token|password|secret)\s*[:=]\s*\S+/gi,'$1=***');
const pageTitles=()=>({home:tr('概览'),nodes:tr('代理节点'),profiles:tr('订阅'),apps:tr('应用分流'),connections:tr('连接'),rules:tr('规则'),logs:tr('日志'),settings:tr('设置')});
let names=pageTitles();
const paths={
 globe:'M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0ZM2 12h20M12 2c-5 5-5 15 0 20 5-5 5-15 0-20Z',
 download:'M12 3v12m-5-5 5 5 5-5M4 16v4h16v-4',
 home:'M3 10 12 3 21 10V21H15V14H9V21H3Z',
 nodes:'M3 6h18v5H3zM3 15h18v5H3zM7 8.5h1M7 17.5h1',
 apps:'M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM17 14v6M14 17h6',
 profiles:'M4 5a15 15 0 0 1 15 15M4 11a9 9 0 0 1 9 9M6 18a1 1 0 1 0 0 .1',
 connections:'M9 15l6-6M6 12l-2 2a4.2 4.2 0 0 0 6 6l4-4M18 12l2-2a4.2 4.2 0 0 0-6-6l-4 4',
 rules:'M4 5h16M4 12h16M4 19h16M8 3v4M16 10v4M10 17v4',
 logs:'M5 3h10l4 4v14H5zM9 10h6M9 14h6M9 18h3',
 settings:'M10 3h4l1 2 3 1 2 3-1 3 1 3-2 3-3 1-1 2h-4l-1-2-3-1-2-3 1-3-1-3 2-3 3-1zM15 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0',
 power:'M12 3v9M7 6a8 8 0 1 0 10 0',tun:'M12 2 3 6v5q0 7 9 11 9-4 9-11V6Z M8 12l3 3 5-6',
 speed:'M3 18a10 10 0 1 1 18 0H3ZM12 14l5-6',more:'M9 6l6 6-6 6',refresh:'M20 10a8 8 0 1 0-1 7M20 4v6h-6',add:'M12 4v16M4 12h16'
};
const icon=k=>`<svg class="ico" aria-hidden="true" viewBox="0 0 24 24"><path d="${paths[k]}"/></svg>`;
const art=`<svg class="art" viewBox="0 0 540 230" preserveAspectRatio="xMaxYMax slice" aria-hidden="true">
<circle cx="438" cy="72" r="37" fill="#ffdbac"/><path fill="#fff" opacity=".5" d="M348 84q12-9 25-8 16-20 37-3 21-4 34 11z"/>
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
let page='home',info={},sys={},tun={},runtime={},model={},groups=[],groupName='',profiles={},rules=[],connections=[],logs=[],cfg={},query='',busy=false,polling=false,timer,batch=0;
const delays=new Map(), group=()=>groups.find(g=>g.name===groupName)||groups[0];
const notice=(t,source='')=>{clearTimeout(timer);$('toast').dataset.source=source;$('toast').textContent=clean(t);$('toast').hidden=false;$('toast').classList.remove('leaving');
 timer=setTimeout(()=>{$('toast').classList.add('leaving');timer=setTimeout(()=>$('toast').hidden=true,165)},4250)};
const searching=s=>String(s).toLowerCase().includes(query.trim().toLowerCase());
function translateShell(){
 names=pageTitles();
 $('nav').innerHTML=Object.keys(names).slice(0,-1).map(k=>btn(k,icon(k)+names[k])).join('');
 $('settings').innerHTML=icon('settings')+names.settings;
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
  translateShell();status();render();
  notice(tr('语言已切换'));
 });
}

const currentVersion=document.querySelector('meta[name="clash-meow-version"]').content;
const updates={checking:false,latest:'',error:'',checked:0,snoozed:false,timer:0};
function updatePanel(){
 return `<div class="table preferences"><div class="line">
  <div class="tools"><span class="tile">${icon('download')}</span><div><div class="versionTitle"><strong>Clash Meow</strong> <span class="pill">v${esc(currentVersion)}</span></div>
  <small id="checkStatus" role="status"></small></div></div>
  <div class="tools"><button data-action="release" class="primary" hidden>${tr('前往下载')}</button>
  <button data-action="checkVersion">${icon('refresh')}${tr('检查更新')}</button></div></div>
  <div class="line"><div class="tools"><span class="tile">${icon('globe')}</span>${tr('界面语言')}</div>
  ${btn('language',languages[document.documentElement.lang]+icon('more'))}</div></div>`;
}
function paintUpdates(){
 const available=!!updates.latest;
 const headline=tr('发现新版本 {0}','v'+updates.latest);
 $('settings').classList.toggle('hasUpdate',available);
 const banner=$('updateBanner');
 const show=available&&!updates.snoozed&&page!=='settings';
 banner.hidden=!show;
 if(show){
  banner.innerHTML=`<div class="tools">${icon('download')}<strong>${esc(headline)}</strong></div><div class="tools">${btn('snooze',tr('稍后提醒'),'','flat')}${btn('release',tr('前往下载'),'','primary')}</div>`;
 }
 const status=$('checkStatus');
 if(!status)return;
 if($('toast').dataset.source==='updates')$('toast').hidden=true;
 const check=document.querySelector('[data-action=checkVersion]');
 check.disabled=updates.checking;
 check.setAttribute('aria-busy',String(updates.checking));
 document.querySelector('.preferences [data-action=release]').hidden=!available;
 const time=updates.checked?new Date(updates.checked).toLocaleTimeString(document.documentElement.lang,{hour:'2-digit',minute:'2-digit'}):'';
 status.textContent=updates.checking?tr('正在检查更新…'):updates.error?tr(updates.error):available?headline:
  time?tr('已是最新版本')+' · '+time:tr('启动时自动检查正式版');
 status.className=updates.error?'checkError':available?'newVersion':'';
}
async function checkVersion(manual=false){
 if(updates.checking)return;
 clearTimeout(updates.timer);
 updates.checking=true;updates.error='';paintUpdates();
 try{
  const result=await send('/api/updates/check','POST',null);
  if(result?.current!==currentVersion||typeof result.available!=='boolean'||!result.latest)throw Error();
  updates.latest=result.available?result.latest:'';
  updates.snoozed=false;
  updates.checked=Date.now();
  if(manual&&!updates.latest&&page!=='settings')notice(tr('已是最新版本'),'updates');
 }catch(e){
  updates.error=known(e.message)?e.message:'检查更新失败，请检查网络后重试';
  if(manual&&page!=='settings')notice(tr(updates.error),'updates');
 }finally{
  updates.checking=false;paintUpdates();
  updates.timer=setTimeout(()=>checkVersion(),updates.error?30*60*1000:6*60*60*1000);
 }
}
async function openRelease(){
 try{await send('/api/updates/open','POST',null)}
 catch{notice(tr('无法打开默认浏览器，请在 GitHub 查看发布页'))}
}
function status(){
 $('core').textContent=runtime.coreHealthy?tr('Meow 内核运行中'):tr('内核未就绪');
 $('dot').className=runtime.coreHealthy?'online':'';
 $('warning').hidden=runtime.coreHealthy;
 $('warning').textContent=clean(tr(runtime.coreFailure?.detail)||tr('内核未启动，请检查端口或在设置中重新启动。'));
}
async function readNodes(){
 model=await invoke('get_proxy_view');
 groups=model.groups.filter(g=>!g.hidden);
 if(model.global) info.mode==='global'?groups.unshift(model.global):groups.push(model.global);
 groupName=group()?.name||'';
}
function control(){
 const other=!sys.managed&&(sys.enabled||sys.pac);
 return art+`<div><div class="eyebrow"><i class="dot ${sys.managed?'online':''}"></i>${tr('系统代理')}</div>
 <h2>${sys.managed?tr('系统代理已开启'):other?tr('其他代理正在运行'):tr('系统代理已关闭')}</h2>
 <p>${other?tr('接管前会请求确认'):tr('127.0.0.1 · 端口 ')+(info.mixed_port||info.port||tr('未配置'))}</p></div>
 ${btn('proxy',icon('power')+(sys.managed?tr('关闭代理'):other?tr('接管代理'):tr('开启代理')),'',sys.managed?'on':'')}`;
}
let last,history=[];
function traffic(data){
 const now=performance.now(),d=data.downloadTotal||0,u=data.uploadTotal||0;
 const rate=(x,y)=>last?Math.max(0,(x-y)*1000/(now-last.time)):0;
 history.push([rate(d,last?.d),rate(u,last?.u)]);history=history.slice(-45);last={time:now,d,u};
 connections=data.connections||[];
 if($('stats'))stats();
}
function stats(){
 const peak=Math.max(1024,...history.flat()),values=history.at(-1)||[0,0];
 const metrics=[tr('下载'),tr('上传')].map((t,i)=>{
  const v=values[i]/1024;
  return `<div class="metric"><small><b class="${i?'up':'down'}">${i?'↑':'↓'}</b>${t}</small>${(v>=1024?v/1024:v).toFixed(1)} <span>${v>=1024?'MB':'KB'}/s</span></div>`;
 }).join('');
 const lines=['#129b86','#e9a056'].map((color,i)=>{
  const pts=history.map((v,j)=>`${(45-history.length+j)*10},${61-v[i]/peak*55}`).join(' ');
  return `<polyline points="0,61 ${pts}" fill="none" stroke="${color}" stroke-width="2" vector-effect="non-scaling-stroke"/>`;
 }).join('');
 $('stats').innerHTML=`<div class="row"><h3>${tr('实时流量')}</h3>${btn('connections',connections.length+tr(' 个连接'),'','num')}</div><div class="split">${metrics}</div><svg class="chart" viewBox="0 0 440 67" preserveAspectRatio="none"><path d="M0 10H440M0 36H440M0 61H440" stroke="#e2ecea" stroke-dasharray="4 4"/>${lines}</svg>`;
}
const infoNode=n=>/流量|到期|过期|重置|官网|剩余|有效期|套餐/.test(n);
function region(n){
 const codes={HK:/香港|港[台区]|🇭🇰/i,TW:/台湾|台北|🇹🇼/,JP:/日本|东京|大阪|🇯🇵/,SG:/新加坡|狮城|🇸🇬/,US:/美国|洛杉矶|美國|🇺🇸/,KR:/韩国|首尔|🇰🇷/,GB:/英国|伦敦|🇬🇧/,DE:/德国|🇩🇪/,FR:/法国|🇫🇷/,CA:/加拿大|🇨🇦/,AU:/澳大利亚|澳洲|🇦🇺/};
 return Object.keys(codes).find(c=>codes[c].test(n)||new RegExp('\\b'+c+'\\b','i').test(n))||icon('nodes');
}
function members(){
 let list=(group()?.members||[]).filter(m=>searching(m.name));
 if(page==='home')list=list.filter(m=>!infoNode(m.name)&&!['REJECT','REJECT-DROP'].includes(m.name)).sort((a,b)=>Number(b.name===group().now)-Number(a.name===group().now)).slice(0,6);
 return list;
}
function nodes(){
 const g=group(),list=members();
 if(!g||!groups.some(item=>item.members.some(m=>m.kind==='node'&&!['DIRECT','REJECT','REJECT-DROP','PASS','COMPATIBLE'].includes(m.name))))return `<div class="card empty">${tr('暂无可用节点，请先导入并启用订阅或本地配置。')}<br>`+btn('profiles',tr('管理订阅'),'','flat')+'</div>';
 if(!list.length)return empty(tr('没有匹配的节点'));
 return '<div class="grid">'+list.map(m=>{
  const n=m.name,r=model.records[n],selected=g.now===n,ms=delays.has(n)?delays.get(n):r?.history?.at(-1)?.delay;
  const label=ms===-1?tr('测速中'):ms===0?tr('超时'):ms?ms+' ms':icon('speed')+tr('测速');
  return `<div class="node ${selected?'selected':''}"><button class="pick" data-action="pick" data-value="${esc(n)}" title="${esc(n)}"><span class="flag">${region(n)}</span><div><strong>${esc(n)}</strong><small>${selected?tr('✓ 已选 · '):''}${esc(r?.type||tr('策略组'))}</small></div></button>${infoNode(n)||['DIRECT','REJECT'].includes(n)?'':btn('delay',label,n,'delay '+(ms===0?'bad':ms>300?'slow':''))}</div>`;
 }).join('')+'</div>';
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
function tunLabel(){
 if(tunBusy())return tun.pending?tr('正在启动虚拟网卡…'):tr('正在关闭虚拟网卡…');
 if(tun.enable)return tr('已启用 · 下次启动自动恢复');
 if(tun.saved)return tr('恢复失败，请重试或取消自动恢复');
 return tun.admin?tr('开启后下次启动自动恢复'):tr('开启需管理员权限');
}
function paintTun(){
 const el=$('tunSwitch');
 if(!el)return;
 const pending=tunBusy();
 el.setAttribute('aria-busy',String(pending));
 el.setAttribute('aria-checked',String(!!tun.enable));
 el.dataset.target=String(pending?tun.pending:tun.enable);
 el.disabled=pending;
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
  tunTimer=setTimeout(check,360);
 }
 if(!tunBusy()&&tun.error&&(wasPending||tun.saved))notice(tr(tun.error));
}
async function switchTun(enable){
 if(tunBusy()||tunRequest)return;
 const previous=tun;
 tunRequest=true;tunRevision++;
 tun={...tun,pending:enable,error:null};paintTun();
 try{
  const data=await send('/api/core/tun','PUT',{enable});
  tunRequest=false;updateTun(data);
  if(data.enable!==enable)throw Error(tr('TUN 状态与设置不一致'));
  if(!enable&&!previous.enable)notice(tr('已取消启动时恢复 TUN'));
 }catch(e){
  tunRequest=false;
  try{updateTun(await get('/api/core/tun'))}catch{updateTun(previous)}
  notice(tr(e.message));
 }
}

function home(){
 return `<div class="hero"><div class="card scene" id="proxy">${control()}</div><div class="card stats" id="stats"></div></div>
 <div class="controls"><div class="card row"><div class="tools"><span class="tile">${icon('rules')}</span><h3>${tr('代理模式')}</h3></div><div class="seg">${['rule','global','direct'].map((m,i)=>btn('mode',[tr('规则'),tr('全局'),tr('直连')][i],m,m===info.mode?'active':'')).join('')}</div></div>
 <div class="card row" id="tunCard"><div class="tools"><span class="tile">${icon('tun')}</span><div><h3>${tr('TUN 模式')}</h3><small id="tunLabel" role="status">${tunLabel()}</small><button hidden id="tunForget" class="flat" data-action="forgetTun">${tr('取消自动恢复')}</button></div></div><button id="tunSwitch" class="switch" role="switch" aria-label="${tr('TUN 模式')}" aria-checked="${!!tun.enable}" data-action="tun"></button></div></div>
 <div class="row section"><div class="tools"><h2>${tr('快捷节点')}</h2><span class="pill ellipsis">${esc(group()?.name||tr('暂无策略组'))}</span></div><div class="tools">${btn('batch',icon('speed')+tr('测速'))}${btn('nodes',tr('全部节点')+icon('more'),'','flat')}</div></div><div id="list">${nodes()}</div>`;
}
function listing(){
 if(page==='nodes'||page==='home')return nodes();
 if(page==='logs')return '<div class="card log">'+esc(logs.filter(searching).slice(-400).reverse().join('\n')||tr('暂无日志'))+'</div>';
 if(page==='rules'){
  const rows=rules.map((r,i)=>[i+1,r.type,r.payload||'—',r.proxy]).filter(r=>searching(r.join(' ')));
  return '<div class="table">'+[[tr('序号'),tr('类型'),tr('匹配内容'),tr('目标')],...rows.slice(0,limit)].map(r=>'<div class="rule">'+r.map(v=>'<span>'+esc(v)+'</span>').join('')+'</div>').join('')+'</div>'+(rows.length>limit?btn('more',tr("加载更多 · 共 {0} 条",rows.length),'','flat'):'');
 }
 if(page==='connections'){
  const items=connections.map(c=>[c.metadata?.host||c.metadata?.destinationIP||tr('未知地址'),c.metadata?.destinationPort,c.metadata?.network,c.chains?.join(' → '),c.rule,c.metadata?.process||c.process||'']).filter(r=>searching(r.join(' ')));
  return items.length?'<div class="table">'+items.slice(0,limit).map(([host,port,net,chain,rule,process])=>`<div class="line"><div><p>${esc(host)}:${esc(port)}</p><small>${process?esc(process)+' · ':''}${esc(net)} · ${esc(rule)}</small></div><div class="ellipsis">${esc(chain)}</div></div>`).join('')+'</div>'+(items.length>limit?btn('more',tr('加载更多'),'','flat'):''):empty(tr('暂无匹配的连接'));
 }
}
let limit=200;
function renderList(){if($('list'))$('list').innerHTML=listing()}
const field=(key,name,value)=>`<label>${name}<input type="number" min="0" max="65535" required name="${key}" value="${Number(value)||0}"></label>`;

const modeTitles=()=>({
 off:[tr('关闭'),tr('所有应用沿用当前代理模式')],
 whitelist:[tr('白名单'),tr('仅选中的应用使用 Clash，其他应用直连')],
 blacklist:[tr('黑名单'),tr('选中的应用直连，其他应用使用 Clash')]
});
let appModes=modeTitles();
let savedApps={mode:'off',whitelist:[],blacklist:[]},draftApps=null,runningApps=[],appSearch='';
const appDirty=()=>draftApps&&JSON.stringify(savedApps)!==JSON.stringify(draftApps);
const activeNames=()=>draftApps[draftApps.mode]||[];
function appHint(){
 if(info.mode==='direct')return tr('当前为直连模式，所有应用均直连。请在概览切换到规则或全局模式。');
 if(!sys.managed&&!tun.enable)return tr('当前未开启系统代理或 TUN。名单仅作用于已接入 Meow 的连接。');
 return info.mode==='global'?tr('使用 Clash 的应用会通过全局策略组选定的出口连接。'):tr('使用 Clash 的应用会继续按订阅规则分流。');
}
function appsView(){
 const mode=draftApps.mode;
 const cards=Object.entries(appModes).map(([key,[title,desc]])=>
  `<button data-action="appMode" data-value="${key}" class="appMode" aria-pressed="${key===mode}"><span class="row"><strong>${title}</strong><i></i></span><small>${desc}</small></button>`).join('');
 const help=`<div class="routeHint">${appHint()}<small>${tr('按实际联网的 .exe 文件名匹配，同名进程共用一条规则。没有使用系统代理的应用可通过 TUN 接入。')}</small></div>`;
 if(mode==='off')return `<div class="appModes">${cards}</div><div class="card appIntro"><div class="tile">${icon('apps')}</div><h2>${tr('选择一种分流模式')}</h2><p>${tr('白名单和黑名单各自保存。关闭应用分流会保留两份名单。')}</p></div>${help}`;
 return `<div class="appModes">${cards}</div>
 <div class="card appSelected"><div class="row"><div class="tools"><h3>${appModes[mode][0]}</h3><span class="pill" id="appCount"></span></div>
 <div class="tools">${btn('clearApps',tr('清空'),'','flat')}${btn('manualApp',tr('手动输入'))}${btn('chooseApps',icon('add')+tr('选择程序'))}</div></div>
 <input id="appFiles" type="file" multiple accept=".exe" hidden><div id="pickedApps"></div></div>
 <div class="row section"><h2>${tr('正在运行的应用')}</h2><div class="tools"><input id="appSearch" type="search" placeholder="${tr('搜索进程名')}" value="${esc(appSearch)}">${btn('reloadApps',icon('refresh')+tr('刷新'))}</div></div>
 <div id="runningApps"></div>${help}`;
}
function updateAppList(){
 if(page!=='apps'||!draftApps)return;
 const dirty=!!appDirty();
 $('actions').innerHTML=`<span class="muted">${dirty?tr('尚未应用 · 保存后会重启内核'):tr('当前 · ')+appModes[savedApps.mode][0]}</span>`+
  (dirty?btn('resetApps',tr('撤销')):'')+`<button class="primary" data-action="saveApps" ${dirty?'':'disabled'}>${tr('保存并应用')}</button>`;
 if(!$('pickedApps'))return;
 const names=activeNames(),chosen=new Set(names);
 $('appCount').textContent=names.length+tr(' 个应用');
 $('pickedApps').innerHTML=names.length?names.map(n=>btn('toggleApp',`<span class="ellipsis">${esc(n)}</span><b>×</b>`,n,'appChip')).join(''):
  `<small>${draftApps.mode==='whitelist'?tr('白名单为空，应用后所有应用都将直连。'):tr('黑名单为空，所有应用沿用当前代理模式。')}</small>`;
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
 draftApps[draftApps.mode]=[...next].sort();updateAppList();
}
async function loadRunningApps(){
 try{runningApps=await get('/api/running-apps')}
 catch{runningApps=[];notice(tr('无法获取进程列表，仍可手动添加应用'))}
}
async function saveApps(){
 const save=async()=>{
  savedApps=await send('/api/app-routing','PUT',draftApps);
  draftApps=structuredClone(savedApps);
  await refresh();notice(tr('已应用 · ')+appModes[savedApps.mode][0]);
 };
 if(draftApps.mode==='whitelist'&&!activeNames().length)
  return confirmAction(tr('白名单为空'),tr('保存后所有应用都将直连。确定继续？'),save);
 await save();
}
function routingAction(a,v){
 switch(a){
  case 'appMode': draftApps.mode=v;appSearch='';return render();
  case 'reloadApps': return loadRunningApps().then(updateAppList);
  case 'toggleApp': {
   const names=activeNames(),idx=names.indexOf(v);
   if(idx===-1)return addApps([v]);
   names.splice(idx,1);return updateAppList();
  }
  case 'clearApps': draftApps[draftApps.mode]=[];return updateAppList();
  case 'chooseApps': return $('appFiles').click();
  case 'manualApp': return dialog(tr('手动添加应用'),`<label>${tr('进程文件名')}<input name="exe" placeholder="${tr('例如 chrome.exe')}" required maxlength="255" autocomplete="off"></label><small>${tr('应用未启动时也可以添加，按文件名匹配。')}</small>`,tr('添加'),data=>addApps([data.get('exe')]));
  case 'resetApps': draftApps=structuredClone(savedApps);appSearch='';return render();
  case 'saveApps': return saveApps();
 }
}
document.addEventListener('input',e=>{
 if(e.target.id==='appSearch'){appSearch=e.target.value;updateAppList()}
});
document.addEventListener('change',e=>{
 if(e.target.id==='appFiles'&&!busy&&draftApps?.mode!=='off'){
  addApps([...e.target.files].map(file=>file.name));e.target.value='';
 }
});

function settings(){
 return '<div class="stack">'+updatePanel()+'<div class="table">'+[['port',tr('HTTP 端口')],['socks-port',tr('SOCKS 端口')],['mixed-port',tr('混合端口')]].map(([k,t])=>`<div class="line">${t}<strong>${cfg[k]||tr('关闭')}</strong></div>`).join('')+
 `<div class="line">${tr('本地监听端口')}${btn('ports',tr('修改端口'))}</div></div><div class="table">`+
 [['unified-delay',tr('统一延迟'),tr('预热连接后再测量响应时间')],['tcp-concurrent',tr('TCP 并发连接'),tr('同时尝试多个解析地址')],['vision-preconnect',tr('Vision 预连接'),tr('提前连接刚用过的节点，加快连续访问，会增加少量流量')]].map(([k,t,s])=>`<div class="line"><div>${t}<small>${s}</small></div><button role="switch" class="switch" data-action="option" data-value="${k}" aria-label="${t}" aria-checked="${!!cfg[k]}"></button></div>`).join('')+
 `<div class="line">${tr('TUN 协议栈')}<select id="stack">${['system','gvisor','mixed'].map(s=>`<option ${cfg.tun?.stack===s?'selected':''}>${s}</option>`).join('')}</select></div></div><small>${tr('更改配置会重启内核，现有连接可能中断。')}</small></div>`;
}
function render(){
 $('heading').textContent=names[page];
 document.querySelectorAll('aside button').forEach(b=>b.classList.toggle('active',b.dataset.action===page));
 let actions='',html='';
 if(page==='home'){html=home();actions=btn('apps',icon('apps')+tr('应用分流 · ')+appModes[savedApps.mode][0],'','routeLink')+btn('refresh',icon('refresh')+tr('刷新状态'))}
 else if(page==='apps'){html=appsView()}
 else if(page==='settings'){actions=btn('restart',icon('refresh')+tr('重启内核'));html=settings()}
 else if(page==='profiles'){
  actions=btn('local',tr('本地配置'))+btn('import',icon('add')+tr('添加订阅'),'','primary');
  html='<div class="stack">'+profiles.items.map(p=>{
   const active=p.uid===profiles.current;
   return `<div class="card row"><div class="tools"><span class="tile">${icon('profiles')}</span><div class="ellipsis"><strong>${esc(p.name)}</strong><small>${p.type==='remote'?tr('远程订阅'):tr('本地配置')}</small></div></div><div class="tools">${active?`<span class="pill">${tr('使用中')}</span>`:btn('activate',tr('启用'),p.uid)}${p.type==='remote'?btn('update',tr('更新'),p.uid):''}${active?'':btn('delete',tr('删除'),p.uid,'danger')}</div></div>`;
  }).join('')+'</div>';
  if(!profiles.items.length)html=empty(tr('请添加订阅或导入本地配置'));
 }else{
  actions=btn('refresh',icon('refresh')+tr('刷新'));
  if(page==='nodes'){
   actions+=btn('batch',icon('speed')+tr('批量测速'),'','primary');
   html='<div class="groups">'+groups.map(g=>btn('group','<span class="ellipsis">'+esc(g.name)+'</span>',g.name,g===group()?'active':'')).join('')+'</div>';
  }
  if(page==='connections')actions+=btn('close',tr('断开全部'));
  if(page==='logs')actions+=btn('clear',tr('清空日志'));
  html+=`<div class="filter"><input type="search" id="search" placeholder="${tr('搜索')}${names[page]}" value="${esc(query)}"><span class="muted">${page==='nodes'?tr('当前选择 · ')+esc(group()?.now||tr('无')):page==='rules'?rules.length+tr(' 条规则'):''}</span>${page==='nodes'&&group()?.fixed?btn('auto',tr('恢复自动选择')):''}</div><div id="list">${listing()}</div>`;
 }
 $('actions').innerHTML=actions;$('view').innerHTML=html;
 if(page==='apps')updateAppList();
 if($('stats'))stats();
 paintTun();paintUpdates();animateView();
}
async function refresh(){
 runtime=await invoke('get_runtime_state');status();
 const revision=tunRevision;
 const [nextInfo,nextSys,nextTun]=await Promise.all([get('/api/clash-info'),get('/api/system-proxy'),tunRequest?null:get('/api/core/tun')]);
 info=nextInfo;sys=nextSys;
 if(nextTun&&!tunRequest&&revision===tunRevision)updateTun(nextTun);
 if(page==='home'||page==='apps'){
  savedApps=await get('/api/app-routing');
  if(page==='apps'){
   if(!draftApps)draftApps=structuredClone(savedApps);
   await loadRunningApps();
  }
 }
 if(page==='home'||page==='nodes'){
  if(runtime.coreHealthy){
   try{await readNodes()}catch(e){groups=[];notice(tr('节点加载失败，请刷新重试'))}
  }else groups=[];
 }
 if(page==='profiles')profiles=await invoke('get_profiles');
 if(page==='rules')rules=(await get('/api/core/rules')).rules||[];
 if(page==='connections'||page==='home')traffic(runtime.coreHealthy?await get('/api/core/connections').catch(()=>({})): {});
 if(page==='logs')logs=(await get('/api/logs')).logs.map(clean);
 if(page==='settings')cfg=await get('/v1/config');
 render();
}
function dialog(title,content,ok,fn){
 $('dialogTitle').textContent=title;$('content').innerHTML=content;$('confirm').textContent=ok;
 $('form').onsubmit=e=>{e.preventDefault();const data=new FormData(e.target);$('modal').close();run(()=>fn(data))};
 $('modal').showModal();
}
const confirmAction=(title,msg,fn)=>dialog(title,'<p>'+esc(msg)+'</p>',tr('确定'),fn);
async function run(fn){
 if(busy)return;
 busy=true;document.body.classList.add('pending');
 try{await fn()}catch(e){
  notice(tr(e.message));
  try{await refresh()}catch{ $('warning').hidden=false;$('warning').textContent=clean(tr(e.message)) }
 }finally{busy=false;document.body.classList.remove('pending')}
}
async function test(n){
 if(delays.get(n)===-1)return;
 delays.set(n,-1);renderList();
 try{
 const r=await invoke('plugin:mihomo|delay_proxy_by_name',{proxyName:n,testUrl:'http://cp.cloudflare.com/generate_204',timeout:8000});
 delays.set(n,r.delay||0);
 }catch{delays.set(n,0)}
 renderList();
}
async function testAll(){
 if(batch)return notice(tr('正在测速'));
 const todo=members().map(m=>m.name).filter(n=>!infoNode(n)&&!['DIRECT','REJECT'].includes(n));
 if(!todo.length)return notice(tr('没有可测速的节点'));
 batch=todo.length;
 try{await Promise.all(Array.from({length:4},async()=>{while(todo.length)await test(todo.shift())}));notice(tr("已完成 {0} 个节点的测速",batch))}finally{batch=0}
}
async function patch(payload){
 await invoke('patch_clash_config',{payload});await refresh();notice(tr('配置已保存'));
}
const profilePath=id=>'/api/profiles/'+encodeURIComponent(id);
async function profileAction(a,id){
 const path=profilePath(id);
 if(a==='delete')await send(path,'DELETE');
 else if(a==='activate')await send(path+'/activate');
 else await send(path+'/update','POST',{option:{with_proxy:false}});
 groupName='';delays.clear();await refresh();notice(({delete:tr('配置已删除'),activate:tr('配置已启用'),update:tr('配置已更新')})[a]);
}
async function action(a,v){
 if(page==='apps'&&Object.hasOwn(names,a)){
  if(a===page)return;
  if(appDirty())return confirmAction(tr('放弃未保存的修改？'),tr('离开后将保留上次应用的名单。'),()=>{draftApps=null;return action(a,v)});
  draftApps=null;appSearch='';
 }
 if(Object.hasOwn(names,a)){if(a==='home'&&info.mode==='global')groupName='GLOBAL';page=a;query='';limit=200;document.querySelector('main').scrollTop=0;return refresh()}
 if(a==='cancel')return $('modal').close();
 if(page==='apps')return routingAction(a,v);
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
 if(a==='group'){groupName=v;query='';render();enter($('list'),[{opacity:.3,transform:'translateY(5px)'},{opacity:1,transform:'translateY(0)'}]);return}
 if(a==='pick'||a==='auto'){
  const g=group();await invoke('switch_proxy_node',{groupName:g.name,proxyName:v||g.now,unfix:a==='auto'});
  await readNodes();render();enter(document.querySelector('.node.selected'),[{transform:'scale(.975)'},{transform:'scale(1)'}],200);if(a==='pick'&&group()?.now!==v)notice(tr('内核当前选择为 ')+group()?.now);return;
 }
 if(a==='more'){limit+=200;return renderList()}
 if(a==='restart'){await invoke('restart_core');return refresh()}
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
 if(a==='delete')return confirmAction(tr('删除配置'),tr('删除后无法恢复，确定继续？'),()=>profileAction(a,v));
 if(a==='activate'||a==='update')return profileAction(a,v);
 if(a==='import'||a==='local'){
  const remote=a==='import';
  return dialog(remote?tr('添加订阅'):tr('本地配置'),`<label>${tr('名称')}<input name="name" placeholder="${tr('选填')}"></label>`+(remote?`<label>${tr('订阅链接')}<input name="url" type="url" required autocomplete="off" placeholder="https://"></label>`:`<label>${tr('选择 YAML 文件')}<input name="file" type="file" accept=".yml,.yaml"></label><label>${tr('或粘贴配置')}<textarea name="content"></textarea></label>`),tr('导入'),async data=>{
   const payload={name:data.get('name').trim(),option:{with_proxy:false}};
   if(remote){const url=new URL(data.get('url'));if(!/^https?:$/.test(url.protocol))throw Error(tr('需要 HTTP 或 HTTPS 链接'));payload.url=url.href;payload.name||=url.hostname}
   else{const f=data.get('file');payload.content=f.size?await f.text():data.get('content').trim();if(!payload.content)throw Error(tr('请选择文件或粘贴配置'));payload.name||=f.name||tr('本地配置')}
   await send('/api/profiles','POST',payload);await refresh();notice(tr('已导入，请选择要启用的配置'));
  });
 }
}
document.addEventListener('click',e=>{
 const b=e.target.closest('[data-action]');if(!b||busy)return;
 const {action:a,value:v}=b.dataset;
 if(a==='language')return chooseLanguage();
 if(a==='checkVersion')return void checkVersion(true);
 if(a==='release')return void openRelease();
 if(a==='snooze'){updates.snoozed=true;return paintUpdates()}
 if(a==='tun'||a==='forgetTun')return void switchTun(a==='tun'&&!tun.enable);
 if(tunBusy()&&['mode','restart','saveApps','activate','update','ports','option'].includes(a))return notice(tr('TUN 正在切换，请稍后再更改内核配置'));
 if(a==='delay')return void test(v);
 if(a==='batch')return void testAll();
 run(()=>action(a,v));
});
document.addEventListener('input',e=>{if(e.target.id==='search'){query=e.target.value;limit=200;renderList()}});
document.addEventListener('change',e=>{if(e.target.id==='stack'){
 if(tunBusy()){e.target.value=cfg.tun?.stack||'system';return notice(tr('TUN 正在切换，请稍后再更改协议栈'))}
 run(()=>patch({tun:{stack:e.target.value}}));
}});
$('view').innerHTML=empty(tr('正在启动 Meow 内核…'));
run(refresh);
updates.timer=setTimeout(()=>checkVersion(),1800);
window.addEventListener('online',()=>{if(updates.error)void checkVersion()});
setInterval(async()=>{
 if(busy||polling||document.hidden||$('modal').open)return;
 polling=true;
 const current=page;
 try{
  const state=await invoke('get_runtime_state'),proxy=await get('/api/system-proxy');
  if(busy||current!==page)return;
  if(state.coreHealthy!==runtime.coreHealthy)return void run(refresh);
  if(state.coreHealthy)$('warning').hidden=true;
  if(JSON.stringify(proxy)!==JSON.stringify(sys)){sys=proxy;if($('proxy'))$('proxy').innerHTML=control()}
  if((page==='home'||page==='connections')&&state.coreHealthy){
   const data=await get('/api/core/connections');if(busy||page!==current)return;
   traffic(data);if(page==='connections')renderList();
  }else if(page==='logs'){const data=await get('/api/logs');if(!busy&&page===current){logs=data.logs.map(clean);renderList()}}
 }catch(e){$('warning').hidden=false;$('warning').textContent=clean(tr(e.message))}
 finally{polling=false}
},2500);
})();
