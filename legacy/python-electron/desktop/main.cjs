const {app, BrowserWindow, ipcMain, dialog} = require('electron');
const {execFile} = require('node:child_process');
const {promisify} = require('node:util');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const http = require('node:http');
const run = promisify(execFile);
const root = path.resolve(__dirname, '../..');
const home = process.env.NODIN_HOME || path.join(os.homedir(), '.nodin');
const binary = app.isPackaged ? path.join(process.resourcesPath, 'engine', process.platform === 'win32' ? 'n3n.exe' : 'n3n') : path.join(root, '.venv', process.platform === 'win32' ? 'Scripts/python.exe' : 'bin/python');
const prefix = app.isPackaged ? [] : [path.join(root, 'n3n.py')];
let win;
function rpc(method, args = {}) {
  const state = JSON.parse(fs.readFileSync(path.join(home, 'connection.json'), 'utf8'));
  const body = JSON.stringify({method,args});
  return new Promise((resolve,reject) => {
    const req = http.request({hostname:'127.0.0.1',port:state.port,path:'/rpc',method:'POST',headers:{Authorization:'Bearer '+state.token,'Content-Type':'application/json','Content-Length':Buffer.byteLength(body)}},res=>{
      let output=''; res.on('data', c=> {output+=c; if(output.length>16*1024*1024) req.destroy(new Error('Response too large'));});
      res.on('end',()=>{try {const result=JSON.parse(output); result.error ? reject(new Error(result.error)) : resolve(result.result);} catch(e){reject(e);}});
    });
    req.setTimeout(20000,()=>req.destroy(new Error('Engine request timeout'))); req.on('error',reject); req.end(body);
  });
}
const allowed = new Set(['health','workflows','workflow.get','workflow.save','workflow.validate','workflow.run','workflow.schedule','workflow.unschedule','workflow.grants','versions','runs','run.get','run.cancel','run.resume','integrations','plugins','credentials','logs','schedules']);
app.whenReady().then(async()=>{
  await run(binary,[...prefix,'up','--detach'],{timeout:20000});
  win = new BrowserWindow({width:1400,height:920,minWidth:980,minHeight:680,title:'nodin — The Knot Tied Inside.',backgroundColor:'#101725',webPreferences:{preload:path.join(__dirname,'preload.cjs'),contextIsolation:true,nodeIntegration:false,sandbox:true}});
  win.webContents.setWindowOpenHandler(()=>({action:'deny'}));
  win.webContents.on('will-navigate',e=>e.preventDefault());
  ipcMain.handle('rpc',async(event,method,args)=>{
    if(event.sender!==win.webContents || event.senderFrame!==win.webContents.mainFrame || !allowed.has(method)) throw new Error('Operation denied');
    return rpc(method,args);
  });
  ipcMain.handle('grant',async(event,id,grants)=>{
    if(event.sender!==win.webContents || event.senderFrame!==win.webContents.mainFrame) throw new Error('Denied');
    const answer=await dialog.showMessageBox(win,{type:'warning',title:'Approve workflow capabilities',message:'Grant these capabilities to '+id+'?',detail:JSON.stringify(grants,null,2)+'\nExecutable grants allow trusted programs to access the host. They are not an operating-system sandbox.',buttons:['Cancel','Grant'],defaultId:0,cancelId:0});
    if(answer.response!==1) return {cancelled:true};
    return rpc('workflow.permissions',{id,grants});
  });
  ipcMain.handle('import',async()=>{
    const answer=await dialog.showOpenDialog(win,{filters:[{name:'Workflow JSON',extensions:['json']}],properties:['openFile']});
    if(answer.canceled) return null;
    return JSON.parse(fs.readFileSync(answer.filePaths[0],'utf8'));
  });
  ipcMain.handle('export',async(_e,wf)=>{
    const answer=await dialog.showSaveDialog(win,{defaultPath:'workflow.json',filters:[{name:'Workflow JSON',extensions:['json']}]});
    if(!answer.canceled) fs.writeFileSync(answer.filePath,JSON.stringify(wf,null,2));
    return !answer.canceled;
  });
  await win.loadFile(path.join(__dirname,'index.html'));
  if(process.env.NODIN_SMOKE_OUTPUT){
    const dest=process.env.NODIN_SMOKE_OUTPUT;
    await new Promise(resolve=>setTimeout(resolve,1500));
    const functional = process.env.NODIN_SMOKE_INTERACT ? await require('./smoke.cjs')(win,rpc) : null;
    const snapshot=await win.webContents.executeJavaScript('({title:document.title,nodes:document.querySelectorAll(".node").length,library:document.querySelectorAll(".library-item").length,errors:document.getElementById("toast").textContent})');
    fs.writeFileSync(dest+'.json',JSON.stringify({...snapshot,functional},null,2));
    fs.writeFileSync(dest+'.png',(await win.webContents.capturePage()).toPNG());
    app.quit();
  }
}).catch(e=>{console.error(e);app.exit(1);});
app.on('window-all-closed',()=>app.quit());
