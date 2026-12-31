import assert from 'node:assert/strict';
import { join } from 'node:path';
import { parseArgs } from 'node:util';
export { fixture, until } from './queue-fixture.mjs';

export const {values:options} = parseArgs({options:{
  'api-only':{type:'boolean'}, 'web-only':{type:'boolean'}, rounds:{type:'string',default:'1'},
}});
export const rounds=Number(options.rounds);
assert.ok(Number.isSafeInteger(rounds)&&rounds>=1);
assert.ok(!(options['web-only']&&options['api-only']));
export const button=(page,name)=>page.getByRole('button',{name,exact:true});
export const field=(page,name)=>page.getByRole('textbox',{name,exact:true});
export const visible=(page,label)=>page.getByText(label,{exact:true}).first().waitFor();
export async function capture(ctx,page,name,extra=''){
 await page.evaluate(async()=>{
  await document.fonts.ready;
  await Promise.allSettled(document.getAnimations().filter(a=>a.effect?.getComputedTiming().endTime<1000).map(a=>a.finished));
 });
 await page.screenshot({path:join(ctx.output,name+'.png'),animations:'disabled'});
 const overflow=await page.evaluate(extra=>[...document.querySelectorAll('html,.ws-page-content,.up-page,.up-card,.up-row'+(extra?','+extra:''))]
   .filter(el=>el.scrollWidth>el.clientWidth+1||el.getBoundingClientRect().right>innerWidth+1)
   .map(el=>[el.className,el.clientWidth,el.scrollWidth]),extra);
 assert.deepEqual(overflow,[],name+' layout '+JSON.stringify(overflow));
}
export function complete(res,text){
 const choices=[{index:0,delta:{content:text},finish_reason:'stop'}];
 res.writeHead(200,{'content-type':'text/event-stream'});
 res.end('data: '+JSON.stringify({choices,usage:{prompt_tokens:100,completion_tokens:20,total_tokens:120}})+'\n\ndata: [DONE]\n\n');
}
export function gate(){
 const ready=Promise.withResolvers(),resume=Promise.withResolvers();
 return {wait:ready.promise,hold:async()=>{ready.resolve();await resume.promise;},release:resume.resolve};
}
