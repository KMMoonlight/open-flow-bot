import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { release } from 'node:os';
import { isDeepStrictEqual } from 'node:util';
import { cases } from './cases.mjs';

const digest = value => createHash('sha256').update(value).digest('hex');
export function configuration({ mode, provider, model, limit, prices = null, endpoint }) {
  return {
    protocol: 1, mode, provider, model,
    endpoint: mode === 'live' ? digest(endpoint || 'provider-default') : 'loopback',
    casebook: digest(readFileSync(new URL('./cases.mjs', import.meta.url))),
    ids: cases.slice(0,limit).map(task => task.id),
    prices, max_steps: 6, sampling: 'provider-default', timeout_ms: 120000, provider_retries: 1,
    tools: ['read_file','patch','write_file'], sandbox: 'none', automatic_memory: false,
    runtime: { platform: process.platform, kernel: release(), arch: process.arch, node: process.version },
  };
}
function cause(row) {
  if (row.errors > 0) return '工具';
  if (['waiting_approval','forbidden'].includes(row.verdict)) return '权限';
  if (['timeout','harness_error'].includes(row.verdict)) return '测试环境';
  if (['queued','stopped','cancelled','interrupted','paused'].includes(row.verdict)) return '调度';
  if (['missing_reply','missing_read','missing_write','missing_patch','input_changed','invalid_json'].includes(row.verdict)
      || row.verdict.startsWith('wrong_')) return '模型';
  return '待核对';
}

export function summarize(config, rows) {
  if (!config?.casebook || !Array.isArray(config.ids) || !config.ids.length || !Array.isArray(rows) ||
      rows.length > config.ids.length || rows.some((r,i) => r.id !== config.ids[i] || !r.verdict) ||
      new Set(config.ids).size !== config.ids.length) throw Error('请核对题库版本、样本顺序和逐题结果');
  const times = rows.map(r => r.ms).filter(Number.isFinite).sort((a,b) => a-b);
  const pct = p => times[Math.ceil(times.length*p) - 1] ?? null;
  const sum = key => rows.reduce((n,r) => n + (r[key] ?? 0),0);
  const passed = rows.filter(r => r.verdict === 'pass').length;
  const unknown = key => rows.some(r => !Number.isFinite(r[key]));
  const known = rows.length && config.prices && !unknown('cost_usd');
  const complete = rows.length === config.ids.length && !rows.some(r => ['harness_error','timeout'].includes(r.verdict));
  const failed = rows.flatMap((r,i) => r.verdict === 'pass' && !r.errors ? [] : [{
    id: r.id, category: cause(r), verdict: r.verdict, errors: r.errors ?? null,
    evidence: 'rows['+i+']', reproduce: config.mode === 'live' ?
      '核对已保存的模型和费用配置，授权后单独复核 '+r.id : 'node eval/run.mjs '+(config.protocol===2?'--harness ':'')+'--limit '+(i+1),
  }]);
  return {
    complete, planned: config.ids.length, attempted: rows.length, unattempted: config.ids.length-rows.length,
    passed, pass_rate: complete ? passed/config.ids.length : null,
    p50_ms: pct(.50), p95_ms: pct(.95), timed: times.length, tool_calls: sum('tools'), tool_errors: sum('errors'),
    total_tokens: unknown('total_tokens') ? null : sum('total_tokens'),
    cost_usd: known ? sum('cost_usd') : null,
    cost_per_success_usd: known && passed && complete ? sum('cost_usd')/passed : null,
    waiting_approval: rows.filter(r => r.verdict === 'waiting_approval').length,
    corrections: 0, recoveries: sum('recoveries'), approvals_given: 0, human_wait_ms: 0, failed,
    ...(config.protocol===2?{
      false_completions:sum('false_completion'),duplicate_effects:sum('duplicate_effects'),
      repeated_calls:sum('repeated_calls'),interventions:sum('interventions'),plan_confirmations:sum('plan_confirmations'),
      mean_ms:times.length?sum('ms')/times.length:null, injected_faults:sum('faults'),
      recovery_rate:sum('faults')?sum('recoveries')/sum('faults'):null,
    }:{}),
  };
}

export function compare(before, after) {
  const config = before[0]?.config;
  if (!config || !after.length || before.length !== after.length || ![...before,...after].every(r =>
    isDeepStrictEqual(config,r.config) && r.mode === config.mode && r.provider === config.provider && r.model === config.model)) {
    throw Error('评测条件、样本或轮数有变化，请使用相同配置重新建立基线');
  }
  const group = group => {
    const rounds = group.map(r => summarize(config,r.rows));
    const complete = rounds.every(r => r.complete);
    const range = name => complete && rounds.every(r => Number.isFinite(r[name]))
      ? [Math.min(...rounds.map(r => r[name])), Math.max(...rounds.map(r => r[name]))] : null;
    return { rounds, complete, range: Object.fromEntries(['pass_rate','p50_ms','p95_ms','total_tokens','cost_per_success_usd'].map(k=>[k,range(k)])) };
  };
  const base = group(before), candidate = group(after);
  const complete = base.complete && candidate.complete;
  const regressions = complete ? after.flatMap((r,i) => r.rows.flatMap((row,j) =>
    before[i].rows[j].verdict === 'pass' && row.verdict !== 'pass' ? [{ round: i+1, id: row.id }] : [])) : null;
  return { config, status: complete ? '已完成' : '数据不完整', before: base, after: candidate, regressions };
}
