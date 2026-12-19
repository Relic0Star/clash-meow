// Rebuild the multi-resolution Windows icon from icon.svg with Playwright and Edge.
// Run from the project root. The built .ico is checked in, so cargo does not require Node.
const fs = require('node:fs');
const {chromium} = require('playwright');
(async()=>{
  const browser=await chromium.launch({channel:'msedge',headless:true});
  try {
    const page=await browser.newPage();
    const svg=fs.readFileSync('icon.svg','utf8');
    const sizes=[16,20,24,28,32,40,48,64,96,128,256];
    const header=Buffer.alloc(6+16*sizes.length);
    header.writeUInt16LE(1,2);
    header.writeUInt16LE(sizes.length,4);
    const images=[];
    let offset=header.length;
    for(const [i,size] of sizes.entries()){
      const png=await page.evaluate(async({svg,size})=>{
        if(size<=24)svg=svg.replace('stroke-width="2.6"','stroke-width="3.8"')
          .replace('stroke-width="3.6"','stroke-width="4.6"').replace('stroke-width="4.4"','stroke-width="5.4"');
        const image=new Image();
        image.src='data:image/svg+xml;charset=utf-8,'+encodeURIComponent(svg);
        await image.decode();
        const canvas=document.createElement('canvas');
        canvas.width=canvas.height=size;
        const context=canvas.getContext('2d');
        context.imageSmoothingQuality='high';
        context.drawImage(image,0,0,size,size);
        return canvas.toDataURL('image/png').split(',')[1];
      },{svg,size});
      const data=Buffer.from(png,'base64');
      const pos=6+i*16;
      header[pos]=header[pos+1]=size%256;
      header.writeUInt16LE(1,pos+4);
      header.writeUInt16LE(32,pos+6);
      header.writeUInt32LE(data.length,pos+8);
      header.writeUInt32LE(offset,pos+12);
      offset+=data.length;
      images.push(data);
    }
    fs.writeFileSync('icon.ico',Buffer.concat([header,...images]));
  } finally {await browser.close()}
})().catch(error=>{console.error(error);process.exitCode=1});

