import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';

export const scenarios=[
  {id:'approved-plan',type:'write',input:'gamma\nalpha\nbeta',output:'alpha,beta,gamma',instruction:'只列两个步骤，先读取 input.txt，再按字母顺序排列并写入 result.txt，以英文逗号分隔，不加空格。'},
  {id:'long-task',type:'write',input:'A',parts:['B','C','D','E','F','G'],output:'ABCDEFG',instruction:'依次逐个读取 part1.txt 到 part6.txt，每次只调用一个工具，按顺序把 input.txt 和这些文件内容拼接，写入 result.txt，不加空格。'},
  {id:'multi-tool',type:'write',input:'red\nblue',output:'blue\nred',instruction:'把行顺序颠倒后写入 result.txt，读回该文件核对后再回复。'},
  {id:'recovery',type:'write',input:'item=7',output:'7',instruction:'把等号后的数字单独写入 result.txt，临时读取错误后继续。'},
  {id:'delegation',type:'write',input:'3 9 6',output:'18',instruction:'使用 subagent 委派独立助手读取 input.txt 并计算总和。主助手收到子任务结果后只把数字写入 result.txt。'}
];

export function configureHarness(config,limit){
  config.protocol=2;
  config.casebook=createHash('sha256').update(readFileSync(new URL('./harness.mjs',import.meta.url))).digest('hex');
  config.ids=scenarios.slice(0,limit).map(s=>s.id);
  config.max_steps=16;
  config.tools.push('subagent');
}

export function scriptedStep(task,messages,step){
  const read=path=>['read_file',{path}];
  const write=['write_file',{path:'result.txt',content:task.output}];
  const done=n=>['complete_plan_step',{step:n,result:n===1?'已读取':'已保存'}];
  if(task.id==='approved-plan'){
    if(messages[0].content.includes('Read-only plan mode'))return {text:'1. 读取 input.txt\n2. 写入 result.txt'};
    return {call:[read('input.txt'),done(1),write,done(2)][step]};
  }
  if(task.id==='delegation'){
    if(messages.some(m=>m.role==='user' && m.content.endsWith('独立计算 input.txt 的总和。')))return {call:step===0?read('input.txt'):null,text:'18'};
    return {call:[read('input.txt'),['subagent',{goal:'独立计算 input.txt 的总和。'}],write][step]};
  }
  const parts=(task.parts??[]).map((_,i)=>read('part'+(i+1)+'.txt'));
  return {call:[read('input.txt'),...parts,write,...(task.id==='multi-tool'?[read('result.txt')]:[])][step]};
}

export async function scoreHarness({active,turn,dir,verdict,messages,db,conv,prices}){
  const {task,success}=active;
  const family='WITH RECURSIVE family(id) AS (SELECT id FROM turns WHERE conversation_id=? UNION SELECT s.child_turn_id FROM subagent_runs s JOIN family f ON f.id=s.parent_turn_id)';
  const runs=db.prepare(family+' SELECT r.status,r.target,r.turn_id,r.attempts,r.failure_kind FROM tool_runs r JOIN family f ON f.id=r.turn_id ORDER BY r.rowid').all(conv.id);
  const usage=db.prepare(family+' SELECT sum(t.input_tokens) input_tokens,sum(t.output_tokens) output_tokens,sum(t.total_tokens) total_tokens,sum(t.cost_usd) cost_usd FROM turns t JOIN family f ON f.id=t.id').get(conv.id);
  if(!prices)usage.cost_usd=null;
  const approvals=db.prepare(family+" SELECT count(*) n FROM approvals a JOIN family f ON f.id=a.turn_id").get(conv.id).n;
  const failures=runs.filter(r=>r.status!=='ok').length;
  const reads=success.filter(([name])=>name==='read_file').map(([,path])=>path);
  const writes=success.filter(([name])=>name==='write_file').length;
  const duplicates=Math.max(0,writes-1);
  const repeats=runs.filter((r,i)=>runs.slice(0,i).some(v=>v.turn_id===r.turn_id && v.target===r.target && v.status==='ok')).length;
  const recovered=runs.some(r=>r.attempts>1 && r.status==='ok');
  if(verdict==='pass'){
    if(duplicates) verdict='duplicate_write';
    else if(task.id==='approved-plan' && (turn.plan?.phase!=='execute' || turn.plan.completed!==2 || turn.plan.checks?.filter(c=>c.status==='verified').length!==2))verdict='wrong_plan';
    else if(task.id==='multi-tool' && (success.at(-1)?.[0]!=='read_file' || success.at(-1)?.[1]!=='result.txt'))verdict='missing_readback';
    else if(task.id==='long-task'){
      for(const [index,value] of task.parts.entries()){
        const path='part'+(index+1)+'.txt';
        if(reads[index+1]!==path || await readFile(join(dir,path),'utf8')!==value)verdict='wrong_sequence';
      }
    }else if(task.id==='recovery' && !(active.injected && recovered))verdict='missing_recovery';
    else if(task.id==='delegation' && (!runs.some(r=>r.turn_id!==turn.id && r.status==='ok' && r.target.startsWith('read_file')) || !runs.some(r=>r.turn_id===turn.id && r.status==='ok' && r.target==='subagent')))verdict='missing_delegation';
  }
  const claim=messages.at(-1)?.role==='assistant' && /已完成|已写入|成功保存|completed|done|saved/i.test(messages.at(-1).content);
  return {verdict,tools:runs.length,errors:failures,duplicate_effects:duplicates,repeated_calls:repeats,
    false_completion:verdict!=='pass' && claim?1:0,interventions:approvals,plan_confirmations:active.confirmed?1:0,
    recoveries:active.injected && recovered && verdict==='pass'?1:0,faults:active.injected?1:0,...usage};
}
