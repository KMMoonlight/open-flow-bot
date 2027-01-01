import assert from 'node:assert/strict';
import { join } from 'node:path';
import { execFileSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { createHash } from 'node:crypto';
import { button, capture, fixture, options, visible } from './upgrade-fixture.mjs';

const python=process.env.FILE_REVIEW_PYTHON||'python3';
let formats='csv,xlsx,md,docx,pptx,pdf,html';
let ocr=false;
const engine={
 features:['file_review'],
 apiEnv:()=>({FILE_REVIEW_PYTHON:python,FILE_REVIEW_FORMATS:formats,FILE_REVIEW_OCR:ocr?'1':'0'}),
 releaseAll(){},
};
const sha=bytes=>createHash('sha256').update(bytes).digest('hex');
const input=(f,patch)=>({kind:'upload',id:f.id,sha256:f.sha256,...patch});
const path='/file-checks';
async function api(ctx){
 const {request,restart,bob,upload,root,api,alice}=ctx;
 const check=(f,patch,opts)=>request(path,input(f,patch),opts);
 const load=async name=>{
   const data=await readFile(join(root,name));
   const f=await upload(name,data);
   assert.equal(f.sha256,sha(data));
   const result=await check(f);
   assert.equal(result.sha256,f.sha256);
   const download=await fetch(api+'/v1'+path+'/download?'+new URLSearchParams(input(f)),{headers:{authorization:'Bearer '+alice.token}});
   assert.ok(download.ok);assert.equal(sha(new Uint8Array(await download.arrayBuffer())),f.sha256);
   return {...result.output,state:result.state,file:f};
 };
 const csv=await load('result.csv');
 assert.equal(csv.state,'checked',JSON.stringify(csv.findings));
 assert.equal(csv.tables[0].count,5);
 assert.deepEqual(csv.tables[0].types,['数值','文本']);
 await check(csv.file,{sha256:'stale'},{status:409});
 await check(csv.file,{}, {...bob,status:404});
 await request(path+'/download?'+new URLSearchParams(input(csv.file)),undefined,{...bob,status:404});
 const xlsx=await load('result.xlsx');assert.equal(xlsx.state,'checked',JSON.stringify(xlsx.findings));
 assert.equal(xlsx.tables[0].formulas,1);assert.equal(xlsx.tables[0].totals[1],'5');
 assert.match((await load('stale.xlsx')).findings.join(' '),/合计/);
 const formula=await check(await upload('formula.csv','id,label\n1,=2+3\n'));
 assert.equal(formula.output.tables[0].rows[1][1],'=2+3');
 assert.equal(formula.state,'review');
 const md=await load('result.md');assert.equal(md.state,'checked');assert.ok(md.text.startsWith('# Delivery'));
 console.log('PASS F01 CSV 5 rows, quoted data, Excel totals, stale cached formula, literal formula, Markdown, scoped download and stale SHA');
 for(const type of ['pdf','docx','pptx']){
   const r=await load('result.'+type);
   assert.equal(r.state,'checked',type+' '+JSON.stringify([r.findings,...r.pages.map(p=>p.findings)]));
   assert.equal(r.pages.length,type==='pptx'?1:2);
   assert.ok(r.pages.every(p=>p.image.length>1000&&p.text.length>0));
 }
 const scan=await load('scan.pdf');
 assert.match(scan.pages[0].findings.join(' '),/OCR/);
 const overflow=await load('overflow.pptx');
 assert.match(overflow.pages[0].findings.join(' '),/超出/);
 const blank=await load('blank.pdf');assert.ok(blank.pages[0].findings.includes('空白页'));
 console.log('PASS F02 real DOCX/PPTX/PDF pages, overflow, blank page and scanned document OCR status');
 const raster=await load('raster.pdf');
 assert.deepEqual(raster.pages.map(p=>[p.number,p.text,p.ocr_confidence]),[[1,'',null],[2,'',null]]);
 if(process.env.WEB_TEST_OCR==='1'){
   ocr=true;
   await restart();
   const recognized=await check(raster.file);
   const [first,second]=recognized.output.pages;
   assert.deepEqual([first.number,second.number],[1,2]);
   assert.match(first.text,/Monthly\s*report/i);
   assert.match(second.text,/502/);
   for(const page of [first,second]){
     assert.ok(Number.isFinite(page.ocr_confidence)&&page.ocr_confidence>=0&&page.ocr_confidence<=100);
     assert.match(page.findings.join(','),page.ocr_confidence<85?/低置信度/:/核对原图/);
   }
   assert.equal(recognized.state,'review');
   assert.equal(recognized.sha256,raster.file.sha256);
   console.log('PASS F02 OCR two scanned pages, text verified, same source bytes, confidence '+[first,second].map(p=>p.ocr_confidence).join(' / '));
 }
 const html=await load('result.html');
 assert.doesNotMatch(html.html,/external\.invalid|script|onclick|onerror|localStorage/);
 assert.match(html.html,/<svg/);assert.match(html.html,/<details>/);
 for(const kind of ['docx','pptx','xlsx']){
    const linked=await load('linked.'+kind);assert.match(linked.findings.join(','),/外部/);
 }
 for(const kind of ['csv','md','html','xlsx','docx','pptx','pdf']){
    const f=await upload('broken.'+kind,Buffer.from([0,255,252,1]));
    const broken=await check(f);assert.equal(broken.state,'review',kind);
    const huge=await upload('large.'+kind,Buffer.alloc(12*1024*1024+1,0x20));
    assert.match((await check(huge)).output.findings[0],/12 MB/);
    const privateFile=await upload('alpha.'+kind,'private-fixture-alpha-'+kind);
    await check(privateFile,{}, {...bob,status:404});
    assert.equal(JSON.stringify(await request('/files',undefined,bob)).includes('private-fixture-alpha'),false);
 }
 console.log('PASS F03 HTML allowlist, linked content, damaged, oversized and cross-owner markers for all seven formats');
 formats='md';await restart();
 assert.equal((await check(csv.file)).state,'review');
 await restart(true,{features:[]});await check(csv.file,{}, {status:403});
 await request(path+'/download?'+new URLSearchParams(input(csv.file)));
 formats='csv,xlsx,md,docx,pptx,pdf,html';
 await restart();
 console.log('PASS F04 per-format and global rollback retains original download');
}
await fixture(async ctx=>{
 execFileSync(python,['-I','scripts/file-samples.py',ctx.root],{timeout:16000});
 if(!options['web-only'])await api(ctx);
 if(!options['api-only'])await web(ctx);
}, true, engine);
async function web(ctx){
 const {page,upload,root,request}=ctx;
 async function ensureFile(name){
   return (await request('/files?q='+encodeURIComponent(name))).find(f=>f.name===name)??upload(name,await readFile(join(root,name)));
 }
 const pdf=await ensureFile('result.pdf'),html=await ensureFile('result.html');
 const mobile=await page('/files',false,false);
 mobile.setDefaultTimeout(22000);
 await mobile.getByLabel('按文件名筛选').fill('result.pdf');
 await mobile.getByRole('button',{name:'预览 result.pdf',exact:true}).click();
 await visible(mobile,'第 1 / 2 页');
 await button(mobile,'下一页').click();
 await visible(mobile,'第 2 / 2 页');
 await mobile.locator('.up-paper img').evaluate(img=>img.decode());
 await capture(ctx,mobile,'files-pages');
 const [file]=await Promise.all([mobile.waitForEvent('download'),button(mobile,'下载此版').click()]);
 assert.equal(sha(await readFile(await file.path())),pdf.sha256);
 await mobile.close();
 const pc=await page('/files',false,false);
 const foreign=[];
 await pc.route('https://external.invalid/**',r=>{foreign.push(r.request().url());r.abort();});
 await pc.getByLabel('按文件名筛选').fill('result.html');
 await pc.getByRole('button',{name:'预览 result.html',exact:true}).click();
 const frame=pc.frameLocator('iframe[title=报告预览]');
 await frame.getByText('Show chart',{exact:true}).click();
 await frame.getByText('Five rows',{exact:true}).waitFor();
 assert.equal(await frame.locator('script,iframe,form,img,link').count(),0);
 assert.equal(await pc.locator('iframe').getAttribute('sandbox'),'');
 assert.equal(await frame.locator('body').evaluate(()=>{try{return localStorage.getItem('wency.console.token')!==null;}catch{return false;}}),false);
 assert.deepEqual(foreign,[]);assert.ok(pc.url().includes(html.id));
 await capture(ctx,pc,'files-interactive');
 await pc.close();
 const slide=await ensureFile('overflow.pptx');
 const tab=await page('/files/check/'+slide.id,false,false);
 tab.setDefaultTimeout(20000);
 await visible(tab,'文本框超出页面边界');
 await capture(ctx,tab,'files-overflow');
 await tab.close();
 console.log('PASS F05 desktop pagination, pinned download, isolated native HTML interaction with no external requests or session access, overflow');
}
