import assert from 'node:assert/strict';
import {inChrome} from '../lib/browser.mjs';
import {boardURL,focus,mouseClick,press,settleScroll,stashRows,wait,waitFor} from '../lib/helpers.mjs';
import {demoEvent,visible,visibleText} from '../lib/demo-events.mjs';
import {assertPoliteAnnouncements,clearLiveRegions,installLiveRegions,readLiveRegions} from '../lib/live-regions.mjs';

const file=boardURL('01-workbench.html');
const openStash='#stash-open', composer='#stash-composer', message='#stash-message', submit='#stash-submit';
const untracked='#stash-include-untracked', keep='#stash-keep-staged', staged='#stash-only-staged';
const branch='#stash-branch-name', create='#stash-create-branch', query='#command-query';
const pop='#stash-pop', apply='#stash-apply', drop='#stash-drop', confirmation='#stash-drop-confirm';
const group='#stashes-summary', feedback='#feedback';
const first='Polish progress badges', second='WIP on main', third='Trace expired sessions';
const draft="fix: it's WIP", quoted=String.raw`-m 'fix: it'\''s WIP'`;
const push='git stash push';

await inChrome(async ({open,size,ev,key,call,errors})=>{
  const failures=[];
  const scenario=async(label,test,width=1440,height=900)=>{
    await size(width,height);
    await open(file,'?theme=evolgit');
    await installLiveRegions(ev);
    try {
      await noHidden('initial');
      await test();
      await noHidden(label);
      console.log(`PASS: ${label}`);
    } catch(error) {
      failures.push(label);
      console.error(`FAIL: ${label}\n${error.stack}`);
    }
  };
  const text=selector=>visibleText(ev,selector);
  const active=()=>ev(()=>`#${document.activeElement.id}`);
  const value=selector=>ev(selector=>document.querySelector(selector).value,selector);
  const checked=selector=>ev(selector=>document.querySelector(selector).checked,selector);
  const enabled=selector=>ev(selector=>{
    const el=document.querySelector(selector);
    return !!el?.getClientRects().length&&!el.matches(':disabled,[aria-disabled=true]');
  },selector);
  const expectText=async(selector,expected)=>assert.equal(await text(selector),expected,selector);
  const waitText=(selector,expected)=>waitFor(ev,(selector,expected)=>{
    const el=document.querySelector(selector);
    return !!el?.getClientRects().length&&el.innerText.replace(/\s+/g,' ').trim()===expected;
  },`${selector} to show ${expected}`,selector,expected);
  const focusOn=selector=>waitFor(ev,selector=>document.activeElement.matches(selector),`focus on ${selector}`,selector);
  const activate=async selector=>{await focus(ev,selector);assert.equal(await ev(selector=>document.activeElement.matches(selector),selector),true,`${selector} accepts focus`);await key('Enter');};
  const toggle=async selector=>{await focus(ev,selector);await focusOn(selector);await press(call,' ','Space',32);};
  const type=async(selector,input)=>{
    assert.equal(await active(),selector);
    await press(call,'a','KeyA',65,2);
    await call('Input.insertText',{text:input});
    assert.equal(await value(selector),input);
  };
  const openComposer=async()=>{await mouseClick(ev,call,openStash);await focusOn(message);await settleScroll(ev,message);};
  const shortcut=()=>press(call,'S','KeyS',83,10);
  const noHidden=async label=>assert.deepEqual(await ev(()=>[...document.querySelectorAll('[hidden]')]
    .filter(el=>el.getClientRects().length).map(el=>el.id||el.localName)),[],`${label}: elements with [hidden] must not render`);
  const titles=()=>ev(selector=>[...document.querySelectorAll(selector)].filter(row=>row.getClientRects().length)
    .map(row=>row.querySelector('strong').innerText.trim()),stashRows);
  const count=async expected=>{
    await expectText(group,`Stashes ${expected}`);
    assert.equal((await titles()).length,expected,'rendered stash rows');
  };
  const select=async title=>{
    const rows=await titles(), index=rows.indexOf(title);
    assert.ok(index>=0,`${title} is listed in ${rows.join(', ')}`);
    await activate(`${stashRows}:nth-child(${index+1}) > button.location`);
    await expectText('#detail-heading',title);
    await noHidden(`stash detail: ${title}`);
  };
  const tab=async(index,name)=>{
    await activate(`#repo-tab-${index}`);
    await expectText('#repo-tabs [aria-selected=true] strong',name);
  };
  const workbench=()=>tab(0,'evolcampus-web');
  const api=()=>tab(1,'evolcampus-api');
  const working=async expected=>{
    await expectText('#detail-heading','Working tree');
    if(expected===0)await expectText('#file-summary','No local changes');
    else assert.match(await text('#file-summary'),new RegExp(`^${expected} changed ${expected===1?'file':'files'}\\b`));
  };
  const assertFile=(index,name)=>expectText(`#file-${index} strong`,name);
  const preview=expected=>expectText('#stash-command',expected);
  const detailPreview=expected=>expectText('#stash-detail-command',expected);
  const published=async(label,expected,id='feedback')=>{
    const entries=await readLiveRegions(ev);
    assertPoliteAnnouncements(entries,expected,label);
    assert.deepEqual([...new Set(entries.map(entry=>entry.id))],[id],`${label}: existing live region`);
  };
  const outcome=async(selector,expected)=>{
    await clearLiveRegions(ev);
    await activate(selector);
    await waitText(feedback,expected);
    await published(expected,[expected]);
    await noHidden(expected);
  };

  await scenario('repository-wide stash fixtures and empty repositories',async()=>{
    await expectText('#repo-tabs [aria-selected=true] strong','evolcampus-web');
    await count(3);
    const note='Shared by all worktrees of this repository';
    assert.equal((await text('#stashes-group')).split(note).length-1,1);
    assert.deepEqual(await ev(selector=>[...document.querySelectorAll(selector)].filter(row=>row.getClientRects().length)
      .map(row=>Array.from(row.querySelectorAll('.location strong,.location .ref,.location .meta'),el=>el.innerText.trim())),stashRows),[
      [first,'On feature/course-progress','23 min ago · 3 files'],
      [second,'On main','2 h ago · 1 file'],
      [third,'On hotfix/session-timeout','1 day ago · 2 files'],
    ]);
    await api();await count(0);await expectText('#stashes-empty','No stashes');
    await noHidden('empty API stash list');
    await activate('#open-repository');
    const recent=await ev(()=>[...document.querySelectorAll('#recent-repositories li')]
      .findIndex(li=>li.getClientRects().length&&li.querySelector('strong')?.innerText==='evolcampus-docs'));
    assert.ok(recent>=0,'evolcampus-docs must be available in Recent');
    await activate(`#recent-repositories li:nth-child(${recent+1}) button`);
    await expectText('#repo-tabs [aria-selected=true] strong','evolcampus-docs');
    await count(0);await expectText('#stashes-empty','No stashes');
  });

  await scenario('composer keyboard and mouse, preserved draft, flags, and an all-files stash',async()=>{
    await expectText(openStash,'Stash changes…');
    await openComposer();
    await preview(push);await expectText(submit,'Stash · 2 files');
    assert.equal(await value(message),'','WIP is a placeholder, not a prefilled message');
    await type(message,draft);await preview(`${push} ${quoted}`);
    await key('Escape');await focusOn(openStash);
    assert.equal(await visible(ev,composer),false);
    await shortcut();await focusOn(message);assert.equal(await value(message),draft);
    await toggle(keep);await preview(`${push} -k ${quoted}`);
    assert.equal(await enabled(staged),false);
    await expectText('#stash-option-reason','Staged only is unavailable while keeping staged changes.');
    await noHidden('keep staged');
    await toggle(keep);await toggle(staged);await preview(`${push} -S ${quoted}`);
    for(const option of [keep,untracked])assert.equal(await enabled(option),false,option);
    await expectText('#stash-option-reason','Staged only cannot be combined with keeping staged changes or including untracked files.');
    await noHidden('only staged');
    await toggle(staged);await toggle(untracked);await preview(`${push} -u ${quoted}`);
    await expectText(submit,'Stash · 3 files');assert.equal(await enabled(submit),true);
    await outcome(submit,'Stashed 3 files · stash@{0}');
    await count(4);assert.deepEqual(await titles(),[draft,first,second,third]);
    await working(0);assert.equal(await visible(ev,composer),false);
    await expectText('#stash-open-reason','No local changes to stash');
    // The opener still exposes the options; the write itself is disabled.
    await shortcut();await focusOn(message);
    assert.equal(await enabled(submit),false);
    await expectText('#stash-blocked','No local changes to stash');
  });

  await scenario('stashing tracked changes leaves an untracked-only tree with a visible remedy',async()=>{
    await openComposer();await outcome(submit,'Stashed 2 files · stash@{0}');
    await working(1);assert.match(await text('#files'),/Untracked/);
    await shortcut();await focusOn(message);
    assert.equal(await enabled(submit),false);
    await expectText('#stash-blocked','Only untracked files. Include untracked files to stash them.');
    await noHidden('untracked-only reason');
    await toggle(untracked);
    assert.equal(await visible(ev,'#stash-blocked'),false);
    assert.equal(await enabled(submit),true);await expectText(submit,'Stash · 1 file');
  });

  await scenario('stash detail describes origin, overlap, diff, and restore-index preview',async()=>{
    await select(first);
    await expectText('#stash-origin','On feature/course-progress');
    assert.match(await text('#detail-meta'),/^stash@\{0\} · /);
    const files=await ev(()=>[...document.querySelectorAll('#files li')].filter(row=>row.getClientRects().length)
      .map(row=>[row.querySelector('strong').innerText,row.querySelector('.delta').innerText.replace(/\s/g,'')]));
    assert.deepEqual(files,[['course-progress.ts','+1−1'],['progress-badge.css','+1−0'],['course-progress.md','+1−0']]);
    const diff=await text('#diff');
    assert.match(diff,/−\s*return percent === 100/);assert.match(diff,/\+\s*return percent >= 100/);
    for(const [selector,label] of [[pop,'Pop into feature/course-progress'],[apply,'Apply into feature/course-progress'],[drop,'Drop'],['#stash-branch','Create branch…']]){
      await expectText(selector,label);assert.equal(await enabled(selector),true,selector);
    }
    await expectText('#stash-overlap','Local changes overlap: src/features/progress/course-progress.ts — pop may conflict');
    await detailPreview('git stash pop stash@{0}');
    assert.equal(await checked('#stash-restore-index'),false);
    await toggle('#stash-restore-index');await detailPreview('git stash pop --index stash@{0}');
  });

  await scenario('pop restores three files and removes the entry',async()=>{
    // Stash the one overlapping file, then drop that setup stash so the
    // original fixture remains stash@{0} and restores three distinct files.
    await assertFile(0,'course-progress.ts');
    await activate('#stage-file');
    await openComposer();await type(message,'Pop setup');await toggle(staged);
    await outcome(submit,'Stashed 1 file · stash@{0}');
    await working(2);
    await select('Pop setup');await activate(drop);await activate('#stash-confirm-drop');
    await count(3);await select(first);
    await outcome(pop,'Popped stash@{0} · 3 files restored');
    await working(5);await count(2);assert.deepEqual(await titles(),[second,third]);
  });

  await scenario('drop names the entry and warns, cancel keeps it, and Undo restores it',async()=>{
    await select(first);await outcome(pop,'Popped stash@{0} · 3 files restored');
    await select(second);await activate(drop);
    await expectText('#stash-drop-title','Drop stash@{0} · WIP on main?');
    await expectText('#stash-drop-warning','This stash cannot be restored from EvolGit after you leave this screen');
    await noHidden('drop confirmation');await count(2);
    await activate('#stash-cancel-drop');
    assert.equal(await visible(ev,confirmation),false);await count(2);
    await expectText('#detail-heading',second);await focusOn(drop);
    await outcome(apply,'Applied stash@{0} · 1 file restored');
    await count(2);assert.deepEqual(await titles(),[second,third]);
    await activate(drop);await outcome('#stash-confirm-drop','Dropped stash@{0} · 81fc271');
    await count(1);assert.deepEqual(await titles(),[third]);
    await expectText('#undo-stash-drop','Undo');
    await outcome('#undo-stash-drop','Restored stash@{0} · WIP on main');
    await count(2);assert.deepEqual(await titles(),[second,third]);
    assert.equal(await visible(ev,'#undo-stash-drop'),false);
  });

  await scenario('conflicting pop keeps the stash and offers conflict resolution',async()=>{
    await select(first);
    await clearLiveRegions(ev);await demoEvent(ev,'Stash pop conflicts');
    await expectText(feedback,'Demo: The next stash pop or apply will conflict.');
    await published('conflict demo',['Demo: The next stash pop or apply will conflict.']);
    await outcome(pop,'Stash applied with conflicts · stash kept');
    assert.match(await text('#stash-conflicts'),/^Stash applied with conflicts · stash kept/);
    await count(3);assert.deepEqual(await titles(),[first,second,third]);
    await expectText('#detail-heading',first);
    await expectText('#stash-resolve-conflicts','Resolve conflicts');
    assert.equal(await ev(()=>new URL(document.querySelector('#stash-resolve-conflicts').href).pathname.split('/').at(-1)),'03-conflicts.html');
    await clearLiveRegions(ev);await activate(pop);
    await count(3);assert.deepEqual(await titles(),[first,second,third]);
    assert.match(await text('#stash-conflicts'),/^Stash applied with conflicts · stash kept/);
    assertPoliteAnnouncements(await readLiveRegions(ev),[],'early Pop after conflicts');
    await wait(ev,650);await outcome(pop,'Popped stash@{0} · 3 files restored');
    await count(2);assert.deepEqual(await titles(),[second,third]);
  });

  await scenario('branch form validates name and overlap; branch on a clean tree pops two files',async()=>{
    await select(first);await activate('#stash-branch');await focusOn(branch);
    const blocked=async reason=>{
      assert.equal(await enabled(create),false);
      await expectText('#stash-branch-reason',reason);
      await noHidden(reason);
    };
    await blocked('Enter a branch name');
    await type(branch,'bad name');await blocked('Invalid Git branch name');
    await detailPreview("git stash branch 'bad name' stash@{0}");
    await type(branch,'feature/badges');await blocked('Local changes overlap this stash. Stash or commit them first.');
    // Save the untracked file first so the two-file tracked stash is latest.
    await activate('#revision-0');
    await assertFile(2,'progress-checklist.md');await activate('#file-2');await activate('#stage-file');
    await shortcut();await focusOn(message);await toggle(staged);
    await outcome(submit,'Stashed 1 file · stash@{0}');await working(2);
    await shortcut();await focusOn(message);await type(message,'Tracked changes for badges');
    await outcome(submit,'Stashed 2 files · stash@{0}');await working(0);
    await select('Tracked changes for badges');await activate('#stash-branch');await type(branch,'feature/badges');
    assert.equal(await enabled(create),true);
    await count(5);
    await clearLiveRegions(ev);await activate(create);
    const created='Created feature/badges · Popped stash@{0} · 2 files restored';
    await waitText(feedback,created);
    const announcements=await readLiveRegions(ev);
    assertPoliteAnnouncements(announcements,[await text('#ref-count'),created],'branch from stash');
    assert.deepEqual(announcements.map(entry=>entry.id),['ref-count','feedback']);
    await expectText('#stage-target','feature/badges');await count(4);await working(2);
    assert.ok(!(await titles()).includes('Tracked changes for badges'));
  });

  const options='#command-list [role=option]';
  const expectSelection=async expected=>{
    const [selected,active]=await ev((options,query)=>[
      [...document.querySelectorAll(`${options}[aria-selected=true]`)].map(option=>
        [option.id,option.querySelector('strong').innerText,option.getAttribute('aria-disabled')]),
      document.querySelector(query).getAttribute('aria-activedescendant'),
    ],options,query);
    assert.deepEqual(selected,expected?[['command-0',expected,null]]:[],'only an available first result is selected');
    assert.equal(active,expected?'command-0':null,'active descendant matches result selection');
  };
  const openPalette=async (input,command,preselect=false)=>{
    await key('p',2);await focusOn(query);
    await expectSelection('View: Switch to Split Diff');
    await type(query,input);await expectText(`${options} strong`,command);
    await expectSelection(preselect?command:null);
    await noHidden(command);
  };
  for(const [input,command,target,result] of [
    ['stash changes','Git: Stash changes…',message],
    ['pop latest','Git: Pop latest stash',openStash,'Popped stash@{0} · 3 files restored'],
    ['apply latest','Git: Apply latest stash',apply,'Applied stash@{0} · 3 files restored'],
    ['show stashes','Git: Show stashes',group],
  ])await scenario(`keyboard palette: ${command}`,async()=>{
    const readOnly=target===group;
    await openPalette(input,command,readOnly);
    if(!readOnly){
      await key('Enter');await focusOn(query);await expectSelection(null);
      await key('ArrowDown');await expectSelection(command);
    }
    await clearLiveRegions(ev);await key('Enter');
    await focusOn(target);
    if(result){await waitText(feedback,result);await published(command,[result]);}
    if(readOnly)await count(3);
  });

  await scenario('empty repository palette shows No stashes for pop, apply, and show',async()=>{
    await api();
    for(const name of ['Pop latest stash','Apply latest stash','Show stashes']){
      await openPalette(name.toLowerCase(),`Git: ${name}`);
      assert.match(await text(options),/No stashes/);
      assert.equal(await enabled(options),false);
      await key('ArrowDown');await key('Enter');await focusOn(query);
      await key('Escape');await waitFor(ev,()=>!document.querySelector('#palette').open,'closed palette');
    }
    await count(0);
  });

  await scenario('stash drafts, flags, and selected entry are independent per repository tab',async()=>{
    await openComposer();await type(message,draft);await toggle(untracked);
    await api();await openComposer();await preview(push);assert.equal(await value(message),'');
    await type(message,'Saved API changes');
    const apiSubmit=await text(submit);
    const apiFiles=apiSubmit.match(/^Stash · (\d+ files?)$/)?.[1];assert.ok(apiFiles,apiSubmit);
    await outcome(submit,`Stashed ${apiFiles} · stash@{0}`);
    await select('Saved API changes');
    await shortcut();await focusOn(message);await type(message,'api draft');await toggle(keep);
    await workbench();
    assert.equal(await value(message),draft);assert.equal(await checked(untracked),true);assert.equal(await checked(keep),false);
    await preview(`${push} -u ${quoted}`);await noHidden('restored web draft');
    await select(first);
    await api();
    assert.ok(await visible(ev,composer),'API composer is still open');
    assert.equal(await value(message),'api draft');assert.equal(await checked(untracked),false);assert.equal(await checked(keep),true);
    await noHidden('restored API draft');
    await select('Saved API changes');
    await workbench();await expectText('#detail-heading',first);
    await api();await expectText('#detail-heading','Saved API changes');
  });

  await scenario('terminal demo removes a selected entry and reports one outside update',async()=>{
    await select(first);await clearLiveRegions(ev);await demoEvent(ev,'Stash changed in a terminal');
    await count(2);assert.deepEqual(await titles(),[second,third]);
    await expectText('#detail-heading',second);
    await expectText('#outside-updates','Updated outside EvolGit · 1 change');
    await published('terminal stash removal',[`Stash removed in a terminal · ${first}`],'external-announcement');
    await activate('#outside-updates');assert.match(await text('#outside-details'),/Stash removed in a terminal · Polish progress badges/);
  });

  await scenario('terminal demo adds one stash to an empty repository',async()=>{
    await api();await clearLiveRegions(ev);await demoEvent(ev,'Stash changed in a terminal');
    await count(1);assert.deepEqual(await titles(),['Review local changes']);
    assert.equal(await visible(ev,'#stashes-empty'),false);
    await published('terminal stash addition',['Stash added in a terminal · Review local changes'],'external-announcement');
  });

  await scenario('busy stash retries twice and writes once without losing the draft',async()=>{
    const demo='Demo: Git will be busy on the next stash write.';
    await clearLiveRegions(ev);await demoEvent(ev,'Git is busy during stash');
    await expectText(feedback,demo);await published('busy demo',[demo]);
    await openComposer();await type(message,draft);
    const retry=attempt=>`Another Git process is using this repository (index.lock). Retrying… attempt ${attempt} of 5`;
    await clearLiveRegions(ev);await activate(submit);
    await waitText('#write-message',retry(1));assert.equal(await enabled(submit),false);
    assert.equal(await value(message),draft);await count(3);await noHidden('pending stash retry');
    await waitText('#write-message',retry(2));
    const success='Stashed 2 files · stash@{0}';await waitText(feedback,success);
    assert.equal(await visible(ev,'#write-status'),false);assert.equal(await visible(ev,composer),false);
    await count(4);assert.deepEqual(await titles(),[draft,first,second,third]);
    const entries=await readLiveRegions(ev);
    assertPoliteAnnouncements(entries,[retry(1),retry(2),success],'busy stash');
    assert.deepEqual(entries.map(entry=>entry.id),['external-announcement','external-announcement','feedback']);
  });

  for(const [width,height] of [[1440,900],[1024,640]])await scenario(`stash composer fits at ${width}×${height}`,async()=>{
    await openComposer();await settleScroll(ev,composer);
    const geometry=await ev(()=>{
      const {top,right,bottom,left,width,height}=document.querySelector('#stash-composer').getBoundingClientRect();
      return {top,right,bottom,left,width,height,viewport:[innerWidth,innerHeight],
        scroll:document.documentElement.scrollWidth,diff:document.querySelector('#diff').getBoundingClientRect().height};
    });
    const [w,h]=geometry.viewport;
    assert.ok(geometry.scroll<=w,`horizontal overflow: ${JSON.stringify(geometry)}`);
    assert.ok(geometry.width>0&&geometry.height>0&&geometry.top>=0&&geometry.left>=0&&geometry.right<=w&&geometry.bottom<=h,
      `composer must be inside viewport: ${JSON.stringify(geometry)}`);
    if(width===1024)assert.ok(geometry.diff>=100,`diff height ${geometry.diff}px must be at least 100px`);
  },width,height);

  assert.deepEqual(errors,[]);
  assert.deepEqual(failures,[],'failing stash scenarios (see individual assertions above)');
});
