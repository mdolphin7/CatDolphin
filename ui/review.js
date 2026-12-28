'use strict';

const limit = 65536;
const sides = ['before', 'after'];
const integer = (n, max = Number.MAX_SAFE_INTEGER) => Number.isSafeInteger(n) && n >= 0 && n <= max;
const bytes = text => new TextEncoder().encode(text).length;
const safeText = text => typeof text === 'string' && !/[\p{Cs}\x00-\x08\x0b\x0c\x0e-\x1f\x7f-\x9f\u2028\u2029\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/u.test(text);

function check(ok) {
  if (!ok) throw new Error('Invalid or mismatched exports');
}

// Rebuild the outer row numbers in the exact order used by the CLI.
function matchReview(exports) {
  check(exports.length === 1 || exports.length === 2);
  const preview = exports.find(item => Array.isArray(item.files));
  check(preview && !Object.hasOwn(preview, 'evidence'));
  const {base, head, files, omitted} = preview;
  const oid = id => typeof id === 'string' && /^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(id);
  check(oid(base) && oid(head) && base.length === head.length && integer(omitted) && files.length <= 16);
  check(base !== head || (!files.length && !omitted));
  const paths = new Set();
  const rows = [];
  for (const {path, kind, before, after} of files) {
    check(typeof path === 'string' && /^[A-Za-z0-9_. /-]{1,240}$/.test(path) && !paths.has(path));
    check(path.split('/').every(part => part && !part.startsWith('.')));
    paths.add(path);
    check(['A', 'D', 'M'].includes(kind));
    check(kind !== 'M' || before.length + after.length > 0);
    check(kind !== 'A' || before.length === 0);
    check(kind !== 'D' || after.length === 0);
    for (const side of sides) {
      const lines = side === 'before' ? before : after;
      check(Array.isArray(lines) && lines.length <= 512);
      let previous = 0;
      for (const [i, {line, text, changed}] of lines.entries()) {
        check(integer(line, 512) && line > previous && typeof changed === 'boolean');
        check(safeText(text) && text.length && bytes(text) <= 480 && !text.slice(0, -1).includes('\n'));
        if (i) check(lines[i - 1].text.endsWith('\n'));
        if (!changed) {
          const next = lines[i + 1];
          check((lines[i - 1]?.changed && previous === line - 1) || (next?.changed && next.line === line + 1));
        }
        if (kind !== 'M') check(changed && line === previous + 1);
        rows.push({index:rows.length + 1, path, side, line, text, changed,
          revision:side === 'before' ? base : head});
        previous = line;
      }
    }
  }
  const answer = exports.find(item => item !== preview);
  const citations = new Set();
  if (exports.length === 2) {
    check(answer && !Object.hasOwn(answer, 'files') && answer.base === base && answer.head === head && answer.omitted === omitted);
    check(safeText(answer.text) && answer.text.trim() && bytes(answer.text) <= 8192);
    check(integer(answer.run_id) && answer.run_id > 0 && integer(answer.steps, 12) && answer.steps >= 2);
    check(integer(answer.unreported_calls, answer.steps));
    check(Array.isArray(answer.evidence) && answer.evidence.length >= 1 && answer.evidence.length <= 8);
    for (const item of answer.evidence) {
      const row = rows[item.index - 1];
      check(row && !citations.has(row.index) && Object.keys(row).every(k => item[k] === row[k]));
      citations.add(row.index);
    }
    for (const side of sides) {
      const changed = rows.filter(r => r.side === side && r.changed);
      check(!changed.length || changed.some(r => citations.has(r.index)));
    }
  }
  const changes = rows.filter(r => r.changed);
  check(!answer || changes.length);
  return {base, head, omitted, files, rows, answer, citations,
    total:changes.length, cited:changes.filter(r => citations.has(r.index)).length};
}

async function readReview(files) {
  check(files.length === 1 || files.length === 2);
  return matchReview(await Promise.all(files.map(async file => {
    check(integer(file.size, limit));
    const data = await file.arrayBuffer();
    check(data.byteLength <= limit);
    return JSON.parse(new TextDecoder('utf-8', {fatal:true}).decode(data));
  })));
}

function element(tag, text, style) {
  const node = document.createElement(tag);
  if (text !== undefined) node.textContent = text;
  if (style) node.className = style;
  return node;
}

// Compare only the displayed literals. Never evaluate the surrounding program.
function compareLiterals({files, rows, omitted}) {
  if (omitted || files.length !== 2 || files.some(f => f.kind !== 'M')) return;
  const pairs = [];
  for (const file of files) {
    const pair = [];
    for (const side of sides) {
      const changed = rows.filter(r => r.changed && r.side === side && r.path === file.path);
      if (changed.length !== 1) return;
      const row = changed[0];
      const line = row.text.replace(/\r?\n$/, '');
      const match = /^([A-Za-z_]\w*)[ \t]*=[ \t]*(.+)$/.exec(line);
      if (!match || !/^"[\w./-]+"$|^\[(?:"[\w./-]+"(?:, *"[\w./-]+")*)?\]$/.test(match[2])) return;
      pair.push({row, name:match[1], value:JSON.parse(match[2])});
    }
    const [old, next] = pair;
    if (old.name !== next.name || Array.isArray(old.value) !== Array.isArray(next.value)) return;
    pairs.push(pair);
  }
  if (Array.isArray(pairs[0][0].value)) pairs.reverse();
  if (Array.isArray(pairs[0][0].value)) return;
  return sides.map((side, i) => {
    const left = pairs[0][i], right = pairs[1][i];
    const list = Array.isArray(right.value);
    const matches = list ? right.value.includes(left.value) : left.value === right.value;
    return {side, left, right, list, matches};
  });
}

function literalPanel(review) {
  const panel = element('section', undefined, 'panel literals');
  const button = element('button', 'Compare changed literals');
  const result = element('div');
  result.setAttribute('role', 'status');
  button.onclick = () => {
    const comparisons = compareLiterals(review);
    if (!comparisons) {
      result.textContent = 'Unavailable. Expected two modified files, one simple string or string-list assignment per side, stable names and types, at least one string and no omissions.';
      return;
    }
    result.replaceChildren(element('small', 'Exact text only · Runtime behavior and model conclusions remain unchecked.'));
    for (const {side, left, right, list, matches} of comparisons) {
      const box = element('div', undefined, 'references');
      box.append(element('strong', side + ' · ' + (list ? 'Membership' : 'Equality') + ' · ' + (matches ? 'Yes' : 'No')));
      box.append(element('code', JSON.stringify(left.value) + (list ? ' in ' : ' vs ') + JSON.stringify(right.value)));
      for (const {row} of [left, right]) box.append(sourceButton(row));
      result.append(box);
    }
  };
  panel.append(button, result);
  return panel;
}

function sourceButton(row) {
  const button = element('button', '#' + row.index + ' · ' + row.side + ' · ' + row.path + ' L' + row.line);
  button.onclick = () => document.getElementById('row-' + row.index).focus();
  return button;
}

function render(review) {
  const {base, head, files, rows, answer, citations, total, cited} = review;
  const content = document.createDocumentFragment();
  const commits = element('section', undefined, 'panel pair commits');
  for (const [title, id] of [['Before', base], ['After', head]]) {
    const box = element('div');
    box.append(element('small', title), element('code', id));
    commits.append(box);
  }
  content.append(commits, literalPanel(review));
  if (answer) {
    const opinion = element('section', undefined, 'panel answer');
    const prose = element('p', answer.text);
    prose.tabIndex = 0;
    opinion.append(element('strong', 'Model answer · Check against the source'), prose,
      element('small', cited + ' of ' + total + ' changed lines cited · ' + answer.steps +
        ' calls · ' + answer.unreported_calls + ' missing usage reports'));
    const links = element('div', undefined, 'references');
    for (const index of citations) links.append(sourceButton(rows[index - 1]));
    opinion.append(links);
    content.append(opinion);
  }
  for (const file of files) {
    const section = element('section', undefined, 'panel');
    const kind = {M:'Modified', A:'Added', D:'Deleted'}[file.kind];
    section.append(element('h2', kind + ' · ' + file.path));
    const pair = element('div', undefined, 'pair');
    for (const side of sides) {
      const column = element('div', undefined, side);
      column.append(element('h3', side === 'before' ? 'Before' : 'After'));
      let last = 0;
      for (const row of rows) {
        if (row.path !== file.path || row.side !== side) continue;
        if (row.line > last + 1) column.append(element('small', '…', 'empty'));
        last = row.line;
        const marked = citations.has(row.index);
        const line = element('div', undefined, 'line' + (row.changed ? ' changed' : '') + (marked ? ' cited' : ''));
        line.id = 'row-' + row.index;
        line.tabIndex = -1;
        const sign = row.changed ? (side === 'before' ? '−' : '+') : '·';
        const code = element('code', row.text.replace(/\r?\n$/, '').replaceAll('\r', '␍'));
        if (!row.text.endsWith('\n')) code.append(element('small', 'No final newline'));
        else if (row.text.endsWith('\r\n')) code.append(element('small', 'CRLF'));
        line.append(element('small', sign + last + (marked ? ' #' + row.index : '')), code);
        column.append(line);
      }
      if (!last) column.append(element('small', 'No exported lines', 'empty'));
      pair.append(column);
    }
    section.append(pair);
    content.append(section);
  }
  return content;
}

function bindReview(doc) {
  const input = doc.getElementById('files');
  const clear = doc.getElementById('clear');
  const output = doc.getElementById('review');
  const status = doc.getElementById('status');
  const error = doc.getElementById('error');
  let generation = 0;
  function reset() {
    generation++;
    output.replaceChildren();
    error.textContent = status.textContent = input.value = '';
    clear.disabled = true;
  }
  clear.onclick = reset;
  input.onchange = async () => {
    if (!input.files.length) return;
    const files = input.files.length <= 2 ? Array.from(input.files) : [];
    reset();
    const ticket = generation;
    clear.disabled = false;
    status.textContent = 'Reading local files…';
    try {
      const result = await readReview(files);
      if (ticket !== generation) return;
      output.replaceChildren(render(result));
      status.textContent = result.files.length + ' files · ' + result.omitted + ' omitted · ' +
        (result.answer ? 'Citations matched to preview' : 'Preview only');
    } catch {
      if (ticket !== generation) return;
      reset();
      error.textContent = 'Cannot display this selection. Check the file sizes, format, commit IDs and citations.';
    }
  };
}

if (typeof module !== 'undefined') module.exports = {compareLiterals, matchReview, readReview, bindReview};
else bindReview(document);
