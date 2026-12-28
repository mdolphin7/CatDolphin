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
get('ask').onsubmit = event => {
  event.preventDefault();
  return run(false);
};
get('repair').onclick = () => run(true);
async function run(demo) {
  if (question.disabled) return;
  reset();
  const items = demo ? [] : selected;
  if (!demo && (!items.length || items.length > 4 || items.some(f => !f.size || f.size > 65536))) {
    statusText.textContent = '请选择 1–4 个非空文件，每个最多 64 KiB。';
    return;
  }
  const controls = [files, question, get('example'), get('send'), get('repair')];
  controls.forEach(c => { c.disabled = true; });
  statusText.textContent = demo ? '正在沙箱中复现错误、生成补丁并复验…' : '正在查找证据…';
  const start = performance.now();
  try {
    const text = await Promise.all(items.map(async f => new TextDecoder('utf-8', {fatal:true, ignoreBOM:true}).decode(await f.arrayBuffer())));
    const response = await fetch(demo ? '/repair-demo' : '/ask', {method:'POST', signal:AbortSignal.timeout(75000),
      headers:{'Content-Type':'application/json'}, body:JSON.stringify(demo ? {} : {question:question.value, files:text})});
    if (!response.ok) {
      statusText.textContent = ({400:'请检查问题和文件内容。',413:'请求过大，请缩短内容。',429:'本次会话的提问次数已用完。',409:'模型正在处理其他问题，请稍后再试。'})[response.status] || (demo ? '未获得已验证补丁，请检查沙箱、Git 和本地模型。' : '未取得答案。请检查模型服务或调整问题。');
      return;
    }
    const result = await response.json();
    const u = result.usage;
    const seconds = ((performance.now() - start) / 1000).toFixed(1);
    const tokens = u.calls ? '已报告 ' + u.input + ' 输入 / ' + u.output + ' 输出 Tokens' : 'Token 用量未知';
    get('usage').textContent = seconds + ' 秒 · ' + (demo ? result.attempts : result.steps) + ' 次调用 · ' + tokens + (u.unreported_calls ? ' · ' + u.unreported_calls + ' 次缺失' : '');
    if (demo) {
      get('answer').textContent = result.patch;
      statusText.textContent = '内置示例 · 修复前失败 ' + result.baseline_failures + ' 项，复验通过 ' + result.tests + ' 项。补丁未写回。';
      get('result').hidden = false;
      return;
    }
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
    statusText.textContent = demo ? '未收到修复结果，请检查本地服务。' : '读取失败或未收到结果，请检查 UTF-8 文件及本地服务。';
  } finally {
    controls.forEach(c => { c.disabled = false; });
  }
}
