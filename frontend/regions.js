// The local API wraps this module with the region codes in flags.webp order.
'use strict';
const positions=new Map(codes.map((code,i)=>[code,i]));
const formatters=new Map(),detected=new Map(),localNames=new Map();
const pair=/[\u{1F1E6}-\u{1F1FF}]{2}\uFE0F?/gu;
const labels={
 HK:'香港|港岛|港島|九龙|九龍|港区|港區|Hong Kong|HongKong|HKG',
 MO:'澳门|澳門|Macau|Macao|MFM',TW:'台湾|臺灣|台灣|台北|臺北|高雄|新北|台中|Taipei|Kaohsiung|TPE|TWN',
 CN:'中国|中國|大陆|大陸|北京|上海|广州|廣州|深圳|杭州|Beijing|Shanghai|Guangzhou|Shenzhen|CHN',
 JP:'日本|东京|東京|大阪|横滨|橫濱|福冈|福岡|名古屋|Tokyo|Osaka|Nagoya|Fukuoka|JPN|NRT|HND|KIX|TYO',
 KR:'韩国|韓國|首尔|首爾|釜山|Seoul|Busan|South Korea|Korea|KOR|ICN',
 SG:'新加坡|狮城|獅城|Singapore|SGP|SIN',MY:'马来西亚|馬來西亞|大马|大馬|吉隆坡|Kuala Lumpur|KUL|MYS',
 US:'美国|美國|美西|美东|美東|美中|洛杉矶|洛杉磯|西雅图|西雅圖|纽约|紐約|硅谷|矽谷|旧金山|舊金山|圣何塞|聖荷西|芝加哥|达拉斯|達拉斯|拉斯维加斯|凤凰城|迈阿密|夏威夷|United States|USA|America|Los Angeles|San Francisco|San Jose|Seattle|New York|Chicago|Dallas|Las Vegas|Portland|Miami|Hawaii|LAX|SFO|SJC|SEA|NYC|JFK|ORD|DFW|IAD',
 GB:'英国|英國|伦敦|倫敦|曼彻斯特|UK|GBR|Britain|England|London|Manchester|LHR',
 DE:'德国|德國|法兰克福|法蘭克福|柏林|慕尼黑|Frankfurt|Berlin|Munich|FRA|DEU',
 FR:'法国|法國|巴黎|Paris|CDG',CA:'加拿大|温哥华|溫哥華|多伦多|多倫多|蒙特利尔|Vancouver|Toronto|Montreal|YVR|YYZ|YUL',
 AU:'澳大利亚|澳大利亞|澳洲|悉尼|雪梨|墨尔本|墨爾本|Sydney|Melbourne|Brisbane|Perth|SYD|MEL|AUS',
 NZ:'新西兰|紐西蘭|奥克兰|Auckland|AKL',NL:'荷兰|荷蘭|阿姆斯特丹|Amsterdam|AMS|NLD',
 RU:'俄罗斯|俄羅斯|俄国|俄國|莫斯科|圣彼得堡|海参崴|Moscow|Vladivostok|RUS',
 IN:'印度|孟买|孟買|新德里|班加罗尔|Mumbai|Delhi|Bangalore|Chennai|IND|BOM',
 ID:'印度尼西亚|印度尼西亞|印尼|IDN|雅加达|雅加達|Jakarta|CGK',TH:'泰国|泰國|曼谷|Bangkok|BKK',
 VN:'越南|胡志明|河内|河內|Ho Chi Minh|Hanoi|SGN',PH:'菲律宾|菲律賓|马尼拉|馬尼拉|Manila|MNL',
 TR:'土耳其|伊斯坦布尔|伊斯坦堡|Turkey|Istanbul|IST',AE:'阿联酋|阿聯酋|迪拜|杜拜|Dubai|UAE|DXB',
 BR:'Brasil|巴西|圣保罗|聖保羅|Sao Paulo|São Paulo|GRU',ZA:'南非|约翰内斯堡|Johannesburg|JNB',
 AR:'阿根廷|布宜诺斯艾利斯|Buenos Aires',IT:'意大利|義大利|米兰|米蘭|罗马|羅馬|Milan|Rome',
 ES:'西班牙|马德里|馬德里|巴塞罗那|Madrid|Barcelona',CH:'瑞士|苏黎世|蘇黎世|Zurich|Zürich|ZRH',
 SE:'瑞典|斯德哥尔摩|Stockholm',FI:'芬兰|芬蘭|赫尔辛基|Helsinki',PL:'波兰|波蘭|华沙|華沙|Warsaw',
 IE:'爱尔兰|愛爾蘭|都柏林|Dublin',NO:'挪威|奥斯陆|Oslo',AT:'奥地利|奧地利|维也纳|維也納|Vienna',
 IL:'以色列|特拉维夫|Tel Aviv',UA:'乌克兰|烏克蘭|基辅|基輔|Kyiv|Kiev',EU:'欧盟|歐盟|European Union',
};
const shortNames={
 'zh-CN':{HK:'香港',MO:'澳门',AE:'阿联酋'},
 'zh-TW':{HK:'香港',MO:'澳門',AE:'阿聯酋'},
 en:{HK:'Hong Kong',MO:'Macao'},ja:{HK:'香港',MO:'マカオ'}
};
function country(code,lang=document.documentElement.lang){
 if(!code)return '';
 if(shortNames[lang]?.[code])return shortNames[lang][code];
 const key=lang+code;
 if(!localNames.has(key)){
  if(!formatters.has(lang))formatters.set(lang,new Intl.DisplayNames([lang],{type:'region',style:'short'}));
  localNames.set(key,formatters.get(lang).of(code)||code);
 }
 return localNames.get(key);
}
const normalize=s=>s.normalize('NFKC').toUpperCase().replace(/[\s._-]+/g,' ').trim();
let placePattern,places;
function buildPlaces(){
 places=new Map();
 for(const lang of ['en','zh-CN','zh-TW','ja']){
  const names=new Intl.DisplayNames([lang],{type:'region'});
  for(const c of codes)places.set(normalize(names.of(c)),c);
 }
 for(const [c,list] of Object.entries(labels))for(const word of list.split('|'))places.set(normalize(word),c);
 const escape=s=>s.replace(/[.*+?^$(){}|[\]\\]/g,'\\$&');
 // Longest first prevents partial country matches such as 印度 in 印度尼西亚.
 const terms=[...places.keys()].sort((a,b)=>b.length-a.length).map(s=>
  /[A-Z]/.test(s)?'(?<![A-Z])'+escape(s)+'(?![A-Z])':escape(s));
 placePattern=new RegExp(terms.join('|'),'gu');
}
function byName(name){
 let result='';
 for(const [flag] of name.matchAll(pair)){
  const code=Array.from(flag).slice(0,2).map(c=>String.fromCharCode(c.codePointAt(0)-0x1F1E6+65)).join('');
  if(positions.has(code))result=code;
 }
 if(result)return result;
 const text=normalize(name).replace(/\d+\s*(?:GB|MB|TB|KB)(?![A-Z])/g,' ');
 if(!places)buildPlaces();
 for(const [part] of text.matchAll(placePattern))result=places.get(part);
 if(result)return result;
 // Match JP01 / 02-HK but never letters inside words or transport labels.
 for(const match of text.matchAll(/(?<![A-Z])[A-Z]{2}(?![A-Z])/g)){
  const token=match[0];
  if(!positions.has(token)||['SS','WS','AI','IP','CF','TO','BY','DO','SO','UP','AS','AD','TV','IO'].includes(token))continue;
  // Common English words are weak hints. Keep explicit codes and numbered labels.
  if(['IN','IS','IT','AT','MY','ME','NO','BE','AM','US'].includes(token)&&text!==token&&
    !/^[0-9 ]+$/.test(text.slice(match.index+2))&&!name.normalize('NFKC').includes(token))continue;
  result=token;
 }
 return result;
}
function identify(name,hint){
 if(!detected.has(name)){
  if(detected.size>=4096)detected.clear();
  detected.set(name,byName(name));
 }
 const named=detected.get(name);
 if(named||!hint||typeof hint!=='string')return named;
 return positions.has(hint)?hint:byName(hint);
}
function describe(name,hint){
 const code=identify(name,hint);
 if(!code)return {name,code:'',label:'',badge:''};
 const i=positions.get(code),label=country(code);
 // Each 64×48 tile has a copied 4×3 border to avoid color bleed during scaling.
 const offset=cell=>(cell*18+1)*100/272;
 const badge='<span class="countryFlag" data-region="'+code+'" role="img" aria-label="'+label+'" title="'+label+' · '+code+'" style="--fx:'+offset(i%16)+'%;--fy:'+offset(Math.floor(i/16))+'%"></span>';
 const clean=name.match(pair)?name.replace(pair,'').trim().replace(/^[|·•丨｜—–:：\s-]+|[|·•丨｜—–:：\s-]+$/g,''):name;
 return {name:clean||label,code,label,badge};
}
let lastNeedle='',needleCode='';
// The small name cache also serves captions. Keep search results for the
// lifetime of the current member objects, even for groups over 4096 entries.
const searchRegions=new WeakMap();
function matches(name,hint,needle,entry){
 if(!needle||name.toLowerCase().includes(needle))return true;
 let code=searchRegions.get(entry);
 if(code===undefined){
  code=identify(name,hint);
  if(entry)searchRegions.set(entry,code);
 }
 if(!code)return false;
 if(needle!==lastNeedle){
  if(!places)buildPlaces();
  lastNeedle=needle;needleCode=places.get(normalize(needle));
 }
 return code.toLowerCase()===needle||needleCode===code||country(code).toLowerCase().includes(needle)||country(code,'en').toLowerCase().includes(needle);
}
window.MeowRegions={describe,identify,matches};
