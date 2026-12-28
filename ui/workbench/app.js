'use strict';
const get = id => document.getElementById(id);
const task = get('task');
let pending, revision = 0;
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
  button.onclick = () => { if (!task.disabled) {task.value=button.textContent;task.focus();} };
}
task.onkeydown = event => {
  if (!event.isComposing && (event.metaKey || event.ctrlKey) && event.key==='Enter') {
    event.preventDefault();get('composer').requestSubmit();
  }
};
get('composer').onsubmit = async event => {
  event.preventDefault();
  if (task.disabled) return;
  const text = task.value.trim();
  if (pending?.text !== text) pending = {id:crypto.randomUUID().replaceAll('-', ''),text};
  task.disabled = get('submit').disabled = true;
  get('result').hidden = true;
  get('status').textContent = '正在生成…';
  const started = performance.now();
  try {
    const response = await fetch('/tasks',{signal:AbortSignal.timeout(12000),method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(pending)});
    if (response.status===429) {
      get('status').textContent = '本次会话已达 100 个任务，请重新启动工作台。';
      return;
    }
    if (response.status===409) {
      pending = undefined;
      get('status').textContent = '任务编号冲突或权限已变更。请核对任务记录再提交。';
      return;
    }
    if (response.status===400) {
      get('status').textContent = '仅支持周报和回复。请填写 1–12 个 0–100 的整数，用逗号、空格或换行隔开，不能留空。';
      return;
    }
    if (!response.ok) throw new Error();
    const draft = await response.json();
    drafts.set(draft.run_id, {text:draft.text, elapsed:Math.round(performance.now() - started)});
    showDraft(draft.run_id);
    get('status').textContent = '';
    task.value = '';
    pending = undefined;
  } catch {
    get('status').textContent = '未收到结果。保持原输入重试可复用同一任务编号。';
  } finally {
    task.disabled = get('submit').disabled = false;
    historyList();
  }
};
historyList();
