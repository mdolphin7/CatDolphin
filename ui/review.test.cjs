const {test} = require('node:test');
const assert = require('node:assert/strict');
const {compareLiterals, matchReview, readReview, bindReview} = require('./review.js');

function pair() {
  const base = 'a'.repeat(40), head = 'b'.repeat(40);
  const context = {line:1, changed:false, text:'// shared\r\n'};
  const before = {line:2, changed:true, text:'return "old";\n'};
  const after = {line:2, changed:true, text:'return "new";\n'};
  const path = 'src/item.ts';
  const preview = {base, head, omitted:1, files:[
    {path, kind:'M', before:[context, before], after:[context, after]},
    {path:'extra.py', kind:'A', before:[], after:[{line:1, changed:true, text:'x = 3'}]}
  ]};
  const answer = {base, head, omitted:1, run_id:1, steps:2, unreported_calls:0, text:'A claim', evidence:[
    {index:4, path, side:'after', revision:head, ...after},
    {index:1, path, side:'before', revision:base, ...context},
    {index:2, path, side:'before', revision:base, ...before}
  ]};
  return [preview, answer];
}

function file(data) {
  const bytes = Buffer.from(JSON.stringify(data));
  return {size:bytes.length, arrayBuffer:async () => bytes};
}

test('matches both sides in preview order and counts only cited changes', async () => {
  const [preview, answer] = pair();
  const result = await readReview([file(answer), file(preview)]);
  assert.equal(result.omitted, 1);
  assert.equal(result.total, 3);
  assert.equal(result.cited, 2);
  assert.deepEqual([...result.citations], [4, 1, 2]);
  assert.equal(result.rows[0].text, '// shared\r\n');
  assert.equal(matchReview([preview]).cited, 0);
  assert.throws(() => matchReview([answer]));
  assert.throws(() => matchReview([preview, preview]));
  assert.throws(() => matchReview([preview, answer, answer]));
});

test('each citation must match all fields including the exact line ending', () => {
  for (const diff of [{index:3}, {index:'4'}, {index:0}, {index:99}, {side:'before'},
    {revision:'a'.repeat(40)}, {path:'src/other.ts'}, {line:1}, {changed:false}, {text:'return "new";'}]) {
    const [preview, answer] = pair();
    Object.assign(answer.evidence[0], diff);
    assert.throws(() => matchReview([preview, answer]));
  }
  for (const mutate of [a => a.head = 'c'.repeat(40), a => a.base = a.head, a => a.omitted++,
    a => a.evidence.pop(), a => a.evidence.shift(), a => a.evidence.push(a.evidence[0]),
    a => a.evidence = [], a => a.steps = 13, a => a.unreported_calls = 3,
    a => a.run_id = 2**53, a => a.text = '  ', a => a.text = 'x'.repeat(8193)]) {
    const [preview, answer] = pair();
    mutate(answer);
    assert.throws(() => matchReview([preview, answer]));
  }
});

test('addition or deletion can have a single cited side', () => {
  for (const side of ['before', 'after']) {
    const [preview, answer] = pair();
    const row = {line:1, changed:true, text:'x=1'}, path = 'src/x.py';
    preview.files = [{path, kind:side === 'before' ? 'D' : 'A', before:[], after:[], [side]:[row]}];
    answer.evidence = [{...row, index:1, side, path, revision:side === 'before' ? preview.base : preview.head}];
    assert.equal(matchReview([preview, answer]).cited, 1);
  }
});

test('rejects unsafe paths, malformed rows, stale indexes and oversized files', async () => {
  for (const mutate of [p => p.files.reverse(), p => p.files.push(p.files[0]), p => p.files[0].before.reverse(),
    p => p.files[0].after[1].line = 1, p => p.files[0].before[0].text = 'a\nb\n',
    p => p.files[0].before[0].text = '\u202e', p => p.files[0].path = '../x.py',
    p => p.files[0].after[1].text = '猫'.repeat(161), p => p.files[0].kind = 'D',
    p => p.head = 'HEAD', p => p.omitted = -1]) {
    const [preview, answer] = pair();
    mutate(preview);
    assert.throws(() => matchReview([preview, answer]));
  }
  await assert.rejects(readReview([{size:1, arrayBuffer:async () => Buffer.from([255])}]));
  let read = false;
  await assert.rejects(readReview([{size:65537, arrayBuffer:() => { read = true; }}]));
  assert.equal(read, false);
});

test('a failed replacement or clear discards pending reads and old data', async () => {
  const nodes = {clear:{}, files:{}, status:{}, error:{}, review:{replaceChildren() { this.empty = true; }}};
  bindReview({getElementById:id => nodes[id]});
  let release;
  nodes.files.files = [{size:50, arrayBuffer:() => new Promise(resolve => { release = resolve; })}];
  const first = nodes.files.onchange();
  nodes.files.files = [file({})];
  await nodes.files.onchange();
  assert.match(nodes.error.textContent, /Cannot display/);
  nodes.clear.onclick();
  release(Buffer.from('bad'));
  await first;
  assert.equal(nodes.error.textContent, '');
  assert.equal(nodes.status.textContent, '');
  assert.ok(nodes.clear.disabled && nodes.review.empty);
});

function literals() {
  const [preview] = pair();
  function file(path, before, after) {
    const line = text => [{line:17, changed:true, text}];
    return {path, kind:'M', before:line(before), after:line(after)};
  }
  preview.omitted = 0;
  preview.files = [file('a.py', 'items = ["A", "abc"]\r\n', 'items = ["a/b", "z"]'),
    file('b.py', 'value = "a"\n', 'value = "a/b"')];
  return preview;
}

test('compares exact values in either order without consulting model text', () => {
  const preview = literals();
  const compare = () => compareLiterals(matchReview([preview]));
  const [before, after] = compare();
  assert.equal(before.matches, false);
  assert.equal(after.matches, true);
  assert.equal(after.list, true);
  assert.equal(after.left.row.index, 4);
  assert.equal(after.right.row.index, 2);
  preview.files.reverse();
  assert.deepEqual(compare().map(x => x.matches), [false, true]);
  preview.files[1].after[0].text = 'items = []';
  assert.equal(compare()[1].matches, false);
  preview.files[1].before[0].text = 'items = "a"';
  preview.files[1].after[0].text = 'items = "a.b"';
  assert.deepEqual(compare().map(x => [x.list, x.matches]), [[false, true], [false, false]]);
});

test('abstains on missing, ambiguous or unsupported operands', () => {
  for (const text of ['items = call()', 'items = [other]', 'renamed = []', 'items = "a"',
    'items = ["a"] # comment', 'items = [["a"]]', 'items = ["a", 3]', 'items = ["a"] + []']) {
    const preview = literals();
    preview.files[0].before[0].text = text;
    assert.equal(compareLiterals(matchReview([preview])), undefined);
  }
  for (const mutate of [p => p.omitted++, p => p.files.pop(), p => p.files[0].after.pop(),
    p => p.files[1].before.push({line:18, changed:true, text:'value = "b"'}),
    p => { for (const side of ['before','after']) p.files[1][side][0].text = 'value = []'; }]) {
    const preview = literals();
    mutate(preview);
    assert.equal(compareLiterals(matchReview([preview])), undefined);
  }
});
