const {test} = require('node:test');
const assert = require('node:assert/strict');
const {parseTrace, describe, readTrace, bindTrace} = require('./callers.js');

function sample() {
  const retrieved = [];
  function file(path, lines) {
    lines.forEach((excerpt, i) => retrieved.push({path, line:i+1, excerpt,
      matched:excerpt.includes('scale'), cited:false}));
  }
  file('src/lib.py', ['def scale(x):', '    return x * 2']);
  file('cart.py', ['from lib import scale as fee', 'def total(x):', '    return fee(x) + 1']);
  file('tests/test_cart.py', ['from cart import total', 'assert total(2) == 5']);
  file('lib_test.py', ['from lib import scale', '    self.assertEqual(scale(2), 4)']);
  const edge = {callee:'scale', file:'src/lib.py', definition_line:1, alias:'fee',
    caller:'total', caller_file:'cart.py', import_line:1, call_line:3};
  const direct = {file:'src/lib.py', definition_line:1, test:'lib_test.py', import_line:1, assertion_line:2};
  const downstream = {...direct, file:'cart.py', test:'tests/test_cart.py'};
  downstream.definition_line = 2;
  return {base:'a'.repeat(40), retrieved, candidates:[direct], candidates_truncated:false,
    caller_trace:{edges:[edge], tests:[downstream], truncated:false}};
}

function answered() {
  const data = sample();
  data.retrieved[6].cited = true;
  return {...data, text:'<b>Reported</b>', run_id:1, steps:2, unreported_calls:1};
}

test('binds references to source rows and preserves only reported citations', () => {
  const data = parseTrace(answered());
  assert.deepEqual(data.links.map(link => link.kind), ['Caller', 'Direct test', 'Downstream test']);
  assert.deepEqual(data.links.map(link => link.refs.map(r => r.id)), [[1,3,4,5],[1,8,9],[4,6,7]]);
  assert.deepEqual(data.citations.map(r => r.id), [7]);
  assert.equal(data.links[2].to, data.citations[0]);
  assert.equal(data.text, '<b>Reported</b>');
  const empty = sample();
  empty.candidates = [];
  empty.caller_trace = {edges:[], tests:[], truncated:true};
  assert.equal(parseTrace(empty).links.length, 0);
  assert.ok(parseTrace(empty).truncated);
});

test('allows distinct plain names only on direct test imports', () => {
  for (const names of ['UNIT, scale', 'scale,UNIT', 'scale,\tUNIT']) {
    const data = sample();
    data.retrieved[7].excerpt = 'from lib import ' + names;
    assert.equal(parseTrace(data).links[1].kind, 'Direct test');
    data.retrieved[5].excerpt = 'from cart import total, UNIT';
    assert.throws(() => parseTrace(data));
  }
  for (const names of ['scale, scale', 'scale, *', 'scale,', 'scale, x as y', 'scale_extra, UNIT', 'scale, class', 'scale,\u00a0UNIT']) {
    const data = sample();
    data.retrieved[7].excerpt = 'from lib import ' + names;
    assert.throws(() => parseTrace(data));
  }
});

test('accepts horizontal token gaps only for grouped direct imports', () => {
  const data = sample();
  for (const gap of ['\t', '  ', ' \t ']) {
    data.retrieved[7].excerpt = ['from', 'lib', 'import', 'UNIT, scale'].join(gap);
    assert.equal(parseTrace(data).links[1].kind, 'Direct test');
    data.retrieved[7].excerpt = 'from lib import' + gap + 'scale';
    assert.throws(() => parseTrace(data));
  }
  for (const gap of ['', '\u00a0']) {
    data.retrieved[7].excerpt = 'from lib import' + gap + 'UNIT, scale';
    assert.throws(() => parseTrace(data));
  }
});

test('sibling names use the evidence row budget, not the focus budget', () => {
  const data = sample();
  const row = data.retrieved[7];
  row.excerpt = 'from lib import scale, ' + 'U'.repeat(257);
  assert.equal(parseTrace(data).links[1].kind, 'Direct test');
  row.excerpt += 'U'.repeat(480 - row.path.length - row.excerpt.length);
  assert.equal(parseTrace(data).links[1].kind, 'Direct test');
  row.excerpt += 'U';
  assert.throws(() => parseTrace(data));
});

test('permits __debug__ in a module path but never as a grouped binding', () => {
  const data = sample();
  data.caller_trace = {edges:[], tests:[], truncated:false};
  data.candidates[0].file = data.retrieved[0].path = '__debug__/lib.py';
  data.retrieved[7].excerpt = 'from __debug__.lib import scale, UNIT';
  assert.equal(parseTrace(data).links[0].kind, 'Direct test');
  data.retrieved[7].excerpt = 'from __debug__.lib import scale, __debug__';
  assert.throws(() => parseTrace(data));
  data.candidates[0].file = data.retrieved[0].path = 'class/lib.py';
  data.retrieved[7].excerpt = 'from class.lib import scale, UNIT';
  assert.throws(() => parseTrace(data));
});

test('accepts both assertEqual orders and keeps grouped imports direct-only', () => {
  const data = sample();
  data.retrieved[7].excerpt = 'from lib import scale, UNIT';
  for (const number of ['4', '-12', '+0']) {
    data.retrieved[8].excerpt = 'self.assertEqual(' + number + ', scale(2))';
    assert.equal(parseTrace(data).links[1].kind, 'Direct test');
  }
  data.retrieved[8].excerpt = 'self.assertEqual( scale(2), UNIT)';
  data.retrieved[6].excerpt = 'self.assertEqual(5, total(2))';
  assert.equal(parseTrace(data).links[2].kind, 'Downstream test');
  data.retrieved[5].excerpt = 'from cart import total, UNIT';
  assert.throws(() => parseTrace(data));
  data.retrieved[5].excerpt = 'from cart import total';
  for (const number of ['04', '4.0', '4 + 0', '']) {
    data.retrieved[8].excerpt = 'self.assertEqual(' + number + ', scale(2))';
    assert.throws(() => parseTrace(data));
  }
});

test('matches Rust whitespace around assertEqual arguments', () => {
  const data = sample();
  data.retrieved[8].excerpt = 'self.assertEqual(\t4\u2003,\t scale(2))';
  assert.equal(parseTrace(data).links[1].kind, 'Direct test');
  for (const args of ['4\uFEFF, scale(2)', '4,\uFEFFscale(2)', '\uFEFFscale(2), 4']) {
    data.retrieved[8].excerpt = 'self.assertEqual(' + args + ')';
    assert.throws(() => parseTrace(data));
  }
});

test('accepts direct predicate assertions without extending downstream links', () => {
  for (const method of ['assertTrue', 'assertFalse']) {
    for (const gap of ['', ' ', '  ']) {
      const data = sample();
      data.retrieved[8].excerpt = '    self.' + method + '( scale(2)' + gap + ')';
      assert.equal(parseTrace(data).links[1].kind, 'Direct test');
      data.retrieved[6].excerpt = 'self.' + method + '(total(2)' + gap + ')';
      assert.throws(() => parseTrace(data));
    }
  }
});

test('rejects inconsistent source bindings and unsupported or unsafe imports', () => {
  for (const change of [d => d.base = 'bad', d => d.retrieved[0].path = '../lib.py',
    d => d.retrieved[2].excerpt = 'from other import scale as fee', d => d.retrieved[3].excerpt = 'def total(fee):',
    d => d.retrieved[4].excerpt = '    return other(x)', d => d.retrieved[5].excerpt = 'from lib import total',
    d => d.retrieved[6].excerpt = 'assert unrelated(2)', d => d.retrieved[0].matched = false,
    d => d.retrieved[0].line = 0, d => d.retrieved.push(d.retrieved[0]), d => d.retrieved[1].excerpt = 'a\nb',
    d => d.caller_trace.edges[0].alias = 'cost', d => d.caller_trace.edges[0].call_line = '3',
    d => d.caller_trace.edges[0].caller = 'wrong', d => d.caller_trace.edges[0].callee = 'wrong',
    d => d.caller_trace.edges.pop(), d => d.caller_trace.tests.push(d.candidates[0]),
    d => d.candidates.push(d.candidates[0]), d => d.candidates = Array(33).fill(d.candidates[0]),
    d => d.candidates[0].assertion_line = 1, d => d.retrieved[6].cited = true]) {
    const data = sample();
    change(data);
    assert.throws(() => parseTrace(data));
  }
  for (const change of [d => d.text = '\u202ebad', d => d.retrieved[6].cited = false,
    d => d.steps = 13, d => d.unreported_calls = 3, d => d.run_id = -1, d => delete d.text]) {
    const data = answered();
    change(data);
    assert.throws(() => parseTrace(data));
  }
});

test('marks ambiguous targets and cycles without expanding repeated paths', () => {
  const data = sample();
  const edge = data.caller_trace.edges[0];
  data.retrieved.push({...data.retrieved[0], path:'lib.py'});
  data.caller_trace.edges.push({...edge, file:'lib.py'});
  const links = parseTrace(data).links;
  assert.deepEqual(describe(links).map(l => l.ambiguous), [true,true,false,false]);
  const [a] = links;
  const back = {...a, from:a.to, to:a.from};
  assert.deepEqual(describe([a,back,links[2]]).map(l => l.cycle), [true,true,false]);
});

test('bounds decoding and discards stale or cleared file reads', async () => {
  await assert.rejects(readTrace({size:1, arrayBuffer:async () => Buffer.from([255])}));
  let opened = false;
  await assert.rejects(readTrace({size:524289, arrayBuffer:async () => { opened = true; }}));
  assert.equal(opened, false);
  const nodes = {file:{}, clear:{}, error:{}, status:{}, trace:{replaceChildren() { this.empty = true; }}};
  bindTrace({getElementById:id => nodes[id]});
  let release;
  nodes.file.files = [{size:1, arrayBuffer:() => new Promise(resolve => { release = resolve; })}];
  const pending = nodes.file.onchange();
  nodes.file.files = [{}, {}];
  await nodes.file.onchange();
  assert.match(nodes.error.textContent, /Cannot display/);
  nodes.clear.onclick();
  release(Buffer.from('!'));
  await pending;
  assert.equal(nodes.error.textContent, '');
  assert.ok(nodes.clear.disabled && nodes.trace.empty);
});

test('a reached symbol retains multiple definition rows for both callers and assertions', () => {
  const data = sample(), trace = data.caller_trace;
  function row(path, line, excerpt) {
    data.retrieved.push({path, line, excerpt, matched:false, cited:false});
  }
  row('cart.py', 8, 'def total(y):');
  row('bill.py', 1, 'from cart import total');
  row('bill.py', 2, 'def invoice(x):');
  row('bill.py', 3, '    return total(x)');
  for (const line of [2, 8]) trace.edges.push({callee:'total', file:'cart.py', definition_line:line,
    caller:'invoice', caller_file:'bill.py', import_line:1, call_line:3});
  trace.tests.push({...trace.tests[0], definition_line:8});
  const links = describe(parseTrace(data).links);
  for (const kind of ['Caller','Downstream test']) {
    const alternatives = links.filter(link => link.kind === kind && link.ambiguous);
    assert.deepEqual(alternatives.map(link => link.from.line), [2, 8]);
    assert.equal(alternatives[0].to, alternatives[1].to);
  }
  row('src/cart.py', 8, 'def total(y):');
  trace.tests[1].file = 'src/cart.py';
  assert.throws(() => parseTrace(data));
  trace.tests[1].file = 'cart.py';
  trace.edges[2].file = 'src/cart.py';
  assert.throws(() => parseTrace(data));
});
