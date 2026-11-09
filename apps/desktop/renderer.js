'use strict';
const $=id=>document.getElementById(id), api=window.nodin;
let catalog=[], wf, selected=null, connection=null, undo=[], redo=[], runState={}, zoom=1, pan=[0,0], dragging=null, clipboard=null;
const clone=x=>JSON.parse(JSON.stringify(x));
function blank(){return {schemaVersion:1,id:'wf_'+Date.now(),name:'Untitled workflow',description:'',nodes:[{id:'start',type:'trigger.manual',label:'Manual trigger',parameters:{},position:[100,100]}],connections:[],triggers:[],variables:{},permissions:{},settings:{timeout:3600},metadata:{}};}
function toast(message){$('toast').textContent=message;clearTimeout(toast.timer);toast.timer=setTimeout(()=>$('toast').textContent='',6000);}
function guard(fn){return async(...args)=>{try{await fn(...args);}catch(e){toast(e.message);}};}
function history(){undo.push(clone(wf));if(undo.length>80)undo.shift();redo=[];}
function bind(id,fn){$(id).onclick=guard(fn);}
function element(tag,text,className){const e=document.createElement(tag);if(text!==undefined)e.textContent=text;if(className)e.className=className;return e;}
function svg(tag,attributes){const e=document.createElementNS('http://www.w3.org/2000/svg',tag);for(const [k,v]of Object.entries(attributes))e.setAttribute(k,v);return e;}
function transform(){$('canvas').style.transform='translate('+pan[0]+'px,'+pan[1]+'px) scale('+zoom+')';$('zoom').textContent=Math.round(zoom*100)+'%';}
function render(){
  $('name').value=wf.name;$('workflow-id').textContent=wf.id;
  $('nodes').replaceChildren();$('edges').replaceChildren();$('minimap').replaceChildren();
  for(const n of wf.nodes){
    n.position??=[100,100];const [x,y]=n.position;
    const box=element('div',undefined,'node'+(selected===n.id?' selected':'')+' '+(runState[n.id]?.status||''));
    box.style.left=x+'px';box.style.top=y+'px';box.dataset.node=n.id;
    box.append(element('strong',(n.breakpoint?'● ':'')+(n.label||n.type)),element('small',n.type+' · JSON'));
    const inp=element('button',undefined,'port in');inp.title='Connect input';inp.setAttribute('aria-label','Connect input of '+n.id);
    inp.onclick=e=>{e.stopPropagation();if(connection&&connection.from!==n.id){history();wf.connections.push({...connection,to:n.id});connection=null;render();}};
    box.append(inp);
    for(const port of n.type==='logic.if'?['true','false']:['out']){
      const out=element('button',undefined,'port out '+port);out.title=port+' output';out.setAttribute('aria-label',n.id+' '+port+' output');
      out.onclick=e=>{e.stopPropagation();connection={from:n.id,port};toast('Now click the destination input');};box.append(out);
    }
    box.onpointerdown=e=>{if(e.target.closest('button'))return;history();selected=n.id;dragging={node:n.id,x:e.clientX,y:e.clientY,start:[...n.position]};inspect();render();};
    $('nodes').append(box);
    $('minimap').append(svg('rect',{x:x/15,y:y/15,width:13,height:6,rx:1,fill:'#8ae6c0'}));
  }
  for(const [i,e]of wf.connections.entries()){
    const a=wf.nodes.find(n=>n.id===e.from), b=wf.nodes.find(n=>n.id===e.to);if(!a||!b)continue;
    const x=a.position[0]+190,y=a.position[1]+(e.port==='false'?68:41),tx=b.position[0],ty=b.position[1]+41;
    const line=svg('path',{d:'M '+x+' '+y+' C '+(x+85)+' '+y+', '+(tx-85)+' '+ty+', '+tx+' '+ty});
    line.onclick=()=>{history();wf.connections.splice(i,1);render();};line.append(svg('title',{}));line.firstChild.textContent='Click to remove connection';$('edges').append(line);
  }
  transform();
}
function inspect(){
  const n=wf.nodes.find(n=>n.id===selected);
  $('node-title').textContent=n?n.type:'Select a node';$('label').value=n?.label||'';$('params').value=JSON.stringify(n?.parameters||{},null,2);
  $('attempts').value=n?.retry?.attempts||1;$('breakpoint').checked=!!n?.breakpoint;
  if(n&&runState[n.id])$('detail').textContent=JSON.stringify(runState[n.id],null,2);
}
function add(type,position){
  history();const spec=catalog.find(n=>n.type===type);
  const n={id:'n_'+Date.now(),type,label:spec.name,parameters:clone(spec.defaults),position:position||[100+wf.nodes.length*80,100+wf.nodes.length*50]};
  wf.nodes.push(n);selected=n.id;render();inspect();
}
function library(){
  $('library').replaceChildren();
  for(const n of catalog.filter(n=>(n.name+' '+n.type).toLowerCase().includes($('search').value.toLowerCase()))){
    const b=element('button','＋  '+n.name,'library-item');b.title=n.description;b.draggable=true;
    b.onclick=()=>add(n.type);b.ondragstart=e=>e.dataTransfer.setData('text/plain',n.type);$('library').append(b);
  }
}
async function list(){
  const flows=await api.call('workflows');$('workflows').replaceChildren();
  for(const w of flows){const option=element('option',w.name);option.value=w.id;$('workflows').append(option);}
  $('workflows').value=wf.id;return flows;
}
async function load(flow){
  wf=flow;$('workflows').value=wf.id;selected=null;undo=[];redo=[];runState={};$('variables').value=JSON.stringify(wf.variables||{},null,2);
  $('grants').value=JSON.stringify(await api.call('workflow.grants',{id:wf.id}),null,2);render();inspect();
}
async function save(){
  wf.name=$('name').value;wf.variables=JSON.parse($('variables').value);
  const r=await api.call('workflow.save',{workflow:wf});await list();toast('Saved version '+r.version);return r;
}
async function refresh(){
  const runs=await api.call('runs');$('runs').replaceChildren();
  for(const r of runs.filter(r=>r.workflow_id===wf.id).slice(0,20)){
    const row=element('div',undefined,'run');row.append(element('span',new Date(r.created*1000).toLocaleTimeString()),element('span',r.status,'status'));
    const view=element('button','Inspect');view.onclick=()=>{runState=r.nodes;render();$('detail').textContent=JSON.stringify(r,null,2);};row.append(view);
    if(['queued','running','waiting_approval'].includes(r.status)){const b=element('button','Cancel');b.onclick=guard(async()=>{await api.call('run.cancel',{id:r.id});await refresh();});row.append(b);}
    if(['waiting_approval','failed','interrupted','timed_out'].includes(r.status)){
      const b=element('button',r.status==='waiting_approval'?'Approve':'Resume');
      b.onclick=guard(async()=>{if(!confirm('Resume this execution? Review prior side effects before retrying.'))return;await api.call('run.resume',{id:r.id,approve:r.status==='waiting_approval'});await refresh();});row.append(b);
    }
    $('runs').append(row);
  }
  const latest=runs.find(r=>r.workflow_id===wf.id);if(latest){runState=latest.nodes;render();}
}
$('search').oninput=library;
$('name').oninput=()=>{wf.name=$('name').value;};
$('workflows').onchange=guard(async()=>{await load(await api.call('workflow.get',{id:$('workflows').value}));await refresh();});
$('viewport').ondragover=e=>e.preventDefault();
$('viewport').ondrop=e=>{e.preventDefault();const type=e.dataTransfer.getData('text/plain');if(!catalog.some(n=>n.type===type))return;const rect=$('viewport').getBoundingClientRect();add(type,[(e.clientX-rect.left-pan[0])/zoom,(e.clientY-rect.top-pan[1])/zoom]);};
$('viewport').onpointerdown=e=>{if(e.target.id==='viewport'||e.target.id==='canvas'||e.target.id==='nodes')dragging={x:e.clientX,y:e.clientY,start:[...pan]};};
window.onpointermove=e=>{if(!dragging)return;const dx=e.clientX-dragging.x,dy=e.clientY-dragging.y;if(dragging.node){const n=wf.nodes.find(n=>n.id===dragging.node);n.position=[Math.max(0,dragging.start[0]+dx/zoom),Math.max(0,dragging.start[1]+dy/zoom)];render();}else{pan=[dragging.start[0]+dx,dragging.start[1]+dy];transform();}};
window.onpointerup=()=>dragging=null;
$('viewport').onwheel=e=>{e.preventDefault();zoom=Math.max(.25,Math.min(2,zoom-e.deltaY*.001));transform();};
bind('theme',()=>{document.body.classList.toggle('light');localStorage.setItem('theme',document.body.classList.contains('light')?'light':'dark');});
bind('new',async()=>{wf=blank();$('variables').value='{}';$('grants').value='{}';selected=null;render();inspect();});
bind('save',save);bind('refresh',refresh);
bind('validate',async()=>{const r=await api.call('workflow.validate',{workflow:wf});toast(r.errors.length?r.errors.join('; '):'Graph is valid');});
bind('run',async()=>{await save();await api.call('workflow.run',{id:wf.id,input:null});await refresh();});
bind('apply',()=>{const n=wf.nodes.find(n=>n.id===selected);if(!n)return;const parameters=JSON.parse($('params').value);history();Object.assign(n,{label:$('label').value,parameters,retry:{attempts:Number($('attempts').value)},breakpoint:$('breakpoint').checked});render();});
bind('delete',()=>{if(!selected)return;history();wf.nodes=wf.nodes.filter(n=>n.id!==selected);wf.connections=wf.connections.filter(e=>e.from!==selected&&e.to!==selected);selected=null;render();inspect();});
bind('layout',()=>{history();wf.nodes.forEach((n,i)=>n.position=[80+(i%3)*260,90+Math.floor(i/3)*150]);render();});
bind('undo',()=>{if(undo.length){redo.push(clone(wf));wf=undo.pop();render();inspect();}});
bind('redo',()=>{if(redo.length){undo.push(clone(wf));wf=redo.pop();render();inspect();}});
bind('plus',()=>{zoom=Math.min(2,zoom+.1);transform();});bind('minus',()=>{zoom=Math.max(.25,zoom-.1);transform();});bind('reset',()=>{zoom=1;pan=[0,0];transform();});
bind('import',async()=>{const imported=await api.import();if(imported){await api.call('workflow.save',{workflow:imported});await load(imported);await list();toast('Imported; capabilities remain separately controlled');}});
bind('export',()=>api.export(wf));
bind('permissions',async()=>{await save();const r=await api.grant(wf.id,JSON.parse($('grants').value));toast(r.cancelled?'Grant cancelled':'Capabilities saved');});
bind('schedule',async()=>{await save();await api.call('workflow.schedule',{id:wf.id,interval:Number($('interval').value)});toast('Background schedule enabled');});
bind('unschedule',async()=>{await api.call('workflow.unschedule',{id:wf.id});toast('Schedule disabled');});
bind('versions',async()=>{$('detail').textContent=JSON.stringify(await api.call('versions',{id:wf.id}),null,2);});
window.onkeydown=e=>{
  if(e.target.matches('input,textarea,select'))return;
  if(e.ctrlKey&&e.key==='z'){$('undo').click();e.preventDefault();}
  if(e.ctrlKey&&e.key==='s'){$('save').click();e.preventDefault();}
  if(e.key==='Delete')$('delete').click();
  if(e.ctrlKey&&e.key==='c'){const n=wf.nodes.find(n=>n.id===selected);if(n)clipboard=clone(n);}
  if(e.ctrlKey&&e.key==='v'&&clipboard){history();const n=clone(clipboard);n.id='n_'+Date.now();n.position=n.position.map(x=>x+40);wf.nodes.push(n);render();}
};
guard(async()=>{
  if(localStorage.getItem('theme')==='light')document.body.classList.add('light');
  wf=blank();catalog=await api.call('integrations');library();
  const flows=await list();if(flows.length)await load(flows[0]);else{render();inspect();}
  const health=await api.call('health');$('health').textContent='● Engine connected · '+health.version;
  await refresh();setInterval(()=>{if(!dragging)guard(refresh)();},1500);
})();
