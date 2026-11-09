const {contextBridge, ipcRenderer} = require('electron');
contextBridge.exposeInMainWorld('nodin',{
  call:(method,args)=>ipcRenderer.invoke('rpc',method,args),
  grant:(id,grants)=>ipcRenderer.invoke('grant',id,grants),
  import:()=>ipcRenderer.invoke('import'),
  export:workflow=>ipcRenderer.invoke('export',workflow)
});
