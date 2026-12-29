'use strict';

const limit = 64 * 1024;
const outcomes = ['succeeded', 'failed', 'failed_without_call', 'retries', 'recovered_after_retry', 'failed_after_retry'];
const counters = ['calls', 'unreported_calls', 'invalid_calls', 'input', 'output', 'cached', 'known_cost_microusd', 'unpriced_calls'];
const retryFields = ['attempts', 'reached', 'verified_here', 'lost_successes', 'skipped_calls', 'skipped_reported_tokens'];
const count = n => Number.isSafeInteger(n) && n >= 0;
const tokens = u => u.input + u.output;
const attempts = u => u.calls + u.unreported_calls;

function check(ok) {
  if (!ok) throw Error('Invalid experience report');
}

function fields(obj, numeric, extra = []) {
  check(obj && typeof obj === 'object' && !Array.isArray(obj));
  check(Object.keys(obj).length === numeric.length + extra.length);
  check(numeric.every(key => count(obj[key])) && extra.every(key => Object.hasOwn(obj, key)));
}

function usage(u) {
  fields(u, counters);
  check(count(tokens(u)) && u.cached <= u.input && u.invalid_calls <= u.unreported_calls);
  check(u.unpriced_calls <= u.calls && (u.calls > u.unpriced_calls || !u.known_cost_microusd));
  check(u.calls || !tokens(u));
}

function batch(row, id) {
  fields(row, outcomes, ['batches', 'usage']);
  check(Array.isArray(row.batches) && row.batches.length === 1 && row.batches[0] === id);
  const tasks = row.succeeded + row.failed;
  const retried = row.recovered_after_retry + row.failed_after_retry;
  check(tasks >= 2 && tasks <= 8 && row.recovered_after_retry <= row.succeeded);
  check(row.failed_without_call + row.failed_after_retry <= row.failed);
  check(retried <= row.retries && row.retries <= 3 * retried);
  usage(row.usage);
  check(attempts(row.usage) === tasks - row.failed_without_call + row.retries);
  check(row.usage.calls >= row.succeeded + row.recovered_after_retry);
  check(row.usage.unreported_calls <= row.failed - row.failed_without_call + 3 * row.failed_after_retry);
}

// Each replay row describes the suffix remaining after one more attempt.
function replay(data) {
  const rows = data.retry_limits;
  check(Array.isArray(rows) && rows.length <= 4);
  let previous = data.usage, successes = data.succeeded;
  let reached = data.succeeded + data.failed - data.failed_without_call;
  rows.forEach((row, i) => {
    fields(row, retryFields, ['skipped_usage']);
    const skipped = row.skipped_usage;
    usage(skipped);
    check(row.attempts === i + 1 && row.reached === reached && reached > 0);
    check(row.skipped_calls === attempts(skipped) && row.skipped_reported_tokens === tokens(skipped));
    const current = Object.fromEntries(counters.map(k => [k, previous[k] - skipped[k]]));
    usage(current);
    // Every task that eventually verified has measured usage on each attempt.
    check(attempts(current) === reached && successes <= current.calls);
    successes -= row.verified_here;
    check(row.lost_successes === successes && (i || successes === data.recovered_after_retry));
    const next = i + 1 < rows.length ? rows[i + 1].reached : 0;
    check(next <= reached - row.verified_here && (i || next === successes + data.failed_after_retry));
    reached = next;
    previous = skipped;
  });
  check(!attempts(previous) && !successes);
}

function parseExperience(text) {
  check(text.length <= limit && new TextEncoder().encode(text).length <= limit);
  // CLI exports contain ASCII field names and unsigned decimal integers only.
  check(!/[^\d\s,:[\]{}]/.test(text.replace(/"[a-z_]+"/g, '')));
  const data = JSON.parse(text);
  const extra = ['batches', 'usage', 'by_batch'];
  if (Object.hasOwn(data, 'retry_limits')) extra.push('retry_limits');
  fields(data, outcomes, extra);
  const ids = data.batches, rows = data.by_batch;
  check(Array.isArray(ids) && Array.isArray(rows) && rows.length === ids.length && ids.length <= 4);
  check(ids.every(id => count(id) && id > 0) && new Set(ids).size === ids.length);
  rows.forEach((row, i) => batch(row, ids[i]));
  usage(data.usage);
  for (const key of outcomes) check(rows.reduce((sum, r) => sum + r[key], 0) === data[key]);
  for (const key of counters) check(rows.reduce((sum, r) => sum + r.usage[key], 0) === data.usage[key]);
  if (Object.hasOwn(data, 'retry_limits')) replay(data);
  // JSON.parse keeps only the last occurrence of a duplicate field.
  check(text.split(':').length === JSON.stringify(data).split(':').length);
  return data;
}

const number = n => n.toLocaleString('en-US');
function el(tag, text = '', style = '') {
  const node = document.createElement(tag);
  node.textContent = text;
  node.className = style;
  return node;
}

function coverage(u) {
  const cost = u.calls > u.unpriced_calls ? number(u.known_cost_microusd) + ' µUSD known cost' : 'No reported price';
  return number(u.unreported_calls) + ' missing usage (' + number(u.invalid_calls) + ' invalid) · ' +
    number(u.unpriced_calls) + ' unpriced calls · ' + cost;
}

function replayPanel(data) {
  const panel = el('section', '', 'panel replay');
  panel.append(el('h2', 'Retry replay'));
  const rows = data.retry_limits;
  if (!rows.length) {
    panel.append(el('p', 'No recorded calls to replay.'));
    return panel;
  }
  panel.append(el('p', 'What if each task stopped earlier? This assumes earlier calls stayed the same. It changes no settings and makes no prediction.'));
  const controls = el('fieldset');
  controls.append(el('legend', 'Attempts per task, including the first call'));
  const output = el('div');
  output.setAttribute('role', 'status');
  output.setAttribute('aria-atomic', 'true');
  function show(row) {
    const u = row.skipped_usage;
    const stats = el('div', '', 'replay-stats');
    for (const [label, value] of [
      ['Verified tasks retained', data.succeeded - row.lost_successes],
      ['Verified tasks lost', row.lost_successes],
      ['Calls skipped', row.skipped_calls],
      ['Reported tokens skipped', row.skipped_reported_tokens]
    ]) {
      const cell = el('div', label);
      cell.append(el('strong', number(value)));
      stats.append(cell);
    }
    const partial = u.unreported_calls ? 'Incomplete token count. ' : '';
    const note = partial + 'Skipped calls · ' + u.unreported_calls +
      ' missing usage (' + u.invalid_calls + ' invalid). Reported tokens include ' + number(u.input) +
      ' input and ' + number(u.output) + ' output.';
    output.replaceChildren(stats, el('small', note, partial ? 'warning' : ''));
  }
  for (const row of rows) {
    const label = el('label'), radio = el('input');
    radio.type = 'radio';
    radio.name = 'attempts';
    radio.value = row.attempts;
    radio.checked = row.attempts === rows.length;
    radio.onchange = () => { if (radio.checked) show(row); };
    label.append(radio, String(row.attempts));
    controls.append(label);
  }
  show(rows[rows.length - 1]);
  panel.append(controls, output);
  return panel;
}

function render(data) {
  const fragment = document.createDocumentFragment();
  if (!data.by_batch.length) {
    fragment.append(el('p', 'No recorded batches in this window.'));
    return fragment;
  }
  const metrics = el('div');
  metrics.id = 'metrics';
  const u = data.usage;
  for (const [label, value, detail] of [
    ['Verified tasks', data.succeeded + ' / ' + (data.succeeded + data.failed), data.recovered_after_retry + ' recovered on retry'],
    ['Failed tasks', data.failed, data.failed_without_call + ' before dispatch'],
    ['Reported tokens', number(tokens(u)), number(u.input) + ' input · ' + number(u.output) + ' output'],
    ['Retries', data.retries, attempts(u) + ' calls including retries']
  ]) {
    const card = el('article', label);
    card.append(el('strong', value), el('small', detail));
    metrics.append(card);
  }
  fragment.append(metrics, el('small', coverage(u), u.unreported_calls ? 'warning' : ''));
  const panel = el('section', '', 'panel');
  const legend = el('div', '', 'legend');
  panel.append(el('h2', 'Batches · newest completion first'), legend);
  const types = [['first', 'First try'], ['recovered', 'Recovered'], ['missed', 'Failed']];
  for (const [style, label] of types) {
    const item = el('span');
    item.append(el('i', '', 'mark ' + style), label);
    legend.append(item);
  }
  const peak = Math.max(1, ...data.by_batch.map(row => tokens(row.usage)));
  for (const row of data.by_batch) {
    const usage = row.usage;
    const details = el('details'), summary = el('summary');
    const outcome = el('span', row.succeeded + ' verified · ' + row.failed + ' failed');
    const marks = el('span', '', 'marks');
    marks.setAttribute('aria-hidden', 'true');
    [row.succeeded - row.recovered_after_retry, row.recovered_after_retry, row.failed].forEach((n, i) => {
      for (let j = 0; j < n; j++) marks.append(el('i', '', 'mark ' + types[i][0]));
    });
    outcome.append(marks);
    const retries = el('span', row.retries + (row.retries === 1 ? ' retry' : ' retries'));
    retries.append(el('small', attempts(usage) + ' calls'));
    const cost = el('span', number(tokens(usage)) + ' reported tokens');
    const bar = el('progress');
    bar.max = peak;
    bar.value = tokens(usage);
    bar.setAttribute('aria-hidden', 'true');
    cost.append(bar);
    if (usage.unreported_calls) cost.append(el('small', 'Incomplete usage', 'warning'));
    summary.append(el('strong', 'Batch #' + row.batches[0]), outcome, retries, cost);
    const info = el('div', '', 'details');
    info.append(el('div', row.recovered_after_retry + ' recovered · ' + row.failed_after_retry + ' failed after retry · ' + row.failed_without_call + ' failed before dispatch'),
      el('div', number(usage.input) + ' input (includes ' + number(usage.cached) + ' cached) · ' + number(usage.output) + ' output'),
      el('div', coverage(usage)));
    details.append(summary, info);
    panel.append(details);
  }
  fragment.append(panel, el('small', 'One mark per task, grouped by outcome. Bars compare reported tokens. Expand a batch for details.'));
  if (data.retry_limits) fragment.append(replayPanel(data));
  return fragment;
}

function bindExperience(doc) {
  const get = id => doc.getElementById(id);
  const input = get('file'), clear = get('clear'), output = get('report');
  const status = get('status'), error = get('error');
  let generation = 0;
  function reset() {
    generation++;
    input.value = status.textContent = error.textContent = '';
    output.replaceChildren();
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
      check(count(file.size) && file.size > 0 && file.size <= limit);
      const bytes = await file.arrayBuffer();
      if (ticket !== generation) return;
      check(bytes.byteLength === file.size);
      const data = parseExperience(new TextDecoder('utf-8', {fatal:true}).decode(bytes));
      output.replaceChildren(render(data));
      status.textContent = 'Window totals · ' + data.batches.length + (data.batches.length === 1 ? ' recorded batch' : ' recorded batches');
    } catch {
      if (ticket !== generation) return;
      reset();
      error.textContent = 'Cannot display this report. Check the file size, batch order and totals.';
    }
  };
}

if (typeof module !== 'undefined') module.exports = {parseExperience, bindExperience};
else bindExperience(document);
