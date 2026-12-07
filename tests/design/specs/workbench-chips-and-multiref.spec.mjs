import assert from 'node:assert/strict';
import {inChrome} from '../lib/browser.mjs';
import {boardURL,wait,press,withHidden,exclusiveCommits} from '../lib/helpers.mjs';
const file=boardURL('01-workbench.html');
await inChrome(async ({open,size,ev,errors,call})=> {

  await size(1440,900);await open(file,'?theme=evolgit');

  // ---------- Part B: visibility menu on the ref chips ----------
  const info=()=>ev(()=>({count:document.querySelector('#ref-count').textContent.replace(/\s+/g,' ').trim(),history:document.querySelector('#history-count').textContent.replace(/\s+/g,' ').trim(),revisions:[...document.querySelectorAll('#revisions li')].map(l=>l.textContent.replace(/\s+/g,' ').trim().slice(0,60)),chips:[...document.querySelectorAll('#revisions .ref')].map(c=>c.textContent.trim()),status:(document.querySelector('#visibility-status')?.innerText||'').replace(/\s+/g,' ').trim(),target:document.querySelector('#stage-target').textContent.trim()}));
  const menu=()=>ev(()=>{const m=document.querySelector('#ref-menu');const r=m.getBoundingClientRect();return {shown:!m.hidden&&r.width>0,label:m.getAttribute('aria-label'),text:m.innerText.replace(/\s+/g,' ').trim(),items:[...m.querySelectorAll('[role=menuitem]')].map(i=>({text:i.textContent.replace(/\s+/g,' ').trim(),disabled:i.getAttribute('aria-disabled')==='true'})),inside:r.left>=0&&r.top>=0&&r.right<=innerWidth&&r.bottom<=innerHeight,focusIsItem:document.activeElement.getAttribute('role')==='menuitem'};});
  const chipCtx=async text=>{await ev(text=>{const c=[...document.querySelectorAll('#revisions .ref')].find(x=>x.textContent.trim()===text);const r=c.getBoundingClientRect();c.dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,button:2,buttons:2,clientX:r.left+6,clientY:r.top+6}));},text);await wait(ev,200);};
  const clickItem=re=>ev(re=>{[...document.querySelectorAll('#ref-menu [role=menuitem]')].find(i=>new RegExp(re).test(i.textContent)).click();},re.source);
  const exclusive=await exclusiveCommits(ev,'Local branches/feature/offline-sync');
  assert.ok(exclusive.length>0,'the offline branch owns at least one commit');
  const base=await info();
  assert.match(base.count,/^\d+ refs$/);const N=base.count;
  assert.ok(base.chips.includes('feature/offline-sync')&&base.chips.includes('release/1.8')&&base.chips.includes('Tag v1.7.0'));

  // checked-out chip: protected, same reason as in the tree
  await chipCtx('main');let m=await menu();
  assert.ok(m.shown&&m.inside&&m.focusIsItem);assert.match(m.label,/main/);
  assert.equal(m.items.find(i=>/^Hide branch/.test(i.text)).disabled,true);assert.match(m.text,/Checked out in/);
  await press(call,'Escape','Escape',27);await wait(ev,150);

  // chip with own commits: hide, commits and lane leave, Undo restores
  await chipCtx('feature/offline-sync');m=await menu();assert.match(m.label,/offline-sync/);
  await clickItem(/^Hide branch/);await wait(ev,250);
  let s=await info();
  assert.equal(s.count,withHidden(N,1));assert.equal(s.revisions.length,base.revisions.length-exclusive.length);assert.ok(!s.chips.includes('feature/offline-sync'));assert.match(s.status,/Hid/);assert.equal(s.target,base.target);
  assert.equal(await ev(()=>{const u=document.querySelector('#undo-visibility');return !u.hidden&&u.getClientRects().length>0;}),true);
  assert.equal(await ev(()=>/Hidden/.test([...document.querySelectorAll('#ref-tree button[data-ref]')].find(b=>b.getAttribute('data-ref')==='Local branches/feature/offline-sync').textContent)),true,'the tree marks it hidden');
  await ev(()=>document.querySelector('#undo-visibility').click());await wait(ev,200);
  s=await info();assert.deepEqual(s.revisions,base.revisions);assert.equal(s.count,N);

  // tag chip: wording for tags; hide only its label
  await chipCtx('Tag v1.7.0');m=await menu();assert.match(m.items[0].text,/Hide tag/);
  await clickItem(/^Hide tag/);await wait(ev,250);s=await info();assert.ok(!s.chips.includes('Tag v1.7.0'));
  await ev(()=>document.querySelector('#undo-visibility').click());await wait(ev,200);
  assert.deepEqual((await info()).chips,base.chips);
  console.log('PASS B1: right-click on a chip opens the same menu, protects checked-out refs, hides commits and lane, tags use tag wording, Undo restores');

  // keyboard: commit rows are the tab stops, chips are not
  const nonTab=await ev(()=>[...document.querySelectorAll('#revisions .ref')].every(c=>!c.hasAttribute('tabindex')&&!c.closest('a')&&c.tagName==='SPAN'&&c.querySelectorAll('button,a,input').length===0));
  assert.equal(nonTab,true,'chips are not tab stops and nothing interactive is nested in the row button');
  await ev(()=>{const li=[...document.querySelectorAll('#revisions li')].find(l=>/feature\/offline-sync/.test(l.textContent));li.querySelector('button.revision').focus();});
  await press(call,'F10','F10',121,8);await wait(ev,250);
  m=await menu();assert.ok(m.shown&&m.focusIsItem);assert.equal(await ev(()=>document.querySelector('#app-menu').getAttribute('aria-label')),'Commit');assert.ok(m.items.some(({text})=>text==='Hide branch'),'the commit menu retains the ref visibility action');
  await press(call,'Escape','Escape',27);await wait(ev,150);
  assert.equal(await ev(()=>document.activeElement.classList.contains('revision')&&/offline-sync/.test(document.activeElement.textContent)),true,'focus returns to the commit row');
  await press(call,'ContextMenu','ContextMenu',93);await wait(ev,250);
  assert.equal((await menu()).shown,true,'the Menu key opens it too');
  await press(call,'Escape','Escape',27);await wait(ev,150);
  // a commit row without refs does not open a menu
  await ev(()=>{const li=[...document.querySelectorAll('#revisions li')].find(l=>/Add a computed progress state/.test(l.textContent));li.querySelector('button.revision').focus();});
  await press(call,'F10','F10',121,8);await wait(ev,200);
  m=await menu();assert.ok(m.shown&&m.focusIsItem,'a commit without refs opens the commit menu');assert.deepEqual(m.items.map(({text})=>text),['Copy commit SHA','Copy subject','Open on GitHub']);
  console.log('PASS B2: keyboard opens the menu from the commit row, focus returns, rows without refs stay quiet');

  // chip hidden through the tree stays consistent, and the other repository is unaffected
  await ev(()=>{const b=[...document.querySelectorAll('#ref-tree button[data-ref]')].find(x=>x.getAttribute('data-ref')==='Local branches/release/1.8');b.scrollIntoView({block:'center'});});await wait(ev,350);
  await ev(()=>{const b=[...document.querySelectorAll('#ref-tree button[data-ref]')].find(x=>x.getAttribute('data-ref')==='Local branches/release/1.8');const r=b.getBoundingClientRect();b.dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,button:2,buttons:2,clientX:r.left+30,clientY:r.top+10}));});await wait(ev,250);
  await clickItem(/^Hide branch/);await wait(ev,250);
  assert.ok(!(await info()).chips.includes('release/1.8'),'hiding from the tree removes the chip as well');
  await press(call,'PageDown','PageDown',34,1);await wait(ev,300);
  const api=await info();assert.doesNotMatch(api.count,/hidden/);
  await press(call,'PageUp','PageUp',33,1);await wait(ev,300);
  assert.match((await info()).count,/1 hidden/);
  console.log('PASS B3: tree and chips share one hidden set per repository');

  // layout
  for(const [w,h] of [[1024,640],[1280,720]]){
    await size(w,h);await open(file);await chipCtx('Tag v1.7.0');
    const geo=await menu();
    assert.ok(geo.shown&&geo.inside,`menu inside ${w}×${h}`);
    assert.equal(await ev(()=>document.documentElement.scrollWidth<=innerWidth),true,`no overflow at ${w}×${h}`);
  }
  assert.deepEqual(errors,[]);
  console.log('PASS: layout and no runtime exceptions');
});

// One commit (83fd24b) carries two refs: branch release/1.8 and tag v1.8.0-rc1.
await inChrome(async ({open,size,ev,errors,call})=> {
 await size(1440,900);await open(boardURL('01-workbench.html'),'?theme=evolgit');
 const state=()=>ev(()=>({count:document.querySelector('#ref-count').textContent.replace(/\s+/g,' ').trim(),chips:[...document.querySelectorAll('#revisions li')].filter(l=>/Expose lesson totals/.test(l.textContent)).flatMap(l=>[...l.querySelectorAll('.ref')].map(c=>c.textContent.trim()))}));
 const menu=()=>ev(()=>{const m=document.querySelector('#ref-menu');const r=m.getBoundingClientRect();return {shown:!m.hidden&&r.width>0,label:m.getAttribute('aria-label'),items:[...m.querySelectorAll('[role=menuitem]')].map(i=>i.textContent.replace(/\s+/g,' ').trim()+(i.getAttribute('aria-disabled')==='true'?' [disabled]':'')),inside:r.left>=0&&r.top>=0&&r.right<=innerWidth&&r.bottom<=innerHeight,focusIsItem:document.activeElement.getAttribute('role')==='menuitem'};});
 const focusRow=()=>ev(()=>[...document.querySelectorAll('#revisions li')].find(l=>/Expose lesson totals/.test(l.textContent)).querySelector('button.revision').focus());
 const pick=re=>ev(re=>[...document.querySelectorAll('#ref-menu [role=menuitem]')].find(i=>new RegExp(re).test(i.textContent.trim())).click(),re);
 const base=await state();
 assert.ok(base.chips.includes('release/1.8')&&base.chips.includes('Tag v1.8.0-rc1')&&
   base.chips.indexOf('release/1.8')<base.chips.indexOf('Tag v1.8.0-rc1'),'one commit carries both refs, branch first');
 await focusRow();await press(call,'F10','F10',121,8);await wait(ev,250);
 const m=await menu();
 assert.ok(m.shown&&m.inside&&m.focusIsItem);
 assert.equal(await ev(()=>document.querySelector('#app-menu').getAttribute('aria-label')),'Commit');assert.ok(m.items.includes('release/1.8: Hide branch')&&m.items.includes('v1.8.0-rc1: Hide tag'),'the commit menu offers a separate Hide item for each ref');
 assert.equal(m.items.filter(i=>/^Show all/.test(i)).length,1,'a single Show all');
 assert.equal(m.items.filter(i=>/^Hide all except/.test(i)).length,base.chips.length,'a solo item per ref');
 // tag only
 await pick('^v1\\.8\\.0-rc1: Hide tag');await wait(ev,250);
 let s=await state();assert.deepEqual(s.chips,base.chips.filter(chip=>chip!=='Tag v1.8.0-rc1'),'hiding the tag leaves the branch chip');assert.match(s.count,/1 hidden/);
 await ev(()=>document.querySelector('#undo-visibility').click());await wait(ev,200);assert.deepEqual((await state()).chips,base.chips);
 // branch only, via the Menu key
 await focusRow();await press(call,'ContextMenu','ContextMenu',93);await wait(ev,250);
 await pick('^release/1\\.8: Hide branch');await wait(ev,250);
 s=await state();assert.deepEqual(s.chips,base.chips.filter(chip=>chip!=='release/1.8'),'hiding the branch leaves the tag chip');
 await ev(()=>document.querySelector('#undo-visibility').click());await wait(ev,200);
 // solo on the tag: everything else goes, checked-out refs stay
 await focusRow();await press(call,'F10','F10',121,8);await wait(ev,250);
 await pick('^Hide all except v1\\.8\\.0-rc1');await wait(ev,250);
 s=await state();assert.ok(s.chips.includes('Tag v1.8.0-rc1')&&!s.chips.includes('release/1.8'),'solo on the tag hides the sibling branch');
 assert.match(await ev(()=>document.querySelector('#visibility-status').textContent),/kept because they are checked out/);
 await ev(()=>document.querySelector('#undo-visibility').click());await wait(ev,200);assert.deepEqual((await state()).chips,base.chips);
 // Escape returns focus to the commit row
 await focusRow();await press(call,'F10','F10',121,8);await wait(ev,250);await press(call,'Escape','Escape',27);await wait(ev,150);
 assert.equal(await ev(()=>document.activeElement.classList.contains('revision')&&/Expose lesson totals/.test(document.activeElement.textContent)),true,'focus returns to the commit row');
 assert.deepEqual(errors,[]);
 console.log('PASS: two refs on one commit: one menu, each ref hidden independently, solo keeps checked-out refs, Undo restores, Escape returns focus');
});
