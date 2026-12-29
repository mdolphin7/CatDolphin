const {test} = require('node:test');
const assert = require('node:assert/strict');
const {parseFrames, parseImport, summarize} = require('./frames.js');

function frame(size = 1) {
  const usage = {calls:0, input:0, output:0, cached:0, unreported_calls:0, invalid_calls:0,
    known_cost_microusd:0, unpriced_calls:0};
  const runs = Array.from({length:size}, (_, i) => ({id:i+1, parent:i || null,
    label:'<example> & "quote"', state:'running', usage:{...usage}}));
  return {ledger:{runs, active:size, active_children:Math.max(0,size-1), runs_without_usage:size, totals:usage},
    project_reviews:[], more_reviews:false};
}

test('keeps snapshots independent and preserves labels and usage', () => {
  const f = frame(2);
  const u = {...f.ledger.totals, calls:1, input:1200, cached:400, output:80, unpriced_calls:1,
    unreported_calls:2, invalid_calls:1};
  f.ledger.runs[1].usage = u;
  f.ledger.totals = u;
  f.ledger.runs_without_usage = 1;
  f.project_reviews.push({seq:7, attempt:2, event_id:'review'});
  const data = [frame(0), f, f];
  assert.deepEqual(parseFrames(data.map(x => JSON.stringify(x)).join('\r\n')), data);
});

test('enforces frame and run limits', () => {
  const line = JSON.stringify(frame(0)) + '\n';
  assert.equal(parseFrames(line.repeat(60)).length, 60);
  assert.throws(() => parseFrames(line.repeat(61)));
  assert.equal(parseFrames(JSON.stringify(frame(500)))[0].ledger.runs.length, 500);
  assert.throws(() => parseFrames(JSON.stringify(frame(501))));
});

test('rejects malformed topology, counts and reviews', () => {
  for (const change of [f => f.ledger.runs[1].parent = 2, f => f.ledger.runs[1].id = 1,
    f => f.ledger.runs[0].state = 'absent', f => f.ledger.runs[1].parent = 99,
    f => f.ledger.active = 1, f => f.ledger.runs[0].usage.cached = 1,
    f => f.ledger.totals.input = 7, f => f.ledger.runs[1].id = 2**53,
    f => f.more_reviews = true, f => f.project_reviews.push({})]) {
    const f = frame(2);
    change(f);
    assert.throws(() => parseFrames(JSON.stringify(f)));
  }
});

test('counts roots separately and folds each descendant into its task once', () => {
  const f = frame(5);
  const {runs} = f.ledger;
  runs[2].state = 'succeeded';
  runs[3].parent = null;
  runs[4].parent = null;
  runs[4].state = 'failed';
  Object.assign(runs[0].usage, {calls:1, input:20, output:5, cached:10});
  Object.assign(runs[2].usage, {calls:1, input:80, output:15, cached:30, unpriced_calls:1});
  Object.assign(runs[1].usage, {unreported_calls:1, invalid_calls:1});
  Object.assign(f.ledger, {active:3, active_children:1, runs_without_usage:3});
  Object.assign(f.ledger.totals, {calls:2, input:100, output:20, cached:40,
    unreported_calls:1, invalid_calls:1, unpriced_calls:1});
  const {ledger} = parseFrames(JSON.stringify(f))[0];
  for (let i = 0; i < 2; i++) {
    const {activeTasks, groups} = summarize(ledger);
    assert.equal(activeTasks, 2);
    assert.deepEqual(groups.get(1), {usage:f.ledger.totals, descendants:2, active:1});
    assert.equal(groups.get(2).usage.input, 80);
    assert.equal(groups.get(4).usage.calls, 0);
    assert.deepEqual(ledger, f.ledger);
  }
});

function report() {
  const empty = frame().ledger.totals;
  const usage = {...empty, input:70, output:10, cached:30, calls:2, unpriced_calls:2};
  const base = 'a'.repeat(40);
  return {base, run_id:1, elapsed_ms:800, retries:1, succeeded:1, failed:1, cancelled:0, skipped:0,
    usage:{...usage, unreported_calls:1}, tasks:[
      {run_id:2, name:'fix_price', state:'succeeded', elapsed_ms:500, retries:1,
        attempt_outcomes:['visible_failed','verified'], failure_reason:null, usage,
        receipt:{run_id:2, base, attempts:2, candidate_checks:2, holdout_checks:1, tests:2,
          holdout_tests:1, baseline_failures:1, patch:'private diff', file:'private.py'}},
      {run_id:3, name:'fix_hours', state:'failed', elapsed_ms:200, retries:0,
        attempt_outcomes:['missing_usage'], failure_reason:'missing_usage', receipt:null,
        usage:{...empty, unreported_calls:1}}
    ]};
}

test('projects a single local repair report without retaining patch data', () => {
  const data = report();
  const [f] = parseImport(JSON.stringify(data, null, 2));
  assert.equal(f.ledger.runs.length, 3);
  assert.equal(f.ledger.runs[0].state, 'failed');
  assert.deepEqual(f.ledger.runs[1].steps, ['visible_failed','verified']);
  assert.equal(f.ledger.runs[2].reason, 'missing_usage');
  assert.deepEqual(summarize(f.ledger).groups.get(1).usage, data.usage);
  assert.equal(summarize(f.ledger).activeTasks, 0);
  assert.doesNotMatch(JSON.stringify(f), /private|patch/);
  const line = JSON.stringify(frame());
  assert.equal(parseImport(line + '\n' + line).length, 2);
  assert.throws(() => parseImport(JSON.stringify(data) + '\n' + line));
});

test('distinguishes cancellation from skipped work and unknown usage', () => {
  const data = report();
  Object.assign(data, {cancelled:1, skipped:2, failed:0});
  Object.assign(data.tasks[1], {state:'cancelled', failure_reason:null, attempt_outcomes:['incomplete']});
  const [f] = parseImport(JSON.stringify(data));
  assert.equal(f.ledger.runs[0].state, 'cancelled');
  assert.equal(f.ledger.runs.length, 3);
  assert.equal(f.batch.skipped, 2);
  assert.equal(f.ledger.totals.unreported_calls, 1);
});

test('rejects inconsistent batch counts, outcomes, receipts and identities', () => {
  for (const change of [d => d.failed++, d => d.skipped++, d => d.retries++, d => d.elapsed_ms = 20,
    d => d.tasks[0].receipt.base = 'b'.repeat(40), d => d.tasks[1].name = 'fix_price',
    d => d.run_id = 4, d => d.tasks[1].run_id = 2, d => d.tasks[0].receipt.run_id = 3, d => d.tasks[1].name = '<bad>',
    d => d.tasks[0].receipt = null, d => d.tasks[0].receipt.holdout_tests = 0,
    d => d.tasks[1].receipt = d.tasks[0].receipt, d => d.tasks[0].attempt_outcomes.reverse(),
    d => d.tasks[0].attempt_outcomes[0] = 'incomplete', d => d.tasks[1].failure_reason = 'raw error',
    d => d.tasks[1].attempt_outcomes = [], d => d.usage.input++, d => d.run_id = 2**53,
    d => d.tasks[0].usage.input = '0'.repeat(100000), d => d.tasks[0].usage.cached = 71, d => d.ledger = frame().ledger]) {
    const data = report();
    change(data);
    assert.throws(() => parseImport(JSON.stringify(data)));
  }
});

test('checks attempt order, verification counts, usage gaps and import bounds', () => {
  for (const change of [t => t.attempt_outcomes[0] = 'repeated', t => t.receipt.holdout_checks++,
    t => t.receipt.candidate_checks--, t => t.receipt.patch = ' ', t => t.receipt.attempts++,
    t => t.name = 'x'.repeat(129), t => t.elapsed_ms = Number.MAX_SAFE_INTEGER + 1]) {
    const data = report();
    change(data.tasks[0]);
    assert.throws(() => parseImport(JSON.stringify(data)));
  }
  const data = report();
  data.tasks[1].attempt_outcomes = ['invalid_edit'];
  data.tasks[1].failure_reason = 'attempt_budget';
  assert.throws(() => parseImport(JSON.stringify(data)));
  assert.throws(() => parseImport(' '.repeat(16 * 1024 * 1024) + '{}'));
  assert.throws(() => parseImport((JSON.stringify(frame()) + '\n').repeat(61)));
});

function viewer(fetch, planned) {
  const fs = require('node:fs');
  const vm = require('node:vm');
  const read = file => fs.readFileSync(require('node:path').join(__dirname, file), 'utf8');
  class Element {
    children = [];
    dataset = {};
    contains() { return false; }
    set textContent(value) { this.children = []; this.text = String(value); }
    get textContent() { return [this.text, ...this.children.map(c => c.textContent)].join(' '); }
    append(...children) { this.children.push(...children); }
    replaceChildren(...children) { this.textContent = ''; this.append(...children); }
    setAttribute(key, value) { this[key] = value; }
  }
  const nodes = Object.fromEntries([...read('index.html').matchAll(/id="([a-z]+)"/g)].map(m => [m[1], new Element()]));
  const document = {getElementById:id => nodes[id], createElement:() => new Element()};
  if (fetch) {
    document.body = {dataset:{watch:'session', planned}, classList:{add(){}, remove(){}}};
    document.querySelector = () => new Element();
  }
  const ctx = vm.createContext({document, TextEncoder, TextDecoder, fetch, AbortController,
    setTimeout:(fn, ms) => { if (ms === 500) queueMicrotask(fn); }, clearTimeout:() => {}});
  for (const file of ['frames.js', 'view.js']) vm.runInContext(read(file), ctx);
  return nodes;
}

test('switching views clears batch details and stale imports cannot overwrite a newer result', async () => {
  const nodes = viewer();
  const open = bytes => nodes.file.onchange({target:{files:[{size:1000, arrayBuffer:async () => bytes}]}});
  const batch = Buffer.from(JSON.stringify(report()));
  await open(batch);
  assert.equal(nodes.timeline.hidden, true);
  assert.match(nodes.details.textContent, /80 tokens/);
  assert.equal(nodes.recovery.hidden, false);
  assert.match(nodes.recovery.textContent, /Visible checks failed.*1 \/ 1 recovered.*80 reported tokens/);
  assert.match(nodes.recovery.textContent, /Tokens unknown.*Missing reports: 1/);
  assert.doesNotMatch(nodes.recovery.textContent, /fix_price|private|patch/);
  const [, children] = nodes.map.children[0].children;
  children.children[1].children[0].onclick();
  assert.match(nodes.details.textContent, /fix_hours.*missing_usage/);
  assert.doesNotMatch(nodes.details.textContent, /private/);
  const previous = nodes.details.textContent;
  await open(Buffer.from([255]));
  assert.match(nodes.error.textContent, /failed/i);
  assert.equal(nodes.details.textContent, previous);
  let release;
  const pending = open(new Promise(resolve => { release = resolve; }));
  await open(Buffer.from(JSON.stringify(frame())));
  release(batch);
  await pending;
  assert.equal(nodes.timeline.hidden, false);
  assert.match(nodes.title.textContent, /Imported history/);
  assert.doesNotMatch(nodes.details.textContent, /fix_hours/);
  assert.equal(nodes.recovery.hidden, true);
  assert.equal(nodes.recovery.textContent.trim(), '');
});


test('live mode polls the fixed session, then stops without showing example data', async () => {
  for (const state of ['finished','stale','invalid','ended','offline']) {
    const requests = [];
    const done = frame(2);
    done.ledger.active = done.ledger.active_children = 0;
    for (const r of done.ledger.runs) r.state = 'failed';
    const nodes = viewer(async (url, options) => {
      requests.push([url, options]);
      if (requests.length === 1) return {ok:true, json:async () => ({state:'live', frame:frame(2)})};
      if (state === 'offline') throw new Error('offline');
      return {ok:true, json:async () => ({state, frame:done})};
    });
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(requests.length, 2);
    for (const [url, options] of requests) {
      assert.equal(url, '/frame');
      assert.equal(options.headers['X-CatDolphin-Watch'], 'session');
      assert.equal(options.redirect, 'error');
      assert.equal(options.credentials, 'omit');
    }
    assert.equal(nodes.file.disabled, true);
    assert.equal(nodes.timeline.hidden, true);
    assert.doesNotMatch(nodes.map.textContent, /Weekly Report/);
    if (state === 'finished') assert.match(nodes.title.textContent, /Batch failed/);
    else assert.match(nodes.error.textContent, /current status|final result/);
  }
});

test('a stopped stream still shows the last validated counts on first load and between polls', async () => {
  for (const state of ['ended', 'stale', 'invalid']) {
    const data = frame(2);
    const usage = {...data.ledger.totals, calls:1, input:33, output:12, unpriced_calls:1};
    data.ledger.runs[1].usage = usage;
    data.ledger.totals = usage;
    data.ledger.runs_without_usage = 1;
    const responses = [{state, frame:data}];
    if (state === 'stale') responses.unshift({state:'live', frame:frame(2)});
    const nodes = viewer(async () => ({ok:true, json:async () => responses.shift()}));
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(nodes.viewer.hidden, false);
    assert.match(nodes.title.textContent, /Updates stopped/);
    assert.match(nodes.error.textContent, /current status|final result/);
    assert.match(nodes.details.textContent, /45 tokens/);
  }
});

test('pair failure overrides two individual successes without retaining patches', () => {
  const data = report();
  const read = () => parseImport(JSON.stringify(data))[0];
  data.integration = 'passed';
  assert.throws(read);
  data.integration = 'skipped';
  assert.equal(read().ledger.runs[0].state, 'failed');
  const [first] = data.tasks;
  data.tasks[1] = {...first, name:'second', run_id:3, receipt:{...first.receipt, run_id:3}};
  Object.assign(data, {failed:0, succeeded:2, elapsed_ms:1000, retries:2});
  for (const key in data.usage) data.usage[key] = first.usage[key] * 2;
  assert.throws(read);
  for (const status of ['failed','passed','error','timeout']) {
    data.integration = status;
    if (status === 'passed') data.combined_patch = 'private combined patch';
    const f = read();
    assert.equal(f.ledger.runs[0].state, status === 'passed' ? 'succeeded' : 'failed');
    assert.equal(f.batch.integration, status);
    assert.equal(f.batch.recovery.recovered, 2);
    assert.doesNotMatch(JSON.stringify(f), /private|patch/);
  }
});

test('partial usage displays both reported tokens and missing reports even at zero', async () => {
  const nodes = viewer();
  for (const input of [12, 0]) {
    const data = report();
    const [a, b] = data.tasks;
    a.attempt_outcomes = ['rejected', 'verified'];
    b.attempt_outcomes = ['visible_failed', 'missing_usage'];
    b.retries = 1;
    data.retries = 2;
    Object.assign(b.usage, {calls:1, input});
    data.usage.calls++;
    data.usage.input += input;
    const bytes = Buffer.from(JSON.stringify(data));
    await nodes.file.onchange({target:{files:[{size:bytes.length, arrayBuffer:async () => bytes}]}});
    const card = nodes.recovery.children.at(-1).children[1];
    assert.match(card.textContent, /Visible checks failed/);
    assert.ok(card.textContent.includes(input + ' reported tokens · Missing reports: 1'));
  }
});

test('counts a fourth-call recovery once and keeps repeat and budget counts separate', async () => {
  const data = report();
  const [a, b] = data.tasks;
  a.attempt_outcomes = ['independent_failed', 'repeated', 'repeated', 'verified'];
  a.retries = 3;
  a.usage.calls = 4;
  Object.assign(a.receipt, {attempts:4, holdout_checks:2});
  Object.assign(b, {attempt_outcomes:['independent_failed', 'repeated'], retries:1, failure_reason:'attempt_budget'});
  Object.assign(b.usage, {calls:2, input:10, output:4, unreported_calls:0});
  Object.assign(data.usage, {calls:6, input:80, output:14, unreported_calls:0});
  data.retries = 4;
  const read = () => parseImport(JSON.stringify(data))[0].batch.recovery;
  assert.deepEqual(read(), {immediate:0, recovered:1, repeated:3, recoveredAfterRepeat:1,
    unchanged:{consecutive:0, recovered:0, only:0, calls:0, tokens:0},
    groups:[{first:'independent_failed', tasks:2, recovered:1, repeats:3, attemptLimit:1,
      outputLimit:0, cancelled:0, other:0, calls:6, tokens:94, missing:0}]});
  const nodes = viewer();
  const bytes = Buffer.from(JSON.stringify(data));
  await nodes.file.onchange({target:{files:[{size:bytes.length, arrayBuffer:async () => bytes}]}});
  const summary = nodes.recovery.textContent;
  assert.ok(summary.includes('A successful final retry counts as a recovery.'));
  assert.ok(summary.includes('1 / 2 recovered'));
  assert.ok(summary.includes('Failed at attempt limit: 1'));
  assert.ok(summary.includes('Failed at output limit: 0'));
  b.failure_reason = 'output_budget';
  assert.equal(read().groups[0].outputLimit, 1);
  assert.equal(read().groups[0].attemptLimit, 0);
});

test('separates first-pass, pre-call and cancelled tasks from skipped work', () => {
  const data = report();
  const [a, b] = data.tasks;
  a.attempt_outcomes = ['verified'];
  a.retries = data.retries = 0;
  a.usage.calls = a.usage.unpriced_calls = data.usage.calls = data.usage.unpriced_calls = 1;
  a.receipt.attempts = a.receipt.candidate_checks = 1;
  b.attempt_outcomes = [];
  b.failure_reason = 'selection';
  b.usage.unreported_calls = data.usage.unreported_calls = 0;
  const read = () => parseImport(JSON.stringify(data))[0].batch.recovery;
  assert.equal(read().immediate, 1);
  assert.equal(read().groups[0].first, 'no_attempt');
  assert.equal(read().groups[0].other, 1);
  Object.assign(data, {cancelled:1, failed:0, skipped:3});
  Object.assign(b, {state:'cancelled', failure_reason:null});
  const [row] = read().groups;
  assert.equal(row.tasks, 1);
  assert.equal(row.cancelled, 1);
  assert.equal(row.other, 0);
});

test('replaces recovery groups across batches and rejects excess tasks or attempts', async () => {
  const nodes = viewer();
  const open = data => {
    const bytes = Buffer.from(JSON.stringify(data));
    return nodes.file.onchange({target:{files:[{size:bytes.length, arrayBuffer:async () => bytes}]}});
  };
  const data = report();
  const [first] = data.tasks;
  function setSize(tasks, attempts) {
    const steps = [...Array(attempts - 1).fill('rejected'), 'verified'];
    const usage = {...first.usage, calls:attempts, unpriced_calls:attempts};
    data.tasks = Array.from({length:tasks}, (_, i) => ({...first, run_id:i+2, name:'task_'+i,
      usage, retries:attempts-1, attempt_outcomes:steps,
      receipt:{...first.receipt, run_id:i+2, attempts, candidate_checks:attempts}}));
    for (const key in usage) data.usage[key] = usage[key] * tasks;
    Object.assign(data, {succeeded:tasks, failed:0, retries:tasks*(attempts-1), elapsed_ms:tasks*first.elapsed_ms});
  }
  setSize(8, 4);
  await open(data);
  const prior = nodes.recovery.textContent;
  assert.match(prior, /Rejected edit.*8 \/ 8 recovered.*640 reported tokens/);
  for (const [tasks, attempts] of [[9, 4], [8, 5]]) {
    setSize(tasks, attempts);
    await open(data);
    assert.match(nodes.error.textContent, /failed/i);
    assert.equal(nodes.recovery.textContent, prior);
  }
  setSize(2, 1);
  await open(data);
  assert.match(nodes.recovery.textContent, /Verified on first try: 2/);
  assert.doesNotMatch(nodes.recovery.textContent, /Rejected edit|640 reported tokens/);
  await open(report());
  assert.match(nodes.recovery.textContent, /Visible checks failed/);
  assert.doesNotMatch(nodes.recovery.textContent, /Verified on first try: 2/);
});

test('unchanged edits are neither candidate checks nor repeats and legacy invalid edits stay distinct', async () => {
  const nodes = viewer();
  const data = report();
  const first = data.tasks[0];
  first.receipt.candidate_checks = 1;
  for (const [code, label] of [['unchanged','Unchanged return line'], ['invalid_edit','Invalid edit']]) {
    first.attempt_outcomes = [code, 'verified'];
    const bytes = Buffer.from(JSON.stringify(data));
    const {recovery} = parseImport(bytes.toString())[0].batch;
    assert.equal(recovery.groups[0].first, code);
    assert.equal(recovery.recovered, 1);
    assert.equal(recovery.repeated, 0);
    await nodes.file.onchange({target:{files:[{size:bytes.length, arrayBuffer:async () => bytes}]}});
    assert.ok(nodes.recovery.textContent.includes(label));
  }
  first.attempt_outcomes = ['unchanged', 'verified'];
  first.receipt.candidate_checks = 2;
  assert.throws(() => parseImport(JSON.stringify(data)));
});

test('counts consecutive unchanged tasks once and excludes mixed attempts from their cost', async () => {
  const data = report();
  const [a, b] = data.tasks;
  a.attempt_outcomes = ['unchanged', 'unchanged', 'unchanged', 'verified'];
  a.retries = 3;
  a.usage.calls = a.receipt.attempts = 4;
  a.receipt.candidate_checks = 1;
  b.attempt_outcomes = ['unchanged', 'unchanged'];
  b.retries = 1;
  b.failure_reason = 'attempt_budget';
  Object.assign(b.usage, {calls:2, input:1200, cached:500, output:20, unreported_calls:0});
  Object.assign(data.usage, {calls:6, input:1270, cached:530, output:30, unreported_calls:0});
  data.retries = 4;
  const read = () => parseImport(JSON.stringify(data))[0].batch.recovery.unchanged;
  assert.deepEqual(read(), {consecutive:2, recovered:1, only:1, calls:2, tokens:1220});
  const nodes = viewer();
  const open = async () => {
    const bytes = Buffer.from(JSON.stringify(data));
    await nodes.file.onchange({target:{files:[{size:bytes.length, arrayBuffer:async () => bytes}]}});
    return nodes.recovery.textContent;
  };
  assert.match(await open(), /consecutive unchanged edits: 2.*Later verified: 1.*2 calls.*1,220 reported tokens/);
  a.attempt_outcomes[1] = b.attempt_outcomes[1] = 'invalid_edit';
  assert.equal(read().consecutive, 0);
  assert.doesNotMatch(await open(), /consecutive unchanged|1,220 reported tokens/);
  b.attempt_outcomes = ['unchanged', 'unchanged', 'missing_usage'];
  b.failure_reason = 'missing_usage';
  b.usage.unreported_calls = data.usage.unreported_calls = 1;
  b.retries++;
  data.retries++;
  assert.deepEqual(read(), {consecutive:1, recovered:0, only:0, calls:0, tokens:0});
  assert.doesNotMatch(await open(), /only unchanged edits/);
});

function watched(root, ...children) {
  const data = frame(1 + children.length);
  const states = [root, ...children];
  data.ledger.runs.forEach((row, i) => {
    row.state = states[i];
    if (i) row.parent = 1;
  });
  data.ledger.active = states.filter(s => s === 'running').length;
  data.ledger.active_children = children.filter(s => s === 'running').length;
  return data;
}

test('only the terminal count distinguishes a task gap from waiting for the parent', async () => {
  for (const end of ['succeeded', 'failed', 'cancelled']) {
    const responses = [watched('running', 'succeeded'), watched('running', 'succeeded', 'running'),
      watched('running', 'succeeded', 'succeeded'), watched(end, 'succeeded', 'succeeded')];
    const seen = [];
    const nodes = viewer(async () => {
      if (responses.length < 4) seen.push(nodes.phase.textContent);
      const frame = responses.shift();
      return {ok:true, json:async () => ({state:responses.length ? 'live' : 'finished', frame})};
    }, '2');
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(seen, ['1 / 2 repairs finished · Batch running', '1 / 2 repairs finished · Batch running',
      '2 / 2 repairs finished · Awaiting final batch result']);
    assert.equal(nodes.progress.hidden, false);
    assert.equal(nodes.phase.textContent, '2 / 2 repairs finished · Batch ' + end);
    assert.equal(nodes.completed.value, 2);
    assert.equal(nodes.completed.max, 2);
    assert.match(nodes.outcomes.textContent, /2 passed · 0 failed/);
  }
});

test('stale or disconnected watchers hide progress and piped counts never authorize it', async () => {
  const frame = watched('running', 'failed', 'succeeded');
  for (const state of ['stale', 'invalid', 'ended', 'offline']) {
    let first = true;
    const nodes = viewer(async () => {
      if (first) {
        first = false;
        return {ok:true, json:async () => ({state:'live', frame})};
      }
      if (state === 'offline') throw new Error('offline');
      return {ok:true, json:async () => ({state, frame})};
    }, '2');
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(nodes.progress.hidden, true);
    assert.match(nodes.error.textContent, /current status|final result/);
  }
  for (const planned of [undefined, '1', '9', '8']) {
    const data = watched('succeeded', 'succeeded', 'succeeded');
    data.planned = 2;
    const nodes = viewer(async () => ({ok:true, json:async () => ({state:'finished', frame:data})}), planned);
    await new Promise(resolve => setImmediate(resolve));
    assert.notEqual(nodes.progress.hidden, false);
    assert.equal(nodes.title.textContent, planned ? 'Disconnected' : 'Batch succeeded');
  }
});

test('planned progress counts finished repairs separately from cancellations and unstarted work', async () => {
  const data = watched('cancelled', 'succeeded', 'failed', 'cancelled');
  const fetch = async () => ({ok:true, json:async () => ({state:'finished', frame:data})});
  const nodes = viewer(fetch, '8');
  const excess = viewer(fetch, '2');
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(nodes.completed.value, 2);
  assert.equal(nodes.completed.max, 8);
  assert.equal(nodes.phase.textContent, '2 / 8 repairs finished · Batch cancelled');
  assert.equal(nodes.outcomes.textContent, '1 passed · 1 failed · 1 cancelled · 5 not started');
  assert.equal(excess.progress.hidden, true);
  assert.equal(excess.title.textContent, 'Disconnected');
});

test('a failed parent before dispatch leaves both planned repairs unstarted', async () => {
  const frame = watched('failed');
  const nodes = viewer(async () => ({ok:true, json:async () => ({state:'finished', frame})}), '2');
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(nodes.title.textContent, 'Batch failed');
  assert.equal(nodes.phase.textContent, '0 / 2 repairs finished · Batch failed');
  assert.equal(nodes.outcomes.textContent, '0 passed · 0 failed · 0 cancelled · 2 not started');
});
