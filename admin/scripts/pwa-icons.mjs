import { chromium } from 'playwright';
import { readFile,writeFile } from 'node:fs/promises';
const svg=await readFile(new URL('../src/assets/openflow.svg',import.meta.url),'utf8');
await writeFile(new URL('../public/favicon.svg',import.meta.url),svg);
const browser=await chromium.launch({headless:true});
try{
 const page=await browser.newPage();
 for(const size of [180,192,512]){
   const data=await page.evaluate(async({size,svg})=>{
     const source=new Image(size,size);
     source.src='data:image/svg+xml;charset=utf-8,'+encodeURIComponent(svg);
     await source.decode();
     const canvas=document.createElement('canvas');canvas.width=canvas.height=size;
     canvas.getContext('2d').drawImage(source,0,0,size,size);
     return canvas.toDataURL('image/png').split(',')[1];
   },{size,svg});
   await writeFile(new URL('../public/icon-'+size+'.png',import.meta.url),Buffer.from(data,'base64'));
 }
}finally{await browser.close();}
