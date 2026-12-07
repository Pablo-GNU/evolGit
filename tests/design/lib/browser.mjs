import {spawn} from 'node:child_process';
import {accessSync,constants,mkdtempSync,rmSync,statSync} from 'node:fs';
import {EventEmitter,once} from 'node:events';
import {tmpdir} from 'node:os';
import {delimiter,join,resolve} from 'node:path';
import {press} from './helpers.mjs';
import {pathToFileURL} from 'node:url';

export function findChrome() {
  const names=['google-chrome','google-chrome-stable','chromium','chromium-browser','chrome'];
  const windows=process.platform==='win32';
  const candidates=[
    process.env.CHROME_BIN,
    ...names.flatMap(name=>(process.env.PATH??'').split(delimiter).filter(Boolean)
      .map(dir=>join(dir.replace(/^"|"$/g,''),windows?`${name}.exe`:name))),
    ...(windows
      ? [process.env.ProgramFiles,process.env['ProgramFiles(x86)'],process.env.LOCALAPPDATA].filter(Boolean)
        .flatMap(dir=>['Google/Chrome/Application/chrome.exe','Chromium/Application/chrome.exe'].map(file=>join(dir,file)))
      : process.platform==='darwin'
        ? ['/Applications','~/Applications'.replace('~',process.env.HOME??'')].flatMap(dir=>
          ['Google Chrome','Chromium'].map(app=>join(dir,`${app}.app/Contents/MacOS/${app}`)))
        : []),
  ].filter(Boolean);
  for(const path of candidates){
    try {
      if(statSync(path).isFile()){
        accessSync(path,windows?constants.F_OK:constants.X_OK);
        return resolve(path);
      }
    } catch { /* try the next candidate */ }
  }
  throw Error('Chrome or Chromium not found. Set CHROME_BIN to the path to its executable.');
}

export async function inChrome(fn) {
  const bin=findChrome();
  const profile=mkdtempSync(join(tmpdir(),'evolgit-desktop-chrome-'));
  const chrome=spawn(bin,['--headless','--disable-gpu','--disable-software-rasterizer','--no-proxy-server','--disable-background-networking','--disable-component-update','--host-resolver-rules=MAP * ~NOTFOUND','--no-first-run','--no-default-browser-check',`--user-data-dir=${profile}`,'--remote-debugging-pipe','about:blank'],{stdio:['ignore','ignore','pipe','pipe','pipe']});
  const exited=once(chrome,'close').catch(()=>{});
  const events=new EventEmitter();
  const stop=()=>chrome.kill();
  process.once('SIGTERM',stop);
  process.on('message',onMessage);
  function onMessage(message){if(message==='design-test-timeout')stop();}
  let err='',buffer='',id=0,sessionId;
  const calls=new Map(),errors=[];
  let stopped;
  function rejectCalls(error){
    stopped=error;
    for(const f of calls.values())f({error});
    calls.clear();
  }
  chrome.on('error',rejectCalls);
  chrome.on('exit',(code,signal)=>rejectCalls(Error(`Chrome exited (${signal??code}): ${err}`)));
  chrome.stderr.on('data',d=>err=(err+d).slice(-6000));
  chrome.stdio[4].setEncoding('utf8');
  chrome.stdio[4].on('data',c=>{
    buffer+=c;let i;
    while((i=buffer.indexOf('\0'))>=0){
      const m=JSON.parse(buffer.slice(0,i));buffer=buffer.slice(i+1);
      if(calls.has(m.id)){const f=calls.get(m.id);calls.delete(m.id);f(m);}
      if(m.sessionId===sessionId&&m.method){
        if(m.method==='Runtime.exceptionThrown')errors.push(m.params.exceptionDetails.exception?.description??m.params.exceptionDetails.text);
        events.emit(m.method,m.params);
      }
    }
  });
  function call(method,params={},targetSessionId=sessionId){
    if(stopped)return Promise.reject(stopped);
    return new Promise((ok,fail)=>{
      const n=++id,t=setTimeout(()=>{calls.delete(n);fail(Error(`${method}: ${err}`));},8000);
      calls.set(n,m=>{clearTimeout(t);m.error?fail(m.error instanceof Error?m.error:Error(JSON.stringify(m.error))):ok(m.result);});
      chrome.stdio[3].write(JSON.stringify({id:n,method,params,sessionId:targetSessionId})+'\0',e=>{if(e){clearTimeout(t);calls.delete(n);fail(e);}});
    });
  }
  async function ev(fn,...args){
    const {result,exceptionDetails}=await call('Runtime.evaluate',{expression:`(${fn})(...${JSON.stringify(args)})`,awaitPromise:true,returnByValue:true,userGesture:true});
    if(exceptionDetails)throw Error(exceptionDetails.exception?.description??exceptionDetails.text);
    return result.value;
  }
  async function open(path,query=''){
    const nav=await call('Page.navigate',{url:(/^(?:file|https?):/.test(path)?path:pathToFileURL(resolve(path)).href)+query});
    if(nav.errorText)throw Error(nav.errorText);
    await ev(async()=>{if(document.readyState!=='complete')await new Promise(r=>addEventListener('load',r,{once:true}));await new Promise(r=>requestAnimationFrame(r));});
  }
  const size=(width,height)=>call('Emulation.setDeviceMetricsOverride',{width,height,mobile:false,deviceScaleFactor:1});
  const codes={ArrowUp:38,ArrowDown:40,Escape:27,Enter:13,Tab:9,p:80};
  const key=(key,modifiers=0)=>press(call,key,key==='p'?'KeyP':key,codes[key],modifiers);
  try {
    const {targetInfos}=await call('Target.getTargets');({sessionId}=await call('Target.attachToTarget',{targetId:targetInfos.find(x=>x.type==='page').targetId,flatten:true}));
    await call('Page.enable');await call('Runtime.enable');
    return await fn({ev,open,size,key,errors,call,events});
  } finally {
    try { await call('Browser.close'); } catch { chrome.kill(); }
    await exited;
    process.off('SIGTERM',stop);
    process.off('message',onMessage);
    rmSync(profile,{recursive:true,force:true,maxRetries:3});
  }
}
