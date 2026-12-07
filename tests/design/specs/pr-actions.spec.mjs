import assert from 'node:assert/strict';
import {assertConfirmHints,atCooldownBoundary} from './activation-assertions.mjs';
import {permissionRows} from './permission-rows.mjs';
import {inChrome} from '../lib/browser.mjs';
import {activateServerControl,checkAccountsOverlay,controlAX,mouseClick,mouseDemoEvent,openServerView,press,revealAndClick,typeText,waitFor,waitForPRTemplate} from '../lib/helpers.mjs';
import {visible,visibleText} from '../lib/demo-events.mjs';
import {assertPoliteAnnouncements,clearLiveRegions,readLiveRegions} from '../lib/live-regions.mjs';
import {assertServerAction,assertServerLayout,pointerHint,readOnly,serverDemo,serverScenarios,uncheckedPermission,waitForVisibleText} from '../lib/server-actions.mjs';

const merge='#server-pr-merge', close='#server-pr-close', confirm='#server-action-confirm', cancel='#server-action-cancel';
const panel='.server-action-panel', remove='#server-delete-branch', details='#server-action-request-details', outcome='#server-action-outcome';
const webBranch='feature/offline-sync', apiBranch='feature/report-export';
const webTitle='Queue sync requests while offline', apiTitle='Add CSV report export';
const webBody='## Summary\nKeep requests in the queue while offline and drain them on reconnect.';
const apiBody='## Summary\nStream report rows as CSV.';
const webSha='6a07ec3e6ee940a63a149a916d8b2749c11141d9', apiSha='6ed80c1cdff1cc719ebee821d631f6e944ad0749';
const webPath='/repos/evolcampus/evolcampus-web', apiPath='/api/v1/repos/evolcampus/evolcampus-api';
const merged='Merged #36 into main · Create a merge commit';
const mergeWarning='This cannot be undone from EvolGit. The provider can revert a merge with a new commit.';
const localNote='Your local branch and worktree are not changed';
const methodSelector=method=>`[data-server-method="${method}"]`;

await inChrome(async chrome=>{
  const {ev,call}=chrome, {run,finish}=serverScenarios(chrome);
  const click=selector=>revealAndClick(ev,call,selector);
  const key=(selector,k)=>activateServerControl(ev,call,selector,k);
  const type=(selector,text)=>typeText(ev,call,selector,text);
  const pulls=n=>openServerView(ev,call,'pulls',n);
  const demo=label=>serverDemo(ev,call,label);
  const text=selector=>visibleText(ev,selector);
  const exact=async(selector,value)=>assert.equal(await text(selector),value,selector);
  const focusIs=async selector=>assert.ok(await ev(selector=>document.activeElement.matches(selector),selector),`focus on ${selector}`);
  const shown=selector=>visible(ev,selector);
  const checked=selector=>ev(selector=>document.querySelector(selector).checked,selector);
  const fields=()=>ev(()=>['title','message'].map(key=>document.querySelector(`#server-action-${key}`).value));
  const open=async selector=>{await click(selector);await focusIs(cancel);assert.equal(await ev(()=>document.querySelectorAll('.server-action-panel').length),1);};
  const escapeKey=()=>press(call,'Escape','Escape',27);
  const result=async message=>{await waitForVisibleText(ev,outcome,message);};
  const once=async message=>assertPoliteAnnouncements(await readLiveRegions(ev),[message],message);
  const clear=()=>clearLiveRegions(ev);
  const filter=async(state,count)=>{
    await exact('#server-states [aria-pressed=true]',state);
    await exact('#server-heading',`Pull requests · ${count}`);
  };
  const badge=state=>exact('#server-detail header .server-mark',state);
  const stillOpen=async()=>{await badge('Open');await exact('#view-pulls-count','3');};
  const local=()=>ev(()=>['#stage-target','#file-summary','#worktree-0','#ref-tree'].map(selector=>document.querySelector(selector).innerText));
  const request=()=>ev(()=>document.querySelector('#server-action-request').innerText);
  const closedRequest=async()=>{
    assert.equal(await shown(`${details}[open]`),false);
    const {nodes}=await call('Accessibility.getFullAXTree');
    assert.ok(!nodes.some(n=>!n.ignored&&/^(PUT|POST) \/.*\/merge/.test(n.name?.value)), 'closed request is not exposed');
  };
  const settings=()=>ev(()=>[...document.querySelectorAll('[data-server-method]')]
    .map(radio=>[radio.value,radio.disabled,radio.closest('label').innerText.replace(/\s+/g,' ').trim()]));
  const verifyRequest=async(method,title,message,deleted,gitea=false)=>{
    const path=gitea?apiPath:webPath, number=gitea?41:36;
    await exact(confirm,{merge:'Create a merge commit',squash:'Squash and merge',rebase:'Rebase and merge'}[method]);
    const payload=gitea?{Do:method,MergeTitleField:title,MergeMessageField:message,delete_branch_after_merge:deleted,head_commit_id:apiSha}:
      {merge_method:method,commit_title:title,commit_message:message,sha:webSha};
    assert.equal(await request(),`${gitea?'POST':'PUT'} ${path}/pulls/${number}/merge\n${JSON.stringify(payload,null,2)}`+
      (!gitea&&deleted?`\n\nDELETE ${path}/git/refs/heads/${webBranch}`:''));
  };

  await run('approval, change request and comment update reviewer, approvals and merge readiness',async()=>{
    await pulls(36);await open('#server-pr-requestChanges');
    await assertServerAction(ev,call,confirm,{name:'Submit change request',disabled:true,reason:'Enter a comment to submit.'});
    await key(confirm);await stillOpen();assert.equal(await shown(outcome),false);
    await type('#server-action-comment','Please add a reconnect regression test.');
    await clear();await key(confirm);await result('Changes requested · #36');await once('Changes requested · #36');
    assert.match(await text('#server-detail'),/Example User · Changes requested/);
    assert.match(await text('.server-readiness'),/Approvals 1 of 1 · A reviewer requested changes/);
    await assertServerAction(ev,call,merge,{name:'Merge…',disabled:true,reason:'A reviewer requested changes'});
    await open('#server-pr-approve');assert.match(await text(panel),/Comment \(optional\)/);
    await clear();await key(confirm,' ');await result('Approved · #36');await once('Approved · #36');
    assert.match(await text('#server-detail'),/Example User · Approved/);
    assert.match(await text('.server-readiness'),/Approvals 2 of 1/);
    await assertServerAction(ev,call,merge,{name:'Merge…'});
    await open('#server-pr-comment');
    await assertServerAction(ev,call,confirm,{name:'Submit comment',disabled:true,reason:'Enter a comment to submit.'});
    await type('#server-action-comment','The offline queue now drains on reconnect.');
    await clear();await key(confirm);await result('Commented on #36');await once('Commented on #36');
    assert.match(await text('.server-comments'),/The offline queue now drains on reconnect\./);
    assert.match(await text('.server-readiness'),/Approvals 2 of 1/);
    await stillOpen();
  });

  await run('GitHub merge previews allowed methods and separate ref deletion; Escape restores focus',async()=>{
    await pulls(36);await open(merge);
    assert.deepEqual(await settings(),[['merge',false,'Merge commit'],['squash',false,'Squash'],
      ['rebase',true,'Rebase · Not allowed in this repository']]);
    const title=`Merge pull request #36 from ${webBranch}`;
    assert.deepEqual(await fields(),[title,webTitle]);assert.equal(await checked(remove),false);
    assert.match(await text(panel),/Merging 6a07ec3/);
    for(const sentence of [mergeWarning,localNote,uncheckedPermission])assert.ok((await text(panel)).includes(sentence),sentence);
    await closedRequest();
    await click(`${details} > summary`);await verifyRequest('merge',title,webTitle,false);
    await click(remove);assert.equal(await checked(remove),true);
    assert.match(await text(panel),/You cannot undo remote branch deletion from EvolGit\./);
    await verifyRequest('merge',title,webTitle,true);
    await click(methodSelector('squash'));assert.deepEqual(await fields(),[webTitle,webBody]);
    await verifyRequest('squash',webTitle,webBody,true);
    await escapeKey();assert.equal(await shown(panel),false);await focusIs(merge);await stillOpen();
  });

  await run('Gitea merge previews one POST and defaults to deleting the head',async()=>{
    await click('#repo-tab-1');await pulls(41);await open(merge);
    assert.deepEqual(await settings(),[['merge',false,'Merge commit'],['squash',false,'Squash'],['rebase',false,'Rebase'],
      ['rebase-merge',true,'Rebase with merge commit · Not allowed in this repository'],
      ['fast-forward-only',true,'Fast-forward only · Not allowed in this repository']]);
    const title=`Merge pull request #41 from ${apiBranch}`;
    assert.deepEqual(await fields(),[title,apiTitle]);assert.equal(await checked(remove),true);
    assert.match(await text(panel),/Merging 6ed80c1/);
    await closedRequest();await click(`${details} > summary`);
    await verifyRequest('merge',title,apiTitle,true,true);
    await click(methodSelector('squash'));assert.deepEqual(await fields(),[apiTitle,apiBody]);
    await verifyRequest('squash',apiTitle,apiBody,true,true);
    await click(methodSelector('rebase'));assert.deepEqual(await fields(),['','']);
    await verifyRequest('rebase','','',true,true);
    await click(remove);await verifyRequest('rebase','','',false,true);
    await clear();await key(confirm,' ');await result('Merged #41 into main · Rebase and merge');
    await badge('Merged');await exact('#view-pulls-count','1');await filter('Merged',2);
    await once('Merged #41 into main · Rebase and merge');
  });

  await run('protected-head checkbox stays visible and unchecked, even on click or Space',async()=>{
    await pulls(34);await open(close);
    assert.equal(await checked(remove),false);
    assert.equal(await ev(selector=>document.querySelector(selector).getAttribute('aria-disabled'),remove),'true');
    await exact('#server-delete-branch-reason','Protected branch');
    await click(remove);await key(remove,' ');assert.equal(await checked(remove),false);
    await escapeKey();await focusIs(close);
  });

  await run('cached branch-delete token denial overrides Gitea’s enabled default',async()=>{
    await click('#repo-tab-1');await pulls(39);await open(close);await click(remove);
    await demo('branch delete refused');await demo('branch delete refused');
    await key(confirm);await result('Closed #39. The branch could not be deleted: The token does not allow this (403).');
    await click('#server-states [data-filter=Open]');await click('#server-item-41');await open(merge);
    assert.equal(await checked(remove),false);await exact('#server-delete-branch-reason','The token does not allow this (403). Check the connection in Settings › Accounts');
    assert.equal(await ev(selector=>document.querySelector(selector).getAttribute('aria-disabled'),remove),'true');
    const ax=await controlAX(call,remove);
    assert.equal(ax.disabled,true);
    assert.equal(ax.description,await text('#server-delete-branch-reason'));
    await key(remove,' ');assert.equal(await checked(remove),false);
    await checkAccountsOverlay(ev,call,'#server-delete-branch-reason a','Enter');
  });

  await run('Retry reviewers keeps its label and names the reason after a role downgrade',async()=>{
    const retry='#pr-retry-reviewers';
    await mouseDemoEvent(ev,call,'Pull request: reviewers failed');
    await click('#pr-open');await waitForPRTemplate(ev);
    await key('#pr-submit');await waitForVisibleText(ev,retry,'Retry reviewers');
    await assertServerAction(ev,call,retry,{name:'Retry reviewers'});
    await demo('role downgraded to read');
    await assertServerAction(ev,call,retry,{name:'Retry reviewers',disabled:true,reason:readOnly});
    assert.equal(await ev(selector=>document.querySelector(selector).getAttribute('aria-describedby'),retry),'pr-retry-reviewers-reason');
    await key(retry);
    await exact(retry,'Retry reviewers');
    assert.ok(await shown('#pr-card-note'),'the failed reviewer was not added');
  });

  await run('close confirmation can delete the remote branch without merging or changing local state',async()=>{
    const before=await local();await pulls(36);await open(close);
    await exact('#server-action-heading','Close #36 without merging?');
    assert.equal(await checked(remove),false);await click(remove);await click(`${details} > summary`);
    assert.equal(await request(),`PATCH ${webPath}/pulls/36\n{\n  "state": "closed"\n}\n\nDELETE ${webPath}/git/refs/heads/${webBranch}`);
    await clear();await key(confirm);await result('Closed #36 without merging');
    await badge('Closed');await filter('Closed',2);await exact('#view-pulls-count','2');
    await once(`Closed #36 without merging Branch ${webBranch} deleted`);
    await openServerView(ev,call,'branches');assert.equal(await shown('#branch-item-3'),false);
    await click('#view-workspace');assert.deepEqual(await local(),before);
  });

  await run('real double-click does not merge; one explicit keyboard confirmation succeeds',async()=>{
    const before=await local();await pulls(36);await clear();await open(merge);
    await ev(selector=>document.querySelector(selector).scrollIntoView({block:'nearest'}),confirm);
    await mouseClick(ev,call,confirm,[1,2]);
    await assertConfirmHints(ev,2,'two early Merge clicks');
    assert.ok((await text(panel)).includes(pointerHint));await stillOpen();
    await clear();await key(confirm);await result(merged);await once(merged);
    await badge('Merged');await filter('Merged',3);await exact('#view-pulls-count','2');
    await click('#view-workspace');assert.deepEqual(await local(),before);
  });

  await run('busy Merge cannot reopen from the control or PR app menu until the cooldown expires',async()=>{
    await pulls(36);await open(merge);await mouseDemoEvent(ev,call,'Git is busy (stays busy)');
    const menuMerge='#app-menu:popover-open [data-cmd=pr-merge]';
    const fromMenu=async()=>{
      await key('#server-item-36');await press(call,'F10','F10',121,8);
      assert.equal(await shown(menuMerge),true);await key(menuMerge);
    };
    await atCooldownBoundary(ev,async advance=>{
      await key(confirm);
      const busy='The server is still busy.';
      await result(busy);await stillOpen();
      await escapeKey();assert.equal(await shown(panel),false);
      await advance(599);await clear();await click(merge);
      assert.equal(await shown(panel),false,'the control cannot reopen Merge at 599 ms');
      await stillOpen();await exact(outcome,busy);
      assertPoliteAnnouncements(await readLiveRegions(ev),[],'early Merge control');
      await fromMenu();
      assert.equal(await shown(panel),false,'the menu cannot reopen Merge at 599 ms');
      await stillOpen();await once('Wait a moment before trying again');
      await advance(601);await clear();await fromMenu();
      await exact('#server-action-heading','Merge #36');await focusIs(cancel);
      await escapeKey();await open(merge);
      await key(confirm);await exact(outcome,merged);await badge('Merged');
      await once(merged);
    });
  });

  await run('a failed delete after successful merge preserves the Merged state and needs a fresh review for retry',async()=>{
    await pulls(36);await open(merge);await click(remove);await demo('branch delete refused');await clear();await key(confirm);
    const partial='Merged #36. The branch could not be deleted: The server refused to delete the branch (422)';
    await result(partial);await badge('Merged');await filter('Merged',3);await exact('#view-pulls-count','2');
    await once(`${partial} Branch ${webBranch} was not changed.`);
    await openServerView(ev,call,'branches');assert.ok(await shown('#branch-item-3'));
    await click('#view-pulls');await exact('#server-action-retry','Delete branch…');await open('#server-action-retry');
    await exact('#server-action-heading',`Delete branch ${webBranch}?`);
    assert.match(await text(panel),/You cannot undo this remote branch deletion from EvolGit/);
    await click(`${details} > summary`);assert.equal(await request(),`DELETE ${webPath}/git/refs/heads/${webBranch}`);
    await clear();await key(confirm);await result(`Branch ${webBranch} deleted`);await once(`Branch ${webBranch} deleted`);
    await badge('Merged');await exact('#view-pulls-count','2');
    await openServerView(ev,call,'branches');assert.equal(await shown('#branch-item-3'),false);
  });

  await run('branch protection 405 leaves the PR open and denies the same merge',async()=>{
    await pulls(36);await demo('merge refused by protection');
    await assertServerAction(ev,call,merge,{name:'Merge…'});
    await open(merge);await clear();await key(confirm);
    const refused='Protected branch rules not satisfied (405)';
    await result(refused);await once(`${refused} Nothing was changed.`);await stillOpen();
    assert.equal(await shown(panel),false);await assertServerAction(ev,call,merge,{name:'Merge…',disabled:true,reason:refused});
    await click('#open-permissions');
    const mergePermission=(await permissionRows(ev,'Pull requests')).find(row=>row.name==='Merge');
    assert.deepEqual(mergePermission&&[mergePermission.state,mergePermission.reason],['Denied',refused]);
  });

  await run('confirm a changed head is refused and requires review of the new SHA',async()=>{
    await pulls(36);await open(merge);await demo('pull request changed');await clear();await key(confirm);
    const changed='This pull request changed since you opened it. Review it again.';
    await result(changed);await once(`${changed} Nothing was changed.`);await stillOpen();
    assert.match(await text(panel),/Merging fa07ec3/);await focusIs(cancel);
  });

  await run('refreshing list rejects confirm, and switching action or repository does not submit',async()=>{
    await pulls(36);await open(merge);await open('#server-pr-comment');
    await exact('#server-action-heading','Comment #36');await escapeKey();await open(merge);
    await type('#server-action-title','Web-only merge title');
    await click('#repo-tab-1');await pulls(41);await open(merge);
    assert.equal((await fields())[0],`Merge pull request #41 from ${apiBranch}`);
    await click('#repo-tab-0');await exact('#server-action-heading','Merge #36');
    assert.equal((await fields())[0],'Web-only merge title');
    await demo('slow response');await clear();await key(confirm);
    const busy='The list is refreshing. Review again when it finishes.';
    await result(busy);assert.ok((await readLiveRegions(ev)).some(entry=>entry.text===`${busy} Nothing was changed.`));
    await stillOpen();await waitFor(ev,()=>document.querySelector('#server-results').getAttribute('aria-busy')==='false','refresh completes');
    await click('#repo-tab-1');await exact('#server-action-heading','Merge #41');await exact('#view-pulls-count','2');
  });

  for(const [width,height] of [[1440,900],[1024,640]])await run(`PR action panels fit at ${width}×${height}, even with long title and branch display`,async()=>{
    await pulls(36);
    for(const action of ['#server-pr-approve',close,merge]){
      await open(action);await assertServerLayout(ev,action);await escapeKey();
    }
    await open(merge);
    // Replace rendered text only; behavior above exercises the unmodified board.
    await ev(()=>{
      for(const s of ['#server-item-title','#server-detail > .server-detail-group > p.mono','#server-item-36 .server-row-title strong','#server-delete-branch + span code']){
        document.querySelector(s).textContent='W'.repeat(1000);
      }
    });
    await assertServerLayout(ev,'1000-character PR title/branch');
  },width,height);
  finish();
});
