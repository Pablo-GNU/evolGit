import assert from 'node:assert/strict';
import {inChrome} from '../lib/browser.mjs';
import {boardURL,wait,press,withHidden,exclusiveCommits} from '../lib/helpers.mjs';
const file=boardURL('01-workbench.html');
await inChrome(async ({open,size,ev,errors,call})=> {
  const sel=ref=>`[...document.querySelectorAll('#ref-tree button[data-action=inspect-ref]')].find(x=>x.getAttribute('data-ref')===${JSON.stringify(ref)})`;
  const reveal=async ref=>{await ev(`()=>${sel(ref)}.scrollIntoView({block:'center'})`);await wait(ev,350);};
  const ctx=async ref=>{await reveal(ref);await ev(`()=>{const b=${sel(ref)};const r=b.getBoundingClientRect();b.dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,button:2,buttons:2,clientX:r.left+30,clientY:r.top+10}));}`);await wait(ev,250);};
  const ctxGroup=async label=>{await ev(label=>{const s=[...document.querySelectorAll('#ref-tree summary')].find(x=>x.textContent.replace(/\s+/g,' ').trim().startsWith(label));s.scrollIntoView({block:'center'});},label);await wait(ev,350);await ev(label=>{const s=[...document.querySelectorAll('#ref-tree summary')].find(x=>x.textContent.replace(/\s+/g,' ').trim().startsWith(label));const r=s.getBoundingClientRect();s.dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,button:2,buttons:2,clientX:r.left+30,clientY:r.top+8}));},label);await wait(ev,250);};
  const menu=()=>ev(()=>{const m=document.querySelector('#ref-menu');const r=m.getBoundingClientRect();return {shown:!m.hidden&&r.width>0,label:m.getAttribute('aria-label'),items:[...m.querySelectorAll('[role=menuitem]')].map(i=>({text:i.innerText.replace(/\s+/g,' ').trim(),disabled:i.getAttribute('aria-disabled')==='true'})),inside:r.left>=0&&r.top>=0&&r.right<=innerWidth&&r.bottom<=innerHeight,focus:(document.activeElement.textContent||'').replace(/\s+/g,' ').trim().slice(0,40),focusIsItem:document.activeElement.getAttribute('role')==='menuitem'};});
  const item=async re=>{const m=await menu();return m.items.find(i=>re.test(i.text));};
  const clickItem=re=>ev(re=>{[...document.querySelectorAll('#ref-menu [role=menuitem]')].find(i=>new RegExp(re).test(i.textContent)).click();},re.source);
  const info=()=>ev(()=>({count:document.querySelector('#ref-count').textContent.replace(/\s+/g,' ').trim(),status:(document.querySelector('#visibility-status')?.innerText||'').replace(/\s+/g,' ').trim(),history:document.querySelector('#history-count').textContent.replace(/\s+/g,' ').trim(),revisions:[...document.querySelectorAll('#revisions li')].map(l=>l.textContent.replace(/\s+/g,' ').trim().slice(0,70)),target:document.querySelector('#stage-target').textContent.trim(),filterFirst:document.querySelector('#history-filter option').textContent}));
  const rowHidden=ref=>ev(`()=>{const b=${sel(ref)};const v=b.querySelector('.ref-visibility');return b.classList.contains('ref-hidden')&&!!v&&!v.hidden&&/Hidden/.test(v.textContent);}`);
  const undo=()=>ev(()=>document.querySelector('#undo-visibility').click());

  await size(1440,900);await open(file,'?theme=evolgit');
  const base=await info();
  assert.match(base.count,/^\d+ refs$/);const N=base.count;assert.equal(base.filterFirst,'All visible refs');
  console.log('base',JSON.stringify({count:base.count,history:base.history,revs:base.revisions.length}));

  // A — right-click
  await ctx('Local branches/release/1.8');
  let m=await menu();
  assert.ok(m.shown&&m.inside&&/release\/1\.8/.test(m.label));assert.ok(m.focusIsItem,'focus moves into the menu');
  assert.deepEqual(m.items.map(i=>i.text),['Hide branch','Hide all except this','Create pull request… No commits ahead of main','Show all No hidden refs','Copy name','Open on GitHub','Show on server']);
  assert.equal((await item(/Show all/)).disabled,true,'Show all is disabled when nothing is hidden');
  assert.match(await ev(()=>document.querySelector('#ref-menu').innerText),/No hidden refs/,'the reason is visible text');
  await press(call,'Escape','Escape',27);await wait(ev,120);
  assert.equal((await menu()).shown,false);
  assert.match(await ev(()=>(document.activeElement.getAttribute('data-ref')||document.activeElement.getAttribute('aria-label')||'')),/release\/1\.8/,'focus returns to the row');
  console.log('PASS A: right-click opens the menu, focus enters it, Escape closes and returns focus to the row');

  // B — keyboard (Shift+F10, ContextMenu key) and C — visible icon
  await reveal('Local branches/release/1.8');
  await ev(`()=>${sel('Local branches/release/1.8')}.focus()`);
  await press(call,'F10','F10',121,8);await wait(ev,250);
  assert.equal((await menu()).shown,true,'Shift+F10 opens the menu');
  await press(call,'Escape','Escape',27);await wait(ev,120);
  await press(call,'ContextMenu','ContextMenu',93);await wait(ev,250);
  assert.equal((await menu()).shown,true,'the Menu key opens the menu');
  await press(call,'ArrowDown','ArrowDown',40);await wait(ev,60);
  assert.match((await menu()).focus,/Hide all except this/,'arrow keys move through the items');
  await press(call,'Escape','Escape',27);await wait(ev,120);
  await ev(()=>document.querySelector('#ref-tree [aria-label="Visibility options for 1.8"], #ref-tree [aria-label="Visibility options for release/1.8"]').click());await wait(ev,250);
  assert.equal((await menu()).shown,true,'the visible icon button opens the same menu');
  await press(call,'Escape','Escape',27);await wait(ev,120);
  console.log('PASS B/C: Shift+F10, Menu key, arrow keys and the visible icon button');

  // D — hide a branch that owns commits, then undo; a branch whose commits main reaches only loses its label
  const OWN='Local branches/feature/offline-sync';
  const exclusive=await exclusiveCommits(ev,OWN);
  assert.ok(exclusive.length>0,'the offline branch owns at least one commit');
  await ctx(OWN);await clickItem(/^Hide branch/);await wait(ev,200);
  let s=await info();
  assert.equal(s.count,withHidden(N,1));assert.equal(await rowHidden(OWN),true,'hidden state is text, not only colour');
  assert.match(s.status,/Hid|hidden/i);
  assert.equal(await ev(()=>{const u=document.querySelector('#undo-visibility');return !u.hidden&&u.getClientRects().length>0;}),true,'Undo is offered after the action');
  assert.equal(s.target,base.target,'staging target unchanged');
  assert.equal(s.revisions.length,base.revisions.length-exclusive.length,'its exclusive commits leave the history');
  assert.ok(await ev(ids=>[...document.querySelectorAll('#revisions li .revision-meta code')].every(code=>!ids.includes(code.textContent)),exclusive),'exclusive commits are absent');
  assert.ok(!s.revisions.some(r=>/offline-sync/.test(r)),'its label is gone from the graph');
  assert.notEqual(s.history,base.history,'the commit count drops');
  await undo();await wait(ev,200);
  s=await info();assert.equal(s.count,N);assert.deepEqual(s.revisions,base.revisions,'Undo restores the history exactly');
  // a branch whose tip main already reaches only loses its label, no commit disappears
  await ctx('Local branches/release/1.8');await clickItem(/^Hide branch/);await wait(ev,200);
  s=await info();assert.equal(s.revisions.length,base.revisions.length,'no commit is exclusive to release/1.8');assert.ok(!s.revisions.some(r=>/release\/1\.8/.test(r)));
  await undo();await wait(ev,200);
  console.log('PASS D: hiding removes a branch\'s own commits and lane, a merged branch only its label; Undo restores exactly');

  // E — checked-out refs cannot be hidden
  for(const ref of ['Local branches/feature/course-progress','Local branches/main','Local branches/hotfix/session-timeout']){
    await ctx(ref);m=await menu();const it=m.items.find(i=>/^Hide branch/.test(i.text));
    assert.equal(it.disabled,true,`${ref} is checked out`);
    assert.match(await ev(()=>document.querySelector('#ref-menu').innerText),/Checked out in/);
    await press(call,'Escape','Escape',27);await wait(ev,120);
  }
  console.log('PASS E: checked-out branches show a disabled Hide with the visible reason');

  // F — hide all except this
  await ctx('Local branches/release/1.8');await clickItem(/Hide all except this/);await wait(ev,200);
  s=await info();console.log('solo status:',s.status.slice(0,140));
  assert.match(s.status,/kept because they are checked out/);assert.match(s.count,/\d+ hidden/);
  for(const ref of ['Local branches/main','Local branches/feature/course-progress','Local branches/hotfix/session-timeout'])assert.equal(await rowHidden(ref),false,`${ref} stays visible`);
  assert.equal(await rowHidden('origin/main'),true);assert.equal(await rowHidden('Tags/v1.7.0'),true);assert.equal(await rowHidden(OWN),true,'the branch with its own commits is hidden too');
  assert.equal(await rowHidden('Local branches/release/1.8'),false);
  // hidden refs: searchable and inspectable, nothing checked out, staging untouched
  await ev(()=>{const q=document.querySelector('#ref-query');q.value='origin';q.dispatchEvent(new Event('input',{bubbles:true}));});await wait(ev,200);
  assert.ok(await ev(`()=>{const b=${sel('origin/main')};return !!b&&b.getClientRects().length>0;}`),'hidden refs stay searchable');
  await ev(`()=>${sel('origin/main')}.click()`);await wait(ev,200);
  const insp=await ev(()=>({label:document.querySelector('#inspection-label')?.textContent.trim(),target:document.querySelector('#stage-target').textContent.trim()}));
  assert.match(insp.label,/Inspecting origin\/main/);assert.equal(insp.target,base.target);
  await ev(()=>document.querySelector('#clear-refs').click());await wait(ev,150);
  // leave the inspected ref: back to the whole visible history
  await ev(()=>{const f=document.querySelector('#history-filter');f.value='';f.dispatchEvent(new Event('change',{bubbles:true}));});await wait(ev,150);
  // Show all via menu on a hidden ref
  await ctx('origin/main');
  m=await menu();assert.ok(m.items.some(i=>/^Show branch|^Show remote branch/.test(i.text)),'a hidden ref offers Show');
  assert.equal((await item(/Show all/)).disabled,false);
  await clickItem(/Show all/);await wait(ev,200);
  s=await info();assert.equal(s.count,N);assert.deepEqual(s.revisions,base.revisions);
  console.log('PASS F: solo keeps checked-out refs, hidden refs stay searchable and inspectable, Show all restores');

  // G — group menu
  const originSize=await ev(()=>[...document.querySelectorAll('#ref-tree summary')]
    .find(x=>x.textContent.trim().startsWith('origin')).parentElement.querySelectorAll('button[data-action=inspect-ref]').length);
  assert.ok(originSize>0,'the origin group contains refs');
  await ctxGroup('origin');
  m=await menu();console.log('group menu',JSON.stringify(m.items.map(i=>i.text)));
  assert.ok(m.items.some(i=>/Hide group/.test(i.text)));
  await clickItem(/Hide group/);await wait(ev,200);
  s=await info();assert.equal(s.count,withHidden(N,originSize));
  await ctxGroup('origin');assert.ok((await menu()).items.some(i=>/Show group/.test(i.text)));
  await clickItem(/Show group/);await wait(ev,200);assert.equal((await info()).count,N);
  console.log('PASS G: group Hide/Show affects every ref below it');

  // H — per repository
  await ctx(OWN);await clickItem(/^Hide branch/);await wait(ev,200);
  assert.match((await info()).count,/1 hidden/);
  await press(call,'PageDown','PageDown',34,1);await wait(ev,250);
  const apiInfo=await info();assert.doesNotMatch(apiInfo.count,/hidden/,'the other repository has its own visibility');
  await press(call,'PageUp','PageUp',33,1);await wait(ev,250);
  assert.match((await info()).count,/1 hidden/,'the first repository keeps its hidden set');
  console.log('PASS H: hidden sets are per repository');

  // I — palette
  await ev(()=>document.querySelector('#open-palette').click());await wait(ev,200);
  const cmds=await ev(()=>({active:document.querySelector('#command-query').getAttribute('aria-activedescendant'),items:[...document.querySelectorAll('#command-list li')].map(e=>e.textContent.replace(/\s+/g,' ').trim())}));
  console.log('palette',JSON.stringify(cmds.items.filter(t=>/Branches:/.test(t))));
  assert.ok(cmds.items.some(t=>/Branches: Show all refs/.test(t))&&cmds.items.some(t=>/Branches: (Hide|Show) /.test(t))&&cmds.items.some(t=>/Branches: Hide all except/.test(t)));
  if(cmds.active)assert.ok(!/stage|unstage/i.test(await ev(id=>document.getElementById(id).textContent,cmds.active)));
  await ev(()=>{const q=document.querySelector('#command-query');q.value='show all refs';q.dispatchEvent(new Event('input',{bubbles:true}));});await wait(ev,150);
  await press(call,'Enter','Enter',13);await wait(ev,250);
  assert.equal((await info()).count,N,'the palette command shows everything');
  console.log('PASS I: palette commands, no index-changing command preselected');

  // J — layout at the proposed minimum size
  for(const [w,h] of [[1024,640],[1280,720]]){
    await size(w,h);await open(file);
    await ctx('Tags/v1.7.0');
    const geo=await menu();assert.ok(geo.shown&&geo.inside,`the menu stays inside ${w}×${h}`);
    assert.equal(await ev(()=>document.documentElement.scrollWidth<=innerWidth),true,`no overflow at ${w}×${h}`);
    await press(call,'Escape','Escape',27);
  }
  assert.deepEqual(errors,[]);
  console.log('PASS J: menu flips inside 1024 × 640 and 1280 × 720; no overflow; no runtime exceptions');
});
