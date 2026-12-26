// Exercise the packaged manager, its Meow core and a second loopback-only
// Meow listener. All endpoints, subscriptions and credentials are fixtures.
'use strict';
const assert=require('node:assert/strict'),http=require('node:http'),net=require('node:net');
const fs=require('node:fs'),path=require('node:path'),os=require('node:os'),crypto=require('node:crypto');
const {spawn,execFile}=require('node:child_process'),{once}=require('node:events'),sleep=require('node:timers/promises').setTimeout;
const dir=path.resolve(process.argv[2]||'clash-meow-windows-x64');
const local='127.0.0.1',b64=s=>Buffer.from(s).toString('base64url');
async function listen(s){s.listen(0,local);await once(s,'listening');return s.address().port}
async function free(){const s=net.createServer(),p=await listen(s);await new Promise(r=>s.close(r));return p}
async function stop(p){if(p&&p.exitCode===null){const done=once(p,'exit');p.kill();await done}}
(async()=>{
 const cwd=fs.mkdtempSync(path.join(os.tmpdir(),'meow-formats-'));
 let remote='',visits=0,app,peer,owned=false,browser;
 const dest=http.createServer((_,res)=>{visits++;res.writeHead(204);res.end()});
 let compressed=false;
 const source=http.createServer((req,res)=>{
  if(!compressed)return res.end(remote);
  if(!req.headers['accept-encoding']?.includes('gzip'))return res.writeHead(406).end();
  res.setHeader('Content-Encoding','gzip');
  const data=require('node:zlib').gzipSync(remote);
  res.end(compressed==='broken'?data.subarray(0,-5):data);
 });
 const target=await listen(dest),url='http://127.0.0.1:'+await listen(source)+'/sub';
 const mixed=await free(),ctl=await free(),apiPort=await free(),ss=await free(),edge=await free();
 const origin='http://127.0.0.1:'+apiPort,endpoint='http://127.0.0.1:'+target+'/test';
 const config=path.join(cwd,'config.yaml'),server=path.join(cwd,'server.yaml');
 const options={cwd,windowsHide:true,stdio:'ignore',env:{...process.env,LOCALAPPDATA:cwd}};
 async function api(route,method='GET',body){
  const r=await fetch(origin+'/api/'+route,{method,headers:{'content-type':'application/json'},body:body&&JSON.stringify(body),signal:AbortSignal.timeout(25000)});
  const text=await r.text();
  if(!r.ok)throw Error(r.status+' '+text.slice(0,180));return text?JSON.parse(text):null;
 }
 const add=data=>api('profiles','POST',{name:'Fixture',...data});
 const activate=id=>api('profiles/'+id+'/activate','POST');
 const select=async name=>{
  await api('core/groups/MEOW-SELECT/select','PUT',{name});
  assert.equal((await api('core/groups/MEOW-SELECT/selection')).now,name);
 };
 const check=async names=>{
  const {proxies}=await api('core/proxies');
  const group=proxies['MEOW-SELECT'];assert(group);
  assert.deepEqual(group.all.map(n=>n.name||n),names);
  for(const name of names){assert(proxies[name],name);await select(name)}
  assert.equal((await api('core/rules')).rules.at(-1).proxy,'MEOW-SELECT');
  assert.equal((await api('clash-info')).mixed_port,mixed);
 };
 try{
  fs.writeFileSync(config,JSON.stringify({'mixed-port':mixed,'external-controller':local+':'+ctl,mode:'rule',tun:{enable:false,'auto-route':false},rules:['MATCH,REJECT']}));
  fs.writeFileSync(server,JSON.stringify({'mixed-port':edge,'allow-lan':false,listeners:[{name:'SS',type:'shadowsocks',listen:local,port:ss,cipher:'aes-256-gcm',password:'test:only',udp:false}],rules:['DST-PORT,'+target+',DIRECT','MATCH,REJECT']}));
  peer=spawn(path.join(dir,'meow.exe'),['-f',server],options);
  app=spawn(path.join(dir,'clash-meow.exe'),['--headless','--config',config,'--api-port',String(apiPort)],options);
  for(let n=0;n<80;n++){try{if((await api('clash-info')).mixed_port===mixed){owned=true;break}}catch{}await sleep(100)}
  assert(owned);assert.equal(peer.exitCode,null);await api('core/start','POST');
  const id='0d93beef-fa11-4000-9abc-a0b1c2d3e4f5',pbk=Buffer.alloc(32,5).toString('base64url');
  const vm=b64(JSON.stringify({v:'2',ps:'VM',add:local,port:'443',id,aid:'0',net:'ws',path:'/stream',host:'node.invalid',tls:'tls'}));
  const lines=[
   'ss://'+b64('aes-256-gcm:test:only')+'@127.0.0.1:'+ss+'#SS',
   'ss://'+b64('aes-256-gcm:test:only@127.0.0.1:'+ss)+'#SS',
   'http://127.0.0.1:'+edge+'#HTTP','socks5://127.0.0.1:'+edge+'#SOCKS',
   'https://user:p%40ss@127.0.0.1:443#HTTPS','vmess://'+vm,
   'vless://'+id+'@127.0.0.1:443?security=tls&sni=node.invalid&type=grpc&serviceName=svc#VL',
   'vless://'+id+'@127.0.0.1:443?security=reality&fp=chrome&pbk='+pbk+'&sid=1234&sni=node.invalid&flow=xtls-rprx-vision#Reality',
   'trojan://t%40p@127.0.0.1:443?type=ws&path=%2Fhello&sni=node.invalid#Trojan',
   'hy2://test@127.0.0.1:443/?sni=node.invalid#HY2',
   'anytls://test@127.0.0.1:443?sni=node.invalid#AnyTLS',
   'socks5://[::1]:1234#%E6%B5%8B%E8%AF%95%20%2B',
   'tuic://unsupported@127.0.0.1:443','ss://bad','trojan://example@127.0.0.1:443?allowInsecure=1'
  ];
  const raw='# test\r\n'+lines.join('\r\n')+'\r\n';
  remote=b64(raw).match(/.{1,57}/g).join('\n');
  const imported=await add({url}),uid=imported.id.id;assert.equal(imported.skipped,3);
  await activate(uid);
  const names=['SS','SS (2)','HTTP','SOCKS','HTTPS','VM','VL','Reality','Trojan','HY2','AnyTLS','测试 +'];
  await check(names);
  console.log('PASS real core loaded and selected',names.length,'URI fixtures including IPv6 and duplicate names');
  for(const name of names.slice(0,4)){
   await select(name);
   const before=visits;
   const sample=await api('core/proxies/'+encodeURIComponent(name)+'/delay?timeout=3500&url='+encodeURIComponent(endpoint));
   assert(Number.isFinite(sample.delay));assert(visits>before);
   const count=visits;
   await require('node:util').promisify(execFile)('curl.exe',['--disable','-fsS','--max-time','4','--noproxy','','--proxy','http://127.0.0.1:'+mixed,endpoint],{windowsHide:true,stdio:'ignore'});
   assert(visits>count);
  }
  console.log('PASS loopback latency and requests through SS (both encodings), HTTP and SOCKS5');
  remote=raw;
  const update=()=>api('profiles/'+uid+'/update','POST',{});
  const same=await update();assert.equal(same.reloaded,false);assert.equal(same.skipped,3);
  const saved=fs.readFileSync(config,'utf8');
  for(const invalid of ['tuic://test@127.0.0.1:443','ss://bad','<html>failure</html>','proxies: []','vmess://bad\nmixed-port: 2333']){
   remote=invalid;await assert.rejects(update(),/400/);assert.equal(fs.readFileSync(config,'utf8'),saved);
  }
  assert.equal((await api('core/groups/MEOW-SELECT/selection')).now,'SOCKS');
  console.log('PASS unchanged update, rejected bad refresh and preserved selection');
  remote='proxies: [{name: broken, type: ss, server: 127.0.0.1, port: 1, cipher: invalid, password: test}]';
  await assert.rejects(update(),/恢复/);assert.equal(fs.readFileSync(config,'utf8'),saved);
  console.log('PASS invalid adapter rejected by strict core and previous profile retained');
  const ec=()=>crypto.generateKeyPairSync('ec',{namedCurve:'prime256v1'});
  const key=type=>ec()[type+'Key'].export({type:type==='private'?'pkcs8':'spki',format:'der'}).toString('base64');
  const base={server:local,port:'443'};
  const nodes=[{...base,type:'hy2',name:'HY',password:'test'},{...base,type:'snell',name:'Snell',version:3,psk:'local-test'},
   {...base,type:'WireGuard',name:'WG',ip:'10.7.0.2','private-key':crypto.randomBytes(32).toString('base64'),'public-key':crypto.randomBytes(32).toString('base64')},
   {...base,type:'masque',name:'MASQUE',ip:'10.8.0.2','private-key':key('private'),'public-key':key('public')},
   {...base,type:'tuic',name:'Unavailable'}];
  remote=JSON.stringify({proxies:nodes});
  assert.equal((await update()).skipped,1);
  await check(['HY','Snell','WG','MASQUE']);
  console.log('PASS provider-only YAML, Snell, WireGuard, MASQUE and hy2 alias loaded and selected');
  const extras=[
   'ss://aes-128-gcm:local@127.0.0.1:443/?plugin=v2ray-plugin%3Btls%3Bhost%3Dexample.test#Plugin',
   'ss://2022-blake3-aes-128-gcm:'+encodeURIComponent(crypto.randomBytes(16).toString('base64'))+'@127.0.0.1:443#SS2022',
   ...['ws','h2','httpupgrade'].map(t=>'vless://'+id+'@127.0.0.1:443?type='+t+'&security=tls&host=node.invalid&path=%2Fstream&sni=node.invalid#'+t),
   'hysteria2://test@127.0.0.1:443?pinSHA256='+'ab'.repeat(32)+'#Pinned'
  ];
  const extra=await add({content:extras.join('\n')});assert.equal(extra.skipped,0);
  await activate(extra.id.id);await check(['Plugin','SS2022','ws','h2','httpupgrade','Pinned']);
  console.log('PASS built-in SS plugin, SS2022, VLESS WS/H2/HTTPUpgrade and pinned Hysteria2 loaded and selected');
  const advanced=[
   'trusttunnel://user:p%40ss@127.0.0.1:443?sni=tt.invalid&alpn=h2#TrustH2',
   'trusttunnel://user:p%40ss@127.0.0.1:443?quic=1&sni=tt.invalid&alpn=h3&udp=true#TrustH3',
   'snell://test%3Akey@127.0.0.1:1234?version=3#Snell3',
   'snell://test@127.0.0.1:1234?version=v6#Snell6',
   'wireguard://'+b64(crypto.randomBytes(32))+'@127.0.0.1:51820?publickey='+b64(crypto.randomBytes(32))+'&address=10.7.0.2%2F32%2Cfd00%3A%3A2%2F128&reserved=1,2,3&keepalive=25#Tunnel',
   'hy2://test@127.0.0.1:443,5000-5100?hopInterval=15s#Hopping',
   'vless://'+id+'@127.0.0.1:443?type=xhttp&security=tls&host=test.invalid&mode=stream-one&path=%2Ftest#XHTTP',
   'socks5s://'+b64('test:password')+'@127.0.0.1:1080#SOCKS-TLS',
   'socks5h://127.0.0.1:'+edge+'#SocksAlias',
   'shadowsocks://'+b64('aes-256-gcm:test:only')+'@127.0.0.1:'+ss+'#SSAlias',
   'trusttunnel://user:pass@127.0.0.1?quic=1&alpn=h2','hy2://test@127.0.0.1:8-4'
  ];
  const extraNames=['TrustH2','TrustH3','Snell3','Snell6','Tunnel','Hopping','XHTTP','SOCKS-TLS','SocksAlias','SSAlias'];
  remote=JSON.stringify(advanced);
  const array=await add({url});assert.equal(array.skipped,2);
  await activate(array.id.id);await check(extraNames);
  compressed=true;
  remote='# fixture: share links\n'+b64(advanced.join('\n'));
  const arrayRefresh=await api('profiles/'+array.id.id+'/update','POST',{});
  assert.equal(arrayRefresh.skipped,2);assert.equal(arrayRefresh.reloaded,false);
  compressed='broken';
  const previous=fs.readFileSync(config,'utf8');
  remote=lines[2];
  await assert.rejects(api('profiles/'+array.id.id+'/update','POST',{}),/502/);
  assert.equal(fs.readFileSync(config,'utf8'),previous);
  compressed=false;
  console.log('PASS compressed subscription refresh and rollback on truncated gzip');
  await api('core/reload','POST');await check(extraNames);
  for(const name of ['SocksAlias','SSAlias']){
    await select(name);const before=visits;
    const sample=await api('core/proxies/'+name+'/delay?timeout=3500&url='+encodeURIComponent(endpoint));
    assert(Number.isFinite(sample.delay)&&visits>before);
  }
  console.log('PASS TrustTunnel H2/H3, Snell, WireGuard, Hy2 ports, XHTTP, SOCKS TLS and aliases after array import, Base64 refresh and restart');
  const latencyAndConnect=async name=>{
   await select(name);
   let before=visits;
   const result=await api('core/proxies/'+encodeURIComponent(name)+'/delay?timeout=3500&url='+encodeURIComponent(endpoint));
   assert(Number.isFinite(result.delay)&&visits>before);
   before=visits;
   await require('node:util').promisify(execFile)('curl.exe',['--disable','-fsS','--max-time','4','--noproxy','','--proxy','http://127.0.0.1:'+mixed,endpoint],{windowsHide:true});
   assert(visits>before);
  };
  const tunnel='masque://'+encodeURIComponent(key('private'))+'@127.0.0.1:443?publicKey='+encodeURIComponent(key('public'))+'&address=10.8.0.2%2F32%2Cfd00%3A%3A2%2F128&mtu=1280&network=quic&congestion-controller=cubic&sni=node.invalid';
  const extraLinks=[
   tunnel+'#MasqueLink',
   'vmess://'+id+'@127.0.0.1:443?security=tls&encryption=auto&type=ws&path=%2Fstream&sni=node.invalid#VMlink',
   'socks://'+b64(local+':'+edge)+'#Packed',
   'vless://'+id+'@127.0.0.1:443?encryption=mlkem768x25519plus.native.1rtt.'+pbk+'#VLenc',
   tunnel.replace('mtu=1280','mtu=1100'),tunnel.replace('network=quic','network=h2'),tunnel+'&insecure=1'
  ];
  const modern=await add({content:extraLinks.join('\n')});
  assert.equal(modern.skipped,3);
  await activate(modern.id.id);await check(['MasqueLink','VMlink','Packed','VLenc']);
  await latencyAndConnect('Packed');
  console.log('PASS MASQUE QUIC, VMess URI, VLESS Encryption and full Base64 SOCKS link, invalid options skipped');
  const sipServer={id,remarks:'SIP',server:local,server_port:ss,method:'aes-256-gcm',password:'test:only',plugin:'',plugin_opts:''};
  remote=JSON.stringify({version:1,servers:[sipServer,{...sipServer,remarks:'SIP',plugin:'external.exe'}]});
  const sip=await add({url});assert.equal(sip.skipped,1);
  await activate(sip.id.id);await check(['SIP']);await latencyAndConnect('SIP');
  console.log('PASS SIP008 import and real Shadowsocks requests');
  const tls={enabled:true,server_name:'node.invalid'};
  const node=(type,tag,opts)=>({type,tag,server:local,server_port:443,...opts});
  const sing={inbounds:[{type:'mixed',listen_port:1}],route:{final:'DIRECT'},dns:{servers:[]},outbounds:[
   node('shadowsocks','BoxSS',{method:'aes-256-gcm',password:'test:only',server_port:ss}),
   node('http','BoxHTTP',{server_port:edge}),node('socks','BoxSocks',{version:'5',server_port:edge}),
   node('vless','BoxVL',{uuid:id,tls,transport:{type:'grpc',service_name:'grpc1'}}),
   node('vless','BoxReality',{uuid:id,flow:'xtls-rprx-vision',tls:{...tls,utls:{enabled:true,fingerprint:'chrome'},reality:{enabled:true,public_key:pbk,short_id:'1234'}}}),
   node('vmess','BoxVM',{uuid:id,tls,security:'auto',alter_id:0,transport:{type:'ws',path:'/test',headers:{Host:'node.invalid'}}}),
   node('trojan','BoxTrojan',{password:'test',tls}),node('anytls','BoxAnyTLS',{password:'test',tls}),
   node('hysteria2','BoxHY2',{password:'test',tls,server_port:undefined,server_ports:['5000:5100','5200'],hop_interval:'15s'}),
   {type:'selector',tag:'select',outbounds:['BoxSS']},{type:'direct',tag:'DIRECT'},
   node('http','Via',{detour:'BoxSS'}),node('trojan','Insecure',{password:'test',tls:{enabled:true,insecure:true}})
  ]};
  const boxNames=sing.outbounds.slice(0,9).map(n=>n.tag);
  remote=b64(JSON.stringify(sing));compressed=true;
  const box=await add({url});assert.equal(box.skipped,4);
  await activate(box.id.id);await check(boxNames);
  for(const n of boxNames.slice(0,3))await latencyAndConnect(n);
  const refreshBox=()=>api('profiles/'+box.id.id+'/update','POST',{});
  remote=JSON.stringify(sing);assert.equal((await refreshBox()).reloaded,false);
  const good=fs.readFileSync(config,'utf8');
  remote=JSON.stringify({outbounds:sing.outbounds.slice(-4)});
  await assert.rejects(refreshBox(),/400/);assert.equal(fs.readFileSync(config,'utf8'),good);
  assert.equal((await api('core/groups/MEOW-SELECT/selection')).now,'BoxSocks');
  await api('core/reload','POST');await check(boxNames);
  compressed=false;
  console.log('PASS sing-box 8 protocols, 9 nodes, HTTP/SOCKS/SS requests, gzip/Base64 refresh, restart and rollback');
  const inline=await add({content:'\uFEFF'+raw});assert.equal(inline.skipped,3);
  await api('profiles/save','POST',{uid:inline.id.id,file_data:b64(lines[2])});
  await activate(inline.id.id);await check(['HTTP']);
  const start=performance.now();
  const large=await add({content:Array.from({length:3000},()=>lines[2]).join('\n')});
  assert.equal(large.skipped,0);
  console.log('PASS local paste, Base64 edit and 3000 duplicate names imported in',Math.round(performance.now()-start),'ms');
  if(process.argv.includes('--ui')){
   browser=await require('playwright').chromium.launch({channel:'msedge',headless:true});
   const page=await browser.newPage();page.setDefaultTimeout(10000);
   await page.route('**/api/updates/check',r=>r.fulfill({json:{available:false}}));
   await page.goto(origin);await page.click('nav [data-action=profiles]');await page.click('[data-action=local]');
   await page.fill('textarea[name=content]',raw);
   await page.click('#confirm');
   await page.getByText(/已跳过 3 个/).first().waitFor();
   console.log('PASS Edge pasted links and skip notice');
   await page.click('[data-action=local]');
   await page.getByText(/sing-box JSON 仅导入兼容的节点/).first().waitFor();
   await page.setInputFiles('input[name=file]',{name:'outbounds.json',mimeType:'application/json',buffer:Buffer.from(JSON.stringify(sing))});
   const importedFile=page.waitForResponse(r=>r.url()===origin+'/api/profiles'&&r.request().method()==='POST');
   await page.click('#confirm');
   const fileResult=await (await importedFile).json();
   assert.equal(fileResult.skipped,4);
   await page.getByText(/已跳过 4 个/).first().waitFor();
   assert.equal((await api('profiles')).current,inline.id.id);
   console.log('PASS Edge sing-box JSON file import, skip notice, no automatic activation');
  }
  await stop(peer);peer=null;
  await assert.rejects(api('core/proxies/HTTP/delay?timeout=1000&url='+encodeURIComponent(endpoint)));
  console.log('PASS listener shutdown prevents access, no direct fallback');
 }finally{
  await browser?.close();if(owned)await api('core/stop','POST').catch(()=>{});
  await stop(app);await stop(peer);dest.close();source.close();
  assert.equal(path.dirname(cwd),path.resolve(os.tmpdir()));assert.match(path.basename(cwd),/^meow-formats-[a-z0-9]+$/i);
  fs.rmSync(cwd,{recursive:true,force:true,maxRetries:4});
 }
})().catch(e=>{console.error(e.stack);process.exitCode=1});
