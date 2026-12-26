'use strict';
const byId = id => document.getElementById(id);
const slider = byId('slider');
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

function drawMap(runs) {
  const map = byId('map');
  const details = byId('details');
  map.replaceChildren();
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
    const u = r.usage;
    details.replaceChildren(element('strong', r.label),
      element('small', '#' + r.id + ' · ' + r.state + (r.parent ? ' · Parent #' + r.parent : ' · Root')),
      element('p', u.calls ? number(u.input) + ' input · ' + number(u.output) + ' output' : 'Tokens unknown'),
      element('small', u.calls ? number(u.cached) + ' cached within input' : 'No reported usage'),
      element('p', number(u.calls) + ' reported · ' + number(u.unpriced_calls) + ' unpriced'),
      element('small', number(u.unreported_calls) + ' missing · ' + number(u.invalid_calls) + ' invalid'));
  }
  for (const r of runs) {
    const branch = element('div', undefined, 'branch');
    const button = element('button', undefined, 'node ' + r.state);
    button.setAttribute('aria-pressed', 'false');
    button.append(element('small', '#' + r.id + ' · ' + r.state), element('bdi', r.label),
      element('small', r.usage.calls ? number(r.usage.input + r.usage.output) + ' tokens' : 'Tokens unknown'));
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
}

function draw(index) {
  const {ledger, project_reviews: reviews, more_reviews: more} = snapshots[index];
  const t = ledger.totals;
  byId('position').textContent = 'Frame ' + (index + 1) + ' / ' + snapshots.length;
  slider.value = index + 1;
  byId('back').disabled = index === 0;
  byId('next').disabled = index === snapshots.length - 1;
  byId('metrics').replaceChildren(
    metric('Active runs', ledger.active, ledger.active_children + ' active children'),
    metric('Reported tokens', t.calls ? number(t.input + t.output) : 'Unknown',
      t.calls ? number(t.cached) + ' cached within input' : 'No reported usage'),
    metric('Missing usage', number(t.unreported_calls), number(t.invalid_calls) + ' invalid reports'),
    metric('Unpriced calls', number(t.unpriced_calls), ledger.runs_without_usage + ' runs without usage'));
  drawMap(ledger.runs);
  const panel = byId('reviews');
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
    load(parseFrames(new TextDecoder('utf-8', {fatal:true}).decode(bytes)), 'Imported history');
  } catch {
    if (ticket === generation) byId('error').textContent = 'Import failed. Check the JSONL format and limits. Previous data is still displayed.';
  }
};

function demo() {
  generation++;
  const empty = Object.fromEntries(counters.map(k => [k, 0]));
  const totals = {...empty, input: 1200, output: 80, cached: 400, calls: 1, unpriced_calls: 1};
  const runs = ['Weekly report', 'Collect figures', 'Verify notes', 'Draft summary', 'Cross-check totals'].map((label, i) => ({
    id:i + 1, parent:[null, 1, 1, 1, 3][i], label, state:i === 1 ? 'succeeded' : 'running', usage:i === 1 ? totals : empty
  }));
  const first = {runs:[runs[0]], active:1, active_children:0, runs_without_usage:1, totals:empty};
  const second = {runs, active:4, active_children:3, runs_without_usage:4, totals};
  load([first, second].map((ledger, i) => validate({ledger, more_reviews:false,
    project_reviews:i ? [{seq:4, event_id:'Example lookup', attempt:2}] : []})), 'Example history');
}
byId('demo').onclick = demo;
demo();
