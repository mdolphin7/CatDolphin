'use strict';
const {test} = require('node:test');
const assert = require('node:assert/strict');
const {parseExperience, bindExperience} = require('./experience.js');

const zero = {calls:0, input:0, output:0, cached:0, unpriced_calls:0, known_cost_microusd:0,
  unreported_calls:0, invalid_calls:0};
const empty = {succeeded:0, failed:0, failed_without_call:0, retries:0, recovered_after_retry:0, failed_after_retry:0};
function sample() {
  const a = {...empty, batches:[1], succeeded:2, recovered_after_retry:1, retries:1,
    usage:{...zero, calls:3, input:100, cached:70, output:20, unpriced_calls:1, known_cost_microusd:5}};
  const b = {...empty, batches:[4], failed:2, failed_without_call:1,
    usage:{...zero, unreported_calls:1, invalid_calls:1}};
  return {...a, batches:[1,4], failed:2, failed_without_call:1,
    usage:{...a.usage, unreported_calls:1, invalid_calls:1}, by_batch:[a,b]};
}
const parse = d => parseExperience(JSON.stringify(d));

test('keeps completion order and gaps, permits cleared history', () => {
  const d = sample();
  assert.deepEqual(parse(d), d);
  assert.deepEqual(parse({...empty, batches:[], usage:zero, by_batch:[], retry_limits:[]}).by_batch, []);
});

test('rejects inconsistent batches, unsupported fields and unsafe numbers', () => {
  for (const mutate of [d => d.batches.reverse(), d => d.batches.push(3),
    d => { d.by_batch[1].batches[0] = d.batches[1] = 1; }, d => d.by_batch.pop(),
    d => { d.batches[0] = d.by_batch[0].batches[0] = 0; },
    d => { d.batches[0] = d.by_batch[0].batches[0] = 2**53; },
    d => { d.by_batch[0].usage.input = d.usage.input = Number.MAX_SAFE_INTEGER; },
    d => { d.usage.cached = d.by_batch[0].usage.cached = 101; },
    d => { d.by_batch[1].usage.invalid_calls = d.usage.invalid_calls = 2; },
    d => { d.usage.unpriced_calls = d.by_batch[0].usage.unpriced_calls = 3; },
    d => { d.by_batch[0].recovered_after_retry = d.recovered_after_retry = 2; },
    d => { d.by_batch[0].usage.calls = d.usage.calls = 4; },
    d => { d.by_batch[0].usage.path = 0; }, d => { d.by_batch[0].model = '<img>'; },
    d => { d.by_batch[1].usage.output = d.usage.output = 1; },
    d => { d.usage.cached++; }, d => { d.failed--; }, d => { delete d.by_batch; }]) {
    const d = sample();
    mutate(d);
    assert.throws(() => parse(d));
  }
  const text = JSON.stringify(sample());
  for (const bad of [text.replace('{', '{"failed":0,'), text.replace('100', '100.0000000000000001'),
    text.replace('100', '1e2'), ' '.repeat(65536) + text, '{', 'null']) assert.throws(() => parseExperience(bad));
});

test('validates the optional retry replay against observed totals', () => {
  const d = sample();
  d.retry_limits = [
    {attempts:1, reached:3, verified_here:1, lost_successes:1, skipped_calls:1, skipped_reported_tokens:15,
      skipped_usage:{...zero, calls:1, input:10, cached:2, output:5, unpriced_calls:1}},
    {attempts:2, reached:1, verified_here:1, lost_successes:0, skipped_calls:0, skipped_reported_tokens:0, skipped_usage:zero}
  ];
  assert.deepEqual(parse(d), d);
  for (const key of ['attempts','reached','verified_here','lost_successes','skipped_calls','skipped_reported_tokens']) {
    const bad = structuredClone(d);
    bad.retry_limits[0][key]++;
    assert.throws(() => parse(bad));
  }
  const missing = structuredClone(d);
  missing.by_batch[0].retries = missing.retries = 2;
  missing.by_batch[0].usage.calls = missing.usage.calls = 4;
  missing.retry_limits[0].skipped_calls = missing.retry_limits[0].skipped_usage.calls = 2;
  missing.retry_limits[1].verified_here = 0;
  missing.retry_limits[1].lost_successes = 1;
  missing.retry_limits[1].skipped_calls = 1;
  missing.retry_limits[1].skipped_reported_tokens = 15;
  missing.retry_limits[1].skipped_usage = {...d.retry_limits[0].skipped_usage, unpriced_calls:0};
  missing.retry_limits.push({...d.retry_limits[1], attempts:3});
  assert.deepEqual(parse(missing), missing);
  missing.by_batch[1].usage.invalid_calls = missing.usage.invalid_calls = 0;
  missing.retry_limits[0].skipped_usage.calls = 1;
  missing.retry_limits[0].skipped_usage.unreported_calls = 1;
  missing.retry_limits[0].skipped_usage.unpriced_calls = 0;
  assert.throws(() => parse(missing));
  d.retry_limits.pop();
  assert.throws(() => parse(d));
});

test('clear and replacement supersede pending reads without exposing errors', async () => {
  const nodes = {file:{}, clear:{}, report:{replaceChildren() {}}, status:{}, error:{}};
  bindExperience({getElementById: id => nodes[id]});
  const open = (...files) => { nodes.file.files = files; return nodes.file.onchange(); };
  let reject;
  const slow = {size:1, arrayBuffer:() => new Promise((_, fail) => { reject = fail; })};
  const older = open(slow);
  const failOld = reject;
  const newer = open(slow);
  failOld(Error('secret'));
  await older;
  assert.match(nodes.status.textContent, /Reading/);
  nodes.clear.onclick();
  reject(Error('secret'));
  await newer;
  assert.equal(nodes.error.textContent, '');
  let read = false;
  const large = {size:65537, arrayBuffer() { read = true; }};
  await open(large);
  assert.equal(read, false);
  assert.match(nodes.error.textContent, /Cannot display/);
  await open(slow, slow);
  assert.match(nodes.error.textContent, /Cannot display/);
  await open({size:1, arrayBuffer:async () => Uint8Array.of(255).buffer});
  assert.match(nodes.error.textContent, /Cannot display/);
});

function viewer() {
  const fs = require('node:fs');
  const vm = require('node:vm');
  const read = file => fs.readFileSync(require('node:path').join(__dirname, file), 'utf8');
  class Element {
    constructor(tag) { this.tag = tag; this.children = []; }
    set textContent(value) { this.children = [String(value)]; }
    get textContent() { return this.children.map(c => c.textContent ?? c).join(' '); }
    append(...children) { this.children.push(...children); }
    replaceChildren(...children) { this.children = children; }
    setAttribute(key, value) { this[key] = value; }
    find(tag) {
      return [this, ...this.children.flatMap(c => c instanceof Element ? c.find(tag) : [])]
        .filter(c => c.tag === tag);
    }
  }
  const ids = [...read('experience.html').matchAll(/id="([a-z]+)"/g)];
  const nodes = Object.fromEntries(ids.map(m => [m[1], new Element()]));
  const document = {getElementById:id => nodes[id], createElement:tag => new Element(tag),
    createDocumentFragment:() => new Element()};
  vm.runInNewContext(read('experience.js'), {document, TextEncoder, TextDecoder});
  return nodes;
}

test('a successful file import renders reconciled metrics and distinguishes missing from zero', async () => {
  const nodes = viewer();
  const open = async data => {
    const bytes = new TextEncoder().encode(JSON.stringify(data));
    nodes.file.files = [{size:bytes.length, arrayBuffer:async () => bytes.buffer}];
    await nodes.file.onchange();
  };
  const report = sample();
  await open(report);
  assert.equal(nodes.error.textContent, '');
  assert.match(nodes.status.textContent, /2 recorded batches/);
  const metrics = nodes.report.find('article').map(card => card.textContent);
  assert.match(metrics[0], /Verified tasks 2 \/ 4 1 recovered/);
  assert.match(metrics[1], /Failed tasks 2 1 before dispatch/);
  assert.match(metrics[2], /Reported tokens 120 100 input · 20 output/);
  assert.match(metrics[3], /Retries 1 4 calls/);
  const [first, last] = nodes.report.find('details');
  assert.match(first.textContent, /Batch #1.*100 input \(includes 70 cached\)/);
  assert.deepEqual([first.find('progress')[0].value, last.find('progress')[0].value], [120, 0]);
  assert.match(last.textContent, /Batch #4.*Incomplete usage.*1 missing usage \(1 invalid\)/);
  report.by_batch[1].usage = {...zero, calls:1, unpriced_calls:1};
  Object.assign(report.usage, {calls:4, unpriced_calls:2, invalid_calls:0, unreported_calls:0});
  await open(report);
  assert.equal(nodes.error.textContent, '');
  assert.match(nodes.report.find('details')[1].textContent, /0 reported tokens.*0 missing usage.*No reported price/);
  assert.doesNotMatch(nodes.report.textContent, /Incomplete usage/);
  nodes.clear.onclick();
  assert.equal(nodes.report.textContent, '');
});
