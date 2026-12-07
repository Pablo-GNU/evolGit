import {spawn} from 'node:child_process';
import {readdirSync,readFileSync} from 'node:fs';
import {fileURLToPath} from 'node:url';
import {findChrome} from './lib/browser.mjs';
import {repoRoot} from './lib/helpers.mjs';

const specs=new URL('./specs/',import.meta.url);
const seconds=start=>`${((performance.now()-start)/1000).toFixed(2)}s`;

function runSpec(file,timeout){
  return new Promise(resolve=>{
    const child=spawn(process.execPath,[fileURLToPath(new URL(file,specs))],{
      cwd:repoRoot,stdio:['ignore','pipe','pipe','ipc'],windowsHide:true,
    });
    let output='',timedOut=false,forceKill,spawnError;
    for(const stream of [child.stdout,child.stderr]){
      stream.setEncoding('utf8');
      stream.on('data',data=>{output+=data;});
    }
    child.once('error',error=>{spawnError=error.message;});
    const timer=setTimeout(()=>{
      timedOut=true;
      if(child.connected)child.send('design-test-timeout',()=>{});
      forceKill=setTimeout(()=>child.kill('SIGKILL'),5000);
    },timeout);
    child.once('close',(code,signal)=>{
      clearTimeout(timer);clearTimeout(forceKill);
      const failure=timedOut?`timeout after ${timeout} ms`:spawnError??(signal?`signal ${signal}`:code!==0?`exit ${code}`:null);
      resolve({output,failure});
    });
  });
}

async function main(args){
  let list=false,bail=false;
  const only=[];
  for(let i=0;i<args.length;i++){
    const arg=args[i];
    if(arg==='--list')list=true;
    else if(arg==='--bail')bail=true;
    else if(arg==='--only'&&args[i+1]&&!args[i+1].startsWith('-'))only.push(args[++i]);
    else throw Error('Usage: node tests/design/run.mjs [--list] [--only <substring>]... [--bail]');
  }
  const files=readdirSync(specs).filter(file=>file.endsWith('.spec.mjs')&&(!only.length||only.some(s=>file.includes(s)))).sort();
  if(!files.length)throw Error('No design specs match the requested selection. Run with --list to see all specs.');
  if(list){for(const file of files)console.log(file);return;}

  const timeout=Number(process.env.DESIGN_TEST_TIMEOUT_MS??120_000);
  if(!Number.isInteger(timeout)||timeout<1||timeout>2_147_483_647){
    throw Error('DESIGN_TEST_TIMEOUT_MS must be a positive integer in milliseconds (max 2147483647).');
  }
  try {console.log(`Chrome: ${findChrome()}`);} catch(error){console.log(`Chrome: ${error.message}`);}
  const header=readFileSync(new URL('./vendor/axe-core/axe.min.js',import.meta.url),'utf8').slice(0,100);
  console.log(`axe-core: ${header.match(/^\/\*! axe v([\d.]+)/)?.[1]??'unknown (invalid header)'}`);
  const start=performance.now();
  let passed=0,failed=0;
  for(const file of files){
    const started=performance.now();
    const {output,failure}=await runSpec(file,timeout);
    if(failure){
      failed++;
      console.log(`FAIL ${file} (${seconds(started)}) — ${failure}`);
      if(output.trim())console.log(output.trimEnd());
      if(bail)break;
    }else{
      passed++;
      console.log(`PASS ${file} (${seconds(started)})`);
    }
  }
  console.log(`Summary: ${passed} passed, ${failed} failed, ${files.length-passed-failed} skipped (${seconds(start)})`);
  if(failed)process.exitCode=1;
}

try {await main(process.argv.slice(2));} catch(error){console.error(error.message);process.exitCode=1;}
