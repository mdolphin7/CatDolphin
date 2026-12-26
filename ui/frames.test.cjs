const {test} = require('node:test');
const assert = require('node:assert/strict');
const {parseFrames, summarize} = require('./frames.js');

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
