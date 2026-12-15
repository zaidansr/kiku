// Run from the repository root with playwright-core and Edge installed.
const fs=require('node:fs'),{chromium}=require('playwright-core');
(async()=>{
 const browser=await chromium.launch({channel:'msedge',headless:true});
 try{
 const page=await browser.newPage();
 const svg=fs.readFileSync('docs/index.html','utf8').match(/<svg class="land"[\s\S]*?<\/svg>/)[0];
 const data=await page.evaluate(async svg=>{
 const pic=new Image();
 pic.src='data:image/svg+xml;charset=utf-8,'+encodeURIComponent(svg.replace('<svg ','<svg xmlns="http://www.w3.org/2000/svg" width="584" height="320" ').replace('0 0 800 680','0 17 800 438'));
 await pic.decode();
 const canvas=document.createElement('canvas');
 canvas.width=292;canvas.height=160;
 const g=canvas.getContext('2d');g.fillStyle='#fffaf0';g.fillRect(0,0,292,160);
 g.drawImage(pic,0,0,292,160);
 const pixels=g.getImageData(0,0,292,160).data;
 for(let i=0;i<pixels.length;i+=4){const red=pixels[i];pixels[i]=pixels[i+2];pixels[i+2]=red}
 return Array.from(pixels);
 },svg);
 fs.writeFileSync('src/coast.bgra',Buffer.from(data));
 }finally{await browser.close()}
})();
