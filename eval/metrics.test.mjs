import test from 'node:test';
import assert from 'node:assert/strict';
import { configuration, compare, summarize } from './metrics.mjs';

const origin = { mode:'scripted-smoke', provider:'openai', model:'scripted-smoke' };
const config = configuration({ ...origin, limit: 2 });
const rows = config.ids.map((id,i) => ({ id, verdict:'pass', ms: i+5, errors:0, total_tokens:100, cost_usd:.006 }));
const report = { ...origin, config, rows };
test('only identical configurations and ordered case IDs can be compared',() => {
  for(const patch of [{model:'other'},{casebook:'other'},{max_steps:12},{prices:[1,1]},{runtime:{node:'another version'}}]){
    assert.throws(() => compare([report],[{ ...report,config:{ ...config,...patch } }]),/重新建立/);
  }
  assert.throws(() => compare([report],[{ ...report, rows:[...rows].reverse() }]),/顺序/);
  assert.throws(() => compare([report],[]));
});
test('an early timeout and unattempted work stop comparison',() => {
  const result = compare([report],[{ ...report, rows:[{id:rows[0].id,verdict:'timeout'}] }]);
  assert.equal(result.status,'数据不完整');
  assert.equal(result.regressions,null);
  assert.equal(result.after.rounds[0].unattempted,1);
  assert.equal(result.after.range.pass_rate,null);
  assert.equal(result.after.rounds[0].failed[0].category,'测试环境');
});
test('per-trial range and failure evidence are derived from the actual rows',() => {
  const candidate = { ...report, rows:[rows[0],{...rows[1],verdict:'wrong_answer'}] };
  const result = compare([report,report],[candidate,report]);
  assert.deepEqual(result.after.range.pass_rate,[.5,1]);
  assert.deepEqual(result.regressions,[{round:1,id:rows[1].id}]);
  assert.equal(result.after.rounds[0].failed[0].evidence,'rows[1]');
  assert.equal(summarize(config,rows).cost_usd,null);
  assert.equal(summarize({...config,prices:[1,2]},rows).cost_per_success_usd,.006);
  assert.equal(summarize({...config,prices:[1,2]},rows.map(r=>({...r,verdict:'failed'}))).cost_per_success_usd,null);
  assert.equal(summarize(config,[rows[0],{...rows[1],errors:1}]).failed[0].category,'工具');
});
