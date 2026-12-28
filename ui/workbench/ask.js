'use strict';
const get = id => document.getElementById(id);
const files = get('files'), question = get('question'), statusText = get('status');
let selected = [];
function reset() {
  get('result').hidden = true;
  get('citations').replaceChildren();
  statusText.textContent = '';
}
function select(items) {
  reset();
  selected = items;
  get('names').textContent = items.map((item, i) => (i + 1) + '. ' + item.name).join(' · ');
}
files.onchange = () => select(Array.from(files.files));
question.oninput = reset;
get('example').onclick = () => {
  files.value = '';
  select([new File(['route = Alpine'], 'routing.txt'), new File(['Alpine = Italy'], 'destinations.txt')]);
  question.value = 'Which country does the route point to? Cite only the country assignment.';
  question.focus();
};
get('ask').onsubmit = async event => {
  event.preventDefault();
  if (question.disabled) return;
  reset();
  const items = selected;
  if (!items.length || items.length > 4 || items.some(f => !f.size || f.size > 65536)) {
    statusText.textContent = '请选择 1–4 个非空文件，每个最多 64 KiB。';
    return;
  }
  const controls = [files, question, get('example'), get('send')];
  controls.forEach(c => { c.disabled = true; });
  statusText.textContent = '正在查找证据…';
  const start = performance.now();
  try {
    const text = await Promise.all(items.map(async f => new TextDecoder('utf-8', {fatal:true, ignoreBOM:true}).decode(await f.arrayBuffer())));
    const response = await fetch('/ask', {method:'POST', signal:AbortSignal.timeout(65000),
      headers:{'Content-Type':'application/json'}, body:JSON.stringify({question:question.value, files:text})});
    if (!response.ok) {
      statusText.textContent = ({400:'请检查问题和文件内容。',413:'请求过大，请缩短内容。',429:'本次会话的提问次数已用完。',409:'模型正在处理其他问题，请稍后再试。'})[response.status] || '未取得答案。请检查模型服务或调整问题。';
      return;
    }
    const result = await response.json();
    const u = result.usage;
    const seconds = ((performance.now() - start) / 1000).toFixed(1);
    const tokens = u.calls ? '已报告 ' + u.input + ' 输入 / ' + u.output + ' 输出 Tokens' : 'Token 用量未知';
    get('usage').textContent = seconds + ' 秒 · ' + result.steps + ' 次调用 · ' + tokens + (u.unreported_calls ? ' · ' + u.unreported_calls + ' 次缺失' : '');
    get('answer').textContent = result.text;
    get('citations').replaceChildren(...result.evidence.map(e => {
      const row = document.createElement('li'), label = document.createElement('span');
      const file = e.file ?? 1;
      label.textContent = file + '. ' + items[file - 1].name + ' · 第 ' + e.line + ' 行';
      row.append(label, e.excerpt);
      return row;
    }));
    get('result').hidden = false;
    statusText.textContent = '回答已生成。';
  } catch {
    statusText.textContent = '读取失败或未收到结果，请检查 UTF-8 文件及本地服务。';
  } finally {
    controls.forEach(c => { c.disabled = false; });
  }
};
