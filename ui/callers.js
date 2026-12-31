'use strict';

const limit = 512 * 1024;
const plainName = s => typeof s === 'string' && /^[A-Za-z_]\w*$/.test(s);
const identifier = s => plainName(s) && s.length <= 256;
const forbidden = new Set(('False None True __peg_parser__ and as assert async await break class continue def del ' +
  'elif else except finally for from global if import in is lambda nonlocal not or pass raise return try while with yield').split(' '));
const safe = s => typeof s === 'string' && !/[\p{Cs}\x00-\x08\x0b-\x1f\x7f-\x9f\u2028\u2029\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/u.test(s);
const positive = n => Number.isSafeInteger(n) && n > 0;
const bytes = s => new TextEncoder().encode(s).length;

function check(ok) {
  if (!ok) throw new Error('Invalid caller export');
}

function parseTrace(report) {
  const {base, retrieved, candidates, candidates_truncated, caller_trace:trace} = report;
  check(typeof base === 'string' && /^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(base));
  check(typeof candidates_truncated === 'boolean' && typeof trace.truncated === 'boolean');
  for (const list of [candidates, trace.edges, trace.tests]) check(Array.isArray(list) && list.length <= 32);
  check(Array.isArray(retrieved) && retrieved.length > 0 && retrieved.length <= 2048);
  const index = new Map();
  const rows = retrieved.map(({path, line, excerpt, matched, cited}, i) => {
    check(typeof path === 'string' && /^[\w. /-]{1,240}$/.test(path) && positive(line));
    check(path.split('/').every(p => p && !p.startsWith('.')) && !index.has(path + ':' + line));
    check(safe(excerpt) && excerpt.trim() && !excerpt.includes('\n') && bytes(path + excerpt) <= 480);
    check(typeof matched === 'boolean' && typeof cited === 'boolean');
    const row = {path, line, excerpt, matched, cited, id:i+1};
    index.set(path + ':' + line, row);
    return row;
  });
  check(rows.some(r => r.matched));
  const citations = rows.filter(r => r.cited);
  const {text, run_id, steps, unreported_calls} = report;
  if (text === undefined) check(!citations.length && [run_id, steps, unreported_calls].every(v => v === undefined));
  else {
    check(safe(text) && text.trim() && bytes(text) <= 8192 && positive(run_id));
    check(positive(steps) && steps >= 2 && steps <= 12 && Number.isInteger(unreported_calls) &&
      unreported_calls >= 0 && unreported_calls <= steps && citations.length >= 1 && citations.length <= 8);
  }

  function at(path, line) {
    check(typeof path === 'string' && path.endsWith('.py') && positive(line));
    const row = index.get(path + ':' + line);
    check(row);
    return row;
  }
  function definition(row) {
    const name = /^def ([A-Za-z_]\w*)\(/.exec(row.excerpt)?.[1];
    check(identifier(name));
    return name;
  }
  function checkImport(source, statement, alias, direct = false) {
    const prefix = /^from[ \t]+([\w.]+)[ \t]+import[ \t]+/.exec(statement.excerpt);
    const module = prefix?.[1];
    check(module && module.split('.').every(identifier));
    const stem = module.replaceAll('.', '/');
    check([stem, 'src/'+stem].some(p => source.path === p+'.py' || source.path === p+'/__init__.py'));
    if (direct && statement.excerpt.includes(',')) {
      const names = statement.excerpt.slice(prefix[0].length).split(',')
        .map(s => s.replace(/^[ \t]+|[ \t]+$/g, ''));
      check([...module.split('.'), ...names].every(name => !forbidden.has(name)));
      check(!names.includes('__debug__') && names.every(plainName));
      check(new Set(names).size === names.length && names.includes(definition(source)));
      return;
    }
    const suffix = alias === undefined ? '' : ' as ' + alias;
    check(statement.excerpt.trimEnd() === 'from ' + module + ' import ' + definition(source) + suffix);
  }

  const links = [], seen = new Set(), reached = new Set();
  // The CLI follows a file and symbol, but retains each possible definition line.
  const symbol = row => row.path + ':' + definition(row);
  let focus;
  function add(kind, from, to, refs, alias) {
    const key = refs.map(r => r.id).join(',');
    check(!seen.has(key));
    seen.add(key);
    links.push({kind, from, to, refs, alias});
  }
  for (const e of trace.edges) {
    const source = at(e.file, e.definition_line), statement = at(e.caller_file, e.import_line);
    const call = at(e.caller_file, e.call_line), wrapper = at(e.caller_file, call.line - 1);
    check(definition(source) === e.callee && definition(wrapper) === e.caller);
    focus ??= e.callee;
    check(e.callee === focus || reached.has(symbol(source)));
    check(e.alias === undefined || identifier(e.alias));
    checkImport(source, statement, e.alias);
    check(statement.line < wrapper.line && wrapper.excerpt.trimEnd().endsWith(':'));
    check(/^[ \t]/.test(call.excerpt) && call.excerpt.trimStart().startsWith('return '+(e.alias ?? e.callee)+'('));
    if (e.alias !== undefined) {
      check(call.line <= statement.line + 3 && call.excerpt.includes(')') && !call.excerpt.includes(';'));
      const local = rows.filter(r => r.path === call.path && r !== statement);
      check(!local.some(r => r.line > statement.line && r.line < wrapper.line));
      check(local.flatMap(r => r.excerpt.split(/\W/)).filter(word => word === e.alias).length === 1);
    }
    add('Caller', source, wrapper, [source, statement, wrapper, call], e.alias);
    reached.add(symbol(wrapper));
  }
  for (const [kind, list] of [['Direct test', candidates], ['Downstream test', trace.tests]]) {
    for (const t of list) {
      const source = at(t.file, t.definition_line), statement = at(t.test, t.import_line);
      const assertion = at(t.test, t.assertion_line), name = definition(source);
      check(t.file !== t.test && /^(?:test_.*|.*_test)\.py$/.test(t.test.split('/').at(-1)));
      if (kind === 'Direct test') {
        focus ??= name;
        check(name === focus);
      } else check(reached.has(symbol(source)));
      checkImport(source, statement, undefined, kind === 'Direct test');
      // Rust uses Unicode White_Space. JS trim also removes U+FEFF.
      const line = assertion.excerpt.replace(/^\p{White_Space}+/u, '');
      const call = name + '(';
      const predicate = kind === 'Direct test' && /\)\p{White_Space}*\)\p{White_Space}*$/u.test(line) &&
        /^self\.assert(?:True|False)\(\p{White_Space}*(.*)$/u.exec(line)?.[1].startsWith(call);
      const args = /^self\.assertEqual\(\p{White_Space}*(.*)$/u.exec(line)?.[1];
      const equal = args?.replace(/^[+-]?(?:0|[1-9]\d*)\p{White_Space}*,\p{White_Space}*/u, '').startsWith(call);
      check(statement.line < assertion.line && (predicate || equal || line.startsWith('assert ' + call)));
      add(kind, source, assertion, [source, statement, assertion]);
    }
  }
  if (focus) check(rows.every(r => r.matched === r.excerpt.includes(focus)));
  return {base, rows, links, citations, text, steps, unreported_calls, truncated:candidates_truncated || trace.truncated};
}

// Bound traversal by the exported links. Never recursively expand a cycle.
function describe(links) {
  return links.map(link => {
    const reachable = new Set([link.to.id]);
    for (const id of reachable) {
      for (const step of links) {
        if (step.kind === 'Caller' && step.from.id === id) reachable.add(step.to.id);
      }
    }
    const ambiguous = links.some(other => other.from.id !== link.from.id && other.refs.at(-1) === link.refs.at(-1));
    return {...link, ambiguous, cycle:link.kind === 'Caller' && reachable.has(link.from.id)};
  });
}

function element(tag, text, style) {
  const node = document.createElement(tag);
  if (text !== undefined) node.textContent = text;
  if (style) node.className = style;
  return node;
}

function render({base, rows, links, citations, text, steps, unreported_calls, truncated}) {
  const fragment = document.createDocumentFragment();
  fragment.append(element('p', 'Reported commit · ' + base));
  if (truncated) fragment.append(element('p', 'Truncated trace · More links may exist.', 'warning'));
  let origin;
  function button(row, role) {
    const label = role + ' #' + row.id + (row.cited ? ' · Cited' : '');
    const b = element('button', label, row.cited ? 'cited' : '');
    b.onclick = () => {
      origin = b;
      document.getElementById('row-' + row.id).focus();
    };
    return b;
  }
  if (text !== undefined) {
    const answer = element('section', undefined, 'panel answer');
    const prose = element('p', text);
    prose.tabIndex = 0;
    const refs = element('div', undefined, 'refs');
    for (const row of citations) refs.append(button(row, 'Evidence'));
    answer.append(element('strong', 'Model answer · Check against the evidence'), prose,
      element('small', steps + ' calls · ' + unreported_calls + ' missing usage reports'), refs);
    fragment.append(answer);
  }
  const columns = element('div', undefined, 'columns');
  const paths = element('section', undefined, 'panel');
  const list = element('div', undefined, 'links');
  paths.append(element('h2', 'Definitions → callers and tests'), list);
  if (!links.length) list.append(element('p', 'No links reported. Inspect the retrieved excerpts.'));
  for (const {kind, from, to, refs, alias, cycle, ambiguous} of describe(links)) {
    const card = element('article', undefined, 'link');
    card.append(element('small', kind + (alias ? ' · imported as ' + alias : '')));
    const route = element('div', undefined, 'route');
    const name = row => row.excerpt.slice(4, row.excerpt.indexOf('('));
    route.append(element('strong', name(from)), element('span', '→'),
      element('strong', kind === 'Caller' ? name(to) : 'Assertion'));
    card.append(route, element('small', from.path + ' L' + from.line + ' → ' + to.path + ' L' + to.line));
    if (cycle) card.append(element('small', 'Cycle in reported links', 'warning'));
    if (ambiguous) card.append(element('small', 'Multiple possible definitions', 'warning'));
    const controls = element('div', undefined, 'refs');
    const roles = kind === 'Caller' ? ['Definition','Import','Wrapper','Call'] : ['Definition','Import','Assertion'];
    refs.forEach((row, i) => controls.append(button(row, roles[i])));
    card.append(controls);
    list.append(card);
  }
  const source = element('section', undefined, 'panel');
  const excerpts = element('div', undefined, 'source');
  excerpts.tabIndex = 0;
  excerpts.onkeydown = event => { if (event.key === 'Escape') origin?.focus(); };
  source.append(element('h2', 'Retrieved excerpts · Report order'), excerpts);
  for (const row of rows) {
    const line = element('div', undefined, row.cited ? 'row cited' : 'row');
    line.id = 'row-' + row.id;
    line.tabIndex = -1;
    line.append(element('small', '#' + row.id + ' · ' + row.path + ' L' + row.line +
      (row.matched ? ' · Match' : '') + (row.cited ? ' · Cited' : '')), element('code', row.excerpt));
    excerpts.append(line);
  }
  columns.append(paths, source);
  fragment.append(columns);
  return fragment;
}

async function readTrace(file) {
  check(positive(file.size) && file.size <= limit);
  const raw = await file.arrayBuffer();
  check(raw.byteLength === file.size);
  return parseTrace(JSON.parse(new TextDecoder('utf-8', {fatal:true}).decode(raw)));
}

function bindTrace(doc) {
  const input = doc.getElementById('file'), clear = doc.getElementById('clear');
  const output = doc.getElementById('trace'), status = doc.getElementById('status'), error = doc.getElementById('error');
  let generation = 0;
  function reset() {
    generation++;
    output.replaceChildren();
    input.value = status.textContent = error.textContent = '';
    clear.disabled = true;
  }
  clear.onclick = reset;
  input.onchange = async () => {
    if (!input.files.length) return;
    const file = input.files.length === 1 && input.files[0];
    reset();
    const ticket = generation;
    clear.disabled = false;
    status.textContent = 'Reading local file…';
    try {
      const data = await readTrace(file);
      if (ticket !== generation) return;
      output.replaceChildren(render(data));
      status.textContent = data.links.length + ' links · ' + data.rows.length + ' excerpts · ' +
        (data.text === undefined ? 'Lookup only' : data.citations.length + ' cited');
    } catch {
      if (ticket !== generation) return;
      reset();
      error.textContent = 'Cannot display this trace. Check the export format, size and source references.';
    }
  };
}

if (typeof module !== 'undefined') module.exports = {parseTrace, describe, readTrace, bindTrace};
else bindTrace(document);
