import assert from 'node:assert/strict';
import {assertConfirmHints,atCooldownBoundary} from './activation-assertions.mjs';
import {inChrome} from '../lib/browser.mjs';
import {boardURL,controlLayoutIssues,focus,mouseClick,mouseDemoEvent,press,revealAndClick,settleScroll,wait,waitFor} from '../lib/helpers.mjs';
import {visible,visibleText} from '../lib/demo-events.mjs';
import {assertPoliteAnnouncements,clearLiveRegions,installLiveRegions,readLiveRegions} from '../lib/live-regions.mjs';

const board=boardURL('01-workbench.html');
const inspector='#repository-inspector', scroll=`${inspector} .inspector-scroll`, toolbar='#working-tree-actions';
const names=['course-progress.ts','course-progress.test.ts','progress-checklist.md'];
const labels=['Expand all','Collapse all','Unified','Split','Stage all','Discard all…','Stash changes…'];
const confirmation='.tree-confirm', confirm='#confirm-discard', cancel='#cancel-discard', undo='#undo-discard';
const all='#discard-all', checkbox='#discard-untracked', bulk='#stage-all', summary='#file-summary';
const sliceAvailability='Toggle slice 5 availability';
const stashReason='Stash changes will be available in a later slice.';
const discardReason='Discard is unavailable until Undo is verified on Windows and WSL.';
const newHunkReason='This patch adds the whole file. Use Discard… on the file to review deletion.';
const fileQuestion=index=>index===2?`Delete ${names[index]}?`:`Discard all changes to ${names[index]}?`;
const tracked=()=>fileQuestion(0), allQuestion='Discard all changes?';
const paths=['src/features/progress/course-progress.ts','src/features/progress/course-progress.test.ts','notes/progress-checklist.md'];
const restore='git restore --source=HEAD --staged --worktree -- ', clean='git clean -f -- ', remove='git rm -f -- ';
const restoreTracked=restore+paths.slice(0,2).join(' ');
const lost='Staged and unstaged changes in these files will be lost. Git cannot restore them.';
const guardMs=600;
const firstHunk={name:`hunk 1 of ${names[0]}`,trigger:'#discard-hunk-0-0',container:'#hunk-confirm-0-0',
  question:`Discard hunk 1 of ${names[0]}?`};
const firstHunkDiscarded=`Discarded ${firstHunk.name}`;
const query='#command-query', options='#command-list [role=option]', selected=`${options}[aria-selected=true]`;
const draft='fix: preserve the progress draft', body='Keep this body through every rejected or retried write.';

await inChrome(async ({open,size,ev,key,call,errors})=>{
  const failures=[];
  const text=selector=>visibleText(ev,selector);
  const expectText=async(selector,expected)=>assert.equal(await text(selector),expected,selector);
  const exists=selector=>visible(ev,selector);
  const mouse=selector=>mouseClick(ev,call,selector);
  const active=()=>ev(()=>`#${document.activeElement.id}`);
  const expectFocus=selector=>waitFor(ev,selector=>document.activeElement.matches(selector),`focus on ${selector}`,selector);
  const activate=async(selector,keyName='Enter')=>{
    await focus(ev,selector);await expectFocus(selector);await settleScroll(ev,selector);
    if(keyName==='Space')await press(call,' ','Space',32);
    else await key(keyName);
  };
  const waitText=(selector,expected)=>waitFor(ev,(selector,expected)=>{
    const el=document.querySelector(selector);
    return !!el?.getClientRects().length&&el.innerText.replace(/\s+/g,' ').trim()===expected;
  },`${selector} to show ${expected}`,selector,expected);
  const enabled=selector=>ev(selector=>{
    const el=document.querySelector(selector);
    return !!el?.getClientRects().length&&!el.matches(':disabled,[aria-disabled=true]');
  },selector);
  const noHidden=async label=>assert.deepEqual(await ev(()=>[...document.querySelectorAll('[hidden]')]
    .filter(el=>el.getClientRects().length).map(el=>el.id||el.localName)),[],`${label}: elements with [hidden] must not render`);
  const scenario=async(label,test,width=1440,height=900)=>{
    await size(width,height);await open(board,'?theme=evolgit');await installLiveRegions(ev);
    try {
      await noHidden('initial');await test();await noHidden(label);
      console.log(`PASS: ${label}`);
    } catch(error) {
      failures.push(label);console.error(`FAIL: ${label}\n${error.stack}`);
    }
  };

  const fileNames=()=>ev(()=>[...document.querySelectorAll('#files .file strong')]
    .filter(el=>el.getClientRects().length).map(el=>el.innerText.trim()));
  const filePath=async index=>`${await text(`#file-${index} code`)}${await text(`#file-${index} strong`)}`;
  const statusLetter=index=>text(`#file-${index} .file-kind`);
  const snapshot=()=>ev(()=>[...document.querySelectorAll('#files > li')].map(row=>({
    text:row.innerText.replace(/\s+/g,' ').trim(),
    expanded:row.querySelector('header button').getAttribute('aria-expanded'),
  })));
  const hunkSnapshot=()=>ev(()=>[...document.querySelectorAll('#files > li')].map(row=>({
    file:row.querySelector('.file strong').innerText,
    counts:[...row.querySelectorAll('.file-stats .plus,.file-stats .minus')].map(count=>count.innerText),
    hunks:[...row.querySelectorAll('.hunk')].map(hunk=>({
      title:hunk.querySelector('.hunk-pick').innerText.replace(/\s+/g,' '),
      action:hunk.querySelector('[data-action=stage-hunk]').innerText,
      lines:[...hunk.querySelectorAll('.patch-row')].map(line=>[line.dataset.kind,line.querySelector('.line-code').textContent]),
    })),
  })));
  const expanded=async expected=>{
    const actual=await ev(()=>[...document.querySelectorAll('#files .file')].map(header=>{
      const diff=document.getElementById(header.getAttribute('aria-controls'));
      return [header.getAttribute('aria-expanded'),!!diff?.getClientRects().length];
    }));
    assert.deepEqual(actual,expected.map(open=>[String(open),open]),'file expansion and rendered diff agree');
  };
  const view=async(split,openCount)=>{
    const actual=await ev(()=>({
      pressed:['#unified-view','#split-view'].map(selector=>document.querySelector(selector).getAttribute('aria-pressed')),
      diffs:[...document.querySelectorAll('#files [role=region]')].filter(el=>el.getClientRects().length).map(el=>({
        split:!!el.querySelector('.patch-row.split-row > .side'),unified:!!el.querySelector('.patch-row.unified'),
      })),
    }));
    assert.deepEqual(actual,{pressed:[String(!split),String(split)],diffs:Array.from({length:openCount},()=>({split,unified:!split}))});
  };
  const announcements=async(label,messages,ids,select=()=>true)=>{
    const entries=(await readLiveRegions(ev)).filter(select);
    assertPoliteAnnouncements(entries,messages,label);
    assert.deepEqual(entries.map(entry=>entry.id),ids??messages.map(()=> 'feedback'),`${label}: live region`);
  };
  const outcome=async(selector,message)=>{
    await clearLiveRegions(ev);await activate(selector);await waitText('#feedback',message);
    await announcements(message,[message]);
  };
  const inline=async(container,question)=>{
    assert.equal(await ev((container,confirmation)=>{
      const row=document.querySelector(`${container} ${confirmation}`);
      return !!row?.getClientRects().length&&!row.closest('dialog,[role=dialog],[role=alertdialog]')&&
        document.querySelectorAll(confirmation).length===1;
    },container,confirmation),true,`one inline confirmation inside ${container}`);
    await expectText('#discard-question',question);await expectFocus(cancel);
  };
  const confirmName=async(visibleName,accessibleName)=>{
    await expectText(confirm,visibleName);
    const {root}=await call('DOM.getDocument',{depth:0});
    const {nodeId}=await call('DOM.querySelector',{nodeId:root.nodeId,selector:confirm});
    assert.ok(nodeId,'confirm button exists');
    const {nodes}=await call('Accessibility.getPartialAXTree',{nodeId,fetchRelatives:false});
    assert.deepEqual(nodes.map(node=>[node.ignored,node.role?.value,node.name?.value]),[[false,'button',accessibleName]]);
  };
  const commands=()=>ev(()=>[...document.querySelectorAll('.tree-confirm code')]
    .filter(el=>el.getClientRects().length).map(el=>el.innerText.trim()));
  const checked=()=>ev(()=>document.querySelector('#discard-untracked').checked);
  const clock=()=>ev(()=>performance.now());
  const afterGuard=opened=>waitFor(ev,(opened,guard)=>performance.now()-opened>=guard,'discard trigger guard to end',opened,guardMs);
  const assertInsideGuard=async(opened,label)=>{
    const elapsed=await clock()-opened;
    assert.ok(elapsed<guardMs,`${label}: ${elapsed.toFixed(1)} ms must be inside the ${guardMs} ms guard`);
  };
  const clickAt=async(point,clickCount=1)=>{
    for(const type of ['mousePressed','mouseReleased']){
      await call('Input.dispatchMouseEvent',{...point,type,button:'left',clickCount});
    }
  };
  const hitPoint=selector=>ev(selector=>{
    const button=document.querySelector(selector);
    button.scrollIntoView({block:'nearest',behavior:'instant'});
    const {x,y,width,height}=button.getBoundingClientRect();
    const point={x:x+width/2,y:y+height/2};
    if(!button.contains(document.elementFromPoint(point.x,point.y)))throw Error(`${selector} not hit at ${JSON.stringify(point)}`);
    return point;
  },selector);
  const reviewLists=()=>ev(()=>[...document.querySelectorAll('#discard-detail ul')].map(list=>({
    label:list.previousElementSibling.innerText,
    files:[...list.children].filter(li=>li.getClientRects().length).map(li=>[
      li.firstChild.textContent.trim(),...[...li.querySelectorAll('.plus,.minus')].map(delta=>delta.innerText),
    ]),
  })));
  const bulkReview=async()=>{
    await inline('#discard-all-confirmation',allQuestion);
    await expectText('#discard-detail p:first-child',lost);
    assert.deepEqual(await reviewLists(),[
      {label:'Tracked files restored to HEAD',files:[[paths[0],'+3','−1'],[paths[1],'+4','−0']]},
      {label:'New files that would be deleted',files:[[paths[2]]]},
    ]);
    await expectText(`label:has(${checkbox})`,'Also delete 1 new file (untracked or staged as new)');
    assert.equal(await checked(),false);
    assert.deepEqual(await commands(),[restoreTracked]);
  };
  const undoOffer=label=>expectText('#discard-undo',`Discarded ${label} · Undo available for 30 s in this offline demo`);
  const trash=async(selector,label)=>{
    await expectText(selector,label);
    assert.ok(await ev(selector=>{
      const icon=document.querySelector(`${selector} svg:has(use[href="#i-trash"])`);
      return icon?.getBoundingClientRect().height>0;
    },selector),`${label} also has a visible trash icon`);
  };
  const empty=async()=>{
    await expectText(summary,'No local changes');await expectText('#diff-empty','No changes in the working tree');
    assert.deepEqual(await fileNames(),[]);
    for(const button of [bulk,all])assert.equal(await enabled(button),false,`${button} is disabled`);
  };
  const tab=async index=>{
    await mouse(`#repo-tab-${index}`);
    await expectText('#repo-tabs [aria-selected=true] strong',['evolcampus-web','evolcampus-api','evolcampus-docs'][index]);
    await settleScroll(ev,scroll);
  };

  const discardTargets=names.map((name,index)=>({
    name,trigger:`#discard-file-${index}`,container:`#file-confirm-${index}`,question:fileQuestion(index),
  })).concat({name:'toolbar',trigger:all,container:'#discard-all-confirmation',question:allQuestion},firstHunk);
  for(const [width,height,maxRows,minDiff] of [[1440,900,1,250],[1024,640,2,150]]){
    await scenario(`toolbar geometry and first visible diff at ${width}×${height}`,async()=>{
      await settleScroll(ev,scroll);
      const g=await ev((toolbar,scroll)=>{
        const bar=document.querySelector(toolbar), area=document.querySelector(scroll), diff=document.querySelector('#diff');
        const rect=el=>{const {top,right,bottom,left,height}=el.getBoundingClientRect();return {top,right,bottom,left,height};};
        const controls=[...bar.querySelectorAll('button')];
        const buttons=controls.map(rect), region=rect(area), patch=rect(diff);
        return {role:bar.getAttribute('role'),name:bar.getAttribute('aria-label'),labels:controls.map(el=>el.innerText.trim()),
          buttons,bar:rect(bar),region,rows:new Set(buttons.map(b=>Math.round((b.top+b.bottom)/2))).size,
          overflow:[bar.scrollWidth-bar.clientWidth,area.scrollWidth-area.clientWidth,document.documentElement.scrollWidth-innerWidth],
          switches:[...document.querySelectorAll('button')].filter(el=>el.getClientRects().length&&['Unified','Split'].includes(el.innerText.trim())).map(el=>el.id),
          scrollTop:area.scrollTop,visibleDiff:Math.min(patch.bottom,region.bottom,innerHeight)-Math.max(patch.top,region.top,0)};
      },toolbar,scroll);
      assert.equal(g.role,'toolbar');assert.equal(g.name,'Working tree actions');assert.deepEqual(g.labels,labels);
      assert.deepEqual(g.switches,['unified-view','split-view'],'the layout switches are not repeated per file');
      assert.ok(g.rows>=1&&g.rows<=maxRows,`toolbar is ${g.rows} rows, ${g.bar.height}px high`);
      for(const [i,b] of g.buttons.entries()){
        assert.ok(b.height>=24,`${labels[i]} is ${b.height}px high`);
        assert.ok(b.left>=g.region.left&&b.right<=g.region.right,`${labels[i]} fits horizontally`);
        for(const [j,c] of g.buttons.slice(i+1).entries())assert.ok(b.right<=c.left||c.right<=b.left||b.bottom<=c.top||c.bottom<=b.top,
          `${labels[i]} overlaps ${labels[i+j+1]}`);
      }
      assert.ok(g.overflow.every(px=>px<=0),`toolbar, inspector or page overflows: ${JSON.stringify(g.overflow)}`);
      assert.equal(g.scrollTop,0);assert.ok(g.visibleDiff>=minDiff,`first diff shows ${g.visibleDiff}px of ${minDiff}px required`);
      console.log(`Measured: toolbar ${g.rows} row(s), ${g.bar.height}px; first diff ${g.visibleDiff}px`);
    },width,height);

    for(const target of discardTargets)await scenario(`double-click ${target.name} keeps the first review at ${width}×${height}`,async()=>{
      const {trigger,container,question}=target;
      const other=discardTargets[trigger===all?0:3];
      if(target===firstHunk)await mouse('#expand-all');
      const patches=await hunkSnapshot();
      await ev(trigger=>document.querySelector(trigger).scrollIntoView({block:'center',behavior:'instant'}),trigger);
      await settleScroll(ev,trigger);
      const geometry=()=>ev(trigger=>{
        const button=document.querySelector(trigger);
        const rect=button.getBoundingClientRect();
        const row=button.closest('.hunk-bar,.file-head,#working-tree-actions').getBoundingClientRect();
        const point={x:rect.x+rect.width/2,y:rect.y+rect.height/2};
        return {point,row:[row.x,row.y],hit:button.contains(document.elementFromPoint(point.x,point.y)),
          question:document.querySelector('#discard-question')?.innerText};
      },trigger);
      const initial=await geometry();assert.ok(initial.hit,`${trigger} is clickable at ${JSON.stringify(initial.point)}`);
      await clearLiveRegions(ev);
      const started=await clock();
      await clickAt(initial.point,1);
      const first=await geometry();
      await clickAt(initial.point,2);
      await assertInsideGuard(started,'second mouse click');
      // At deviceScaleFactor 1, scroll rounding can change fractional CSS coordinates without moving a pixel.
      assert.deepEqual(first.row.map(Math.round),initial.row.map(Math.round),`${trigger} row pixels after first click`);
      assert.equal(first.question,question,'the first click opened the requested review');
      assert.ok(first.hit,`${trigger} remains under its center after the first click`);
      assert.deepEqual(Object.values(first.point).map(Math.round),Object.values(initial.point).map(Math.round),
        `${trigger} hit pixels after first click`);
      await inline(container,question);
      assert.deepEqual(await fileNames(),names);assert.equal(await exists(undo),false);
      assert.deepEqual(await controlLayoutIssues(ev,confirmation),[],'review controls must not overlap or clip');
      assert.deepEqual(await hunkSnapshot(),patches,'the trigger double-click did not discard any hunk');
      await clickAt(await hitPoint(other.trigger));
      await assertInsideGuard(started,'pointer click on a different discard trigger');
      await inline(container,question);assert.equal(await exists(`${other.container} ${confirmation}`),false);
      await expectText(`${confirmation} [role=status]`,'');
      await announcements('blocked pointer triggers',[]);

      if(trigger==='#discard-file-2'){
        assert.equal(await enabled(confirm),false,'a double-click cannot opt in to file deletion');
        await activate(checkbox,'Space');
      }
      const point=await hitPoint(confirm);
      await clickAt(point,1);await assertInsideGuard(started,'first pointer click on Confirm');
      const hint='Press again to confirm.';
      await expectText(`${confirmation} [role=status]`,hint);
      assert.ok(await ev(({x,y},selector)=>document.querySelector(selector).contains(document.elementFromPoint(x,y)),point,confirm),
        'the second click still hits Confirm after the status appears');
      await clickAt(point,2);await assertInsideGuard(started,'pointer double-click on Confirm');
      await assertConfirmHints(ev,2,'blocked Confirm double-click');
      assert.equal((await text(`${confirmation} [role=status]`)).replace(/\u200b$/,''),hint);
      await expectText('#discard-question',question);
      assert.deepEqual(await hunkSnapshot(),patches,'blocked pointer confirmation leaves every patch and staged flag intact');
      assert.deepEqual(await fileNames(),names);assert.equal(await exists(undo),false);

      await focus(ev,other.trigger);await key('Enter');
      await assertInsideGuard(started,'keyboard activation of a different discard trigger');
      await inline(other.container,other.question);
      assert.equal(await exists(`${container} ${confirmation}`),false);
      assert.deepEqual(await hunkSnapshot(),patches,'keyboard can retarget the review without writing');
      assert.equal(await exists(undo),false);
      await afterGuard(await clock());await clickAt(await hitPoint(confirm));
      assert.equal(await exists(confirmation),false,'delayed pointer Confirm completes the retargeted review');
      assert.notDeepEqual(await hunkSnapshot(),patches,'delayed pointer Confirm changes the reviewed patch');
      assert.equal(await exists(undo),true);
    },width,height);
  }

  await scenario('accordion click and keyboard, all diff hunks, one scroller, and legacy anchors',async()=>{
    assert.deepEqual(await fileNames(),names);
    await expanded([true,false,false]);await view(false,1);
    for(const selector of ['#files','#file-0','#file-1','#file-2','#diff','#stage-file','#stage-0'])assert.ok(await exists(selector),selector);
    const metadata=await ev(()=>[...document.querySelectorAll('#files .file')].map(el=>
      ['.file-kind','strong','code','.file-stats .meta','.plus','.minus'].map(selector=>el.querySelector(selector)?.innerText.trim()??'')));
    for(const [i,[letter,name,path,state,plus,minus]] of metadata.entries()){
      assert.equal(letter,i===2?'?':'M');assert.equal(name,names[i]);
      assert.equal(path,i===2?'notes/':'src/features/progress/');assert.equal(state,i===2?'Untracked':'Unstaged');
      assert.match(plus,/^\+\d+$/);if(i===0)assert.match(minus,/^−\d+$/);
    }
    await mouse('#file-0 svg');await expanded([false,false,false]);
    await expectFocus('#file-0');await key('Enter');await expanded([true,false,false]);
    await expectFocus('#file-0');await press(call,' ','Space',32);await expanded([false,false,false]);
    await mouse('#expand-all');await expanded([true,true,true]);await view(false,3);
    assert.deepEqual(await ev(()=>[...document.querySelectorAll('#files button')]
      .filter(el=>el.getClientRects().length&&['Unified','Split'].includes(el.innerText.trim())).map(el=>el.innerText.trim())),
    [],'no per-file layout switches even when every diff is open');
    const hunks=await ev(()=>[...document.querySelectorAll('#files > li')].map(row=>[...row.querySelectorAll('.hunk')]
      .map(hunk=>[hunk.getClientRects().length>0,hunk.querySelector('.hunk-actions button')?.innerText.trim()])));
    assert.deepEqual(hunks,[[[true,'Stage hunk'],[true,'Stage hunk']],[[true,'Stage hunk']],[[true,'Stage hunk']]]);
    // Read the visible markers, including any removed or context rows.
    const signs=await ev(()=>[...document.querySelector('#file-2').closest('section').querySelectorAll('.patch-row')]
      .map(row=>row.querySelector('.mark-sign').innerText.trim()));
    assert.deepEqual(signs,['+','+']);
    assert.match(await text('#file-2'),/Untracked/);
    const scrollers=await ev((scroll,inspector)=>{
      const region=document.querySelector(scroll);
      const nested=[...document.querySelector(inspector).querySelectorAll('*')].filter(el=>el!==region&&el.getClientRects().length&&
        ['X','Y'].some(axis=>/^(auto|scroll)$/.test(getComputedStyle(el)[`overflow${axis}`]))).map(el=>el.id||el.className);
      return {nested,viewport:region.clientHeight,content:region.scrollHeight,overflow:getComputedStyle(region).overflowY};
    },scroll,inspector);
    assert.deepEqual(scrollers.nested,[],'no nested scrollers in the expanded Working tree');
    assert.ok(/^(auto|scroll)$/.test(scrollers.overflow)&&scrollers.content>scrollers.viewport,JSON.stringify(scrollers));
    await mouse('#split-view');await view(true,3);
    await mouse('#unified-view');await view(false,3);
    await mouse('#collapse-all');await expanded([false,false,false]);
    assert.equal(await ev(()=>[...document.querySelectorAll('#files > li section')].every(section=>{
      const rendered=[...section.children].filter(el=>el.getBoundingClientRect().height>0);
      return rendered.length===1&&rendered[0].matches('header');
    })),true,'collapsed sections show exactly their three header rows');
    await activate('#file-2');await expanded([false,false,true]);
    assert.equal(await ev(()=>document.querySelector('#file-2').closest('section').contains(document.querySelector('#stage-file'))),true);
  });

  await scenario('Stage all / Unstage all and per-file staging update the index',async()=>{
    await outcome(bulk,'Staged 3 files');await expectText(summary,'3 changed files · 3 fully staged files');
    await expectText(bulk,'Unstage all');await expectText('#commit-staged','4 hunks staged');assert.equal(await statusLetter(2),'A');
    await outcome(bulk,'Unstaged 3 files');await expectText(summary,'3 changed files · 0 fully staged files');
    await expectText(bulk,'Stage all');await expectText('#commit-staged','Nothing staged');assert.equal(await statusLetter(2),'?');
    await mouse('#stage-file');await expectText('#stage-file','Unstage file');
    await expectText(summary,'3 changed files · 1 fully staged file');await expectText('#commit-staged','2 hunks staged');
    await mouse('#stage-file');await expectText('#stage-file','Stage file');await expectText('#commit-staged','Nothing staged');
  });

  for(const [repo,counts] of [[0,[2,1,1]],[1,[2,1]]]){
    await scenario(`every ${repo===0?'web':'api'} hunk has a named, reachable discard action at 1024×640`,async()=>{
      await tab(repo);await mouse('#expand-all');await mouse('#stage-0');
      const sections=await ev(scroll=>{
        const area=document.querySelector(scroll).getBoundingClientRect();
        return [...document.querySelectorAll('#files > li')].map(row=>({
          file:row.querySelector('.file strong').innerText,
          hunks:[...row.querySelectorAll('.hunk-bar')].map(bar=>{
            const pick=bar.querySelector('.hunk-pick'), stage=bar.querySelector('[data-action=stage-hunk]');
            const discard=bar.querySelector('[data-action=discard-hunk]');
            const buttons=[pick,stage,discard];
            const boxes=buttons.map(button=>button.getBoundingClientRect()), bounds=bar.getBoundingClientRect();
            const fits=bar.scrollWidth<=bar.clientWidth && bounds.left>=area.left-1 && bounds.right<=area.right+1 &&
              boxes.every(({left,right,width,height},i)=>width>0&&height>0&&
                left>=bounds.left-1&&right<=bounds.right+1&&(!i||left>=boxes[i-1].right-1));
            return {selectors:buttons.map(button=>`#${button.id}`),stage:stage.innerText,discard:discard.innerText,
              fits};
          }),
        }));
      },scroll);
      assert.deepEqual(sections.map(({hunks})=>hunks.length),counts);
      const {nodes}=await call('Accessibility.getFullAXTree');
      const expectedNames=[];
      for(const [fileIndex,{file,hunks}] of sections.entries())for(const [i,hunk] of hunks.entries()){
        const {selectors:[title,stage,discard]}=hunk;
        assert.equal(hunk.stage,fileIndex===0&&i===0?'Unstage hunk':'Stage hunk');
        assert.equal(hunk.discard,'Discard hunk…');
        assert.ok(hunk.fits,`${file} hunk ${i+1}: header controls must fit without overlapping or overflowing`);
        expectedNames.push(`Discard hunk ${i+1} of ${file}`);
        await focus(ev,title);await expectFocus(title);
        await key('Tab');await expectFocus(stage);
        await key('Tab');await expectFocus(discard);
      }
      assert.deepEqual(nodes.filter(node=>!node.ignored&&node.role?.value==='button'&&/^Discard hunk/.test(node.name?.value))
        .map(node=>node.name.value).sort(),expectedNames.sort(),'Chrome exposes exactly one correctly named discard action for every hunk');
    },1024,640);
  }

  for(const action of ['Enter','Space','Cancel'])await scenario(`fast keyboard ${action} on a hunk review`,async()=>{
    const before=await hunkSnapshot(), point=await hitPoint(firstHunk.trigger);
    await clearLiveRegions(ev);
    const started=await clock();
    await clickAt(point);
    assert.equal(await active(),cancel,'the review initially focuses Cancel');
    // One frame gives the new review a chance to paint, not time for the pointer guard to expire.
    await ev(()=>new Promise(resolve=>requestAnimationFrame(resolve)));
    if(action==='Cancel')await key('Enter');
    else {
      await key('Tab',8);
      assert.equal(await active(),confirm,'Shift+Tab moves from Cancel to Confirm');
      if(action==='Enter')await key('Enter');
      else await press(call,' ','Space',32);
    }
    await assertInsideGuard(started,`keyboard ${action}`);
    assert.equal(await exists(confirmation),false);
    if(action==='Cancel'){
      await expectFocus(firstHunk.trigger);
      assert.equal(await exists(undo),false);
      assert.deepEqual(await hunkSnapshot(),before,'Enter on Cancel does not discard');
      await announcements('keyboard Cancel',[]);
    } else {
      await waitText('#feedback',firstHunkDiscarded);
      await expectFocus(undo);await undoOffer(firstHunk.name);
      assert.deepEqual(await hunkSnapshot(),[{...before[0],counts:['+1','−0'],hunks:before[0].hunks.slice(1)},...before.slice(1)],
        'the keyboard discards exactly the reviewed hunk');
      await announcements(`keyboard ${action}`,[firstHunkDiscarded]);
    }
  });

  for(const staged of [false,true])await scenario(`discard and Undo preserve other hunks and restore the exact ${staged?'staged':'unstaged'} patch`,async()=>{
    await mouse('#expand-all');
    await mouse(staged?'#stage-0':'#stage-1');
    const before=await hunkSnapshot();
    const openReview=async()=>{
      await mouse(firstHunk.trigger);const opened=await clock();
      await inline(firstHunk.container,firstHunk.question);await expectText(cancel,'Cancel');
      const range='@@ -18,4 +18,5 @@ getCourseProgress';
      await expectText('#discard-detail code',range);
      await expectText('#discard-detail .plus','+2');await expectText('#discard-detail .minus','−1');
      await expectText('#discard-detail p:last-child','This change will be lost. Git cannot restore it.');
      await expectText('#discard-detail p:nth-child(2)',staged?
        'It is staged: it will be removed from the index and the working tree.':
        'Only the working tree is changed; the index is not touched.');
      await confirmName('Discard hunk',`Discard ${firstHunk.name}`);
      assert.deepEqual(await commands(),[range,`git apply -R ${staged?'--index':'--recount'} <patch of this hunk>`]);
      return opened;
    };
    let opened=await openReview();
    await key('Escape');await expectFocus(firstHunk.trigger);
    assert.equal(await exists(confirmation),false);assert.deepEqual(await hunkSnapshot(),before);
    await afterGuard(opened);await openReview();
    await outcome(confirm,firstHunkDiscarded);
    const remaining=[{...before[0],counts:['+1','−0'],hunks:before[0].hunks.slice(1)},...before.slice(1)];
    assert.deepEqual(await hunkSnapshot(),remaining,'only the reviewed patch and its line counts were removed');
    await expectText(summary,`3 changed files · ${staged?'0 fully staged files':'1 fully staged file'}`);
    await expectText('#commit-staged',staged?'Nothing staged':'1 hunk staged');
    await expectFocus(undo);await undoOffer(firstHunk.name);
    await outcome(undo,`Restored ${firstHunk.name}`);
    assert.deepEqual(await hunkSnapshot(),before,'Undo restores each line, count and staging action');
    await expectText('#commit-staged','1 hunk staged');
    assert.equal(await exists(undo),false);

    const lastHunk={trigger:'#discard-hunk-1-0',container:'#hunk-confirm-1-0',name:`hunk 1 of ${names[1]}`};
    await activate(lastHunk.trigger);opened=await clock();
    await inline(lastHunk.container,`Discard ${lastHunk.name}?`);await afterGuard(opened);
    await outcome(confirm,`Discarded ${lastHunk.name}`);
    assert.deepEqual(await hunkSnapshot(),[before[0],before[2]],'a file leaves the list only after its last hunk is discarded');
    await expectText(summary,'2 changed files · 0 fully staged files');
    await undoOffer(lastHunk.name);
    await outcome(bulk,'Staged 2 files · Undo is no longer available.');
    assert.equal(await exists(undo),false,'a later write invalidates hunk Undo');
    await expectText(summary,'2 changed files · 2 fully staged files');
  });

  for(const stagedNew of [false,true])await scenario(`whole-file addition cannot be discarded as a ${stagedNew?'staged-new':'untracked'} hunk`,async()=>{
    await mouse('#expand-all');
    if(stagedNew)await activate('#stage-0-file-2');
    const trigger='#discard-hunk-2-0', before=await hunkSnapshot(), index=await text('#commit-staged');
    assert.equal(await enabled(trigger),false);
    const description=await ev(trigger=>document.querySelector(trigger).getAttribute('aria-describedby'),trigger);
    await expectText(`#${description}`,newHunkReason);
    await clearLiveRegions(ev);await revealAndClick(ev,call,trigger);await activate(trigger);
    assert.equal(await exists(confirmation),false);assert.equal(await exists(undo),false);
    assert.deepEqual(await hunkSnapshot(),before);await expectText('#commit-staged',index);
    await announcements('unavailable hunk discard',[]);
  });

  await scenario('per-file discard review, Escape, and immediate Cancel with Enter',async()=>{
    const before=await snapshot(), path=await filePath(0);
    assert.equal(path,paths[0]);
    await trash('#discard-file-0','Discard…');await mouse('#discard-file-0');const opened=await clock();
    await inline('#file-confirm-0',tracked());
    await expectText('#discard-detail','Staged and unstaged changes in this file will be lost. Git cannot restore them.');
    assert.deepEqual(await commands(),[restore+path]);await trash(confirm,'Discard');
    assert.equal(await exists(checkbox),false,'tracked files do not require new-file deletion opt-in');
    await key('Escape');await expectFocus('#discard-file-0');assert.equal(await exists(confirmation),false);assert.deepEqual(await snapshot(),before);
    await activate('#discard-file-0');await inline('#file-confirm-0',tracked());
    await key('Enter');await assertInsideGuard(opened,'Cancel with Enter');
    await expectFocus('#discard-file-0');assert.equal(await exists(confirmation),false);
    assert.deepEqual(await snapshot(),before);assert.equal(await exists(undo),false);
  });

  await scenario('discard updates the Commit trigger and Undo restores exact partial staging and diff',async()=>{
    await mouse('#stage-0');await expectText('#commit-staged','1 hunk staged');
    assert.match(await text('#file-0'),/Partially staged/);
    const before=await snapshot();
    await mouse('#discard-file-0');const opened=await clock();
    await outcome(confirm,`Discarded changes to ${names[0]}`);await assertInsideGuard(opened,'Confirm with Enter');
    assert.deepEqual(await fileNames(),names.slice(1));await expectText(summary,'2 changed files · 0 fully staged files');
    await expectText('#commit-staged','Nothing staged');await expectFocus(undo);await undoOffer(names[0]);
    await outcome(undo,`Restored ${names[0]}`);
    assert.deepEqual(await snapshot(),before);await expectText(summary,'3 changed files · 0 fully staged files');
    await expectText('#commit-staged','1 hunk staged');await expectText('#stage-0','Unstage hunk');
    assert.equal(await exists(undo),false);
    await afterGuard(opened);await activate('#discard-file-0');await activate(confirm);assert.equal(await exists(undo),true);
    await outcome(bulk,'Staged 2 files · Undo is no longer available.');
    assert.equal(await exists(undo),false,'a later write invalidates Undo');
    await expectText(summary,'2 changed files · 2 fully staged files');
    // The board has no public clock control: expiry is covered manually, without a 30-second test sleep.
  });

  await scenario('Discard all only deletes untracked files with opt-in; Undo restores both versions',async()=>{
    const before=await snapshot(), untracked=await filePath(2);
    await trash(all,'Discard all…');await mouse(all);let opened=await clock();await bulkReview();
    assert.equal(await ev(()=>document.querySelector('#working-tree-actions').nextElementSibling.id),'discard-all-confirmation');
    await trash(confirm,'Discard all');
    await key('Escape');await expectFocus(all);assert.equal(await exists(confirmation),false);assert.deepEqual(await snapshot(),before);
    await afterGuard(opened);await mouse(all);opened=await clock();await mouse(checkbox);assert.equal(await checked(),true);
    assert.deepEqual(await commands(),[restoreTracked,clean+untracked]);await trash(confirm,'Discard all');
    await mouse(cancel);await expectFocus(all);assert.equal(await exists(confirmation),false);assert.deepEqual(await snapshot(),before);
    await afterGuard(opened);await mouse(all);opened=await clock();
    assert.equal(await checked(),false,'each new review defaults to keeping untracked files');
    await outcome(confirm,'Discarded changes to 2 files');assert.deepEqual(await fileNames(),[names[2]]);
    await expectText(summary,'1 changed file · 0 fully staged files');await undoOffer('2 files');await outcome(undo,'Restored 2 files');
    assert.deepEqual(await snapshot(),before);
    await afterGuard(opened);await mouse(all);await mouse(checkbox);await outcome(confirm,'Discarded changes to 3 files');await empty();
    await outcome(undo,'Restored 3 files');assert.deepEqual(await snapshot(),before);
  });

  await scenario('Discard all keeps staged-new content and index by default; only-new review requires opt-in',async()=>{
    await activate('#file-2');await outcome(bulk,'Staged 3 files');
    await expectText('#file-2 .file-kind','A');await expectText('#file-2 .file-stats .meta','Staged');
    const newFilePatch=await text('#diff');
    await mouse(all);const opened=await clock();await bulkReview();
    await outcome(confirm,'Discarded changes to 2 files');
    assert.deepEqual(await fileNames(),[names[2]]);await expectText(summary,'1 changed file · 1 fully staged file');
    await expectText('#file-0 .file-kind','A');await expectText('#file-0 .file-stats .meta','Staged');
    await expectText('#diff',newFilePatch);await expectText('#commit-staged','1 hunk staged');
    await afterGuard(opened);await mouse(all);await inline('#discard-all-confirmation',allQuestion);
    await expectText('#discard-detail p:nth-child(2)','No tracked files to restore.');
    assert.deepEqual(await reviewLists(),[{label:'New files that would be deleted',files:[[paths[2]]]}]);
    assert.equal(await checked(),false);assert.deepEqual(await commands(),[]);
    assert.ok(await exists(`${confirm}:disabled`),'only new files: unchecked opt-in disables confirmation');
    await mouse(checkbox);assert.equal(await enabled(confirm),true);
    assert.deepEqual(await commands(),[remove+paths[2]]);
    await outcome(confirm,`Discarded changes to ${names[2]}`);await empty();
  });

  for(const stagedNew of [false,true])await scenario(`single ${stagedNew?'staged-new':'untracked'} file deletion requires a fresh opt-in`,async()=>{
    await mouse('#expand-all');
    if(stagedNew)await activate('#stage-0-file-2');
    const trigger='#discard-file-2', before=await hunkSnapshot(), index=await text('#commit-staged');
    const openReview=async()=>{
      await activate(trigger);await inline('#file-confirm-2',fileQuestion(2));
      await expectText('#discard-path',paths[2]);
      await expectText('#discard-detail',stagedNew?'It was staged as a new file and does not exist in HEAD. Git cannot restore it.':
        'It is not tracked by Git, so it cannot be restored.');
      await expectText(`label:has(${checkbox})`,'Delete this new file');
      await confirmName('Delete file',`Delete file ${names[2]}`);
      assert.equal(await checked(),false);assert.equal(await enabled(confirm),false);assert.deepEqual(await commands(),[]);
    };
    await openReview();await clearLiveRegions(ev);await mouse(confirm);
    assert.deepEqual(await hunkSnapshot(),before);await expectText('#commit-staged',index);
    assert.equal(await exists(undo),false);await announcements('unchecked file deletion',[]);
    await activate(checkbox,'Space');await expectFocus(checkbox);assert.equal(await enabled(confirm),true);
    assert.deepEqual(await commands(),[(stagedNew?remove:clean)+paths[2]]);
    await activate(checkbox,'Space');assert.equal(await enabled(confirm),false);assert.deepEqual(await commands(),[]);
    await activate(checkbox,'Space');await key('Escape');await expectFocus(trigger);
    assert.deepEqual(await hunkSnapshot(),before);await expectText('#commit-staged',index);
    await openReview();await mouse(checkbox);
    await outcome(confirm,`Discarded changes to ${names[2]}`);
    assert.deepEqual(await hunkSnapshot(),before.slice(0,2));await expectText('#commit-staged','Nothing staged');
    await undoOffer(names[2]);await outcome(undo,`Restored ${names[2]}`);
    assert.deepEqual(await hunkSnapshot(),before);await expectText('#commit-staged',index);
  });

  await scenario('mixed bulk opt-in deletes the staged-new file with git rm',async()=>{
    await outcome(bulk,'Staged 3 files');
    await activate(all);await bulkReview();
    await mouse(checkbox);assert.deepEqual(await commands(),[restoreTracked,remove+paths[2]]);
    await outcome(confirm,'Discarded changes to 3 files');await empty();
  });

  const chooseDemo=label=>mouseDemoEvent(ev,call,label);
  await scenario('slice 5 shows disabled Stash and Discard, with staging and a separate offline Undo reference',async()=>{
    await chooseDemo(sliceAvailability);await expectFocus('#demo-events');
    assert.deepEqual(await ev(toolbar=>[...document.querySelectorAll(`${toolbar} button`)].map(button=>button.innerText.trim()),toolbar),labels);
    const before=await hunkSnapshot(), index=await text('#commit-staged');
    for(const [selector,reason] of [['#stash-open',stashReason],[all,discardReason],['#discard-file-0',discardReason],[firstHunk.trigger,discardReason]]){
      assert.ok(await exists(selector),`${selector} is visible`);assert.equal(await enabled(selector),false,selector);
      const description=await ev(selector=>document.querySelector(selector).getAttribute('aria-describedby'),selector);
      await expectText(`#${description}`,reason);
    }
    await clearLiveRegions(ev);
    for(const selector of ['#stash-open',all,'#discard-file-0',firstHunk.trigger]){
      await revealAndClick(ev,call,selector);await activate(selector);
    }
    await key('s',10); // Control+Shift+S
    assert.equal(await exists('#stash-composer'),false);assert.equal(await exists(confirmation),false);
    assert.equal(await exists(undo),false);assert.equal(await exists('#write-status'),false);
    assert.deepEqual(await hunkSnapshot(),before);await expectText('#commit-staged',index);
    await announcements('unavailable slice 5 actions',[]);
    await outcome(bulk,'Staged 3 files');await expectText(summary,'3 changed files · 3 fully staged files');
    await outcome(bulk,'Unstaged 3 files');await expectText(summary,'3 changed files · 0 fully staged files');
    await chooseDemo(sliceAvailability);
    assert.equal(await enabled('#stash-open'),true);assert.equal(await enabled(all),true);
    await activate('#discard-file-0');await outcome(confirm,`Discarded changes to ${names[0]}`);await undoOffer(names[0]);
    await chooseDemo(sliceAvailability);assert.equal(await exists(undo),false);
    await chooseDemo(sliceAvailability);await outcome(undo,`Restored ${names[0]}`);
    assert.deepEqual(await hunkSnapshot(),before);
  },1024,640);

  const enterDraft=async()=>{
    await mouse('#commit-open');await expectFocus('#commit-message');await call('Input.insertText',{text:draft});
    await key('Tab');await expectFocus('#commit-body');await call('Input.insertText',{text:body});await key('Escape');
    await expectText('#commit-draft',draft);
  };
  const assertDraft=async()=>{
    await expectText('#commit-draft',draft);await mouse('#commit-open');
    assert.deepEqual(await ev(()=>['#commit-message','#commit-body'].map(selector=>document.querySelector(selector).value)),[draft,body]);
  };
  const drift='The working tree changed. Nothing was written. Review the refreshed changes.';
  const burst='Agent edits files (burst)', updating='#burst-status';
  const finishBurst=()=>waitFor(ev,selector=>!document.querySelector(selector).getClientRects().length,'external update to finish',updating);
  const pressDuringBurst=async selector=>{
    await expectText(updating,'Updating…');
    await focus(ev,selector);await expectFocus(selector);await key('Enter');
    await expectText(updating,'Updating…');
  };
  for(const [{trigger,container,question},label] of [[discardTargets[0],'per-file Discard'],[discardTargets[3],'Discard all'],[firstHunk,'Discard hunk']]){
    await scenario(`${label} cannot confirm during an external update`,async()=>{
      await mouse(trigger);await inline(container,question);
      if(trigger===all)await mouse(checkbox);
      const patches=trigger===firstHunk.trigger?await hunkSnapshot():null;
      await clearLiveRegions(ev);await chooseDemo(burst);await pressDuringBurst(confirm);
      const message='Files are changing outside EvolGit. Review again when the update finishes.';
      await expectText('#write-message',message);await expectText('#discard-question',question);
      assert.deepEqual(await fileNames(),names,'confirming during the update leaves every file intact');
      assert.equal(await exists(undo),false);
      if(patches)assert.deepEqual(await hunkSnapshot(),patches,'pending update cannot discard the reviewed patch');
      await pressDuringBurst(confirm);
      assert.deepEqual(await fileNames(),names,'a repeated confirmation during the update leaves every file intact');
      await finishBurst();await expectText('#discard-question',question);
      assert.deepEqual((await fileNames()).slice(0,names.length),names,'the rejected discard is not replayed after the update');
      if(patches){
        const {hunks,counts}=patches[0];
        assert.deepEqual((await hunkSnapshot())[0],{...patches[0],counts:['+4',counts[1]],hunks:[
          {...hunks[0],title:'@@ -18,4 +18,6 @@ getCourseProgress',lines:[
            ...hunks[0].lines,['+','// Recheck this path after configuration changes.'],
          ]},...hunks.slice(1),
        ]},'after the burst, both original hunks are present with only the external edit applied');
      }
      await announcements(label,[message],['external-announcement'],entry=>entry.text===message);
    });
  }
  await scenario('Undo during an external update never restores the discarded file',async()=>{
    await mouse('#discard-file-0');await outcome(confirm,`Discarded changes to ${names[0]}`);
    await clearLiveRegions(ev);await chooseDemo(burst);await pressDuringBurst(undo);
    const message='Undo is unavailable: files changed outside EvolGit.';
    await expectText('#write-message',message);assert.equal(await exists(undo),false);
    assert.deepEqual(await fileNames(),names.slice(1));
    await finishBurst();
    const after=await fileNames();
    assert.ok(after.length>names.length-1,'the burst finished and added files');
    assert.ok(!after.includes(names[0]),'the rejected Undo is not replayed after the update');
    await announcements('Undo during external update',[message],['external-announcement'],entry=>entry.text===message);
  });

  await scenario('failure of discard Undo A does not delay a new discard Undo B',async()=>{
    await activate('#discard-file-0');await outcome(confirm,`Discarded changes to ${names[0]}`);
    await chooseDemo('Change a file right before staging');
    // Keep A's cooldown active for the whole B round trip.
    await atCooldownBoundary(ev,async()=>{
      await activate(undo);
      await expectText('#write-message','Undo is no longer available.');
      assert.equal(await exists(undo),false);
      assert.deepEqual(await fileNames(),names.slice(1),'Undo A did not restore its file');
      const beforeB=await hunkSnapshot();
      await activate('#discard-file-0');await expectText('#discard-question',fileQuestion(1));
      await activate(confirm);
      assert.deepEqual(await fileNames(),names.slice(2));
      await undoOffer(names[1]);await activate(undo);
      await expectText('#feedback',`Restored ${names[1]}`);
      assert.deepEqual(await hunkSnapshot(),beforeB,'Undo B immediately restores just its own discard');
    });
  });

  const rejectEarlyRetry=async note=>{
    await clearLiveRegions(ev);await mouse('#retry-write');
    await expectText('#write-message',note);
    assert.deepEqual(await readLiveRegions(ev),[],'early Retry must not start another write or announce again');
    await wait(ev,650);
  };
  await scenario('discard drift rejects the stale write, refreshes the diff, and preserves the commit draft',async()=>{
    await enterDraft();await chooseDemo('Change a file right before staging');await mouse('#discard-file-0');
    await clearLiveRegions(ev);await activate(confirm);await waitText('#write-message',drift);
    assert.deepEqual(await fileNames(),names);await expectText(summary,'3 changed files · 0 fully staged files');
    assert.match(await text('#diff'),/Changed outside EvolGit/);
    assert.equal(await exists(confirmation),false);assert.equal(await exists(undo),false);
    await expectFocus('#retry-write');await announcements('discard drift',[drift],['external-announcement']);
    await rejectEarlyRetry(drift);
    await mouse('#retry-write');await inline('#file-confirm-0',tracked());assert.deepEqual(await fileNames(),names);
    await key('Escape');await assertDraft();
  });
  const retryMessage=n=>`Another Git process is using this repository (index.lock). Retrying… attempt ${n} of 5`;
  await scenario('discard lock retries twice, writes once, and preserves the commit draft',async()=>{
    await enterDraft();await chooseDemo('Git is busy (clears after retries)');await mouse('#discard-file-0');
    const done=`Discarded changes to ${names[0]}`;
    await clearLiveRegions(ev);await activate(confirm);await waitText('#write-message',retryMessage(1));
    assert.equal(await enabled(confirm),false);assert.deepEqual(await fileNames(),names);
    await waitText('#feedback',done);assert.deepEqual(await fileNames(),names.slice(1));
    assert.equal(await exists('#write-status'),false);assert.ok(await exists(undo));
    await announcements('discard lock',[retryMessage(1),retryMessage(2),done],['external-announcement','external-announcement','feedback']);
    await assertDraft();
  });

  const busyDemo='Git is busy (stays busy)', busy='Git is still busy. Nothing was discarded.', retry='#retry-write';

  await scenario('hunk discard rejects drift and Retry opens a new review of the same patch',async()=>{
    await mouse('#expand-all');const before=await hunkSnapshot();
    await chooseDemo('Change a file right before staging');await mouse(firstHunk.trigger);
    const opened=await clock();await inline(firstHunk.container,firstHunk.question);await afterGuard(opened);
    await clearLiveRegions(ev);await activate(confirm);await waitText('#write-message',drift);
    const refreshed=await hunkSnapshot();
    assert.deepEqual(refreshed[0].hunks[0].lines,[...before[0].hunks[0].lines,['+','// Changed outside EvolGit.']]);
    assert.deepEqual(refreshed[0].hunks.slice(1),before[0].hunks.slice(1));
    assert.deepEqual(refreshed.slice(1),before.slice(1));
    assert.equal(await exists(confirmation),false);assert.equal(await exists(undo),false);
    await expectFocus(retry);await announcements('hunk discard drift',[drift],['external-announcement']);
    await rejectEarlyRetry(drift);
    await mouse(retry);await inline(firstHunk.container,firstHunk.question);
    await expectText('#discard-detail code','@@ -18,4 +18,6 @@ getCourseProgress');
    assert.deepEqual(await hunkSnapshot(),refreshed,'Retry only reviews; it does not discard the patch');
  });
  const expectLockExhaustion=async()=>{
    await waitText('#write-message',retryMessage(1));assert.deepEqual(await fileNames(),names);
    await waitText('#write-message',busy);await expectText(retry,'Retry');assert.equal(await enabled(retry),true);
    assert.deepEqual(await fileNames(),names);assert.equal(await exists(undo),false);
    const messages=[1,2,3,4,5].map(retryMessage).concat(busy);
    await announcements('discard lock exhaustion',messages,messages.map(()=> 'external-announcement'));
  };
  await scenario('hunk discard Retry re-enters the lock pipeline and writes once',async()=>{
    await mouse('#expand-all');const before=await hunkSnapshot();
    await chooseDemo(busyDemo);await mouse(firstHunk.trigger);
    const opened=await clock();await inline(firstHunk.container,firstHunk.question);await afterGuard(opened);
    await clearLiveRegions(ev);await activate(confirm);await expectLockExhaustion();
    assert.deepEqual(await hunkSnapshot(),before,'a locked index cannot discard the hunk');
    await rejectEarlyRetry(busy);
    await chooseDemo('Git is busy (clears after retries)');await clearLiveRegions(ev);await mouse(retry);
    await waitText('#write-message',retryMessage(1));
    assert.deepEqual(await hunkSnapshot(),before);
    await waitText('#feedback',firstHunkDiscarded);
    assert.deepEqual(await hunkSnapshot(),[{...before[0],counts:['+1','−0'],hunks:before[0].hunks.slice(1)},...before.slice(1)]);
    assert.equal(await exists(confirmation),false);assert.equal(await exists('#write-status'),false);
    await undoOffer(firstHunk.name);
    await announcements('hunk discard Retry',[retryMessage(1),retryMessage(2),firstHunkDiscarded],['external-announcement','external-announcement','feedback']);
  });
  const busyBulkReview=async(include=true)=>{
    await chooseDemo(busyDemo);await mouse(all);await inline('#discard-all-confirmation',allQuestion);
    if(include)await mouse(checkbox);
    await clearLiveRegions(ev);await activate(confirm);await expectLockExhaustion();
  };
  await scenario('Retry honors a newly armed lock; Cancel releases the write pipeline',async()=>{
    await busyBulkReview();await rejectEarlyRetry(busy);await chooseDemo(busyDemo);await clearLiveRegions(ev);
    await mouse(retry);await expectLockExhaustion();
    await activate(cancel);await expectFocus(all);
    assert.equal(await exists(confirmation),false);assert.equal(await exists('#write-status'),false);
    await outcome(bulk,'Staged 3 files');await expectText(summary,'3 changed files · 3 fully staged files');
  });
  await scenario('Retry on a changed working tree requires a fresh discard review',async()=>{
    await busyBulkReview();await chooseDemo(burst);await finishBurst();
    const refreshed=await fileNames();assert.ok(refreshed.length>names.length);
    await clearLiveRegions(ev);await mouse(retry);await waitText('#write-message',drift);
    assert.deepEqual(await fileNames(),refreshed);assert.equal(await exists(undo),false);
    await announcements('discard Retry drift',[drift],['external-announcement']);
    await rejectEarlyRetry(drift);
    await mouse(retry);await inline('#discard-all-confirmation',allQuestion);
    assert.deepEqual(await fileNames(),refreshed);assert.equal(await exists(undo),false);
    assert.ok((await reviewLists())[0].files.length>2,'the refreshed review includes the new tracked changes');
  });
  for(const include of [false,true])await scenario(`Retry preserves ${include?'checked':'unchecked'} opt-in when nothing changed`,async()=>{
    await busyBulkReview(include);assert.equal(await checked(),include);
    assert.deepEqual(await commands(),include?[restoreTracked,clean+paths[2]]:[restoreTracked]);
    await rejectEarlyRetry(busy);
    await outcome(retry,`Discarded changes to ${include?3:2} files`);
    if(include)await empty();
    else {
      assert.deepEqual(await fileNames(),[names[2]]);
      await expectText('#file-0 .file-kind','?');await expectText('#file-0 .file-stats .meta','Untracked');
    }
  });

  const stageCommand='Git: Stage all changes', unstageCommand='Git: Unstage all changes', discardCommand='Git: Discard all changes…';
  const expandCommand='View: Expand all files', collapseCommand='View: Collapse all files', commitCommand='Git: Open commit editor';
  const search=async command=>{
    await key('p',2);await expectFocus(query);await call('Input.insertText',{text:command});
    await expectText(`${options} strong`,command);
  };
  const runCommand=async(command,preselected)=>{
    await search(command);
    if(preselected)await expectText(`${selected} strong`,command);
    else {
      assert.equal(await exists(selected),false,`${command} mutates and must not be preselected`);
      await key('Enter');await expectFocus(query);
    }
    await key('ArrowDown');await expectText(`${selected} strong`,command);await key('Enter');
    await waitFor(ev,()=>!document.querySelector('#palette').open,'palette closes after execution');
  };
  await scenario('palette runs Working tree actions from the keyboard, with safe preselection and empty reasons',async()=>{
    await runCommand(stageCommand,false);await expectText(summary,'3 changed files · 3 fully staged files');
    await runCommand(unstageCommand,false);await expectText(summary,'3 changed files · 0 fully staged files');
    await runCommand(expandCommand,true);await expanded([true,true,true]);
    await runCommand(collapseCommand,true);await expanded([false,false,false]);
    await runCommand(commitCommand,true);await expectFocus('#commit-message');await key('Escape');
    await runCommand(discardCommand,true);await inline('#discard-all-confirmation','Discard all changes?');
    assert.deepEqual(await fileNames(),names,'the palette opens a review, not a destructive write');
    assert.equal(await checked(),false);await activate(checkbox,'Space');await activate(confirm);await empty();
    for(const command of [stageCommand,unstageCommand,discardCommand,expandCommand,collapseCommand]){
      await search(command);await expectText(`${options}[aria-disabled=true] .meta`,'No local changes');
      assert.equal(await exists(selected),false);await key('ArrowDown');await key('Enter');await expectFocus(query);
      await key('Escape');await empty();
    }
    await runCommand(commitCommand,true);await expectFocus('#commit-message');
  });

  await scenario('repository tabs keep independent expanded files, view modes and discard reviews',async()=>{
    await mouse('#expand-all');await mouse('#split-view');await mouse('#discard-file-0');await inline('#file-confirm-0',tracked());
    await tab(1);const api=await fileNames();assert.equal(api.length,2);assert.ok(api.every(name=>!names.includes(name)));
    await expanded([true,false]);await view(false,1);assert.equal(await exists(confirmation),false);
    await mouse('#collapse-all');await mouse(all);await inline('#discard-all-confirmation','Discard all changes?');
    await tab(0);await expanded([true,true,true]);await view(true,3);await expectText('#discard-question',tracked());
    await tab(1);await expanded([false,false]);await view(false,0);await expectText('#discard-question','Discard all changes?');
    await mouse('#open-repository');
    const recent=await ev(()=>[...document.querySelectorAll('#recent-repositories li')]
      .findIndex(li=>li.getClientRects().length&&li.querySelector('strong')?.innerText==='evolcampus-docs'));
    assert.ok(recent>=0,'evolcampus-docs is available in Recent');
    await activate(`#recent-repositories li:nth-child(${recent+1}) button`);
    await expectText('#repo-tabs [aria-selected=true] strong','evolcampus-docs');
    const docs=await fileNames();assert.ok(docs.length>0&&docs.every(name=>![...names,...api].includes(name)));
    await expanded(docs.map((_,i)=>i===0));await view(false,1);assert.equal(await exists(confirmation),false);
    await mouse('#expand-all');await expanded(docs.map(()=>true));await mouse('#split-view');await view(true,docs.length);
    await mouse(all);await inline('#discard-all-confirmation','Discard all changes?');
    await activate(confirm);await empty();await activate(undo);assert.deepEqual(await fileNames(),docs);
    await tab(1);await expanded([false,false]);await expectText('#discard-question','Discard all changes?');
    await tab(0);await expanded([true,true,true]);await view(true,3);await expectText('#discard-question',tracked());
  });

  await scenario('Tab traverses visible Working tree controls in toolbar, section and row order',async()=>{
    await mouse('#discard-file-0');await inline('#file-confirm-0',tracked());await activate('#file-1');
    const order=['#expand-all','#collapse-all','#unified-view','#split-view',bulk,all,'#stash-open',
      '#file-0','#stage-file-0','#discard-file-0',confirm,cancel,'#file-diff-0',
      '#hunk-0-file-0','#stage-0-file-0','#discard-hunk-0-0','#hunk-1-file-0','#stage-1-file-0','#discard-hunk-0-1',
      '#file-1','#stage-file','#discard-file-1','#diff','#hunk-0','#stage-0','#discard-hunk-1-0','#file-2','#stage-file-2','#discard-file-2'];
    const outOfOrder=await ev(order=>order.slice(1).flatMap((selector,i)=>{
      const previous=document.querySelector(order[i]), current=document.querySelector(selector);
      const a=previous.getBoundingClientRect(), b=current.getBoundingClientRect();
      const sameRow=!previous.contains(current)&&a.top<b.bottom&&b.top<a.bottom;
      return (sameRow?b.left<a.left:b.top<a.top)?[[order[i],selector]]:[];
    }),order);
    assert.deepEqual(outOfOrder,[],'controls are rendered in visual row and column order');
    await focus(ev,order[0]);
    for(const selector of order){
      assert.equal(await active(),selector,`expected ${selector} in visual order`);await key('Tab');
    }
    assert.equal(await ev(inspector=>document.activeElement.closest(inspector)===null,inspector),true,'Tab leaves the inspector after the last visible control');
  });

  assert.deepEqual(errors,[]);
  assert.deepEqual(failures,[],'failing Working tree scenarios (see individual assertions above)');
});
