const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
class Element {
  children=[];
  append(child){this.children.push(child)}
  replaceChildren(...nodes){this.children=nodes}
}
function setup(history) {
  const nodes = {};
  const document = {getElementById:id=>nodes[id]??=new Element(),createElement:()=>new Element(),querySelectorAll:()=>[]};
  const runs = [], calls=[];
  let fail = true;
  async function fetch(path, options) {
    assert.ok(options.signal instanceof AbortSignal);
    if(path==='/runs')return history ? history() : {ok:true,json:async()=>runs.slice()};
    assert.equal(path,'/tasks');
    const request=JSON.parse(options.body);
    calls.push(request.id);
    if(request.text==='unsupported')return {ok:false,status:400};
    if(fail){fail=false;throw new Error('receipt lost')}
    const id=runs.length+1;
    runs.push({id,label:'Local report draft',state:'succeeded'});
    return {ok:true,json:async()=>({run_id:id,text:'<draft> '+id})};
  }
  vm.runInNewContext(fs.readFileSync(require.resolve('./app.js'),'utf8'),{document,fetch,performance,AbortSignal,crypto:require('node:crypto').webcrypto});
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
