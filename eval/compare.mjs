import { readFile } from 'node:fs/promises';
import { compare } from './metrics.mjs';

const args = process.argv.slice(2);
const split = args.indexOf('--');
if (split < 1 || split === args.length-1) throw Error('node eval/compare.mjs before1.json ... -- after1.json ...');
const load = names => Promise.all(names.map(async name => JSON.parse(await readFile(name, 'utf8'))));
const report = compare(await load(args.slice(0,split)), await load(args.slice(split+1)));
console.log(JSON.stringify(report,null,2));
if (!report.regressions || report.regressions.length || report.after.rounds.some(r => r.failed.length)) process.exitCode = 1;
