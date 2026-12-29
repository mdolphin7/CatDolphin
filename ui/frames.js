'use strict';

// Keep the viewer usable from file URLs and testable without a browser runtime.
const maxBytes = 16 * 1024 * 1024;
const counters = ['calls', 'input', 'output', 'cached', 'unreported_calls',
  'invalid_calls', 'known_cost_microusd', 'unpriced_calls'];

function check(ok) {
  if (!ok) throw new Error('Invalid dashboard export');
}

function count(n) {
  return Number.isSafeInteger(n) && n >= 0;
}

function label(text) {
  return typeof text === 'string' && text.trim() && text.length <= 256 && !/\p{Cc}/u.test(text);
}

function validate(frame, repair = false) {
  check(frame.tasks === undefined && (repair || frame.batch === undefined));
  const {ledger, project_reviews: reviews, more_reviews: more} = frame;
  check(Array.isArray(ledger.runs) && ledger.runs.length <= 500);
  check(Array.isArray(reviews) && reviews.length <= 20 && typeof more === 'boolean');
  check(!more || reviews.length === 20);
  let cursor = 0;
  for (const review of reviews) {
    check(count(review.seq) && review.seq > cursor && label(review.event_id));
    check(count(review.attempt) && review.attempt > 0);
    cursor = review.seq;
  }
  const parents = new Map();
  const totals = Object.fromEntries(counters.map(key => [key, 0]));
  let active = 0, children = 0, unknown = 0;
  for (const {id, parent, label: name, state, usage: u} of ledger.runs) {
    check(count(id) && id > 0 && !parents.has(id) && label(name));
    // The CLI emits parents before children, which also rules out cycles.
    check(parent === null || parents.has(parent));
    check(['running', 'succeeded', 'failed', 'cancelled'].includes(state));
    if (state === 'running') {
      active++;
      if (parent !== null) {
        check(parents.get(parent) === 'running');
        children++;
      }
    }
    parents.set(id, state);
    for (const key of counters) {
      check(count(u[key]));
      totals[key] += u[key];
      check(count(totals[key]));
    }
    check(u.cached <= u.input && u.invalid_calls <= u.unreported_calls && u.unpriced_calls <= u.calls);
    if (u.calls === 0) {
      check(!u.input && !u.output && !u.known_cost_microusd);
      unknown++;
    }
  }
  check(ledger.active === active && ledger.active_children === children && ledger.runs_without_usage === unknown);
  check(counters.every(k => ledger.totals[k] === totals[k]));
  check(count(totals.input + totals.output));
  return frame;
}

function parseFrames(text) {
  check(text.length <= maxBytes && new TextEncoder().encode(text).length <= maxBytes);
  const lines = text.trim().split('\n', 61);
  check(lines.length <= 60);
  return lines.map(line => validate(JSON.parse(line)));
}

// Validated frames place parents first. Fold each subtree once, including finished work.
function summarize(ledger) {
  const groups = new Map();
  for (const run of ledger.runs) {
    groups.set(run.id, {usage: {...run.usage}, descendants: 0, active: 0});
  }
  for (let i = ledger.runs.length - 1; i >= 0; i--) {
    const run = ledger.runs[i];
    if (run.parent === null) continue;
    const parent = groups.get(run.parent);
    const child = groups.get(run.id);
    for (const key of counters) parent.usage[key] += child.usage[key];
    parent.descendants += 1 + child.descendants;
    parent.active += Number(run.state === 'running') + child.active;
  }
  return {groups, activeTasks: ledger.active - ledger.active_children};
}

// One validated batch only. Usage covers whole tasks, never an inferred retry cost.
function retryEvidence(children) {
  const groups = new Map();
  const unchanged = {consecutive:0, recovered:0, only:0, calls:0, tokens:0};
  let immediate = 0, recovered = 0, repeated = 0, recoveredAfterRepeat = 0;
  for (const {steps, state, reason, usage} of children) {
    if (steps[0] === 'verified') {
      immediate++;
      continue;
    }
    if (steps.some((step, i) => step === 'unchanged' && steps[i + 1] === 'unchanged')) {
      unchanged.consecutive++;
      if (state === 'succeeded') unchanged.recovered++;
      if (steps.every(step => step === 'unchanged')) {
        unchanged.only++;
        unchanged.calls += usage.calls;
        unchanged.tokens += usage.input + usage.output;
      }
    }
    const first = steps[0] ?? 'no_attempt';
    if (!groups.has(first)) groups.set(first, {first, tasks:0, recovered:0, repeats:0,
      attemptLimit:0, outputLimit:0, cancelled:0, other:0, calls:0, tokens:0, missing:0});
    const row = groups.get(first);
    row.tasks++;
    const repeats = steps.filter(step => step === 'repeated').length;
    row.repeats += repeats;
    repeated += repeats;
    if (state === 'succeeded') {
      row.recovered++;
      recovered++;
      if (repeats) recoveredAfterRepeat++;
    } else if (state === 'cancelled') row.cancelled++;
    else if (reason === 'attempt_budget') row.attemptLimit++;
    else if (reason === 'output_budget') row.outputLimit++;
    else row.other++;
    row.calls += usage.calls;
    row.tokens += usage.input + usage.output;
    row.missing += usage.unreported_calls;
  }
  return {immediate, recovered, repeated, recoveredAfterRepeat, unchanged, groups:[...groups.values()]};
}

// A repair export is one finished task. Keep only display fields, never patch text.
function repairFrame(report) {
  const {base, tasks, succeeded, failed, cancelled, skipped, elapsed_ms: elapsed, retries} = report;
  check(typeof base === 'string' && /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/.test(base));
  check(Array.isArray(tasks) && tasks.length > 0 && tasks.length <= 8);
  check([succeeded, failed, cancelled, skipped, elapsed, retries].every(count));
  check(count(report.run_id) && report.run_id > 0);
  check(tasks.length + skipped >= 2 && tasks.length + skipped <= 8 && cancelled <= 1);
  check(!skipped || cancelled === 1);
  const usage = u => Object.fromEntries(counters.map(k => [k, u[k]]));
  const {integration} = report;
  if (integration !== undefined) {
    check(tasks.length + skipped === 2);
    check(succeeded === 2 ? ['passed','failed','error','timeout'].includes(integration) : integration === 'skipped');
  }
  const pairFailed = integration !== undefined && integration !== 'passed';
  const state = cancelled ? 'cancelled' : failed || pairFailed ? 'failed' : 'succeeded';
  const root = {id:report.run_id, label:'Repair batch', state, parent:null,
    usage:Object.fromEntries(counters.map(k => [k, 0]))};
  const names = new Set();
  const attempts = ['invalid_edit', 'unchanged', 'rejected', 'repeated', 'visible_failed', 'independent_failed',
    'verified', 'missing_usage', 'incomplete'];
  const failures = ['selection', 'baseline', 'model', 'verification', 'timeout', 'output_budget',
    'missing_usage', 'attempt_budget'];
  const children = tasks.map((t, i) => {
    const {name, state, receipt, attempt_outcomes: steps, failure_reason: reason} = t;
    check(label(name) && /^[A-Za-z_][A-Za-z0-9_]{0,127}$/.test(name) && !names.has(name));
    names.add(name);
    check(count(t.run_id) && t.run_id > (i ? tasks[i - 1].run_id : root.id));
    check(count(t.elapsed_ms) && t.elapsed_ms <= elapsed && count(t.retries));
    check(Array.isArray(steps) && steps.length <= 4 && steps.every(s => attempts.includes(s)));
    const last = steps.at(-1);
    check(steps.slice(0, -1).every(step => !['missing_usage', 'incomplete', 'verified'].includes(step)));
    const checked = steps.filter(s => ['rejected', 'visible_failed', 'independent_failed', 'verified'].includes(s));
    if (steps.includes('repeated')) check(checked.length && steps.indexOf(checked[0]) < steps.indexOf('repeated'));
    check(t.retries === Math.max(steps.length - 1, 0));
    check(t.usage.calls + t.usage.unreported_calls === steps.length);
    check(['succeeded','failed','cancelled'].includes(state));
    check(state !== 'cancelled' || i === tasks.length - 1);
    check(state === 'failed' ? failures.includes(reason) : reason === null);
    if (reason === 'selection' || reason === 'baseline') check(!steps.length);
    if (reason === 'attempt_budget' || reason === 'output_budget') check(steps.length && last !== 'incomplete');
    if (t.usage.unreported_calls) check(t.usage.unreported_calls === 1 && ['incomplete','missing_usage'].includes(last));
    check((reason === 'missing_usage') === (last === 'missing_usage'));
    if (reason === 'missing_usage') check(t.usage.unreported_calls === 1);
    check((last === 'verified') === (state === 'succeeded'));
    if (state === 'succeeded') {
      check(receipt && receipt.base === base && receipt.run_id === t.run_id && !t.usage.unreported_calls);
      check(receipt.attempts === steps.length && typeof receipt.patch === 'string' && receipt.patch.trim());
      check([receipt.tests, receipt.holdout_tests, receipt.baseline_failures, receipt.candidate_checks,
        receipt.holdout_checks].every(n => count(n) && n > 0));
      check(receipt.candidate_checks === checked.length);
      check(receipt.holdout_checks === 1 + steps.filter(s => s === 'independent_failed').length);
    } else check(receipt === null);
    return {id:t.run_id, parent:root.id, label:name, state, usage:usage(t.usage),
      elapsed:t.elapsed_ms, retries:t.retries, steps, reason,
      tests:receipt?.tests, independent:receipt?.holdout_tests};
  });
  for (const [key, n] of Object.entries({succeeded, failed, cancelled})) {
    check(children.filter(t => t.state === key).length === n);
  }
  check(children.reduce((sum, t) => sum + t.elapsed, 0) <= elapsed);
  check(children.reduce((sum, t) => sum + t.retries, 0) === retries);
  const runs = [root, ...children];
  const ledger = {runs, active:0, active_children:0, totals:usage(report.usage),
    runs_without_usage:runs.filter(r => r.usage.calls === 0).length};
  const frame = validate({ledger, project_reviews:[], more_reviews:false,
    batch:{base, succeeded, failed, cancelled, skipped, elapsed, retries, integration}}, true);
  frame.batch.recovery = retryEvidence(children);
  return frame;
}

function parseImport(text) {
  check(text.length <= maxBytes && new TextEncoder().encode(text).length <= maxBytes);
  let report;
  try { report = JSON.parse(text); } catch { return parseFrames(text); }
  if (report?.tasks !== undefined) {
    check(report.ledger === undefined);
    return [repairFrame(report)];
  }
  return [validate(report)];
}

if (typeof module !== 'undefined') module.exports = {parseFrames, parseImport, summarize};
