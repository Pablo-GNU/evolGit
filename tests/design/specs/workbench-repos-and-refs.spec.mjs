import assert from 'node:assert/strict';
import {inChrome} from '../lib/browser.mjs';
import {boardURL,press,shownCount} from '../lib/helpers.mjs';
await inChrome(async ({open,size,ev,key,errors,call})=> {
  const tabs=()=>ev(()=>[...document.querySelectorAll('#repo-tabs [role=tab]')].map(e=>[e.getAttribute('aria-selected'),e.textContent.replace(/\s+/g,' ').trim()]));
  const rail=()=>ev(()=>({repo:document.querySelector('#rail-repo')?.textContent.trim(),path:document.querySelector('#rail-path')?.textContent.trim(),worktrees:[...document.querySelectorAll('#worktrees button, #worktrees li, #worktrees a')].map(e=>e.textContent.replace(/\s+/g,' ').trim()),target:document.querySelector('#stage-target')?.textContent.trim(),file:document.querySelector('#diff-file')?.textContent.trim(),summary:document.querySelector('#index-summary')?.textContent.trim(),env:document.querySelector('#repo-env')?.textContent.trim()}));
  const alt=(name,code)=>press(call,name,name,code,1);

  // 1 — workbench with two open repositories
  await size(1440,900);await open(boardURL('01-workbench.html'),'?theme=evolgit');
  const first=await rail();
  await alt('PageDown',34);
  const apiBaseline=await rail();
  await alt('PageUp',33);
  const initialTabs=(await tabs()).map(t=>t[0]);
  assert.deepEqual(initialTabs.slice(0,2),['true','false']);
  assert.equal(initialTabs.filter(value=>value==='true').length,1);
  await ev(()=>document.querySelector('#files button, #files [role=button]').click());
  await ev(()=>document.querySelector('[data-action=stage-file]').click());
  const stagedWeb=(await rail()).summary;
  assert.match(stagedWeb,/[1-9]\d* staged hunk/);
  await alt('PageDown',34);
  assert.deepEqual((await tabs()).map(t=>t[0]),initialTabs.map((_,i)=>String(i===1)),'Alt+PageDown switches to the second repository');
  const api=await rail();
  assert.notEqual(api.repo,first.repo);assert.notEqual(api.worktrees.join('|'),first.worktrees.join('|'));
  assert.equal(api.summary,apiBaseline.summary,'second repository keeps its own index');
  await alt('PageUp',33);
  assert.equal((await rail()).summary,stagedWeb,'first repository keeps its staged hunks after switching away and back');
  console.log('PASS 1: repositories',JSON.stringify({first:first.repo,second:api.repo,env:[first.env,api.env]}));

  // 2 — global reference tree: inspect without checkout or staging-target change
  const targetBefore=(await rail()).target;
  const search=await ev(()=>{const q=document.querySelector('#ref-query');q.value='release';q.dispatchEvent(new Event('input',{bubbles:true}));return [document.querySelector('#ref-count').textContent.trim(),[...document.querySelectorAll('#ref-tree button[data-action=inspect-ref]')].filter(e=>e.getClientRects().length).map(e=>e.textContent.replace(/\s+/g,' ').trim().slice(0,60))];});
  console.log('filter',JSON.stringify(search));
  assert.ok(search[1].some(t=>/release\/1\.8|1\.8/.test(t)));
  await ev(()=>[...document.querySelectorAll('#ref-tree button[data-action=inspect-ref]')].find(e=>e.getClientRects().length&&/1\.8/.test(e.textContent)).click());
  const inspected=await ev(()=>({label:document.querySelector('#inspection-label')?.textContent.trim(),filter:document.querySelector('#history-filter').value,target:document.querySelector('#stage-target').textContent.trim(),branch:document.querySelector('#status-branch').textContent.trim()}));
  console.log('inspected',JSON.stringify(inspected));
  assert.equal(inspected.target,targetBefore,'inspecting a ref does not change the staging target');
  assert.ok(/inspect/i.test(inspected.label||''),'the UI says it is inspecting');
  await ev(()=>document.querySelector('#clear-refs').click());
  console.log('PASS 2: reference tree search and non-destructive inspection');

  // 3 — worktrees and branches
  const wt=(await rail()).worktrees;
  assert.ok(wt.some(t=>/Primary/.test(t))&&wt.some(t=>/Linked/.test(t))&&wt.some(t=>/Merge paused/.test(t))&&wt.some(t=>/No worktree/.test(t)));
  console.log('PASS 3: worktree kinds present');

  // palette: repo/branch commands, never preselect index changes
  await ev(()=>document.querySelector('#open-palette').click());
  const cmds=await ev(()=>({active:document.querySelector('#command-query').getAttribute('aria-activedescendant'),items:[...document.querySelectorAll('#command-list li')].map(e=>e.textContent.replace(/\s+/g,' ').trim())}));
  console.log('palette',JSON.stringify(cmds.items.slice(0,14)));
  assert.ok(cmds.items.some(t=>/repo|repositor/i.test(t)),'palette lists repository commands');
  assert.ok(cmds.items.some(t=>/ref|branch|worktree/i.test(t)),'palette lists branch or worktree commands');
  if(cmds.active){const text=await ev(id=>document.getElementById(id).textContent,cmds.active);assert.ok(!/stage|unstage/i.test(text),'preselected command is not an index change');}
  await key('Escape');
  console.log('PASS: repository, branch and worktree palette commands are safe by default');
  assert.match(await ev(()=>document.querySelector('#full-inbox').getAttribute('href')),/^04-notifications\.html/);
  console.log('PASS: the global notifications panel links to the full inbox');
  assert.deepEqual(errors,[]);
});

await inChrome(async ({size,open,ev,key,errors})=> {
 const path=boardURL('01-workbench.html');
 await size(1440,900);await open(path,'?theme=evolgit');
 assert.ok(await ev(()=>document.querySelector('.patch-row[data-kind="+"]').getBoundingClientRect().bottom<innerHeight),'first change is on screen');
 await ev(()=>document.querySelector('#file-0').focus());await key('p',2);
 assert.equal(await ev(()=>document.querySelector('#palette').open&&document.activeElement.id==='command-query'),true);
 assert.equal(await ev(()=>document.querySelector('#command-query').getAttribute('aria-activedescendant')),'command-0','default is a non-mutating command');
 const base=await ev(()=>document.querySelector('#index-summary').textContent);
 const query=t=>ev(t=>{const input=document.querySelector('#command-query');input.value=t;input.dispatchEvent(new Event('input',{bubbles:true}));},t);
 await query('stage file');await key('Enter');
 assert.deepEqual(await ev(()=>[document.querySelector('#palette').open,document.querySelector('#index-summary').textContent]),[true,base],'no implicit write');
 await key('Escape');assert.equal(await ev(async()=>{await new Promise(r=>requestAnimationFrame(r));return !document.querySelector('#palette').open&&document.activeElement.id==='file-0';}),true);
 await key('p',2);await query('split');await key('Enter');
 assert.equal(await ev(()=>!document.querySelector('#palette').open&&document.querySelector('#split-view').getAttribute('aria-pressed')==='true'&&!!document.querySelector('.patch-row.split-row > [data-kind="-"] + [data-kind="+"]')),true);
 await key('p',2);await query('stage hunk');await key('ArrowDown');await key('Enter');
 assert.equal(shownCount(await ev(()=>document.querySelector('#index-summary').textContent),'staged hunk'),shownCount(base,'staged hunk')+1);
 await ev(()=>document.querySelector('#stage-file').click());assert.equal(await ev(()=>document.querySelector('#stage-file').textContent),'Unstage file');
 await size(740,680);assert.equal(await ev(()=>document.documentElement.scrollWidth<=740),true);
 assert.deepEqual(errors,[]);
 console.log('PASS: Workbench diff and narrow layout; palette preselects only navigation/view, staging needs explicit selection, keyboard focus returns.');
});
