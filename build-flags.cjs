// Rebuild with Node, sharp and the extracted flag-icons 7.5.0 package directory.
// The runtime reads one lossless sheet. Its 16 columns are sorted by region code.
'use strict';
const fs=require('node:fs'),path=require('node:path'),sharp=require('sharp');
const source=path.resolve(process.argv[2]||'node_modules/flag-icons');
const out=path.join(__dirname,'frontend');
async function build(){
 const data=JSON.parse(fs.readFileSync(path.join(source,'country.json'),'utf8'));
 const codes=data.filter(c=>c.iso||['eu','xk'].includes(c.code)).map(c=>c.code).sort();
 if(codes.length!==251||new Set(codes).size!==codes.length)throw Error('Unexpected region data');
 const layers=[];
 for(const [i,code] of codes.entries()){
  const input=await sharp(path.join(source,'flags','4x3',code+'.svg')).resize(64,48,{fit:'fill'})
   .extend({top:3,bottom:3,left:4,right:4,extendWith:'copy'}).png().toBuffer();
  layers.push({input,left:i%16*72,top:Math.floor(i/16)*54});
 }
 await sharp({create:{width:1152,height:864,channels:4,background:'#0000'}}).composite(layers)
  .webp({lossless:true,effort:6}).toFile(path.join(out,'flags.webp'));
 fs.copyFileSync(path.join(source,'LICENSE'),path.join(out,'LICENSE.flag-icons.txt'));
 fs.writeFileSync(path.join(out,'flag-codes.json'),JSON.stringify(codes.map(c=>c.toUpperCase()))+'\n');
}
build().catch(e=>{console.error(e);process.exitCode=1});
