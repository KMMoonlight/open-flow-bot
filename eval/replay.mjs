import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { fileURLToPath } from 'node:url';

const cwd = fileURLToPath(new URL('../admin/',import.meta.url));
const suites = [
  ['A1','queue','Q01/Q02/Q06/Q08','调度'],
  ['A4','progress','I01/I02','调度'],
  ['B2','review','D01','工具'],
  ['C3','boards','C2.1 C3.1','调度'],
  ['D4','reports','W01','调度'],
];
const results = [];
for (const [id,suite,rule,stage] of suites) {
  const args = ['scripts/check-'+suite+'.mjs','--api-only'];
  if (id === 'B2') args.push('--delivery-only');
  const child = spawn(process.execPath,args,{cwd,stdio:['ignore','pipe','pipe']});
  let output = '';
  child.stdout.on('data',b=>{ output+=b; });
  child.stderr.pipe(process.stderr,{end:false});
  const [code] = await once(child,'close');
  const assertions = output.split('\n').filter(s=>s.startsWith('PASS '));
  const pass = code === 0 && assertions.some(line=>line.includes(rule));
  const reproduce = 'cd admin && node '+args.join(' ');
  results.push({ id, pass, code, assertions, reproduce, triage:pass ? null : assertions.length ? stage : '测试环境' });
}
const passed = results.filter(r=>r.pass).length;
console.log(JSON.stringify({ mode:'local-integration', attempted: results.length, passed, results },null,2));
if (passed !== suites.length) process.exitCode = 1;
