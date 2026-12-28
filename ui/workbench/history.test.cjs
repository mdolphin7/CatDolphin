const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
class Element {
  children=[];
  focus(){}
  append(...children){this.children.push(...children)}
  replaceChildren(...nodes){this.children=nodes}
}
function setup(history, send) {
  const nodes = {};
  const document = {getElementById:id=>nodes[id]??=new Element(),createElement:()=>new Element(),querySelectorAll:()=>[]};
  const runs = [], calls=[];
  let fail = true;
  async function fetch(path, options) {
    assert.ok(options.signal instanceof AbortSignal);
    if(path==='/runs')return history ? history() : {ok:true,json:async()=>runs.slice()};
    if (send) return send(path, JSON.parse(options.body));
    assert.equal(path,'/tasks');
    const request=JSON.parse(options.body);
    calls.push(request.id);
    if(request.text==='unsupported')return {ok:false,status:400};
    if(fail){fail=false;throw new Error('receipt lost')}
    const id=runs.length+1;
    runs.push({id,label:'Local report draft',state:'succeeded'});
    return {ok:true,json:async()=>({run_id:id,text:'<draft> '+id})};
  }
  vm.runInNewContext(fs.readFileSync(require.resolve('./app.js'),'utf8'),{document,fetch,performance,AbortSignal,setTimeout,clearTimeout,crypto:require('node:crypto').webcrypto});
  document.getElementById('result').hidden = true;
  return {nodes,calls};
}
test('retries a lost response and opens earlier drafts without resubmitting',async()=>{
  const {nodes,calls}=setup();
  async function submit(text){
    nodes.task.value=text;
    await nodes.composer.onsubmit({preventDefault(){}});
    await new Promise(resolve=>setImmediate(resolve));
  }
  await submit('report 45');
  assert.equal(nodes.result.hidden,true);
  await submit('report 45');
  await submit('report 55');
  assert.equal(calls[0],calls[1]);
  assert.notEqual(calls[1],calls[2]);
  assert.equal(nodes.output.textContent,'<draft> 2');
  nodes.history.children[1].children[0].onclick();
  assert.equal(nodes.output.textContent,'<draft> 1');
  assert.match(nodes.receipt.textContent,/历史任务 #1/);
  assert.equal(calls.length,3);
});
test('stale history cannot overwrite newer data and refresh never resubmits',async()=>{
  let finishFirst, index=0;
  const {nodes,calls}=setup(()=>{
    index++;
    if(index===1)return new Promise(resolve=>{finishFirst=resolve});
    if(index===3)throw new Error('offline');
    return {ok:true,json:async()=>[{id:9,label:'Local report draft',state:'succeeded'}]};
  });
  await nodes.refresh.onclick();
  finishFirst({ok:true,json:async()=>[]});
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(nodes.history.children.length,1);
  await nodes.refresh.onclick();
  assert.match(nodes.historyState.textContent,/未刷新/);
  assert.equal(nodes.history.children.length,1);
  assert.equal(nodes.refresh.disabled,false);
  await nodes.refresh.onclick();
  assert.equal(calls.length,0);
  assert.match(nodes.historyState.textContent,/1 个任务/);
});
test('a rejected submission cannot present an unrelated draft as its result',async()=>{
  const {nodes,calls}=setup();
  async function submit(text){
    nodes.task.value=text;
    await nodes.composer.onsubmit({preventDefault(){}});
    await new Promise(resolve=>setImmediate(resolve));
  }
  await submit('report 70');
  await submit('report 70');
  assert.equal(nodes.result.hidden,false);
  await submit('unsupported');
  assert.equal(nodes.result.hidden,true);
  assert.equal(nodes.task.value,'unsupported');
  assert.match(nodes.status.textContent,/仅支持/);
  nodes.history.children[0].children[0].onclick();
  assert.equal(nodes.output.textContent,'<draft> 1');
  assert.match(nodes.receipt.textContent,/历史任务 #1/);
  assert.equal(nodes.result.hidden,false);
  assert.equal(calls.length,3);
});

function sequence(send) {
  const {nodes} = setup(null, async (path, body) => {
    if (path === '/validate') return {ok:true, json:async()=>({valid:true})};
    assert.equal(path, '/tasks');
    const result = await send(body);
    return {ok:true, json:async()=>result};
  });
  nodes.series.checked = true;
  nodes.task.value = 'report 30\nreply 70';
  return {nodes, submit:()=>nodes.composer.onsubmit({preventDefault(){}})};
}

test('stopping during a write waits for its receipt, then resumes only pending work',async()=>{
  const calls = [];
  const first = Promise.withResolvers();
  const started = Promise.withResolvers();
  const {nodes,submit} = sequence(item=>{
    calls.push(item);
    started.resolve();
    return calls.length === 1 ? first.promise : {run_id:2, text:'reply'};
  });
  const running = submit();
  await started.promise;
  nodes.stop.onclick();
  nodes.stop.onclick();
  await submit();
  assert.equal(nodes.meter.value, 0);
  assert.equal(nodes.task.disabled, true);
  first.resolve({run_id:1, text:'report'});
  await running;
  assert.equal(nodes.meter.value, 1);
  assert.match(nodes.status.textContent,/已停止/);
  await submit();
  assert.deepEqual(calls.map(x=>x.text), ['report 30','reply 70']);
  assert.equal(nodes.meter.value, 2);
  assert.match(nodes.status.textContent,/全部草稿/);
});

test('stopping a wait cancels only that sequence and retry reuses an uncertain ID',async()=>{
  const ids = [];
  const {nodes,submit} = sequence(item=>{
    ids.push(item.id);
    if (ids.length === 2) throw new Error('lost receipt');
    return {run_id:ids.length===1 ? 1 : 2, text:'draft'};
  });
  const running = submit();
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(nodes.meter.value,1);
  nodes.stop.onclick();
  await running;
  assert.equal(ids.length,1);
  await submit();
  assert.match(nodes.status.textContent,/未收到/);
  await submit();
  assert.equal(ids.length,3);
  assert.equal(ids[1],ids[2]);
  assert.notEqual(ids[0],ids[1]);
  assert.equal(nodes.meter.value,2);
});

test('file questions keep names in the browser and clear stale evidence', async()=>{
  const nodes = {}, calls = [];
  const document = {getElementById:id=>nodes[id]??=new Element(), createElement:()=>new Element()};
  const fetch = async (url, options) => {
    calls.push([url, JSON.parse(options.body)]);
    if (calls.length > 1) return {ok:false,status:409};
    return {ok:true,json:async()=>({text:'<answer>', steps:2, usage:{calls:0,unreported_calls:2},
      evidence:[{file:2,line:1,excerpt:'<text>'}]})};
  };
  vm.runInNewContext(fs.readFileSync(require.resolve('./ask.js'),'utf8'),
    {document,fetch,performance,AbortSignal,TextDecoder,File:require('node:buffer').File});
  const submit = ()=>nodes.ask.onsubmit({preventDefault(){}});
  nodes.example.onclick();
  nodes.question.value='where';
  await submit();
  assert.deepEqual(calls,[['/ask',{question:'where',files:['route = Alpine','Alpine = Italy']}]]);
  assert.equal(nodes.answer.textContent,'<answer>');
  assert.match(nodes.usage.textContent,/用量未知/);
  assert.match(nodes.citations.children[0].children[0].textContent,/2. destinations.txt · 第 1 行/);
  assert.equal(nodes.citations.children[0].children[1],'<text>');
  nodes.question.oninput();
  assert.equal(nodes.result.hidden,true);
  assert.equal(nodes.citations.children.length,0);
  await submit();
  assert.match(nodes.status.textContent,/其他问题/);
  nodes.files.files=[new Blob([Uint8Array.of(255)])];
  nodes.files.onchange();
  await submit();
  assert.match(nodes.status.textContent,/UTF-8/);
  assert.equal(calls.length,2);
  assert.equal(nodes.send.disabled,false);
});

test('repair demo submits no selected files and displays only the returned patch', async()=>{
  const nodes = {}, calls = [];
  const document = {getElementById:id=>nodes[id]??=new Element(), createElement:()=>new Element()};
  const fetch = async (url, options) => {
    calls.push([url, JSON.parse(options.body)]);
    return {ok:true,json:async()=>({patch:'<diff>', attempts:2, tests:1, baseline_failures:1,
      usage:{calls:2,input:30,output:6}})};
  };
  vm.runInNewContext(fs.readFileSync(require.resolve('./ask.js'),'utf8'),
    {document,fetch,performance,AbortSignal,TextDecoder,File:require('node:buffer').File});
  nodes.example.onclick();
  await nodes.repair.onclick();
  assert.deepEqual(calls,[['/repair-demo',{}]]);
  assert.equal(nodes.answer.textContent,'<diff>');
  assert.match(nodes.usage.textContent,/2 次调用/);
  assert.match(nodes.status.textContent,/复验通过 1 项/);
  assert.equal(nodes.citations.children.length,0);
  assert.equal(nodes.send.disabled,false);
});
