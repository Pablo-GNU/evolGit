import assert from 'node:assert/strict';
import {assertConfirmHints,atCooldownBoundary} from './activation-assertions.mjs';
import {inChrome} from '../lib/browser.mjs';
import {AXE,axeScan} from '../lib/axe.mjs';
import {activateServerControl,boardURL,controlAX,focus,mouseDemoEvent,openServerView,press,revealAndClick,settleScroll,typeText,wait,waitFor,waitForSettingsOverlay} from '../lib/helpers.mjs';
import {visible,visibleText} from '../lib/demo-events.mjs';
import {assertPoliteAnnouncements,clearLiveRegions,installLiveRegions,readLiveRegions} from '../lib/live-regions.mjs';
import {assertServerAction,readOnly,serverDemo,serverScenarios,workbench} from '../lib/server-actions.mjs';
import {permissionRows} from './permission-rows.mjs';

const menu='#app-menu:popover-open', item=cmd=>`${menu} [data-cmd="${cmd}"]`;
const commit='#revisions [data-revision=d2415bc] > button', chip='[data-ref-chip="Local branches/release/1.8"]';
const ref=name=>`#ref-tree [data-ref="Local branches/${name}"]`;
const providers=['open-on-provider','copy-link','copy-number'];
const pr=[...providers,'pr-approve','pr-request-changes','pr-comment','pr-merge','pr-close'];
const issue=[...providers,'issue-comment','issue-close'];
const textItems=['cut','copy','paste','select-all'];

await inChrome(async chrome=>{
  const {ev,call,open,size}=chrome, {run,finish}=serverScenarios(chrome);
  const click=s=>revealAndClick(ev,call,s);
  const text=s=>visibleText(ev,s);
  const key=(name,code=name,id,mods)=>press(call,name,code,id,mods);
  const escapeKey=()=>key('Escape','Escape',27);
  const focusIs=(s,doc=ev)=>waitFor(doc,s=>document.activeElement.matches(s),`focus on ${s}`,s);
  const closed=(doc=ev)=>waitFor(doc,s=>!document.querySelector(s),'app menu closed',menu);
  const view=(name,n)=>openServerView(ev,call,name,n);
  const listen=doc=>doc(()=>{
    const events=[];
    document.addEventListener('contextmenu',e=>events.push({trusted:e.isTrusted,prevented:e.defaultPrevented,kind:e.target.closest('[data-ctx]')?.dataset.ctx??null}));
    // Observe the browser event after the app sees it, not by calling the menu directly.
    document.documentElement.menuTestEvents=events;
  });
  const mouse=async(point,button,clickCount=1)=>{
    for(const type of ['mousePressed','mouseReleased'])await call('Input.dispatchMouseEvent',{...point,type,button,clickCount});
  };
  const point=async(s,doc,edge)=>{
    await doc(s=>document.querySelector(s).scrollIntoView({block:'nearest',inline:'nearest'}),s);
    await settleScroll(doc,s);
    return doc((s,edge)=>{
      const target=document.querySelector(s), r=target.getBoundingClientRect();
      let x=Math.floor((r.left+r.right)/2);
      if(edge==='left')x=Math.ceil(r.left+2);
      else if(edge==='right')x=Math.floor(r.right-2);
      // A scrolled row can be partly beneath a sticky header; choose a point the pointer can actually hit.
      const y=[Math.floor((r.top+r.bottom)/2),Math.floor(r.bottom-3),Math.ceil(r.top+3)].find(y=>target.contains(document.elementFromPoint(x,y)));
      if(y===undefined)throw Error(`Cannot right-click ${s} at x=${x}, ${JSON.stringify(r.toJSON())}`);
      return {x,y};
    },s,edge);
  };
  const right=async(s,kind,{doc=ev,offset={x:0,y:0},edge}={})=>{
    const before=await doc(()=>document.documentElement.menuTestEvents.length);
    const at=await point(s,doc,edge);await mouse({x:at.x+offset.x,y:at.y+offset.y},'right');
    assert.deepEqual(await doc(before=>document.documentElement.menuTestEvents.slice(before),before),[{trusted:true,prevented:true,kind}],s);
    return at;
  };
  const entries=(doc=ev)=>doc(menu=>[...document.querySelectorAll(`${menu} [data-cmd]`)].map(e=>({cmd:e.dataset.cmd,label:e.dataset.label,
    role:e.getAttribute('role'),disabled:e.getAttribute('aria-disabled')==='true',reason:e.querySelector('.app-menu-reason')?.innerText,
    description:e.getAttribute('aria-description')??undefined})),menu);
  const check=async(kind,commands,doc=ev)=>{
    const actual=await entries(doc);
    assert.deepEqual(actual.map(e=>e.cmd),commands,kind);
    assert.equal(await doc(menu=>document.querySelectorAll('#app-menu').length===1&&document.querySelector(menu)?.matches('[role=menu]'),menu),true);
    assert.equal(await doc(menu=>document.querySelector(menu).getAttribute('aria-label'),menu),kind);
    for(const e of actual){
      assert.match(e.role,/^menuitem(?:checkbox)?$/);assert.ok(e.label);
      assert.equal(e.reason,e.description,`${e.cmd}: visible and accessible reasons match`);
      assert.equal(e.disabled,Boolean(e.reason),`${e.cmd}: disabled has a reason`);
    }
  };
  const denial=async(cmd,reason)=>{
    const ax=await controlAX(call,item(cmd));assert.equal(ax.disabled,true);
    if(reason instanceof RegExp)assert.match(ax.description,reason);else assert.equal(ax.description,reason);
    const row=(await entries()).find(e=>e.cmd===cmd);assert.equal(row.reason,ax.description);
  };
  const clickCommand=async cmd=>{await click(item(cmd));await closed();};
  const heldEnter=async(cmd,cancel,confirm,opened)=>{
    const enter={key:'Enter',code:'Enter',windowsVirtualKeyCode:13};
    const down={...enter,type:'keyDown',text:'\r'};
    await focus(ev,item(cmd));await focusIs(item(cmd));
    await call('Input.dispatchKeyEvent',down);await closed();await focusIs(cancel);
    await opened?.();
    // Even if focus reaches Confirm before Enter is released, repeating the opener cannot confirm.
    await focus(ev,confirm);await focusIs(confirm);
    await call('Input.dispatchKeyEvent',{...down,autoRepeat:true});await focusIs(confirm);
    await focus(ev,cancel);await focusIs(cancel);
    await call('Input.dispatchKeyEvent',{...down,autoRepeat:true});
    assert.equal(await visible(ev,confirm),true,'held Enter on Cancel leaves the confirmation open');
    await call('Input.dispatchKeyEvent',{...enter,type:'keyUp'});
    await key('Enter','Enter',13);
    await waitFor(ev,s=>!document.querySelector(s)?.checkVisibility(),'fresh Enter on Cancel closes the confirmation',confirm);
  };
  const once=async (...messages)=>assertPoliteAnnouncements(await readLiveRegions(ev),messages,messages.join(' then '));
  const clipboard=()=>ev(()=>{
    // Isolate the browser boundary: never inspect or overwrite the user's clipboard with Copy/Paste.
    const sample={text:'',reads:0,writes:[]};
    Object.defineProperty(navigator,'clipboard',{value:{
      writeText:async text=>{sample.text=text;sample.writes.push(text);},
      readText:async()=>{sample.reads++;if(sample.deny)throw Error('Clipboard access denied');return sample.text;},
    }});
    document.documentElement.menuTestClipboard=sample;
  });
  const links=async expected=>{
    const actual=await ev(s=>{const a=document.querySelector(s);return [a.getAttribute('href'),a.target,a.rel];},item('open-on-provider'));
    assert.deepEqual(actual,[expected,'_blank','noopener noreferrer']);
  };

  await run('commit, repository tab, worktree, ref chip and ref tree open their own app menu',async()=>{
    await listen(ev);await clipboard();
    await right(`${commit} code`,'commit');
    const commands=(await entries()).map(e=>e.cmd);
    assert.deepEqual(commands.slice(0,3),['copy-commit-sha','copy-subject','open-on-provider']);
    assert.ok(commands.some(cmd=>cmd.startsWith('hide-ref')));assert.equal(commands.at(-1),'show-all-refs');
    await clearLiveRegions(ev);await clickCommand('copy-commit-sha');await once('Copied commit SHA');
    assert.deepEqual(await ev(()=>document.documentElement.menuTestClipboard.writes),['d2415bc']);await focusIs(commit);
    await ev(()=>{
      navigator.clipboard.writeText=async()=>{throw Error('Clipboard access denied');};
      document.execCommand=()=>false;
    });
    await right(`${commit} code`,'commit');await clearLiveRegions(ev);
    await clickCommand('copy-commit-sha');await once('Could not copy');await focusIs(commit);
    await right('#repo-tab-0','repository-tab');await check('Repository tab',['close-repository-tab','copy-path','show-in-file-manager']);
    await clearLiveRegions(ev);await clickCommand('show-in-file-manager');await once('Opened in the file manager');
    await right('#worktree-0','worktree');await check('Worktree',['copy-path','show-in-file-manager','open-worktree']);
    await clickCommand('open-worktree');await focusIs('#worktree-0');
    await right(chip,'ref-chip');
    await check('Ref chip',['hide-ref','hide-all-except','create-pull-request','show-all-refs','copy-name','open-on-provider','show-on-server']);
    await denial('show-all-refs','No hidden refs');
    await clearLiveRegions(ev);await clickCommand('hide-ref');await once(await text('#ref-count'),'Hid release/1.8');
    assert.equal(await visible(ev,chip),false);assert.match(await text(ref('release/1.8')),/Hidden/);
    await right(ref('release/1.8'),'ref-tree');
    await check('Ref tree',['show-ref','hide-all-except','create-pull-request','show-all-refs','copy-name','open-on-provider','show-on-server']);
    await clearLiveRegions(ev);await clickCommand('show-ref');await once(await text('#ref-count'),'Showing release/1.8');assert.equal(await visible(ev,chip),true);
    await right(ref('main'),'ref-tree');await denial('hide-ref',/^Checked out in /);
    await click(item('hide-ref'));assert.equal(await visible(ev,menu),true);assert.doesNotMatch(await text(ref('main')),/Hidden/);
    await escapeKey();await focusIs(ref('main'));
    await right('#ref-tree summary[data-ctx=ref-tree]','ref-tree');
    await check('Ref tree',['toggle-ref-group','show-all-refs']);
  });

  await run('changed file and hunk menus stage once and open guarded discard without changing the patch',async()=>{
    await listen(ev);
    const tree=()=>ev(()=>[...document.querySelectorAll('.file-head .file,.diff-rows')].map(e=>e.innerText));
    const file='#file-0', hunk='#hunk-0';
    await right(file,'changed-file');await check('Changed file',['stage-file','discard-file','copy-path','show-in-file-manager','open-in-editor']);
    await clearLiveRegions(ev);await clickCommand('stage-file');
    assert.match(await text('#stage-file'),/^Unstage file$/);
    await once('Staged file · course-progress.ts (fixture)');
    await right(file,'changed-file');assert.equal((await entries())[0].cmd,'unstage-file');
    const state=await tree();await clearLiveRegions(ev);await clickCommand('discard-file');
    assert.match(await text('#discard-question'),/^Discard.*course-progress\.ts/);await focusIs('#cancel-discard');
    assert.deepEqual(await tree(),state);assert.deepEqual(await readLiveRegions(ev),[]);
    const confirm=await point('#confirm-discard',ev);
    await mouse(confirm,'left');await mouse(confirm,'left',2);
    await assertConfirmHints(ev,2,'two early menu-opened Discard clicks');
    assert.equal(await visible(ev,'#discard-question'),true);
    assert.deepEqual(await tree(),state,'early Confirm cannot discard any changes');
    await click('#cancel-discard');
    assert.equal(await visible(ev,'#discard-question'),false,'pointer Cancel closes immediately');
    assert.deepEqual(await tree(),state);await assertConfirmHints(ev,2,'Cancel adds no hint');
    await right(hunk,'hunk');await check('Hunk',['unstage-hunk','discard-hunk']);
    await clearLiveRegions(ev);await clickCommand('unstage-hunk');await once('Unstaged hunk 1 · course-progress.ts (fixture)');
    await right(hunk,'hunk');await check('Hunk',['stage-hunk','discard-hunk']);
    const patch=await tree();await clearLiveRegions(ev);await key('End','End',35);await key('Enter','Enter',13);await closed();
    assert.match(await text('#discard-question'),/^Discard.*hunk 1.*course-progress\.ts/);await focusIs('#cancel-discard');
    assert.deepEqual(await tree(),patch);assert.deepEqual(await readLiveRegions(ev),[]);await escapeKey();
    await mouseDemoEvent(ev,call,'Agent edits files (burst)');
    await right(hunk,'hunk');await check('Hunk',['stage-hunk','discard-hunk']);
    assert.doesNotMatch(await text('#diff'),/Recheck this path after configuration changes/);
    // Let the pending update finish without any further menu interaction.
    await waitFor(ev,()=>document.querySelector('#diff')?.innerText.includes('Recheck this path after configuration changes.'),'the open hunk patch changes');
    assert.equal(await visible(ev,menu),false,'a changed hunk must close its stale menu');
    const updated=await tree();await right(hunk,'hunk');await clickCommand('discard-hunk');
    await wait(ev,650);await click('#confirm-discard');
    assert.equal(await visible(ev,'#discard-question'),false,'delayed pointer Confirm closes the review');
    assert.notDeepEqual(await tree(),updated,'delayed pointer Confirm discards the reviewed patch');
  });

  for(const lostKeyup of [false,true])await run(`changed file Discard confirms on first fresh Enter ${lostKeyup?'after a lost keyup':'after releasing held Enter'}`,async()=>{
    await listen(ev);
    const file='#file-0', confirm='#confirm-discard';
    const files=()=>ev(()=>[...document.querySelectorAll('#files .file strong')].map(e=>e.innerText));
    const before=await files();assert.equal(before.length,3);
    await right(file,'changed-file');await focus(ev,item('discard-file'));await focusIs(item('discard-file'));
    const enter={key:'Enter',code:'Enter',windowsVirtualKeyCode:13};
    const down={...enter,type:'keyDown',text:'\r'};
    await call('Input.dispatchKeyEvent',down);await closed();await focusIs('#cancel-discard');
    await focus(ev,confirm);await focusIs(confirm);
    await call('Input.dispatchKeyEvent',{...down,autoRepeat:true});
    assert.equal(await visible(ev,confirm),true,'Enter repeated on Confirm cannot discard');
    assert.deepEqual(await files(),before);
    assert.equal(await visible(ev,'#undo-discard'),false);
    if(lostKeyup)await wait(ev,750);
    else {
      await call('Input.dispatchKeyEvent',{...enter,type:'keyUp'});
      const cancel='#cancel-discard', space={key:' ',code:'Space',windowsVirtualKeyCode:32};
      await focus(ev,cancel);await focusIs(cancel);
      await call('Input.dispatchKeyEvent',{...space,type:'rawKeyDown'});
      await focus(ev,confirm);await focusIs(confirm);
      await call('Input.dispatchKeyEvent',{...space,type:'keyUp'});
      assert.equal(await visible(ev,confirm),true,'Space pressed on Cancel and released on Confirm leaves the review open');
      assert.deepEqual(await files(),before,'cross-target Space does not discard');
    }
    await key('Enter','Enter',13);
    assert.equal(await visible(ev,confirm),false);
    assert.deepEqual(await files(),before.slice(1),'fresh Enter discards only the reviewed file');
    assert.equal(await visible(ev,'#undo-discard'),true);
  });

  await run('stash and repository destructive entries only open the existing confirmation',async()=>{
    await listen(ev);await clipboard();
    const stashes=()=>ev(()=>[...document.querySelectorAll('#stashes-list [data-ctx=stash]')].map(e=>[e.id,e.getAttribute('title')]));
    const saved=await stashes(), first=`#${saved[0][0]}`;
    await right(first,'stash');await check('Stash',['pop','apply','drop','create-branch','copy-message']);
    await clearLiveRegions(ev);await clickCommand('copy-message');await once('Copied message');
    assert.equal(await ev(()=>document.documentElement.menuTestClipboard.writes.length),1);
    await right(first,'stash');await clearLiveRegions(ev);
    await heldEnter('drop','#stash-cancel-drop','#stash-confirm-drop');
    assert.equal(await visible(ev,'#stash-drop-confirm'),false);assert.deepEqual(await stashes(),saved);await once();
    const tabs=(await text('#repo-tabs'));await right('#repo-tab-0','repository-tab');await clearLiveRegions(ev);
    await heldEnter('close-repository-tab','#close-repository-cancel','#close-repository-confirm',async()=>{
      assert.equal(await text('#close-repository-title'),'Close evolcampus-web?');
    });
    assert.equal(await text('#repo-tabs'),tabs);assert.equal(await text('#rail-repo'),'evolcampus-web');await once();
    assert.equal(await visible(ev,'#close-repository-dialog[open]'),false);await focusIs('#repo-tab-0');
    await right('#repo-tab-0','repository-tab');
    const at=await point(item('close-repository-tab'),ev);
    await mouse(at,'left');await mouse(at,'left',2);await closed();
    assert.equal(await visible(ev,'#close-repository-dialog[open]'),true);await focusIs('#close-repository-cancel');
    assert.equal(await text('#repo-tabs'),tabs);
  });

  await run('PR row and detail share actions; merge and close only open their confirmation',async()=>{
    await listen(ev);await clipboard();await view('pulls',36);
    await right('#server-item-36','pull-request');await check('Pull request',pr);
    await links('https://github.com/evolcampus/evolcampus-web/pull/36');
    await clearLiveRegions(ev);await clickCommand('copy-number');await once('Copied number');
    assert.deepEqual(await ev(()=>document.documentElement.menuTestClipboard.writes),['36']);
    const before=await text('#view-pulls-count');
    for(const [target,kind,cmd,heading] of [
      ['#server-item-36','pull-request','pr-merge',/Merge.*#36/],
      ['#server-detail [data-ctx=pull-request-detail]','pull-request-detail','pr-close',/^Close #36 without merging\?$/],
    ]){
      await right(target,kind);await check(kind==='pull-request'?'Pull request':'Pull request detail',pr);
      await clickCommand(cmd);assert.match(await text('#server-action-heading'),heading);await focusIs('#server-action-cancel');
      assert.equal(await text('#view-pulls-count'),before);assert.equal(await text('#server-item-36 .server-mark'),'Open');
      await escapeKey();assert.equal(await visible(ev,'#server-action-heading'),false);
    }
    await activateServerControl(ev,call,'#server-item-38');
    const reason=await text('#server-pr-merge-reason');assert.match(reason,/Required checks are failing/);
    await right('#server-item-38','pull-request');
    await denial('pr-merge',reason);
    await click(item('pr-merge'));assert.equal(await visible(ev,menu),true);assert.equal(await visible(ev,'#server-action-heading'),false);
    await escapeKey();await right('#server-item-38','pull-request');
    await check('Pull request',[...providers,'open-worktree',...pr.slice(3)]);
    await clickCommand('open-worktree');assert.equal(await visible(ev,'#view-workspace[aria-selected=true]'),true);
    await focusIs('#worktree-2[aria-current=true]');assert.match(await text('#worktree-2'),/hotfix\/session-timeout/);
  });

  await run('issue row and detail share actions; closed issues offer Reopen, and a Read role blocks writes',async()=>{
    await listen(ev);await clipboard();await view('issues',39);
    await right('#server-item-39','issue');await check('Issue',issue);await links('https://github.com/evolcampus/evolcampus-web/issues/39');
    await clearLiveRegions(ev);await clickCommand('copy-link');await once('Copied link');
    assert.deepEqual(await ev(()=>document.documentElement.menuTestClipboard.writes),['https://github.com/evolcampus/evolcampus-web/issues/39']);
    const count=await text('#view-issues-count');
    await right('#server-detail [data-ctx=issue-detail]','issue-detail');await check('Issue detail',issue);
    await clearLiveRegions(ev);await heldEnter('issue-close','#server-action-cancel','#server-action-confirm',async()=>{
      assert.equal(await text('#server-action-heading'),'Close issue #39?');
    });
    assert.equal(await text('#server-item-39 .server-mark'),'Open');assert.equal(await text('#view-issues-count'),count);await once();
    await key('p','KeyP',80,2);await typeText(ev,call,'#command-query','Demo: Server: role downgraded to read');
    assert.equal(await text('#command-0 strong'),'Demo: Server: role downgraded to read');
    await key('ArrowDown','ArrowDown',40);await key('Enter','Enter',13);
    await right('#server-detail [data-ctx=issue-detail]','issue-detail');
    await denial('issue-comment',readOnly);await denial('issue-close',await text('#server-issue-close-reason'));
    await click(item('issue-close'));assert.equal(await visible(ev,'#server-action-heading'),false);assert.equal(await visible(ev,menu),true);
    await escapeKey();await activateServerControl(ev,call,'#server-states [data-filter=Closed]');
    const row='#server-list [data-ctx=issue]:has(.server-mark)';
    assert.equal(await text(`${row} .server-mark`),'Closed');await right(row,'issue');await check('Issue',[...providers,'issue-comment','issue-reopen']);
    await denial('issue-reopen',new RegExp(`^${readOnly}`));
  });

  await run('Create 410 denies issue writes in the controls, menus and Permissions for this repository only',async()=>{
    await listen(ev);await view('issues',39);const before=await text('#view-issues-count');
    const reason='Issues are disabled in this repository';
    await click('#issue-open');
    await waitFor(ev,()=>!document.querySelector('#issue-template-source').innerText.startsWith('Reading template'),'issue template loaded');
    await typeText(ev,call,'#issue-title','Issue creation returns 410');await serverDemo(ev,call,'issues disabled');
    await click('#issue-submit');assert.equal(await text('#issue-failure-message'),reason);await click('#issue-back');
    assert.equal(await text('#view-issues-count'),before);
    await assertServerAction(ev,call,'#issue-open',{name:'New issue…',disabled:true,reason});
    await click('#open-palette');await typeText(ev,call,'#command-query','Git: New issue…');
    assert.equal(await text('#command-0 strong'),'Git: New issue…');assert.equal(await text('#command-0 .meta'),reason);
    assert.equal((await controlAX(call,'#command-0')).disabled,true);await escapeKey();
    const denied=async(cmd,name)=>{
      await assertServerAction(ev,call,`#server-${cmd}`,{name,disabled:true,reason});
      await denial(cmd,reason);
    };
    await click('#server-item-39');await right('#server-item-39','issue');
    await denied('issue-comment','Comment…');await denied('issue-close','Close issue…');await escapeKey();
    await click('#server-states [data-filter=Closed]');
    const closedIssue='#server-list [data-ctx=issue]';await click(closedIssue);await right(closedIssue,'issue');
    await denied('issue-reopen','Reopen issue…');await escapeKey();
    await click('#open-permissions');
    const actions=['Create','Comment','Close','Reopen'];
    const states=async()=>{
      const rows=await permissionRows(ev,'Issues');
      return actions.map(name=>{const row=rows.find(row=>row.name===name);return row&&[row.state,row.reason];});
    };
    assert.deepEqual(await states(),actions.map(()=>['Denied',reason]));await click('#close-permissions');
    await click('#repo-tab-1');await view('issues',40);
    for(const control of ['#issue-open','#server-issue-comment','#server-issue-close'])assert.equal((await controlAX(call,control)).disabled,false,control);
    await right('#server-item-40','issue');
    for(const cmd of ['issue-comment','issue-close'])assert.equal((await controlAX(call,item(cmd))).disabled,false,cmd);
    await escapeKey();await click('#server-states [data-filter=Closed]');await click(closedIssue);await right(closedIssue,'issue');
    for(const control of ['#server-issue-reopen',item('issue-reopen')])assert.equal((await controlAX(call,control)).disabled,false,control);
    await escapeKey();await click('#open-permissions');
    for(const state of await states())assert.ok(state&&state[0]!=='Denied'&&state[1]!==reason);
  });

  await run('branch row and detail offer the same actions; deletion is guarded and default branch stays protected',async()=>{
    await listen(ev);await clipboard();await view('branches',1);
    await waitFor(ev,()=>document.querySelector('#branch-detail-1-create')?.checkVisibility(),'branch compare makes Create available');
    const count=await text('#view-branches-count'), title='#server-item-title';
    await right('#branch-item-1','branch');await check('Branch',['create-pull-request','delete-branch','copy-name','open-on-provider']);
    await links('https://github.com/evolcampus/evolcampus-web/tree/feature/course-progress');
    await clearLiveRegions(ev);await clickCommand('copy-name');await once('Copied name');
    assert.deepEqual(await ev(()=>document.documentElement.menuTestClipboard.writes),['feature/course-progress']);
    await right(title,'branch-detail');await check('Branch detail',['create-pull-request','delete-branch','copy-name','open-on-provider']);
    const danger=await point(item('delete-branch'),ev);
    await mouse(danger,'left');await mouse(danger,'left',2);await closed();
    assert.equal(await text('#branch-review-heading'),'Delete branch feature/course-progress on GitHub?');
    await focusIs('#branch-cancel');assert.equal(await text('#view-branches-count'),count);assert.equal(await visible(ev,'#branch-item-1'),true);
    await escapeKey();await focusIs(title);
    await right('#branch-item-0','branch');await check('Branch',['delete-branch','copy-name','open-on-provider']);
    await denial('delete-branch','The default branch cannot be deleted');
    await click(item('delete-branch'));assert.equal(await visible(ev,'#branch-review-heading'),false);assert.equal(await visible(ev,menu),true);
  });

  await run('Shift+F10, Menu key, arrows, Home/End, type-ahead, Escape, outside click, wheel and resize',async()=>{
    await listen(ev);await click('#repo-tab-0');await key('F10','F10',121,8);
    await check('Repository tab',['close-repository-tab','copy-path','show-in-file-manager']);
    await focusIs(item('close-repository-tab'));await key('ArrowUp','ArrowUp',38);await focusIs(item('show-in-file-manager'));
    const arrow={key:'ArrowDown',code:'ArrowDown',windowsVirtualKeyCode:40};
    await call('Input.dispatchKeyEvent',{...arrow,type:'rawKeyDown'});await focusIs(item('close-repository-tab'));
    await call('Input.dispatchKeyEvent',{...arrow,type:'rawKeyDown',autoRepeat:true});await focusIs(item('copy-path'));
    await call('Input.dispatchKeyEvent',{...arrow,type:'keyUp'});
    await key('End','End',35);await focusIs(item('show-in-file-manager'));await key('Home','Home',36);await focusIs(item('close-repository-tab'));
    await key('s','KeyS',83);await focusIs(item('show-in-file-manager'));
    await escapeKey();await closed();await focusIs('#repo-tab-0');
    await key('ContextMenu','ContextMenu',93);await focusIs(item('close-repository-tab'));
    await clearLiveRegions(ev);await click('#open-permissions');await closed();
    assert.equal(await visible(ev,'#permissions-dialog[open]'),false,'the outside click only dismisses the menu');
    await wait(ev,650); // The prior outside click must not shield this independent double-click.
    const staged=await text('#index-summary'), stageAll=await point('#stage-all',ev);
    await right('#repo-tab-0','repository-tab');
    await mouse(stageAll,'left');await mouse(stageAll,'left',2);await closed();
    assert.equal(await text('#index-summary'),staged,'an outside double-click must not stage anything');
    await once();
    await right('#repo-tab-0','repository-tab');
    const target=await point('#revisions',ev);
    const before=await ev(()=>document.querySelector('#revisions').scrollTop);
    await call('Input.dispatchMouseEvent',{type:'mouseWheel',...target,deltaX:0,deltaY:180});await closed();
    await waitFor(ev,before=>document.querySelector('#revisions').scrollTop>before,'history scrolled after wheel',before);
    await right('#repo-tab-0','repository-tab');await size(1440,900);await closed();
    await right('#detail-heading',null);await closed();
  },1024,640);

  await run('pointer placement stays in the viewport at all four corners, flipping at right and bottom edges',async()=>{
    await listen(ev);
    // Expand enough real rows to reach the lower edge of the viewport.
    await click('#expand-all');
    for(const [xEdge,yEdge] of [['left','top'],['right','top'],['left','bottom'],['right','bottom']]){
      const found=await ev((xEdge,yEdge)=>{
        const kinds='[data-ctx=repository-tab],[data-ctx=worktree],[data-ctx=ref-tree],[data-ctx=commit],[data-ctx=changed-file],[data-ctx=hunk]';
        const points=[];
        for(const e of document.querySelectorAll(kinds)){
          const box=e.getBoundingClientRect();const x=Math.round(xEdge==='left'?box.left+2:box.right-2);
          for(let y=Math.max(1,Math.ceil(box.top+2));y<Math.min(innerHeight-1,box.bottom-1);y+=3){
            if(document.elementFromPoint(x,y)?.closest('[data-ctx]')!==e)continue;
            const score=(xEdge==='left'?x:innerWidth-x)+(yEdge==='top'?y:innerHeight-y);
            points.push({x,y,score,kind:e.dataset.ctx});
          }
        }
        return points.sort((a,b)=>a.score-b.score)[0];
      },xEdge,yEdge);
      assert.ok(found,`${yEdge} ${xEdge}: real visible target`);
      const {x,y,kind}=found;await mouse({x,y},'right');
      assert.deepEqual(await ev(()=>document.documentElement.menuTestEvents.at(-1)),{trusted:true,prevented:true,kind});
      const box=await ev(menu=>{const {left,top,right,bottom,width,height}=document.querySelector(menu).getBoundingClientRect();
        return {left,top,right,bottom,width,height,vw:document.documentElement.clientWidth,vh:document.documentElement.clientHeight};},menu);
      assert.ok(box.left>=8&&box.top>=8&&box.right<=box.vw-8&&box.bottom<=box.vh-8,JSON.stringify({xEdge,yEdge,x,y,box}));
      if(xEdge==='right')assert.ok(x+box.width>box.vw-8&&box.right<=x,`right-edge flip: ${JSON.stringify({x,y,box})}`);
      else assert.ok(box.left>=x,`left-edge placement: ${JSON.stringify({x,y,box})}`);
      if(yEdge==='bottom')assert.ok(y+box.height>box.vh-8&&box.bottom<=y,`bottom-edge flip: ${JSON.stringify({x,y,box})}`);
      else assert.ok(box.top>=y,`top-edge placement: ${JSON.stringify({x,y,box})}`);
      await escapeKey();await closed();
    }
  },1024,640);

  await run('editable text menu uses selection, clipboard, and disabled reasons; a denied paste stays safe',async()=>{
    await listen(ev);await clipboard();const field='#ref-query';
    await click(field);await right(field,'text-field');await check('Text field',textItems);
    for(const cmd of ['cut','copy'])await denial(cmd,'No text selected');
    assert.deepEqual((await entries()).map(e=>e.label),['Cut','Copy','Paste','Select all']);
    assert.deepEqual((await entries()).map(e=>e.disabled),[true,true,false,false]);
    await click(item('copy'));assert.equal(await visible(ev,menu),true);await escapeKey();await focusIs(field);
    await typeText(ev,call,field,'gated menu example');await right(field,'text-field');await clickCommand('select-all');
    const selection=()=>ev(s=>{const e=document.querySelector(s);return [e.value,e.selectionStart,e.selectionEnd];},field);
    assert.deepEqual(await selection(),['gated menu example',0,18]);await focusIs(field);
    await key('F10','F10',121,8);await check('Text field',textItems);
    assert.ok((await entries()).every(e=>!e.disabled));await clickCommand('copy');
    assert.deepEqual(await ev(()=>document.documentElement.menuTestClipboard.writes),['gated menu example']);
    await key('a','KeyA',65,2);await key('ContextMenu','ContextMenu',93);await clickCommand('cut');
    assert.deepEqual(await selection(),['',0,0]);await focusIs(field);
    await right(field,'text-field');await clickCommand('paste');
    assert.equal((await selection())[0],'gated menu example');
    assert.equal(await ev(()=>document.documentElement.menuTestClipboard.reads),1);
    await ev(()=>{document.documentElement.menuTestClipboard.deny=true;});
    await right(field,'text-field');await click(item('paste'));
    await waitFor(ev,s=>document.querySelector(s).getAttribute('aria-disabled')==='true','browser denies clipboard read',item('paste'));
    await denial('paste','Use Ctrl+V');assert.equal((await selection())[0],'gated menu example');await escapeKey();await focusIs(field);
  });

  await run('Settings overlay has the same text menu inside its document and Escape returns to the field',async()=>{
    await click('#settings-link');const doc=await waitForSettingsOverlay(ev,call,'appearance');await listen(doc);
    const offset=await ev(()=>{const e=document.querySelector('#settings-overlay iframe'),r=e.getBoundingClientRect();return {x:r.left+e.clientLeft,y:r.top+e.clientTop};});
    const insideClick=async s=>{const p=await point(s,doc);await mouse({x:p.x+offset.x,y:p.y+offset.y},'left');};
    await insideClick('#settings [aria-controls=keyboard]');
    const field='#shortcut-search';
    await right(field,'text-field',{doc,offset});await check('Text field',textItems,doc);
    assert.deepEqual((await entries(doc)).map(e=>[e.cmd,e.reason]),[['cut','No text selected'],['copy','No text selected'],['paste',undefined],['select-all',undefined]]);
    await escapeKey();await closed(doc);await focusIs(field,doc);assert.equal(await visible(ev,'#settings-overlay[open]'),true);
    await call('Input.insertText',{text:'Ctrl'});await key('a','KeyA',65,2);await key('F10','F10',121,8);
    assert.ok((await entries(doc)).every(e=>!e.disabled));await insideClick(item('cut'));await closed(doc);await focusIs(field,doc);
    assert.equal(await doc(field=>document.querySelector(field).value,field),'');
    assert.equal(await visible(ev,menu),false,'no host menu opens over the overlay');
    await activateServerControl(doc,call,'#settings [aria-controls=accounts]');
    await waitFor(doc,()=>document.querySelector('#add-connection')?.checkVisibility(),'Accounts section');
    await activateServerControl(doc,call,'#add-connection');
    await waitFor(doc,()=>document.querySelector('#connection-guide').open,'Settings connection guide opens');
    await activateServerControl(doc,call,'[name=connection-provider][value=gitea]',' ');
    assert.equal(await doc(()=>document.querySelector('[name=connection-provider]:checked').value),'gitea');
    await activateServerControl(doc,call,'#connection-next');
    const readonly='#connection-hosted-url[readonly]';
    await waitFor(doc,s=>document.querySelector(s)?.checkVisibility(),'hosted Gitea read-only URL',readonly);
    await right(readonly,'text-field',{doc,offset});await check('Text field',textItems,doc);
    assert.deepEqual((await entries(doc)).map(e=>[e.cmd,e.reason]),[['cut','This field is read-only'],['copy','No text selected'],['paste','This field is read-only'],['select-all',undefined]]);
    await insideClick(item('select-all'));await closed(doc);await focusIs(readonly,doc);
    await key('ContextMenu','ContextMenu',93);
    assert.deepEqual((await entries(doc)).map(e=>e.disabled),[true,false,true,false]);
    await escapeKey();await closed(doc);await focusIs(readonly,doc);
    assert.equal(await doc(s=>document.querySelector(s).value,readonly),'https://gitea.com');
    await escapeKey();assert.equal(await visible(doc,'#connection-guide[open]'),false);

    const card='#account-instances > li:nth-child(2)', next='#connection-next';
    await activateServerControl(doc,call,`${card} [data-connection-edit]`);
    await activateServerControl(doc,call,next);
    await typeText(doc,call,'#connection-token','fixture-replacement-token');
    await activateServerControl(doc,call,next);
    const saved=await visibleText(doc,card);
    assert.match(saved,/Token ending …a3f9/);
    await installLiveRegions(doc);
    await atCooldownBoundary(doc,async()=>{
      await activateServerControl(doc,call,next);
      assert.equal(await visibleText(doc,next),'Finish');
      await clearLiveRegions(doc);await insideClick(next);
      assert.equal(await visible(doc,'#connection-guide[open]'),true,'early Finish stays in the embedded guide');
      assert.equal(await visibleText(doc,card),saved,'early Finish keeps the original credential');
      await assertConfirmHints(doc,1,'early embedded Finish');
      await activateServerControl(doc,call,next);
      assert.equal(await visible(doc,'#connection-guide[open]'),false,'fresh Enter finishes in the embed');
    });
    assert.match(await visibleText(doc,card),/Token ending …b701/);
  });

  await run('Visual description and Markdown textarea share the app text menu',async()=>{
    await listen(ev);await view('issues');await click('#issue-open');
    await waitFor(ev,()=>document.querySelector('#issue-preview h2'),'template rendered as Visual blocks');
    await right('#issue-preview h2','text-field');await check('Text field',textItems);
    await clickCommand('select-all');
    assert.match(await ev(()=>getSelection().toString()),/Describe the bug/);await focusIs('#issue-preview');
    await key('m','KeyM',77,3);await typeText(ev,call,'#issue-body','Line one\nLine two');
    await right('#issue-body','text-field');await check('Text field',textItems);await clickCommand('select-all');
    assert.deepEqual(await ev(()=>{const e=document.querySelector('#issue-body');return [e.selectionStart,e.selectionEnd,e.value];}),[0,17,'Line one\nLine two']);
    await focusIs('#issue-body');
  });

  for(const [file,target] of [['03-conflicts.html','h1'],['04-notifications.html','h1']])await run(`${file}: empty area suppresses the native menu`,async()=>{
    await open(boardURL(file));await listen(ev);await right(target,null);await closed();
  });

  for(const theme of ['evolgit','latte','frappe','macchiato','mocha'])await run(`axe: app menu open in ${theme}`,async()=>{
    await open(workbench,`?theme=${theme}`);await listen(ev);await view('branches',0);await right('#branch-item-0','branch');
    assert.equal(await ev(()=>document.documentElement.dataset.theme),theme);await check('Branch',['delete-branch','copy-name','open-on-provider']);
    await ev(`()=>{${AXE}\n}`);assert.deepEqual((await ev(axeScan,false,false,true)).violations,[],theme);
  });
  finish();
});
