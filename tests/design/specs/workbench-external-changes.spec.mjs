import assert from 'node:assert/strict';
import {inChrome} from '../lib/browser.mjs';
import {boardURL,click,enter,focus,mouseClick,press,shownCount,typeText,wait,waitFor} from '../lib/helpers.mjs';
import {demoEvent,demoItems,visible,visibleText,workbenchDemo} from '../lib/demo-events.mjs';
import {assertPoliteAnnouncements,clearLiveRegions,installLiveRegions,readLiveRegions} from '../lib/live-regions.mjs';

const file=boardURL('01-workbench.html');
const labels=[
  'Commit made in a terminal','Branch deleted in a terminal','Agent edits files (burst)',
  'Change a file right before staging','Git is busy (clears after retries)','Git is busy (stays busy)',
  'Repository deleted in a terminal','Folder is back','Network path','Watch limit reached',
  'Hook fails (pre-commit)','Hook fails (commit-msg)','Hook runs long','Hook changes files',
  'Signing waits for a key','Signing fails',
  'Settings: Confirm before skipping hooks · Off','Settings: Show hook output · Always','Settings: Show hook output · Never',
  'Settings: Warn before amending · Off','Settings: Add Signed-off-by by default · On','Settings: Sign commits · Always',
  'Settings: Sign commits · Never','Settings: Commits · Defaults',
  'Stash pop conflicts','Git is busy during stash','Stash changed in a terminal',
  'Pull request: permission denied','Pull request: already exists','Pull request: reviewers failed',
  'Pull request: push rejected','Pull request: creation failed','Pull request: title rejected',
  'Template unreadable','Template stale',
  // The remaining entries are prototype scaffolding, not shipping commands.
  'Server: rate limited','Server: no permission','Server: unreachable',
  'Server: new pull request opened by someone','Server: slow response',
  // Server permission, merge and branches prototype scaffolding.
  'Server: token cannot merge','Server: pull request changed','Server: merge refused by protection',
  'Server: role downgraded to read','Server: branch delete refused','Server: token cannot close issues',
  'Server: issue changed','Server: issue update refused','Server: branch changed',
  'Server: branch list refreshed','Server: counts unavailable',
  'Server: token cannot create issues','Server: issues disabled','Server: issue title rejected',
  'Issue: template unreadable',
  'Pictures: hide','Pictures: show','Pictures: fail to load',
  'Toggle slice 5 availability',
];

await inChrome(async ({open,size,ev,key,call,errors})=>{
  const fresh=async()=>{await open(file,'?theme=latte');await installLiveRegions(ev);};
  const text=selector=>visibleText(ev,selector);
  const announced=async(label,...expected)=>{
    const entries=await readLiveRegions(ev);
    // Deleting a branch or reopening the workspace can also update the rail count.
    const counts=entries.filter(entry=>entry.id==='ref-count');
    if(counts.length){
      assert.equal(counts.length,1,`${label}: no repeated ref count`);
      assert.match(counts[0].text,/^\d+ refs?$/);
      assertPoliteAnnouncements(counts,[counts[0].text],label);
    }
    assertPoliteAnnouncements(entries.filter(entry=>entry.id!=='ref-count'),expected,label);
  };
  const rememberFocus=()=>ev(()=>{window.beforeEventFocus=document.activeElement;});
  const keptFocus=async label=>assert.ok(await ev(()=>document.activeElement===window.beforeEventFocus),`${label}: focus is unchanged`);
  const closeDialogWithKey=async (selector,closingKey='Escape')=>{
    // Native dialog `close` handlers restore focus asynchronously.
    await ev(selector=>{
      window.dialogClosed=false;
      document.querySelector(selector).addEventListener('close',()=>{window.dialogClosed=true;},{once:true});
    },selector);
    await key(closingKey);
    await waitFor(ev,()=>window.dialogClosed,`${selector} close event from ${closingKey}`);
  };
  const act=async index=>{
    await clearLiveRegions(ev);
    await demoEvent(ev,labels[index]);
    assert.equal(await ev(()=>document.activeElement.id),'demo-events',`${labels[index]}: no focus move after the menu returns focus`);
  };
  const staged=async()=>shownCount(await text('#index-summary'),'staged hunk');
  const changes=async()=>shownCount(await text('#file-summary'),'changed file');
  const history=async()=>shownCount(await text('#history-count'),'commit');
  const selected=()=>ev(()=>({
    revision:document.querySelector('#revisions [aria-pressed=true]').closest('li').dataset.revision,
    file:document.querySelector('#files [aria-pressed=true]')?.title,
  }));
  await size(1440,900);await fresh();
  assert.ok(await visible(ev,`.statusbar ${workbenchDemo}[aria-haspopup=menu]`));
  assert.equal(await text(workbenchDemo),'Demo events');
  await focus(ev,workbenchDemo);await key('Enter');
  assert.deepEqual(await demoItems(ev,workbenchDemo),labels);
  await key('ArrowDown');assert.equal(await ev(()=>document.activeElement.innerText),labels[1]);
  await key('Escape');assert.equal(await ev(()=>document.activeElement.id),'demo-events');
  assert.equal(await visible(ev,'#demo-menu'),false);
  await mouseClick(ev,call,'#open-palette');await typeText(ev,call,'#command-query','Demo:');
  assert.deepEqual(await ev(()=>[...document.querySelectorAll('#command-list [role=option] strong')].map(e=>e.innerText)),
    labels.map(label=>`Demo: ${label}`));
  await closeDialogWithKey('#palette');

  await click(ev,'#revisions li[data-revision]:not([data-revision=working]) button');
  const selection=await selected(), commits=await history(), branch=await text('#stage-target');
  const head=()=>ev(()=>{
    const row=document.querySelector('#revisions li:not([data-revision=working])');
    return {sha:row.dataset.revision,chips:[...row.querySelectorAll('[data-ref-chip]')].map(e=>e.innerText)};
  });
  const previousHead=await head();
  await focus(ev,workbenchDemo);await key('Enter');
  assert.equal(await ev(()=>document.activeElement.innerText),labels[0]);
  await clearLiveRegions(ev);
  await ev(()=>{
    window.eventFocus=[];
    document.addEventListener('focusin',event=>window.eventFocus.push(event.target.id));
  });
  await key('Enter');
  assert.deepEqual(await ev(()=>window.eventFocus),['demo-events'],'the only focus move is the menu returning focus to its button');
  await announced(labels[0],'New commit on feature/course-progress');
  assert.equal(await history(),commits+1);
  assert.deepEqual(await selected(),selection);
  assert.equal(await text('#stage-target'),branch);
  assert.notEqual((await head()).sha,previousHead.sha);
  assert.ok((await head()).chips.includes(branch),'new head carries the checked-out branch chip');
  console.log('PASS: keyboard Demo events and matching palette commands; terminal commit advances the branch and keeps selection and focus');

  const ref='Local branches/release/1.8', tag='Tags/v1.8.0-rc1';
  const chip=key=>`#revisions [data-ref-chip="${key}"]`;
  const tree=`#ref-tree button[data-ref="${ref}"]`;
  assert.ok(await visible(ev,tree)&&await visible(ev,chip(ref))&&await visible(ev,chip(tag)));
  await click(ev,tree);
  assert.match(await text('#inspection-label'),/Inspecting release\/1\.8/);
  await act(1);
  await announced(labels[1],'release/1.8 was deleted outside EvolGit. Showing all refs.');
  assert.equal(await visible(ev,tree),false);
  assert.equal(await visible(ev,chip(ref)),false);
  assert.ok(await visible(ev,chip(tag)),'the tag on the same commit remains');
  assert.equal(await ev(()=>document.querySelector('#history-filter').selectedOptions[0].label),'All visible refs');
  assert.match(await text('#feedback'),/release\/1\.8 was deleted outside EvolGit.*Showing all refs/);
  console.log('PASS: terminal branch deletion removes the tree row and graph chip, keeps the tag and falls back from the inspected branch');

  await fresh();
  const initialChanges=await changes();
  await ev(()=>{
    const files=document.querySelector('#files');
    window.fileUpdates=[];
    new MutationObserver(records=>window.fileUpdates.push({
      count:files.children.length,replacements:records.filter(record=>record.target===files).length,
    })).observe(files,{childList:true,subtree:true,characterData:true,attributes:true});
  });
  await act(2);
  assert.equal(await text('#burst-status'),'Updating…');
  await announced('Burst started','Updating…');
  assert.equal(await changes(),initialChanges,'no partial update during the burst');
  await focus(ev,'#file-0');await rememberFocus();
  await waitFor(ev,()=>!document.querySelector('#burst-status').getClientRects().length,'burst to finish');
  await keptFocus('Background burst refresh');
  const finalChanges=await changes();
  assert.equal(finalChanges,5);
  // The burst touches two existing files and adds files up to five total.
  // The fixture's untracked file is already present and is not changed.
  const touched=2+finalChanges-initialChanges;
  const burstMessage=`${touched} files changed in the working tree`;
  await announced('Full burst','Updating…',burstMessage);
  const updates=await ev(()=>window.fileUpdates);
  assert.deepEqual(updates.map(update=>update.count),[finalChanges],`one coalesced file-list update: ${JSON.stringify(updates)}`);
  const replacements=updates.reduce((sum,update)=>sum+update.replacements,0);
  assert.ok(replacements>0&&replacements<=6,`expected a handful of file-list mutations, got ${replacements}`);
  assert.equal(await text('#outside-updates'),`Updated outside EvolGit · ${touched} changes`);
  await focus(ev,'#outside-updates');await key('Enter');
  assert.deepEqual(await ev(()=>[...document.querySelectorAll('#outside-list li')].map(li=>li.innerText)),
    [burstMessage,'Coalesced 40 file events into one update']);
  assert.equal(await ev(()=>document.activeElement.id),'dismiss-updates');
  assert.equal(await text('#dismiss-updates'),'Dismiss');
  await key('Escape');assert.equal(await ev(()=>document.activeElement.id),'outside-updates');
  assert.equal(await visible(ev,'#outside-details'),false);
  assert.equal(await ev(()=>[...document.querySelectorAll('#files .update-badge')]
    .filter(badge=>badge.getClientRects().length).length),touched,'only touched files are marked');
  await key('Enter');await key('Enter');
  assert.equal(await visible(ev,'#outside-updates'),false);
  assert.equal(await visible(ev,'#repo-workspace .update-badge:not([hidden])'),false);
  console.log(`PASS: burst updates ${initialChanges} → ${finalChanges} files once (${replacements} direct file-list mutations); details, Escape and Dismiss work`);

  for(const [name,selector] of [['file','#stage-file'],['hunk','#stage-0']]){
    await fresh();
    const before=await staged(), button=await text(selector), diff=await text('#diff');
    assert.match(button,/^Stage/);
    await act(3);
    await announced(labels[3],'Demo: The next stage will find a file changed on disk.');
    const filename=await text('#diff-file');
    await clearLiveRegions(ev);await focus(ev,selector);await rememberFocus();
    await key('Enter');
    await keptFocus(`Drift before staging ${name}`);
    await announced(`Drift before staging ${name}`,
      `${filename} changed on disk after this diff was shown. The diff was refreshed. Review it, then stage again.`);
    assert.equal(await staged(),before,`stale ${name} is not staged`);
    assert.equal(await text(selector),button);
    assert.notEqual(await text('#diff'),diff,'the diff was refreshed');
    assert.match(await text('#write-message'),/changed on disk after this diff was shown.*Review it, then stage again/);
    assert.equal(await text('#diff .update-badge'),'Changed');
    await clearLiveRegions(ev);await click(ev,selector);
    assert.equal(await staged(),before,`early ${name} staging is inert`);
    await announced(`Early stage ${name}`);
    await wait(ev,650);await click(ev,selector);
    assert.ok(await staged()>before,`reviewed ${name} is staged after the cooldown`);
    assert.match(await text(selector),/^Unstage/);
  }
  console.log('PASS: drift blocks both stale file and hunk staging, marks the refreshed diff, and lets the reviewed write through');

  for(const clears of [true,false]){
    await fresh();
    const before=await staged();
    await act(clears?4:5);
    await announced('Demo lock setup',clears?'Demo: Git will be busy on the next write.':'Demo: Git will stay busy on the next write.');
    await clearLiveRegions(ev);await focus(ev,'#stage-file');await rememberFocus();
    const locked='Another Git process is using this repository (index.lock).';
    const attempts=clears?[1,2]:[1,2,3,4,5];
    const retries=attempts.map(n=>`${locked} Retrying… attempt ${n} of 5`);
    const filename=await text('#diff-file');
    await key('Enter');
    assert.match(await text('#write-message'),/Retrying… attempt 1 of 5/);
    assert.equal(await staged(),before,'write is pending while Git holds the lock');
    if(clears){
      await waitFor(ev,()=>document.querySelector('#stage-file').innerText==='Unstage file','write after retries');
      await announced('Cleared Git lock',...retries,`Staged file · ${filename} (fixture)`);
      await keptFocus('Background write after retries');
    }else{
      await waitFor(ev,()=>document.querySelector('#write-message').innerText.includes('Still busy'),'Still busy');
      await announced('Persistent Git lock',...retries,`${locked} Still busy`);
      await keptFocus('Background retries exhausted');
      assert.equal(await staged(),before,'the failed write did not stage');
      assert.equal(await text('#retry-write'),'Retry');assert.equal(await text('#show-lock-details'),'Details');
      await click(ev,'#show-lock-details');
      const details=await text('#lock-details');
      assert.match(details,/\.git\/index\.lock.*EvolGit never deletes this file/);
      await clearLiveRegions(ev);await click(ev,'#retry-write');
      assert.equal(await staged(),before,'early Retry does not stage after lock exhaustion');
      assert.match(await text('#write-message'),/Still busy/);
      await announced('Early Retry after persistent lock');
      await wait(ev,650);await click(ev,'#retry-write');
    }
    assert.ok(await staged()>before,'the write stages once the lock clears or a delayed Retry is used');
    assert.match(await text('#stage-file'),/^Unstage/);
    console.log(`PASS: busy ${clears?'clears and applies the write':'exhausts retries, explains the lock and Retry applies the write'} (attempts ${attempts.join(', ')})`);
  }

  await size(1024,640);await fresh();
  const tabs=()=>ev(()=>[...document.querySelectorAll('#repo-tabs [role=tab]')].map(tab=>({
    id:tab.id,name:tab.querySelector('strong').innerText,text:tab.innerText,selected:tab.getAttribute('aria-selected')==='true',
    warning:tab.querySelector('svg use')?.getAttribute('href')==='#i-alert'&&!!tab.querySelector('svg').getClientRects().length,
  })));
  const initialTabs=await tabs(), active=initialTabs.find(tab=>tab.selected), other=initialTabs.find(tab=>!tab.selected);
  assert.ok(active&&other);
  const snapshot=async()=>[await selected(),await changes(),await history(),await staged()];
  await click(ev,`#${other.id}`);const otherBefore=await snapshot();
  await click(ev,`#${active.id}`);
  const repoPath=await text('#rail-path');
  await click(ev,'#open-repository');
  const recentEnvironment=await ev(name=>{
    const row=[...document.querySelectorAll('#recent-repositories button')].find(row=>row.querySelector('strong').innerText===name);
    return row.querySelector('strong + span').innerText;
  },active.name);
  await closeDialogWithKey('#open-repository-dialog');
  await act(6);
  // The missing-repository warning has a visual alert icon, but #feedback
  // remains role=status (polite), including for an unsuccessful Retry.
  await announced(labels[6],`${active.name} · Repository not found`);
  const missingTabs=await tabs();
  assert.deepEqual(missingTabs.filter(tab=>/Not found/.test(tab.text)||tab.warning).map(tab=>tab.id),[active.id]);
  assert.equal(missingTabs.find(tab=>tab.selected).warning,true);
  assert.match(missingTabs.find(tab=>tab.selected).text,/Not found/);
  assert.match(await text('#repo-missing'),/Repository not found.*Repository.*Environment.*Path.*Last seen/);
  assert.equal(await text('#missing-name'),active.name);
  assert.equal(await text('#missing-environment'),recentEnvironment);
  assert.equal(await text('#missing-path'),repoPath);
  assert.ok(await text('#missing-last-seen'));
  assert.match(await text('#missing-write-reason'),/Stage, unstage and commit are unavailable/);
  assert.equal(await visible(ev,'#stage-file'),false);
  await clearLiveRegions(ev);await focus(ev,'#retry-repository');await rememberFocus();await key('Enter');
  await announced('Retry missing repository','Still not found');
  await keptFocus('Retry while still missing');
  assert.equal(await text('#feedback'),'Still not found');
  await focus(ev,'#locate-repository');await key('Enter');
  const locate=await ev(name=>{
    const row=[...document.querySelectorAll('#recent-repositories button')].find(row=>row.querySelector('strong').innerText===name);
    return {modal:document.querySelector('#open-repository-dialog').matches(':modal'),
      env:document.querySelector('#open-environment').selectedOptions[0].label,path:document.querySelector('#open-path').value,
      recent:row.innerText,disabled:row.disabled};
  },active.name);
  assert.deepEqual([locate.modal,locate.env,locate.path,locate.disabled],[true,recentEnvironment,repoPath.replace(/[/\\][^/\\]+$/,''),true]);
  assert.match(locate.recent,/Not found/);await closeDialogWithKey('#open-repository-dialog');
  await focus(ev,'#close-missing-repository');await key('Enter');
  assert.match(await text('#close-repository-dialog'),/Nothing is deleted because the folder is already gone/);
  await closeDialogWithKey('#close-repository-dialog');
  await click(ev,'#clone-repository');assert.ok(await visible(ev,'#clone-repository-dialog'));await closeDialogWithKey('#clone-repository-dialog');
  const settingsHref=await ev(()=>{
    const link=document.querySelector('#settings-link');
    link.addEventListener('click',event=>event.preventDefault(),{once:true});
    link.click();
    return link.href;
  });
  assert.equal(settingsHref,`${boardURL('02-settings.html')}?theme=latte`);
  await click(ev,'#notifications-button');assert.ok(await visible(ev,'#notifications-dialog'));await closeDialogWithKey('#notifications-dialog');
  await click(ev,'#open-palette');await enter(ev,'#command-query','Git:');
  const writes=await ev(()=>[...document.querySelectorAll('#command-list [role=option]')].map(option=>({
    name:option.querySelector('strong').innerText,disabled:option.getAttribute('aria-disabled'),text:option.innerText,
  })));
  for(const label of ['Stage File','Stage Hunk','Unstage File','Unstage Hunk','Commit staged changes']){
    const row=writes.find(({name})=>name===`Git: ${label}`);
    assert.ok(row&&row.disabled==='true'&&row.text.includes('The folder is missing'),label);
  }
  await closeDialogWithKey('#palette');
  await click(ev,`#${other.id}`);assert.deepEqual(await snapshot(),otherBefore);
  assert.equal(await visible(ev,'#repo-missing'),false);
  await click(ev,`#${active.id}`);assert.ok(await visible(ev,'#repo-missing'));
  await act(7);
  await announced(labels[7],'Folder is back · Retry to reopen the repository.');
  // Keep focus on Demo events here; a keyboard Retry moves focus intentionally
  // when its button disappears, independently of the restoration announcement.
  await clearLiveRegions(ev);await rememberFocus();await click(ev,'#retry-repository');
  await announced('Retry after folder returns',`${active.name} restored`);
  await keptFocus('Repository restored');
  assert.match(await text('#feedback'),/restored/);
  assert.equal(await visible(ev,'#repo-missing'),false);
  assert.deepEqual(await tabs(),initialTabs);
  console.log('PASS: only the missing tab is marked; Retry, Locate, close confirmation and restoration work without disrupting other tabs or global controls');

  assert.equal(await visible(ev,'#limited-watch'),false,'a normal repository has no limited-watching chip');
  const watchChip=async reason=>{
    assert.equal(await text('#limited-watch'),'Auto-refresh limited · checks every 10 s');
    await focus(ev,'#limited-watch');await key('Enter');
    assert.match(await text('#limited-reason'),reason);
    const href=new URL(await ev(()=>document.querySelector('#limited-details a').href));
    assert.ok(href.pathname.endsWith('/02-settings.html'));assert.equal(href.hash,'#git');assert.equal(href.searchParams.get('theme'),'latte');
    await key('Escape');assert.equal(await ev(()=>document.activeElement.id),'limited-watch');
  };
  await act(8);
  await announced(labels[8],'Auto-refresh limited · checks every 10 s. This repository is on a network drive, which may not report file changes.');
  await watchChip(/network drive/);
  await act(9);
  await announced(labels[9],'Auto-refresh limited · checks every 10 s. There are too many files to watch on this system.');
  await watchChip(/too many files to watch/);
  await click(ev,`#${other.id}`);assert.equal(await visible(ev,'#limited-watch'),false);
  assert.deepEqual(await snapshot(),otherBefore);
  await click(ev,'#open-repository');await enter(ev,'#open-environment','ubuntu','change');await click(ev,'#open-browse');
  await ev(()=>{
    const mounted=[...document.querySelectorAll('#open-folders button')].find(row=>row.innerText.startsWith('/mnt/c/'));
    if(!mounted)throw Error('expected a /mnt/c repository in Browse');
    mounted.click();
  });
  const mountPath=await ev(()=>document.querySelector('#open-path').value);
  assert.match(mountPath,/^\/mnt\/c\//);await closeDialogWithKey('#open-repository-dialog','Enter');
  assert.equal(await text('#rail-path'),mountPath);
  assert.ok((await tabs()).some(tab=>tab.selected&&!initialTabs.some(initial=>initial.id===tab.id)));
  await watchChip(/WSL cannot reliably watch changes on Windows drives/);
  const newHistory=await history();
  await focus(ev,'#diff');await click(ev,'#open-palette');await enter(ev,'#command-query',`Demo: ${labels[0]}`);
  await key('ArrowDown');await closeDialogWithKey('#palette','Enter');
  assert.equal(await ev(()=>document.activeElement.id),'diff','the palette restores focus before returning to the diff');
  assert.equal(await history(),newHistory+1,'the palette runs the demo on the newly opened repository');
  await click(ev,`#${other.id}`);assert.deepEqual(await snapshot(),otherBefore);
  console.log('PASS: limited watching explains network, watch limit and /mnt/c; themed Settings link, new-tab demo and per-tab isolation');

  const beforeRefresh=await snapshot();
  await focus(ev,'#refresh-repository');await rememberFocus();await clearLiveRegions(ev);await key('Enter');
  await announced('Refresh button','Refreshed · no changes');
  await keptFocus('Refresh button');
  await clearLiveRegions(ev);await press(call,'F5','F5',116);
  await announced('F5','Refreshed · no changes');
  await keptFocus('F5');
  assert.deepEqual(await snapshot(),beforeRefresh);
  console.log('PASS: Refresh and F5 announce without reloading or changing selection');

  await open(boardURL('02-settings.html'),'?theme=latte#keyboard');
  const shortcut=await ev(()=>[...document.querySelectorAll('dt')].find(row=>
    row.getClientRects().length&&row.innerText==='Commit staged changes (opens the commit editor)')?.nextElementSibling.innerText);
  assert.equal(shortcut,'Ctrl+Enter');
  assert.deepEqual(errors,[]);
});
