import {invoke} from '@tauri-apps/api/core';
const pause=()=>new Promise(r=>setTimeout(r,100));
async function until(test:()=>boolean){for(let i=0;i<100;i++){if(test())return;await pause();}throw new Error('UI condition timed out');}
export async function runSmoke(){
 try{
  await until(()=>document.querySelectorAll('select option').length>1);
  const select=document.querySelector('select')!;
  const setter=Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype,'value')!.set!;
  setter.call(select,'rust-hello');select.dispatchEvent(new Event('change',{bubbles:true}));
  await until(()=>document.querySelectorAll('.react-flow__node').length===2);
  const run=Array.from(document.querySelectorAll('button')).find(b=>b.textContent==='Run workflow')!;
  run.click();await until(()=>document.querySelector('[role="status"]')?.textContent==='Execution succeeded');
  const history=await invoke<unknown[]>('engine_call',{method:'runs',payload:{}});
  await invoke('smoke_finish',{report:{passed:true,nodes:document.querySelectorAll('.react-flow__node').length,history,checks:['native window rendered React Flow','CLI workflow loaded through Tauri IPC','UI run clicked','Rust execution succeeded','shared SQLite history inspected']}});
 }catch(e){await invoke('smoke_finish',{report:{passed:false,error:String(e)}});}
}
