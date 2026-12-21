// Isolated manager and DNS listeners. With --live, query example.com only.
// No OS DNS, TUN, system proxy or WFP changes.
'use strict';
const fs=require('node:fs'),path=require('node:path'),os=require('node:os'),net=require('node:net');
const assert=require('node:assert/strict'),{spawn}=require('node:child_process'),{once}=require('node:events');
const sleep=require('node:timers/promises').setTimeout,host='127.0.0.1';
const dir=path.resolve(process.argv[2]||'clash-meow-windows-x64');
async function port(){const s=net.createServer().listen(0,host);await once(s,'listening');const p=s.address().port;await new Promise(r=>s.close(r));return p}
async function stop(p){if(p&&p.exitCode===null){const end=once(p,'exit');p.kill();await end}}
async function coreProbe(cwd,ip){
 const socket=require('node:dgram').createSocket('udp4');
 socket.bind(0,host);await once(socket,'listening');
 const listen=host+':'+socket.address().port;
 socket.close();await once(socket,'close');
 const controller=host+':'+await port(),file=path.join(cwd,'doh.yaml'),doh='https://'+ip+'/dns-query';
 fs.writeFileSync(file,JSON.stringify({strict:true,ipv6:true,'allow-lan':false,'external-controller':controller,tun:{enable:false},
  dns:{enable:true,ipv6:true,listen,'enhanced-mode':'redir-host',nameserver:[doh],'default-nameserver':[doh],
   'proxy-server-nameserver':[doh],fallback:[],'use-hosts':false,'use-system-hosts':false},rules:['MATCH,REJECT']}));
 const p=spawn(path.join(dir,'meow.exe'),['-f',file],{cwd,windowsHide:true,stdio:'ignore'});
 try{
  let ready=false;
  for(let n=0;n<75&&p.exitCode===null;n++){
   try{const r=await fetch('http://'+controller+'/configs',{signal:AbortSignal.timeout(500)});if(r.ok){ready=true;break}}catch{}
   await sleep(80);
  }
  assert(ready,'core not ready');
  const resolver=new (require('node:dns').promises.Resolver)({timeout:6000,tries:1});
  resolver.setServers([listen]);
  const [v4,v6]=await Promise.all([resolver.resolve4('example.com'),resolver.resolve6('example.com')]);
  assert(v4.some(net.isIPv4)&&v6.some(net.isIPv6));
 }finally{await stop(p)}
}
(async()=>{
 const cwd=fs.mkdtempSync(path.join(os.tmpdir(),'meow-dns-')),file=path.join(cwd,'config.yaml');
 const mixed=await port(),manager=await port(),origin='http://'+host+':'+manager;
 const profile={'mixed-port':mixed,'external-controller':host+':'+await port(),tun:{enable:false},dns:{enable:false,nameserver:['192.0.2.1']},rules:['MATCH,REJECT']};
 fs.writeFileSync(file,JSON.stringify(profile));
 let app;
 async function api(route,method='GET',body){
  const r=await fetch(origin+'/api/'+route,{method,headers:{origin,'content-type':'application/json'},body:body&&JSON.stringify(body),signal:AbortSignal.timeout(10000)});
  if(!r.ok)throw Error('HTTP '+r.status);
  const text=await r.text();return text?JSON.parse(text):null;
 }
 async function start(){
  app=spawn(path.join(dir,'clash-meow.exe'),['--headless','--api-port',String(manager),'--config',file],
   {cwd,windowsHide:true,stdio:'ignore',env:{...process.env,LOCALAPPDATA:cwd}});
  for(let n=0;n<75&&app.exitCode===null;n++){try{if((await api('clash-info')).mixed_port===mixed)return}catch{}await sleep(80)}
  throw Error('manager startup');
 }
 try{
  await start();const initial=await api('privacy'),before=fs.readFileSync(file,'utf8');
  assert.equal(initial.dns,'223.5.5.5');assert(initial.dnsOptions.find(x=>x.ip===initial.dns).mainland);
  assert.equal(new Set(initial.dnsOptions.map(x=>x.ip)).size,8);
  assert.equal(initial.dnsOptions.filter(x=>x.mainland).length,4);
  const failed=[];
  for(const {ip,provider} of initial.dnsOptions){
   await api('privacy/dns','PUT',{dns:ip});
   assert.equal((await api('privacy')).dns,ip);
   if(process.argv.includes('--live')){
    let managerResult='failed',kernelResult='failed';
    try{const result=await api('privacy/dns/test','POST',{dns:ip});assert.equal(result.dns,ip);assert(result.delay>0);managerResult=result.delay+'ms'}catch(e){failed.push([ip,'manager',e.message])}
    try{await coreProbe(cwd,ip);kernelResult='A+AAAA'}catch(e){failed.push([ip,'core',e.message])}
    console.log(provider,ip,'manager',managerResult,'Meow',kernelResult);
   }
  }
  assert.equal(fs.readFileSync(file,'utf8'),before);
  const last=initial.dnsOptions.at(-1).ip;
  await assert.rejects(api('privacy/dns/test','POST',{dns:initial.dns}),/400/);
  await assert.rejects(api('privacy/dns','PUT',{dns:'127.0.0.1'}),/400/);
  await assert.rejects(api('privacy/dns','PUT',{dns:'8.8.8.8',url:'https://example.invalid'}),/422/);
  const source=require('node:http').createServer((_,res)=>res.end(JSON.stringify({...profile,dns:{enable:false,nameserver:['192.0.2.3']}})));
  source.listen(0,host);await once(source,'listening');
  try{
   const next=await api('profiles','POST',{name:'Other',url:'http://127.0.0.1:'+source.address().port+'/subscription',content:JSON.stringify({...profile,dns:{enable:false,nameserver:['192.0.2.2']}})});
   await api('profiles/'+next.id.id+'/activate','POST');
   assert.equal((await api('privacy')).dns,last);
   await api('profiles/'+next.id.id+'/update','POST',{});
   assert(fs.readFileSync(file,'utf8').includes('192.0.2.3'));
  }finally{source.close()}
  assert.equal((await api('privacy')).dns,last);
  await stop(app);await start();assert.equal((await api('privacy')).dns,last);
  console.log('PASS default, endpoint allowlist, profile isolation, activation, refresh and restart persistence');
  assert.deepEqual(failed,[]);
 }finally{
  await stop(app);
  assert.equal(path.dirname(cwd),path.resolve(os.tmpdir()));assert.match(path.basename(cwd),/^meow-dns-[a-z0-9]+$/i);
  fs.rmSync(cwd,{recursive:true,force:true,maxRetries:4});
 }
})().catch(e=>{console.error(e);process.exitCode=1});
