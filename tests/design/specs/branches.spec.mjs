import assert from 'node:assert/strict';
import {assertConfirmHints,atCooldownBoundary} from './activation-assertions.mjs';
import {permissionRows} from './permission-rows.mjs';
import {inChrome} from '../lib/browser.mjs';
import {activateServerControl,checkAccountsOverlay,controlAX,mouseClick,openServerView,press,revealAndClick,selectOption,typeText,wait,waitFor,waitForServerLoad} from '../lib/helpers.mjs';
import {visible,visibleText} from '../lib/demo-events.mjs';
import {assertPoliteAnnouncements,clearLiveRegions,readLiveRegions} from '../lib/live-regions.mjs';
import {assertServerAction,assertServerLayout,openRecentRepository,pointerHint,readOnly,serverDemo,serverScenarios,uncheckedPermission,waitForVisibleText} from '../lib/server-actions.mjs';

const branch=n=>`#branch-item-${n}`, row=n=>`#server-browser li[data-branch="${n}"]`;
const del=n=>`#branch-detail-${n}-delete`, create=n=>`#branch-detail-${n}-create`;
const confirm='#branch-confirm', cancel='#branch-cancel', review='.branch-confirm', bulk='#branch-bulk';
const result='#branch-result > p', restore='#branch-restore', choice='[data-branch-choice]';
const status='#server-message', paging='#server-showing', search='#server-search', sort='#server-sort';
const tracing='chore/request-tracing', timeout='hotfix/session-timeout';
const readonlyRepo='evolcampus-infra';
const restoreStrip='[aria-label="Restore deleted branches"]';
const blocked='Acknowledge the commits that are not in main';
const refused='The server refused to delete the branch (422)';
const token='The token does not allow this (403). Check the connection in Settings › Accounts';

await inChrome(async chrome=>{
  const {ev,call}=chrome, {run,finish}=serverScenarios(chrome);
  const branches=id=>openServerView(ev,call,'branches',id);
  const click=selector=>revealAndClick(ev,call,selector);
  const key=(selector,k)=>activateServerControl(ev,call,selector,k);
  const demo=label=>serverDemo(ev,call,label);
  const shown=selector=>visible(ev,selector);
  const text=selector=>visibleText(ev,selector);
  const exact=async(selector,value)=>assert.equal(await text(selector),value,selector);
  const waitText=(selector,value)=>waitForVisibleText(ev,selector,value);
  const focusIs=async selector=>assert.ok(await ev(selector=>document.activeElement.matches(selector),selector),`focus on ${selector}`);
  const fact=n=>`#server-detail [data-branch="${n}"]`;
  const counts=n=>`${fact(n)} .server-bits[aria-busy]`;
  const ready=(n,value)=>waitText(counts(n),value);
  const showList=async()=>{if(await shown('#server-back'))await click('#server-back');};
  const select=async n=>{await showList();await click(branch(n));};
  const repo=()=>click('#repo-tab-1');
  const clear=()=>clearLiveRegions(ev);
  const once=async (...args)=>assertPoliteAnnouncements(await readLiveRegions(ev),args,args.join(' then '));
  const state=name=>click(`#server-states [data-filter="${name}"]`);
  const names=selector=>ev(selector=>[...document.querySelectorAll(selector)].filter(el=>el.checkVisibility()).map(el=>el.innerText.replace(/\s+/g,' ').trim()),selector);
  const rows=()=>names('#server-list .branch-name');
  const action=(selector,name,disabled,reason)=>assertServerAction(ev,call,selector,{name,disabled,reason});
  const begin=async selector=>{await click(selector);await focusIs(cancel);assert.equal(await ev(()=>document.querySelectorAll('.branch-confirm').length),1);};
  const escapeKey=()=>press(call,'Escape','Escape',27);
  const retryReview=async note=>{
    await clear();await click('#branch-retry');
    await exact(result,note);assert.equal(await shown(review),false,'early Retry must not open a review');
    await once();
    await wait(ev,650);await begin('#branch-retry');
  };

  await run('Branches tab, default and other sections, asynchronous counts, and PR chip',async()=>{
    const tabs=await ev(()=>[...document.querySelectorAll('#repository-views[role=tablist] [role=tab]')].map(e=>e.innerText.replace(/\s+/g,' ').trim()));
    assert.deepEqual(tabs,['Workspace','Pull requests 3','Issues 8','Branches 5']);
    await press(call,'4','Digit4',52,2);await focusIs('#view-branches');await waitForServerLoad(ev);
    assert.ok(await shown('#view-branches[aria-selected=true]'));
    await exact('#branch-sections h2','Default branch');await exact('#branch-default .branch-name','main');
    assert.deepEqual(await names('#branch-default .server-mark'),['Default','Protected','Merged']);
    assert.ok(await shown(`${branch(0)}[aria-current=true]`));await exact('#server-item-title','main');
    await select(1);
    assert.match(await text(fact(1)),/Worktree: .* · Your local branch and worktree are not changed/);
    await select(2);
    await exact(counts(2),'Computing…');await ready(2,'3 ahead · 2 behind');
    assert.deepEqual(await names(`${row(2)} .server-mark`),['Not merged']);
    assert.match(await text(fact(2)),/b48b7aa Fix session timeout redirect Example Author/);
    await exact(`${fact(2)} a[data-branch-action=pull]`,'PR #38');
    await click(`${fact(2)} a[data-branch-action=pull]`);await waitForServerLoad(ev);
    await exact('#server-item-title','Fix session timeout redirect');assert.ok(await shown('#server-item-38[aria-current=true]'));
    assert.ok(await shown('#view-pulls[aria-selected=true]'));
  });

  for(const [width,height] of [[1440,900],[1024,640]])await run(`compact rows and complete detail at ${width}×${height}`,async()=>{
    await branches();
    const layout=await ev(()=>[...document.querySelectorAll('#branch-default li,#server-list li[data-branch]')].map(row=>{
      const link=row.querySelector('a'), name=link.querySelector('.branch-name').innerText;
      const marks=[...link.querySelectorAll('.server-mark')].map(el=>el.innerText);
      return {id:link.id,name,marks,text:link.innerText.replace(/\s+/g,' ').trim(),height:row.getBoundingClientRect().height,
        controls:[...row.querySelectorAll('button,a,input,select,textarea,[role=button]')].map(el=>el.id||el.localName),
        selected:link.getAttribute('aria-current')};
    }));
    assert.ok(layout.length>1);assert.deepEqual(layout.filter(row=>row.selected==='true').map(row=>row.id),['branch-item-0']);
    for(const {id,name,marks,text,height,controls} of layout){
      assert.deepEqual(controls,[id],`${id}: only the row is actionable`);
      assert.equal(text,[name,...marks].join(' '),`${id}: name and badges only`);
      assert.ok(height>=24&&height<=52,`${id}: height ${height}px`);
      assert.ok(marks.slice(0,-1).every(mark=>['Default','Protected'].includes(mark)));
      assert.ok(['Merged','Not merged'].includes(marks.at(-1)),id);
    }
    assert.equal(await ev(()=>document.querySelector('button[id^="branch-"]:not([id^="branch-detail-"]):is([id$="-create"],[id$="-delete"]), [id^="branch-"]:not([id^="branch-detail-"]):is([id$="-create-reason"],[id$="-delete-reason"])')===null),true);
    if(width===1440)await exact('#server-item-title','main');
    else assert.equal(await shown('#server-detail-pane'),false);
    await select(1);await ready(1,'1 ahead · 0 behind');
    assert.match(await text(fact(1)),/Last commit .+ Worktree: .+ · Your local branch and worktree are not changed/);
    assert.ok(await shown(create(1)));assert.ok(await shown(del(1)));
    const href=await ev(()=>document.querySelector('#server-detail a[target="_blank"]').getAttribute('href'));
    assert.equal(new URL(href).pathname,'/evolcampus/evolcampus-web/tree/feature/course-progress');
    await exact('#server-detail a[target="_blank"]','Open on GitHub');
    if(width===1024){
      assert.equal(await shown('#server-list-pane'),false);await focusIs('#server-back');
      await click('#server-back');assert.equal(await shown('#server-detail-pane'),false);await focusIs(branch(1));
      assert.equal(await shown(`${branch(1)}[aria-current=true]`),true);await key(branch(1));await focusIs('#server-back');
    }
    await begin(del(1));assert.equal(await shown('#branch-request-details[open]'),false);
    await click('#branch-request-details summary');
    await exact('#branch-request-details pre','DELETE /repos/evolcampus/evolcampus-web/git/refs/heads/feature/course-progress');
    await escapeKey();await focusIs(del(1));assert.equal(await shown(review),false);
  },width,height);

  await run('filters, search, sorts and paging keep the default pinned and announce one load',async()=>{
    await branches();await exact(paging,'Showing 8 of 11');assert.equal((await rows()).length,7);
    assert.deepEqual(await names('#server-states button'),['All 11','Active 5','Merged 5','Stale 2']);
    await clear();await click('#server-more');await exact(paging,'Showing 11 of 11');assert.equal((await rows()).length,10);
    assert.equal(await shown('#server-more'),false);await once('Loaded 3 more.');
    await state('Active');assert.deepEqual(await rows(),['feature/course-progress',timeout,'feature/offline-sync','feature/lesson-totals','experiment/progress-ring']);
    await state('Merged');assert.deepEqual(await rows(),[tracing,'fix/progress-badges','release/1.8','fix/header-overflow','old/progress-badges']);
    await state('Stale');assert.deepEqual(await rows(),['old/progress-badges','experiment/progress-ring']);
    await select(9);assert.match(await text(fact(9)),/No commits for 90\+ days/);
    await state('All');await typeText(ev,call,search,'PROGRESS');
    assert.deepEqual(await rows(),['feature/course-progress','fix/progress-badges','old/progress-badges','experiment/progress-ring']);
    await selectOption(ev,call,sort,'Name');
    assert.deepEqual(await rows(),['experiment/progress-ring','feature/course-progress','fix/progress-badges','old/progress-badges']);
    await select(10);await ready(10,'5 ahead · 16 behind');await selectOption(ev,call,sort,'Updated');
    assert.deepEqual(await rows(),['feature/course-progress','fix/progress-badges','old/progress-badges','experiment/progress-ring']);
    await selectOption(ev,call,sort,'Ahead');
    assert.deepEqual(await rows(),['experiment/progress-ring','feature/course-progress','fix/progress-badges','old/progress-badges']);
    await exact('#branch-default .branch-name','main');
  });

  await run('default, protected and unknown actions explain permission; Create hands off the remote head',async()=>{
    await branches();
    for(const [id,reason] of [[0,'The default branch cannot be deleted'],[4,'Protected branch'],[7,'Protected branch']]){
      await select(id);await action(del(id),'Delete…',true,reason);await key(del(id));assert.equal(await shown(review),false);
    }
    await select(5);await action(del(5),'Delete…',false,uncheckedPermission);
    await select(1);await ready(1,'1 ahead · 0 behind');await action(create(1),'Create pull request…',false,uncheckedPermission);
    await click(create(1));await waitText('#pr-head','feature/course-progress');
    assert.ok(await shown('#pr-form'));await focusIs('#pr-title');
    assert.equal(await ev(()=>document.querySelector('#pr-base').value),'main');
    await click('#pr-back');assert.ok(await shown('#view-branches[aria-selected=true]'));await focusIs(create(1));
  });

  await run('merged branch delete: Cancel focus, true double click blocked, then Enter and Restore',async()=>{
    await branches(5);await begin(del(5));await exact('#branch-review-heading',`Delete branch ${tracing} on GitHub?`);
    assert.match(await text(review),/EvolGit cannot undo this, but the branch can be restored from commit d4a9fb1/);
    assert.equal(await shown(choice),false);
    assert.equal(await shown('#branch-request-details[open]'),false);
    await click('#branch-request-details summary');
    await exact('#branch-request-details pre',`DELETE /repos/evolcampus/evolcampus-web/git/refs/heads/${tracing}`);
    await escapeKey();await focusIs(del(5));assert.equal(await shown(review),false);
    await clear();await begin(del(5));
    await ev(selector=>document.querySelector(selector).scrollIntoView({block:'nearest'}),confirm);
    await mouseClick(ev,call,confirm,[1,2]);
    await assertConfirmHints(ev,2,'two early Delete clicks');
    assert.ok((await text(review)).includes(pointerHint));assert.ok(await shown(branch(5)));
    await clear();await key(confirm);await waitText(result,`Deleted ${tracing} (d4a9fb1)`);
    assert.equal(await shown(branch(5)),false);await once(`Deleted ${tracing} (d4a9fb1)`);
    assert.match(await text(restoreStrip),/Restore available for 30 s/);
    await click('#branch-restore-details summary');
    await exact('#branch-restore-details pre',`POST /repos/evolcampus/evolcampus-web/git/refs ${JSON.stringify({ref:`refs/heads/${tracing}`,sha:'d4a9fb1'.padEnd(40,'0')})}`);
    await clear();await key(restore);await waitText(result,`Restored ${tracing} (d4a9fb1)`);
    assert.ok(await shown(branch(5)));assert.equal(await shown(restoreStrip),false);
    await once(`Restored ${tracing} (d4a9fb1)`);
    // The board has no exposed clock hook; verify consumption, not wall-clock expiry.
  });

  await run('unmerged GitHub branch requires acknowledgement and warns that its open PR will close',async()=>{
    await branches(2);await ready(2,'3 ahead · 2 behind');await begin(del(2));
    assert.match(await text(review),/Pull request #38 is open from this branch; deleting the branch closes it/);
    await exact(`${review} label:has(${choice})`,'I understand 3 commits are not in main');
    await action(confirm,'Delete branch',true,blocked);await key(confirm);assert.ok(await shown(branch(2)));
    await key(choice,' ');await action(confirm,'Delete branch',false);await clear();await key(confirm,' ');
    await waitText(result,`Deleted ${timeout} (b48b7aa)`);await once(`Deleted ${timeout} (b48b7aa)`);
    await exact('#view-branches-count','4');await exact('#view-pulls-count','2');
    await openServerView(ev,call,'pulls');await state('Closed');await click('#server-item-38');
    await exact('#server-detail header .server-mark','Closed');
  });

  await run('Gitea returns 422 instead of deleting a branch used by an open PR',async()=>{
    await repo();await branches(1);await ready(1,'2 ahead · 0 behind');await begin(del(1));
    assert.match(await text(review),/Pull request #41 is open from this branch; Gitea refuses to delete it while the pull request is open/);
    await key(choice,' ');await clear();await key(confirm);
    const refusal='The branch could not be deleted: Pull request #41 is open (422)';
    await waitText(result,refusal);await once(refusal);
    assert.ok(await shown(branch(1)));assert.equal(await shown(restoreStrip),false);
    await exact('#view-pulls-count','2');await exact('#view-branches-count','3');
  });

  await run('branch changed since review refuses the stale delete and offers a new review',async()=>{
    await branches(5);await begin(del(5));await demo('branch changed');await clear();await key(confirm);
    const stale='This branch changed since you opened it. Review it again. (409) Nothing was changed.';
    await waitText(result,stale);await once(stale);
    assert.ok(await shown(branch(5)));assert.equal(await shown(restoreStrip),false);
    await retryReview(stale);assert.match(await text(review),/f4a9fb1/);
    await escapeKey();assert.ok(await shown(branch(5)));
  });

  await run('Delete cannot reopen at 599 ms after a stale refusal, but works at 601 ms',async()=>{
    await branches(5);await begin(del(5));await demo('branch changed');
    await atCooldownBoundary(ev,async advance=>{
      await key(confirm);
      const stale='This branch changed since you opened it. Review it again. (409) Nothing was changed.';
      await exact(result,stale);
      await advance(599);await clear();await click(del(5));
      assert.equal(await shown(review),false,'early Delete cannot reopen the review');
      assert.ok(await shown(branch(5)));await exact(result,stale);await once();
      await advance(601);await begin(del(5));assert.match(await text(review),/f4a9fb1/);
      await key(confirm);await exact(result,`Deleted ${tracing} (f4a9fb1)`);
      assert.equal(await shown(branch(5)),false);await once(`Deleted ${tracing} (f4a9fb1)`);
    });
  });

  await run('bulk review selects only eligible branches, reports partial success, retries and restores the batch',async()=>{
    await branches();await begin(bulk);
    await exact('#branch-review-heading','Delete merged branches on GitHub?');
    assert.deepEqual(await names(`${review} label:has(${choice})`),[`${tracing} · d4a9fb1`,'fix/progress-badges · f5329b9',
      'fix/header-overflow · f941aa8','old/progress-badges · ae7ca55']);
    const choices=await ev(()=>[...document.querySelectorAll('[data-branch-choice]')].map(el=>[el.dataset.branchChoice,el.checked]));
    assert.deepEqual(choices,[['5',true],['6',true],['8',true],['9',true]]);
    for(const [id] of choices)await key(`${choice}[data-branch-choice="${id}"]`,' ');
    await action(confirm,'Delete selected branches',true,'Select at least one branch');
    await key(confirm);assert.equal(await shown(result),false);
    for(const [id] of choices)await key(`${choice}[data-branch-choice="${id}"]`,' ');
    await demo('branch delete refused');await clear();await key(confirm);
    await waitText(result,'Deleted 3 of 4 branches');await once('Deleted 3 of 4 branches');
    assert.deepEqual(await names('#branch-result li'),[`${tracing} Refused · The server refused to delete the branch (422)`,
      'fix/progress-badges Deleted','fix/header-overflow Deleted','old/progress-badges Deleted']);
    assert.match(await text(restoreStrip),/Deleted 3 branches · Restore available for 30 s/);
    await retryReview('Deleted 3 of 4 branches');assert.deepEqual(await names(`${review} label:has(${choice})`),[`${tracing} · d4a9fb1`]);
    await clear();await key(confirm);await waitText(result,'Deleted 1 of 1 branches');await once('Deleted 1 of 1 branches');
    await clear();await key(restore);await waitText(result,'Restored 4 of 4 branches');await once('Restored 4 of 4 branches');
    assert.equal(await shown(restoreStrip),false);await state('Merged');assert.equal((await rows()).length,5);
  });

  await run('bulk 422 denies only the refused branch in its detail, bulk choice and Permissions',async()=>{
    await branches(5);await begin(bulk);
    // Leave another eligible branch available in the second review.
    await key(`${choice}[data-branch-choice="6"]`,' ');
    await demo('branch delete refused');await key(confirm);
    await waitText(result,'Deleted 2 of 3 branches');
    await action(del(5),'Delete…',true,refused);
    await click('#open-permissions');
    const denied=(await permissionRows(ev,'Branches')).find(row=>row.name==='Delete branch');
    assert.deepEqual(denied&&[denied.state,denied.reason],['Denied',refused]);
    const {nodes}=await call('Accessibility.getFullAXTree');
    assert.ok(nodes.some(node=>!node.ignored&&node.role?.value==='StaticText'&&node.name?.value.includes(refused)),
      'the expanded capability denial is exposed to assistive technology');
    await click('#close-permissions');
    await select(6);await action(del(6),'Delete…',false);
    await wait(ev,650);await begin(bulk);
    const refusedChoice=`${choice}[data-branch-choice="5"]`;
    await exact('#branch-choice-5-reason',refused);
    assert.equal(await ev(selector=>document.querySelector(selector).getAttribute('aria-describedby'),refusedChoice),'branch-choice-5-reason');
    assert.deepEqual(await controlAX(call,refusedChoice),{role:'checkbox',name:`${tracing} · d4a9fb1`,description:refused,disabled:true});
    await key(refusedChoice,' ');
    assert.equal(await ev(selector=>document.querySelector(selector).checked,refusedChoice),false);
  });

  await run('bulk 403 keeps the branch and exposes an Accounts overlay link',async()=>{
    await branches(5);await begin(bulk);
    await demo('branch delete refused');await demo('branch delete refused');await key(confirm);
    await waitText(result,'Deleted 0 of 4 branches');
    await exact('#branch-choice-5-reason',token);
    assert.equal((await controlAX(call,`${choice}[data-branch-choice="5"]`)).description,token);
    await checkAccountsOverlay(ev,call,'#branch-result a','Enter');
    await escapeKey();await action(del(5),'Delete…',true,token);
  });

  await run('background list update removes one row in place without stealing focus or selection',async()=>{
    await branches(1);const before=await rows();await focusIs(branch(1));await clear();
    await press(call,'p','KeyP',80,2);await typeText(ev,call,'#command-query','Demo: Server: branch list refreshed');
    await exact('#command-0 strong','Demo: Server: branch list refreshed');
    await press(call,'ArrowDown','ArrowDown',40);await press(call,'Enter','Enter',13);
    await waitFor(ev,()=>document.activeElement.id==='branch-item-1','focus returns to the selected branch');
    const after=await rows();assert.equal(after.includes(tracing),false);
    // The initial page fills the vacated slot with the next row.
    assert.deepEqual(after,[...before.filter(name=>name!==tracing),'fix/header-overflow']);
    assert.ok(await shown(`${branch(1)}[aria-current=true]`));await exact('#server-item-title','feature/course-progress');
    await once(`${tracing} was removed on the server.`);
  });

  await run('unavailable counts offer a named retry and recover without replacing the branch',async()=>{
    await branches(2);await ready(2,'3 ahead · 2 behind');await demo('counts unavailable');
    await waitText(counts(2),'Unavailable Retry');
    const retry=`${fact(2)} button[aria-label="Retry counts for ${timeout}"]`;
    await action(retry,`Retry counts for ${timeout}`,false);await click(retry);
    await ready(2,'3 ahead · 2 behind');assert.equal(await shown(retry),false);await focusIs(del(2));
  });

  await run('offline, stale, permission, rate and slow loading states preserve the snapshot',async()=>{
    await repo();await branches(1);assert.match(await text('#server-updated'),/^Updated 14 min ago/);
    const before=await rows();
    await clear();await demo('no permission');
    const permission='This token cannot read branches. Check the connection in Settings › Accounts.';
    await exact(status,permission);await exact('#server-updated','Showing the list loaded at 14:02 ·');
    assert.deepEqual(await rows(),before);await once(`${permission} Showing the list loaded at 14:02.`);
    await checkAccountsOverlay(ev,call,'#server-message a','Enter');
    await clear();await demo('rate limited');await exact(status,'Gitea rate limit reached. Resets in 12 min.');
    assert.ok(await shown('#server-refresh:disabled'));assert.deepEqual(await rows(),before);
    await once('Gitea rate limit reached. Resets in 12 min.');
    await clear();await demo('unreachable');await exact('#server-retry','Retry');assert.equal(await shown('#server-refresh'),false);
    await exact('#server-updated','Showing the last loaded list from 14:02 ·');assert.deepEqual(await rows(),before);
    await once('Showing the last loaded list from 14:02.');await click('#server-retry');await waitForServerLoad(ev);
    await clear();await demo('slow response');await exact(status,'Loading branches…');
    assert.ok(await shown('#server-results[aria-busy=true] #server-skeleton'));
    await waitForServerLoad(ev);await once('Loading branches…','Branches refreshed.');
    assert.deepEqual(await rows(),before);assert.ok(await shown(`${branch(1)}[aria-current=true]`));
  });

  await run('initial 403 has no snapshot, and absent account or provider exposes no destructive controls',async()=>{
    await click('#view-branches');await demo('no permission');
    await exact(status,'This token cannot read branches. Check the connection in Settings › Accounts.');
    assert.equal(await shown('#server-updated'),false);assert.equal(await shown(del(0)),false);
    await click('#clone-repository');await typeText(ev,call,'#clone-url','https://github.com/evolcampus/branches-fixture.git');
    await click('#clone-submit');await waitText('#rail-repo','branches-fixture');await click('#view-branches');
    await exact(status,'Sign in to GitHub to see branches');assert.equal(await shown('#server-refresh'),false);
    assert.equal(await shown(bulk),false);await checkAccountsOverlay(ev,call,'#server-message a','Enter');
    await openRecentRepository(ev,call,'evolcampus-docs');await click('#view-branches');
    await exact(status,'No provider for origin');assert.equal(await shown('#server-refresh'),false);
    assert.deepEqual(await rows(),[]);assert.equal(await shown(bulk),false);
  });

  await run('later-opened Read repository can view branches but cannot create or delete',async()=>{
    await openRecentRepository(ev,call,readonlyRepo);await branches();
    await click('#open-permissions');await exact('.permissions-role','Read');
    assert.equal((await permissionRows(ev,'Branches')).find(row=>row.name==='View branches')?.state,'Granted');
    await click('#close-permissions');
    for(const [selector,name,id] of [[bulk,'Delete merged branches…'],[del(0),'Delete…',0],[del(2),'Delete…',2],[create(2),'Create pull request…',2]]){
      if(id!==undefined)await select(id);
      if(selector===create(2))await ready(2,'1 ahead · 2 behind');
      await action(selector,name,true,id===0?'The default branch cannot be deleted':readOnly);await key(selector);
      assert.equal(await shown(review),false);assert.equal(await shown('#pull-request'),false);
    }
  });

  await run('role downgrade denies branch writes and dismisses an open deletion review',async()=>{
    await branches(5);await begin(del(5));
    const point=await ev(selector=>{
      const button=document.querySelector(selector);
      const {x,y,width,height}=button.getBoundingClientRect();
      const center={x:x+width/2,y:y+height/2};
      return button.contains(document.elementFromPoint(center.x,center.y))?center:null;
    },confirm);
    assert.ok(point,'Confirm is reachable by pointer before access is revoked');
    await clear();await demo('role downgraded to read');
    const revoked='Your role changed: this action is no longer allowed.';
    await exact(result,revoked);
    await action(del(5),'Delete…',true,readOnly);
    await focusIs(del(5));
    assert.equal(await ev(selector=>document.querySelector(selector)===null,confirm),true,
      'Confirm must not be reachable by pointer or keyboard after access is revoked');
    await press(call,'Enter','Enter',13);
    for(const type of ['mousePressed','mouseReleased'])await call('Input.dispatchMouseEvent',{...point,type,button:'left',clickCount:1});
    await once(revoked);
    assert.ok(await shown(branch(5)),'the branch was not deleted');
    assert.equal(await shown(review),false,'a deletion review must not stay open after access is revoked');
  });

  for(const [width,height] of [[1440,900],[1024,640]])await run(`Branches list, delete, bulk and Restore fit at ${width}×${height}`,async()=>{
    const failures=[];
    const layout=async label=>{
      try{await assertServerLayout(ev,label);}catch(error){failures.push(error.message);}
    };
    await branches();await layout('Branches list');
    await select(1);await ready(1,'1 ahead · 0 behind');await layout('Branch detail');
    await select(2);await ready(2,'3 ahead · 2 behind');await begin(del(2));await layout('unmerged deletion');await escapeKey();
    await showList();await begin(bulk);await layout('bulk review');await escapeKey();
    await select(5);await begin(del(5));await key(confirm);await layout('Restore strip');
    assert.deepEqual(failures,[],`layouts at ${width}×${height}`);
  },width,height);
  for(const [width,height] of [[1440,900],[1024,640]])await run(`1000-character branch name fits at ${width}×${height}`,async()=>{
    await branches(1);
    await ev(()=>{
      for(const s of ['#server-item-title','#branch-item-1 .branch-name'])document.querySelector(s).textContent='W'.repeat(1000);
    });
    await assertServerLayout(ev,'long branch');
  },width,height);
  finish();
});
