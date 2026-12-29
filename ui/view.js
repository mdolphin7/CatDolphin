'use strict';
const byId = id => document.getElementById(id);
const slider = byId('slider');
const watch = document.body?.dataset?.watch;
const number = value => value.toLocaleString('en-US');
let snapshots = [], selected, generation = 0;

function element(tag, text, style) {
  const node = document.createElement(tag);
  if (text !== undefined) node.textContent = text;
  if (style) node.className = style;
  return node;
}

function metric(name, value, note) {
  const card = element('article');
  card.append(element('small', name), element('strong', value), element('small', note));
  return card;
}

function tokens(u) {
  return u.calls ? number(u.input + u.output) + ' tokens' : 'Tokens unknown';
}

function drawMap(runs, summaries, batch) {
  const map = byId('map');
  const details = byId('details');
  const focused = watch && map.contains(document.activeElement) ? document.activeElement.dataset.run : null;
  map.replaceChildren();
  map.className = batch || watch ? 'batch' : '';
  details.textContent = 'No runs in this frame.';
  if (!runs.length) {
    map.textContent = 'Waiting for the first recorded run.';
    return;
  }
  const depth = new Map([[null, -1]]);
  for (const r of runs) depth.set(r.id, depth.get(r.parent) + 1);
  const flat = Math.max(...depth.values()) > 12;
  if (flat) map.append(element('small', 'Deep tree · Parent IDs shown in list view'));
  const groups = new Map([[null, map]]);
  let current;
  function select(r, button) {
    current?.setAttribute('aria-pressed', 'false');
    current = button;
    selected = r.id;
    button.setAttribute('aria-pressed', 'true');
    const {usage: u, descendants, active} = summaries.get(r.id);
    details.replaceChildren(element('strong', r.label),
      element('small', '#' + r.id + ' · ' + r.state + (r.parent ? ' · Parent #' + r.parent : ' · Root')),
      element('p', tokens(u), 'amount'),
      element('small', descendants ? 'Subtasks included · ' + descendants + ' total · ' + active + ' active' : 'This run only'),
      element('p', u.calls ? number(u.input) + ' input · ' + number(u.output) + ' output' : 'Tokens unknown'),
      element('small', u.calls ? number(u.cached) + ' cached within input' : 'No reported usage'),
      element('p', number(u.calls) + ' reported · ' + number(u.unpriced_calls) + ' unpriced'),
      element('small', number(u.unreported_calls) + ' missing · ' + number(u.invalid_calls) + ' invalid'));
    if (batch) {
      const item = descendants ? batch : r;
      details.append(element('p', number(item.elapsed) + ' ms · ' + item.retries + (item.retries === 1 ? ' retry' : ' retries')));
      if (r.parent) {
        details.append(element('small', r.steps.length ? r.steps.join(' → ') : 'No model calls'));
        if (r.reason) details.append(element('p', 'Failed · ' + r.reason));
        if (r.tests) details.append(element('p', r.tests + ' visible · ' + r.independent + ' independent tests'));
      }
    } else if (descendants) details.append(element('p', 'Direct usage'), element('small', tokens(r.usage)));
  }
  for (const r of runs) {
    const branch = element('div', undefined, 'branch');
    const button = element('button', undefined, 'node ' + r.state);
    button.setAttribute('aria-pressed', 'false');
    if (watch) button.dataset.run = String(r.id);
    const summary = summaries.get(r.id);
    const kind = r.parent === null ? 'Task' : 'Subtask';
    button.append(element('small', kind + ' #' + r.id + ' · ' + r.state), element('bdi', r.label),
      element('strong', tokens(summary.usage), 'amount'));
    if (batch && r.parent) button.append(element('small', number(r.elapsed) + ' ms · ' + r.steps.length + (r.steps.length === 1 ? ' attempt' : ' attempts')));
    if (summary.descendants) button.append(element('small', 'Subtasks included · ' + summary.descendants));
    if (summary.usage.unreported_calls) button.append(element('small', 'Partial usage · ' + summary.usage.unreported_calls + ' missing'));
    if (flat && r.parent) button.append(element('small', 'Parent #' + r.parent));
    button.onclick = () => select(r, button);
    branch.append(button);
    groups.get(flat ? null : r.parent).append(branch);
    if (!flat) {
      const children = element('div', undefined, 'group');
      groups.set(r.id, children);
      branch.append(children);
    }
    if (r.id === (selected ?? runs[0].id)) select(r, button);
  }
  if (!current) map.querySelector('button').click();
  if (focused) map.querySelector('[data-run="' + focused + '"]')?.focus({preventScroll:true});
}

function drawRecovery(batch) {
  const panel = byId('recovery');
  panel.replaceChildren();
  panel.hidden = !batch;
  if (!batch) return;
  const {immediate, recovered, repeated, recoveredAfterRepeat, unchanged, groups} = batch.recovery;
  panel.append(element('h2', 'Repair outcomes · This batch only'),
    element('p', 'Verified on first try: ' + immediate + ' · Recovered on retry: ' + recovered +
      ' · Repeated proposals: ' + repeated + ' · Recovered after a repeat: ' + recoveredAfterRepeat));
  if (unchanged.consecutive) {
    panel.append(element('p', 'Tasks with consecutive unchanged edits: ' + unchanged.consecutive +
      ' · Later verified: ' + unchanged.recovered));
    if (unchanged.only) panel.append(element('small', 'Tasks with only unchanged edits across multiple attempts: ' +
      unchanged.only + ' · ' + unchanged.calls + ' calls · ' + number(unchanged.tokens) + ' reported tokens'));
  }
  if (!groups.length) return;
  panel.append(element('small', 'Grouped by first unsuccessful attempt. Tokens cover the entire task. ' +
    'A successful final retry counts as a recovery. Limit counts include only tasks that failed when their budget ran out. ' +
    'Skipped tasks and pair verification are excluded.'));
  const labels = {invalid_edit:'Invalid edit', unchanged:'Unchanged return line', rejected:'Rejected edit', visible_failed:'Visible checks failed',
    independent_failed:'Independent checks failed', incomplete:'Incomplete attempt',
    missing_usage:'Missing usage', no_attempt:'No model attempt'};
  const cards = element('div', undefined, 'recovery-groups');
  for (const row of groups) {
    const card = element('article');
    const usage = row.calls ? number(row.tokens) + ' reported tokens' : row.missing ? 'Tokens unknown' : 'No calls';
    card.append(element('strong', labels[row.first]),
      element('span', row.recovered + ' / ' + row.tasks + ' recovered', 'amount'),
      element('small', 'Repeated proposals: ' + row.repeats),
      element('small', 'Failed at attempt limit: ' + row.attemptLimit),
      element('small', 'Failed at output limit: ' + row.outputLimit),
      element('small', 'Other failures: ' + row.other + ' · Cancelled: ' + row.cancelled),
      element('small', usage + (row.missing ? ' · Missing reports: ' + row.missing : '')));
    cards.append(card);
  }
  panel.append(cards);
}

function draw(index) {
  const {ledger, batch, project_reviews: reviews, more_reviews: more} = snapshots[index];
  const t = ledger.totals;
  byId('timeline').hidden = Boolean(batch || watch);
  byId('position').textContent = 'Frame ' + (index + 1) + ' / ' + snapshots.length;
  slider.value = index + 1;
  byId('back').disabled = index === 0;
  byId('next').disabled = index === snapshots.length - 1;
  const {activeTasks, groups} = summarize(ledger);
  byId('reviewtitle').textContent = batch ? 'Batch receipt' : 'Project reviews';
  const panel = byId('reviews');
  drawMap(ledger.runs, groups, batch);
  drawRecovery(batch);
  const tokenCard = metric('Reported tokens', t.calls ? number(t.input + t.output) : 'Unknown',
    t.calls ? number(t.input) + ' in · ' + number(t.output) + ' out' : 'No reported usage');
  const coverage = number(t.unreported_calls) + ' missing usage reports · ' + number(t.invalid_calls) +
    ' invalid · ' + number(t.unpriced_calls) + ' unpriced calls';
  if (batch) {
    const planned = ledger.runs.length - 1 + batch.skipped;
    byId('metrics').replaceChildren(
      metric('Verified in report', batch.succeeded + ' / ' + planned, batch.failed + ' failed'),
      metric('Retries', batch.retries, batch.cancelled + ' cancelled · ' + batch.skipped + ' skipped'),
      tokenCard,
      metric('Elapsed', number(batch.elapsed) + ' ms', 'Includes verification'));
    byId('coverage').textContent = coverage;
    panel.replaceChildren(element('small', 'Commit reported by the file'), element('p', batch.base),
      element('p', 'Local import only. Results have not been reverified. Patches are hidden.'));
    if (batch.integration) panel.append(element('strong', 'Pair verification · ' + batch.integration));
    return;
  }
  byId('metrics').replaceChildren(
    metric('Active tasks', activeTasks, 'Top-level only'),
    metric('Active subtasks', ledger.active_children, 'All nested levels'),
    tokenCard,
    metric('Cached input', t.calls ? number(t.cached) : 'Unknown', 'Included in input'));
  byId('coverage').textContent = coverage + ' · ' + ledger.runs_without_usage + ' runs without usage';
  if (watch) {
    byId('reviewtitle').textContent = 'Repair session';
    panel.textContent = 'Only started tasks appear here. Each repair runs in sequence. Cached tokens are included in input.';
    return;
  }
  panel.textContent = reviews.length ? '' : 'No escalations';
  for (const item of reviews) panel.append(element('p', item.event_id),
    element('small', 'Attempt ' + item.attempt + ' · Sequence ' + item.seq));
  if (more) panel.append(element('p', 'More reviews in the CLI after ' + reviews.at(-1).seq));
}

function load(data, title) {
  snapshots = data;
  selected = undefined;
  byId('error').textContent = '';
  byId('title').textContent = title;
  slider.max = snapshots.length;
  byId('viewer').hidden = false;
  draw(snapshots.length - 1);
}

slider.oninput = () => draw(Number(slider.value) - 1);
byId('back').onclick = () => draw(Number(slider.value) - 2);
byId('next').onclick = () => draw(Number(slider.value));
byId('file').onchange = async event => {
  const file = event.target.files[0];
  if (!file) return;
  event.target.value = '';
  const ticket = ++generation;
  try {
    check(file.size <= maxBytes);
    const bytes = await file.arrayBuffer();
    if (ticket !== generation) return;
    const frames = parseImport(new TextDecoder('utf-8', {fatal:true}).decode(bytes));
    load(frames, frames[0].batch ? 'Imported repair batch' : 'Imported history');
  } catch {
    if (ticket === generation) byId('error').textContent = 'Import failed. Check the report format and limits. Previous data is still displayed.';
  }
};

function demo() {
  generation++;
  const empty = Object.fromEntries(counters.map(k => [k, 0]));
  const usage = (input, output, cached) => ({...empty, input, output, cached, calls:1, unpriced_calls:1});
  const runs = [
    [null, 'Weekly Report', 'running', usage(250, 70, 0)],
    [1, 'Collect figures', 'succeeded', usage(1200, 80, 400)],
    [1, 'Draft summary', 'running'],
    [null, 'Search Coding', 'running'],
    [4, 'Check changes', 'running'],
    [5, 'Run tests', 'running', usage(2000, 400, 600)],
    [null, 'IcM Triage', 'running'],
    [7, 'Review signals', 'running', usage(700, 100, 100)]
  ].map(([parent, label, state, usage = empty], i) => ({id:i + 1, parent, label, state, usage}));
  const first = {runs:[{...runs[0], usage:empty}], active:1, active_children:0, runs_without_usage:1, totals:empty};
  const totals = {...empty, input:4150, output:650, cached:1100, calls:4, unpriced_calls:4};
  const second = {runs, active:7, active_children:4, runs_without_usage:4, totals};
  load([first, second].map((ledger, i) => validate({ledger, more_reviews:false,
    project_reviews:i ? [{seq:4, event_id:'Example lookup', attempt:2}] : []})), 'Example · Synthetic data');
}
// Only the terminal wrapper knows the planned count. A gap between children
// does not imply that the parent is about to finish.
function showProgress([root, ...children], planned) {
  check(children.length <= planned && children.every(r => r.parent === root.id));
  const countState = state => children.filter(r => r.state === state).length;
  const passed = countState('succeeded'), failed = countState('failed');
  const done = passed + failed;
  check(root.state !== 'succeeded' || passed === planned);
  const pending = root.state === 'running' && done === planned;
  const status = pending ? 'Awaiting final batch result' : 'Batch ' + root.state;
  byId('phase').textContent = done + ' / ' + planned + ' repairs finished · ' + status;
  byId('completed').max = planned;
  byId('completed').value = done;
  byId('outcomes').textContent = passed + ' passed · ' + failed + ' failed · ' +
    countState('cancelled') + ' cancelled · ' + (planned - children.length) + ' not started';
  byId('progress').hidden = false;
}

async function follow() {
  const title = byId('title');
  title.textContent = 'Waiting for repair batch';
  let last, finished = false;
  const planned = document.body.dataset.planned;
  try {
    check(planned === undefined || /^[2-8]$/.test(planned));
    for (let poll = 0; poll < 600; poll++) {
      const controller = new AbortController();
      const timer = setTimeout(() => controller.abort(), 4000);
      let data;
      try {
        const response = await fetch('/frame', {headers:{'X-CatDolphin-Watch':watch},
          cache:'no-store', credentials:'omit', redirect:'error', signal:controller.signal});
        check(response.ok);
        data = await response.json();
      } finally {
        clearTimeout(timer);
      }
      const {state, frame} = data;
      const stopped = ['invalid', 'ended', 'stale'].includes(state);
      check(stopped || ['waiting', 'live', 'finished'].includes(state));
      if (frame != null && state !== 'waiting') {
        validate(frame);
        const root = frame.ledger.runs[0];
        if (!stopped) check(root && (root.state === 'running') === (state === 'live'));
        const key = JSON.stringify(frame);
        if (root && last !== key) {
          if (planned && !stopped) showProgress(frame.ledger.runs, Number(planned));
          last = key;
          snapshots = [frame];
          byId('viewer').hidden = false;
          draw(0);
        }
      }
      if (stopped) {
        title.textContent = 'Updates stopped';
        byId('error').textContent = state === 'invalid' ? 'Invalid stream. No current status.' :
          'No final result. Any visible counts are from the last snapshot.';
        return;
      }
      if (state !== 'waiting') {
        check(frame);
        const caption = state === 'live' ? 'Live repair batch' : 'Batch ' + frame.ledger.runs[0].state;
        if (title.textContent !== caption) title.textContent = caption;
        if (state === 'finished') {
          finished = true;
          return;
        }
      }
      await new Promise(resolve => setTimeout(resolve, 500));
    }
    title.textContent = 'Watch expired';
  } catch {
    title.textContent = 'Disconnected';
    byId('error').textContent = 'No current status. Any visible counts are from the last snapshot.';
  } finally {
    if (!finished) byId('progress').hidden = true;
    document.body.classList.remove('following');
  }
}

if (watch) {
  document.body.classList.add('following');
  byId('file').disabled = true;
  document.querySelector('footer').textContent = 'Read-only local session · No commands or files accepted';
  follow();
} else {
  byId('demo').onclick = demo;
  demo();
}
