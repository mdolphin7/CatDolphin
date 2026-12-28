'use strict';
const get = id => document.getElementById(id);
const task = get('task');
const series = get('series');
const stopButton = get('stop');
let pending, active, revision = 0;
// Only responses received by this tab can be reopened. No draft bodies on disk.
const drafts = new Map();
function showDraft(id, historical = false) {
  const {text, elapsed} = drafts.get(id);
  get('receipt').textContent = (historical ? '历史任务 #' : '任务 #') + id + ' · 本地草稿 · 请求耗时 ' + elapsed + ' ms';
  get('output').textContent = text;
  get('result').hidden = false;
}
async function historyList() {
  const ticket = ++revision;
  get('refresh').disabled = true;
  try {
    const res = await fetch('/runs', {signal: AbortSignal.timeout(12000)});
    if (!res.ok) throw new Error();
    const runs = await res.json();
    if (ticket !== revision) return;
    get('historyState').textContent = runs.length ? runs.length + ' 个任务 · 无模型调用' : '还没有任务';
    get('history').replaceChildren(...runs.reverse().map(run => {
      const li = document.createElement('li');
      const title = '#' + run.id + ' · ' + (run.label === 'Local report draft' ? '周报' : '回复');
      if (drafts.has(run.id)) {
        const button = document.createElement('button');
        button.textContent = title + ' ↗';
        button.onclick = () => showDraft(run.id, true);
        li.append(button);
      } else {
        li.textContent = title;
      }
      const state = document.createElement('span');
      state.textContent = run.state === 'succeeded' ? '已生成草稿' : run.state;
      li.append(state);
      return li;
    }));
  } catch {
    if (ticket === revision) get('historyState').textContent = '任务列表未刷新，保留上次记录。';
  } finally {
    if (ticket === revision) get('refresh').disabled = false;
  }
}
get('refresh').onclick = historyList;
for (const button of document.querySelectorAll('.examples button')) {
  button.onclick = () => {
    if (task.disabled) return;
    series.checked = button.dataset.series === 'true';
    task.value = series.checked ? '周报 25 50\n回复 50 70\n周报 25 50 90\n回复 90 100' : button.textContent;
    task.focus();
  };
}
task.onkeydown = event => {
  if (!event.isComposing && (event.metaKey || event.ctrlKey) && event.key==='Enter') {
    event.preventDefault();get('composer').requestSubmit();
  }
};
async function post(path, body) {
  const response = await fetch(path, {
    signal: AbortSignal.timeout(12000), method: 'POST',
    headers: {'Content-Type':'application/json'}, body: JSON.stringify(body)
  });
  if (!response.ok) throw new Error('Request failed', {cause: response.status});
  return response.json();
}

function showCount(plan) {
  get('count').textContent = '已完成 ' + plan.done + ' / ' + plan.items.length;
  get('meter').max = plan.items.length;
  get('meter').value = plan.done;
}

// Only this tab schedules the next item. Never abort an in-flight write and
// assume it failed. Keep its ID until a receipt confirms the outcome.
stopButton.onclick = () => {
  if (!active || active.stopped) return;
  active.stopped = true;
  stopButton.disabled = true;
  get('status').textContent = '正在停止，等待当前请求返回…';
  active.wake?.();
};

function pause(plan) {
  return new Promise(resolve => {
    const timer = setTimeout(resolve, 2000);
    plan.wake = () => { clearTimeout(timer); resolve(); };
  });
}

get('composer').onsubmit = async event => {
  event.preventDefault();
  if (active) return;
  const text = task.value.trim();
  const batch = Boolean(series.checked);
  const lines = batch ? text.split('\n') : [text];
  const status = get('status');
  get('result').hidden = true;
  get('progress').hidden = true;
  if (batch && (lines.length < 2 || lines.length > 8)) {
    status.textContent = '分步生成需要 2–8 行任务，每行一条。';
    return;
  }
  if (pending?.text !== text || pending.batch !== batch) {
    const items = lines.map(text => ({id:crypto.randomUUID().replaceAll('-', ''), text}));
    pending = {text, batch, items, done:0};
  }
  const plan = pending;
  active = plan;
  plan.stopped = false;
  task.disabled = series.disabled = get('submit').disabled = true;
  stopButton.disabled = !batch;
  get('progress').hidden = !batch;
  showCount(plan);
  status.textContent = '正在检查输入…';
  try {
    if (batch && (await post('/validate', lines)).valid !== true) throw new Error('Invalid plan');
    while (!plan.stopped && plan.done < plan.items.length) {
      status.textContent = '正在生成第 ' + (plan.done + 1) + ' 份草稿…';
      const started = performance.now();
      const draft = await post('/tasks', plan.items[plan.done]);
      drafts.set(draft.run_id, {text:draft.text, elapsed:Math.round(performance.now() - started)});
      showDraft(draft.run_id);
      plan.done++;
      showCount(plan);
      if (!plan.stopped && plan.done < plan.items.length) {
        historyList();
        status.textContent = '等待下一条模拟任务…';
        await pause(plan);
        plan.wake = undefined;
      }
    }
    if (plan.done === plan.items.length) {
      status.textContent = batch ? '全部草稿已生成。' : '';
      task.value = '';
      pending = undefined;
    } else {
      status.textContent = '已停止。保留原输入再次提交可继续剩余任务。';
    }
  } catch (error) {
    if (error.cause === 429) {
      status.textContent = '本次会话已达 100 个任务，请重新启动工作台。';
    } else if (error.cause === 409) {
      status.textContent = '任务编号冲突或权限已变更，请核对任务记录。';
    } else if (error.cause === 400) {
      status.textContent = '仅支持周报和回复。每条需要 1–12 个 0–100 的整数。';
    } else {
      status.textContent = '未收到结果。保持原输入重试可复用同一任务编号。';
    }
  } finally {
    active = undefined;
    stopButton.disabled = true;
    task.disabled = series.disabled = get('submit').disabled = false;
    historyList();
  }
};
historyList();
