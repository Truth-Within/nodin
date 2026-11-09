// Test harness for the application's own rendered controls; no external browser/session.
module.exports = async function smoke(win,rpc) {
  const evaluate=code=>win.webContents.executeJavaScript(code);
  const wait=async test=>{for(let i=0;i<100;i++){if(await test())return;await new Promise(r=>setTimeout(r,100));}throw new Error('Desktop smoke timeout');};
  await wait(()=>evaluate('document.querySelectorAll(".library-item").length>0'));
  await evaluate('document.getElementById("new").click()');
  await evaluate('document.getElementById("name").value="Desktop verification";document.getElementById("name").dispatchEvent(new Event("input"))');
  await evaluate('Array.from(document.querySelectorAll(".library-item")).find(e=>e.textContent.includes("Set JSON")).click()');
  const ids=await evaluate('Array.from(document.querySelectorAll(".node")).map(e=>e.dataset.node)');
  if(ids.length!==2)throw new Error('Library did not add a node');
  await evaluate('document.querySelector("[data-node=start] .port.out").click()');
  await evaluate('document.querySelector("[data-node='+ids[1]+'] .port.in").click()');
  await evaluate('document.getElementById("params").value=JSON.stringify({value:{verified:"desktop",count:3}});document.getElementById("apply").click()');
  await evaluate('document.getElementById("save").click()');
  let wf;
  await wait(async()=>{wf=(await rpc('workflows')).find(w=>w.name==='Desktop verification');return !!wf;});
  if(wf.connections.length!==1)throw new Error('Connection was not persisted');
  await evaluate('document.getElementById("run").click()');
  let execution;
  await wait(async()=>{execution=(await rpc('runs')).find(r=>r.workflow_id===wf.id&&r.status==='succeeded');return !!execution;});
  if(execution.nodes[ids[1]].output.verified!=='desktop')throw new Error('Configured node did not execute');
  await evaluate('document.getElementById("theme").click()');
  const light=await evaluate('document.body.classList.contains("light")');
  await evaluate('document.getElementById("theme").click()');
  return {passed:true,workflowId:wf.id,executionId:execution.id,checks:['add node','connect handles','edit JSON','save graph','execute via UI','persist result','toggle theme'],lightTheme:light};
};
