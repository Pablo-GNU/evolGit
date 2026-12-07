import assert from 'node:assert/strict';
import {inChrome} from '../lib/browser.mjs';
import {boardURL,wait,press} from '../lib/helpers.mjs';
const file=boardURL('01-workbench.html');
await inChrome(async ({open,size,ev,errors,call})=> {
  const state=()=>ev(()=>{
    const d=document.querySelector('#notifications-dialog');
    const rows=[...document.querySelectorAll('#notification-feed .notification-row')].filter(e=>e.getClientRects().length);
    const detail=document.querySelector('#notification-detail');
    return {open:d.open,detailShown:!!detail&&detail.getClientRects().length>0,rows:rows.map(r=>r.textContent.replace(/\s+/g,' ').trim()),rowIds:rows.map(r=>r.dataset.notice),unreadRows:rows.filter(r=>/Unread/.test(r.textContent)).length,badge:document.querySelector('#notifications-badge')?.textContent.trim()||'',button:document.querySelector('#notifications-button').textContent.replace(/\s+/g,' ').trim(),focus:(document.activeElement.id||document.activeElement.className||document.activeElement.tagName),focusText:document.activeElement.textContent.replace(/\s+/g,' ').trim().slice(0,70)};
  });

  await size(1440,900);await open(file,'?theme=evolgit');
  // regression: no CI-scoped control in the repository toolbar
  assert.equal(await ev(()=>!document.querySelector('#ci-inbox')&&!!document.querySelector('header #notifications-button, .titlebar #notifications-button'),),true,'the control is global and lives in the title bar');
  assert.match((await state()).button,/^Notifications/);

  // open with the shortcut, list is global across repositories
  await press(call,'n','KeyN',78,1);await wait(ev,80);
  let s=await state();
  assert.equal(s.open,true);assert.equal(s.detailShown,false);
  assert.ok(s.rows.some(r=>/evolcampus-api/.test(r)&&/Passed/.test(r)),'a notification from the non-active repository is listed');
  assert.ok(s.rows.some(r=>/evolcampus-web/.test(r)),'notifications from the active repository are listed');
  assert.ok(s.rows.some(r=>/Failed/.test(r))&&s.rows.some(r=>/Paused/.test(r))&&s.rows.some(r=>/Stale/.test(r)));
  assert.ok(s.rows.every(r=>/WSL · Ubuntu|Windows/.test(r)),'each row names repository environment');
  const initialRows=s.rowIds;
  console.log('PASS list: global, grouped, four kinds, repo + environment on every row');

  // keyboard: arrows, M, Enter, Escape layers
  const before=s.focusText;
  await press(call,'ArrowDown','ArrowDown',40);await wait(ev,80);
  assert.notEqual((await state()).focusText,before,'ArrowDown moves the selection');
  const unreadBefore=(await state()).unreadRows;
  await press(call,'m','KeyM',77);await wait(ev,80);
  assert.notEqual((await state()).unreadRows,unreadBefore,'M toggles read on the focused row');
  await press(call,'m','KeyM',77);await wait(ev,80);
  assert.equal((await state()).unreadRows,unreadBefore,'M toggles back');
  await press(call,'Enter','Enter',13);await wait(ev,80);
  s=await state();assert.equal(s.detailShown,true,'Enter opens the detail');
  await press(call,'Escape','Escape',27);await wait(ev,80);
  s=await state();assert.equal(s.open,true,'first Escape goes back to the list');assert.equal(s.detailShown,false);
  await press(call,'Escape','Escape',27);await wait(ev,80);
  s=await state();assert.equal(s.open,false);assert.equal(s.focus,'notifications-button','focus returns to the global button');
  console.log('PASS keyboard: arrows, M, Enter, Escape back then close, focus return');

  // filters, no-results and clearing
  await ev(()=>document.querySelector('#notifications-button').click());await wait(ev,80);
  await ev(()=>document.querySelector('#notification-unread').click());await wait(ev,80);
  s=await state();assert.ok(s.rows.length>0&&s.rows.every(r=>/Unread/.test(r)),'Unread filter shows only unread');
  await ev(()=>{const sel=document.querySelector('#notification-repo');const o=[...sel.options].find(o=>/api/.test(o.textContent));sel.value=o.value;sel.dispatchEvent(new Event('change',{bubbles:true}));});await wait(ev,80);
  s=await state();
  assert.ok(s.rows.every(r=>/evolcampus-api/.test(r)),'the repository filter excludes other repositories');
  // Read any matching rows so this still exercises no-results if the fixture gains unread API rows.
  for(const id of s.rowIds){
    await ev(id=>[...document.querySelectorAll('#notification-feed .notification-row')].find(row=>row.dataset.notice===id).focus(),id);
    await press(call,'m','KeyM',77);
  }
  const none=await ev(()=>document.querySelector('#notifications-dialog').textContent.replace(/\s+/g,' '));
  assert.match(none,/no .*match|no notifications match|clear filters/i,'no-results state keeps the filters and offers a way back');
  await ev(()=>{const b=[...document.querySelectorAll('#notifications-dialog button')].find(b=>/clear filters|show all|reset/i.test(b.textContent));b.click();});await wait(ev,80);
  s=await state();assert.deepEqual(s.rowIds,initialRows,'clearing filters restores the list');
  console.log('PASS filters: unread, repository, no-results, clear');

  // cross-repository navigation without checkout or staging change
  await ev(()=>document.querySelector('#notifications-dialog').close());
  await press(call,'PageDown','PageDown',34,1);await wait(ev,80);
  const apiBaseline=await ev(()=>({idx:document.querySelector('#index-summary').textContent.trim(),target:document.querySelector('#stage-target').textContent.trim()}));
  await press(call,'PageUp','PageUp',33,1);await wait(ev,80);
  await ev(()=>document.querySelector('[data-action=stage-file]').click());
  const web=await ev(()=>({idx:document.querySelector('#index-summary').textContent.trim(),target:document.querySelector('#stage-target').textContent.trim()}));
  assert.match(web.idx,/[1-9]\d* staged hunk/);
  await ev(()=>document.querySelector('#notifications-button').click());await wait(ev,80);
  await ev(()=>[...document.querySelectorAll('#notification-feed .notification-row')].find(r=>/evolcampus-api/.test(r.textContent)).click());await wait(ev,80);
  assert.equal((await state()).detailShown,true);
  const detail=await ev(()=>document.querySelector('#notification-detail').textContent.replace(/\s+/g,' '));
  for(const need of [/evolcampus-api/,/Windows/,/origin\/feature\/report-export/,/[0-9a-f]{40}/,/Report export tests/,/6ed80c1/,/What happened/,/Why/,/How this was detected/,/Relationship to local work/]) assert.match(detail,need,String(need));
  await ev(()=>[...document.querySelectorAll('#notification-detail button')].find(b=>/go to branch/i.test(b.textContent)).click());await wait(ev,80);
  const api=await ev(()=>({tab:document.querySelector('#repo-tabs [aria-selected=true]').textContent.replace(/\s+/g,' ').trim(),target:document.querySelector('#stage-target').textContent.trim(),inspect:document.querySelector('#inspection-label')?.textContent.trim(),summary:document.querySelector('#index-summary').textContent.trim(),open:document.querySelector('#notifications-dialog').open}));
  assert.match(api.tab,/evolcampus-api/,'Go to branch switches repository');
  assert.equal(api.target,apiBaseline.target,'staging target of the other repository is unchanged');
  assert.match(api.inspect||'',/inspect/i);assert.equal(api.summary,apiBaseline.idx);
  await press(call,'PageUp','PageUp',33,1);await wait(ev,80);
  const back=await ev(()=>({idx:document.querySelector('#index-summary').textContent.trim(),target:document.querySelector('#stage-target').textContent.trim()}));
  assert.deepEqual(back,web,'the first repository keeps its staged hunks and staging target');
  console.log('PASS navigation: detail fields, switch repository, inspect only, both indexes untouched');

  // detail variants
  await ev(()=>document.querySelector('#notifications-button').click());await wait(ev,80);
  await ev(()=>[...document.querySelectorAll('#notification-feed .notification-row')].find(r=>/Merge paused/.test(r.textContent)).click());await wait(ev,80);
  const merge=await ev(()=>({text:document.querySelector('#notification-detail').textContent.replace(/\s+/g,' '),links:[...document.querySelectorAll('#notification-detail a')].map(a=>a.getAttribute('href'))}));
  assert.ok(merge.links.some(h=>/^03-conflicts\.html/.test(h)),'merge kind links to the conflict editor');assert.match(merge.text,/conflicted file/i);
  await press(call,'Escape','Escape',27);await wait(ev,80);
  await ev(()=>[...document.querySelectorAll('#notification-feed .notification-row')].find(r=>/Failed/.test(r.textContent)).click());await wait(ev,80);
  const failed=await ev(()=>document.querySelector('#notification-detail').textContent.replace(/\s+/g,' '));
  assert.match(failed,/Open run/);assert.match(failed,/log excerpt|not downloaded|requires opening/i,'the failure explanation states what is not downloaded');
  assert.ok(!/https?:\/\/[^\s]*run/i.test(failed),'no invented run URL');
  await ev(()=>[...document.querySelectorAll('#notification-detail button')].find(b=>/mute/i.test(b.textContent)).click());await wait(ev,80);
  assert.match(await ev(()=>document.querySelector('#notification-detail').textContent.replace(/\s+/g,' ')),/Muted/i,'mute gives visible state');
  console.log('PASS detail kinds: merge link, failure explanation, no invented run URL, mute state');

  // A held Enter opens Notifications but cannot also mark everything read.
  await press(call,'Escape','Escape',27);await wait(ev,80);
  const {unreadRows:unread,badge}=await state();
  assert.ok(unread>0&&badge,'there are unread notifications before the carry-over check');
  await press(call,'Escape','Escape',27);
  assert.equal((await state()).focus,'notifications-button');
  const enterDown={key:'Enter',code:'Enter',windowsVirtualKeyCode:13,type:'keyDown',text:'\r'};
  await call('Input.dispatchKeyEvent',enterDown);
  assert.equal((await state()).open,true);
  await ev(()=>document.querySelector('#notifications-read-all').focus());
  assert.equal((await state()).focus,'notifications-read-all');
  await call('Input.dispatchKeyEvent',{...enterDown,autoRepeat:true});
  await call('Input.dispatchKeyEvent',{...enterDown,type:'keyUp',text:''});
  s=await state();
  assert.equal(s.unreadRows,unread,'held Enter cannot activate Mark all read');
  assert.equal(s.badge,badge,'the unread badge is unchanged');
  await press(call,'Enter','Enter',13);
  s=await state();assert.equal(s.unreadRows,0);assert.ok(!/\b[1-9]\d*\b/.test(s.badge)||s.badge==='0'||s.badge==='');
  await ev(()=>document.querySelector('#notifications-dialog').close());

  // palette integration
  await ev(()=>document.querySelector('#open-palette').click());await wait(ev,80);
  const cmds=await ev(()=>({active:document.querySelector('#command-query').getAttribute('aria-activedescendant'),items:[...document.querySelectorAll('#command-list li')].map(e=>e.textContent.replace(/\s+/g,' ').trim())}));
  assert.ok(cmds.items.some(t=>/Notifications: Open/.test(t))&&cmds.items.some(t=>/Notifications: Mark all read/.test(t)));
  if(cmds.active)assert.ok(!/stage|unstage/i.test(await ev(id=>document.getElementById(id).textContent,cmds.active)));
  await ev(()=>{const q=document.querySelector('#command-query');q.value='notifications: open';q.dispatchEvent(new Event('input',{bubbles:true}));});await wait(ev,80);
  await press(call,'Enter','Enter',13);await wait(ev,80);
  assert.equal((await state()).open,true,'palette command opens notifications');
  await ev(()=>document.querySelector('#notifications-dialog').close());
  console.log('PASS palette: open and mark-all-read commands, nothing index-changing preselected');

  // layout at the proposed minimum window size
  for(const [w,h] of [[1024,640],[1280,720]]){
    await size(w,h);await open(file);
    await ev(()=>document.querySelector('#notifications-button').click());await wait(ev,80);
    const fit=await ev(()=>{const d=document.querySelector('#notifications-dialog').getBoundingClientRect();return {inside:d.left>=0&&d.right<=innerWidth&&d.top>=0&&d.bottom<=innerHeight+1,overflow:document.documentElement.scrollWidth>innerWidth};});
    assert.deepEqual(fit,{inside:true,overflow:false},`list fits at ${w}×${h}`);
    await ev(()=>document.querySelector('#notification-feed .notification-row').click());await wait(ev,80);
    const fit2=await ev(()=>{const d=document.querySelector('#notifications-dialog').getBoundingClientRect();return {inside:d.left>=0&&d.right<=innerWidth&&d.bottom<=innerHeight+1,overflow:document.documentElement.scrollWidth>innerWidth};});
    assert.deepEqual(fit2,{inside:true,overflow:false},`detail fits at ${w}×${h}`);
  }
  assert.deepEqual(errors,[]);
  console.log('PASS layout: list and detail fit at 1024 × 640 and 1280 × 720; no runtime exceptions');
});

await inChrome(async ({open,size,ev,errors})=> {
  await size(1440,900);await open(file,'?theme=evolgit');

  // ---------- Part A: Open run in the global notification detail ----------
  await ev(()=>document.querySelector('#notifications-button').click());await wait(ev,150);
  const probe=kind=>ev(kind=>{
    const row=[...document.querySelectorAll('#notification-feed .notification-row')].find(r=>new RegExp(kind).test(r.textContent));
    row.click();
    const d=document.querySelector('#notification-detail');
    const ctl=[...d.querySelectorAll('a,button')].filter(x=>/^Open run/.test(x.textContent.trim())&&x.getClientRects().length);
    const c=ctl[0];const desc=c?.getAttribute('aria-describedby');
    const out={count:ctl.length,tag:c?.tagName,visible:c?.textContent.replace(/\s+/g,' ').trim(),name:(c?.getAttribute('aria-label')||c?.textContent||'').replace(/\s+/g,' ').trim(),href:c?.getAttribute('href'),target:c?.getAttribute('target'),rel:c?.getAttribute('rel'),ariaDisabled:c?.getAttribute('aria-disabled'),reason:desc?document.getElementById(desc)?.innerText.replace(/\s+/g,' ').trim():null,reasonShown:desc?document.getElementById(desc)?.getClientRects().length>0:null,focusable:!!c&&c.getAttribute('aria-disabled')!=='true'&&!c.disabled};
    document.querySelector('#notifications-back').click();
    return out;
  },kind);
  const expect={
    'Course progress CI':{tag:'A',text:'Open run on Gitea',href:'https://gitea.evolcampus.example/evolcampus/evolcampus-web/actions/runs/184'},
    'Report export tests':{tag:'A',text:'Open run on GitHub',href:'https://github.example/evolcampus/evolcampus-api/actions/runs/92'}
  };
  const order=['Could not refresh','Course progress CI','Merge paused','Report export tests','Could not refresh','Report export tests','Course progress CI'];
  const seen=[];
  for(const kind of order){
    const r=await probe(kind);seen.push([kind,r.tag,r.visible]);
    if(expect[kind]){
      assert.equal(r.count,1,`${kind}: one visible control`);assert.equal(r.tag,'A',kind);assert.equal(r.visible,expect[kind].text,`${kind}: provider follows the repository`);
      assert.equal(r.href,expect[kind].href);assert.equal(r.target,'_blank');assert.match(r.rel,/noopener/);assert.ok(r.name.includes(r.visible),'label in name');assert.equal(r.focusable,true);
    } else if(kind==='Could not refresh') {
      assert.equal(r.count,1,`${kind}: one disabled control`);
      assert.equal(r.tag,'BUTTON',`${kind}: no link without a run`);assert.ok(!r.href);assert.equal(r.ariaDisabled,'true');assert.equal(r.focusable,false);assert.ok(r.reason&&r.reasonShown,`${kind}: a visible reason is attached`);assert.ok(r.name.includes(r.visible));
    } else {
      assert.equal(r.count,0,`${kind}: no run control for a paused merge`);
    }
  }
  console.log(JSON.stringify(seen));
  await ev(()=>document.querySelector('#notifications-dialog').close());
  console.log('PASS A: Open run is a real provider link where a run exists, disabled with a visible reason where not, in any order');

  assert.deepEqual(errors,[]);
});
