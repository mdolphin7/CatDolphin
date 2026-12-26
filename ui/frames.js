'use strict';

// Keep the viewer usable from file URLs and testable without a browser runtime.
const maxBytes = 16 * 1024 * 1024;
const counters = ['calls', 'input', 'output', 'cached', 'unreported_calls',
  'invalid_calls', 'known_cost_microusd', 'unpriced_calls'];

function check(ok) {
  if (!ok) throw new Error('Invalid dashboard export');
}

function count(n) {
  return Number.isSafeInteger(n) && n >= 0;
}

function label(text) {
  return typeof text === 'string' && text.trim() && text.length <= 256 && !/\p{Cc}/u.test(text);
}

function validate(frame) {
  const {ledger, project_reviews: reviews, more_reviews: more} = frame;
  check(Array.isArray(ledger.runs) && ledger.runs.length <= 500);
  check(Array.isArray(reviews) && reviews.length <= 20 && typeof more === 'boolean');
  check(!more || reviews.length === 20);
  let cursor = 0;
  for (const review of reviews) {
    check(count(review.seq) && review.seq > cursor && label(review.event_id));
    check(count(review.attempt) && review.attempt > 0);
    cursor = review.seq;
  }
  const parents = new Map();
  const totals = Object.fromEntries(counters.map(key => [key, 0]));
  let active = 0, children = 0, unknown = 0;
  for (const {id, parent, label: name, state, usage: u} of ledger.runs) {
    check(count(id) && id > 0 && !parents.has(id) && label(name));
    // The CLI emits parents before children, which also rules out cycles.
    check(parent === null || parents.has(parent));
    check(['running', 'succeeded', 'failed', 'cancelled'].includes(state));
    if (state === 'running') {
      active++;
      if (parent !== null) {
        check(parents.get(parent) === 'running');
        children++;
      }
    }
    parents.set(id, state);
    for (const key of counters) {
      check(count(u[key]));
      totals[key] += u[key];
      check(count(totals[key]));
    }
    check(u.cached <= u.input && u.invalid_calls <= u.unreported_calls && u.unpriced_calls <= u.calls);
    if (u.calls === 0) {
      check(!u.input && !u.output && !u.known_cost_microusd);
      unknown++;
    }
  }
  check(ledger.active === active && ledger.active_children === children && ledger.runs_without_usage === unknown);
  check(counters.every(k => ledger.totals[k] === totals[k]));
  check(count(totals.input + totals.output));
  return frame;
}

function parseFrames(text) {
  check(text.length <= maxBytes && new TextEncoder().encode(text).length <= maxBytes);
  const lines = text.trim().split('\n', 61);
  check(lines.length <= 60);
  return lines.map(line => validate(JSON.parse(line)));
}

// Validated frames place parents first. Fold each subtree once, including finished work.
function summarize(ledger) {
  const groups = new Map();
  for (const run of ledger.runs) {
    groups.set(run.id, {usage: {...run.usage}, descendants: 0, active: 0});
  }
  for (let i = ledger.runs.length - 1; i >= 0; i--) {
    const run = ledger.runs[i];
    if (run.parent === null) continue;
    const parent = groups.get(run.parent);
    const child = groups.get(run.id);
    for (const key of counters) parent.usage[key] += child.usage[key];
    parent.descendants += 1 + child.descendants;
    parent.active += Number(run.state === 'running') + child.active;
  }
  return {groups, activeTasks: ledger.active - ledger.active_children};
}

if (typeof module !== 'undefined') module.exports = {parseFrames, summarize};
