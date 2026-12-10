import assert from 'node:assert/strict';
import {assertConfirmHints} from './activation-assertions.mjs';
import {inChrome} from '../lib/browser.mjs';
import {boardURL,click,controlLayoutIssues,enter,focus,mouseClick,press,settleScroll,shownCount,wait,waitFor} from '../lib/helpers.mjs';
import {demoEvent,visible,visibleText} from '../lib/demo-events.mjs';
import {assertPoliteAnnouncements,clearLiveRegions,installLiveRegions,readLiveRegions} from '../lib/live-regions.mjs';

const file=boardURL('01-workbench.html');
const dialog='#commit-composer', opener='#commit-open', advanced='#commit-options', command='#commit-command-details';
const subject='#commit-message', body='#commit-body', submit='#commit-submit';
const amend='#commit-amend', skip='#commit-skip-hooks', confirm='#commit-confirm-skip', cancel='#commit-cancel-skip';
const hookStatus='#commit-hook-status', feedback='#feedback';
const draft='fix: round course progress', details='Keep fractional values until rendering.';
const plain='git commit -F -', amended='git commit --amend -F -', reword='git commit --amend --only -F -';
const noVerify='git commit --no-verify -F -';
const scope='Skip pre-commit and commit-msg hooks. prepare-commit-msg and post-commit still run';
const running=['Running hooks… pre-commit','Running hooks… commit-msg'];
const failure=hook=>`${hook} failed (exit 1)`;
const passed=sha=>`Committed ${sha} · hooks passed (pre-commit, commit-msg)`;
const skipped=sha=>`Committed ${sha} · hooks skipped`;
const waiting='Waiting for signing. If Git needs a passphrase or key, Cancel stops the commit.';
const refused='Git refused the commit (exit 128)';
const setting={skipAsk:'Settings: Confirm before skipping hooks · Off',hooksAlways:'Settings: Show hook output · Always',
  hooksNever:'Settings: Show hook output · Never',amendWarn:'Settings: Warn before amending · Off',
  signoff:'Settings: Add Signed-off-by by default · On',signAlways:'Settings: Sign commits · Always',
  signNever:'Settings: Sign commits · Never',defaults:'Settings: Commits · Defaults'};
const signatureError='Nothing was committed. Signing was on: check the output for the signature error.';

await inChrome(async ({open,size,ev,key,call,errors})=>{
  const failures=[];
  const scenario=async(label,test,width=1440,height=900)=>{
    await size(width,height);
    await open(file,'?theme=evolgit');
    await installLiveRegions(ev);
    try {
      await noHidden('initial composer');
      await test();
      console.log(`PASS: ${label}`);
    } catch(error) {
      failures.push(label);
      console.error(`FAIL: ${label}\n${error.stack}`);
    }
  };
  const text=selector=>visibleText(ev,selector);
  const value=selector=>ev(selector=>document.querySelector(selector).value,selector);
  const active=()=>ev(()=>`#${document.activeElement.id}`);
  const checked=selector=>ev(selector=>document.querySelector(selector).checked,selector);
  const activate=async selector=>{await focus(ev,selector);await key('Enter');};
  const type=async(selector,input)=>{
    await focus(ev,selector);
    assert.equal(await active(),selector,`${selector} should accept focus for typing`);
    await press(call,'a','KeyA',65,2);
    await call('Input.insertText',{text:input});
    assert.equal(await value(selector),input);
    assert.equal(await active(),selector,`${selector} should keep focus after typing`);
  };
  const modalOpen=()=>ev(selector=>document.querySelector(selector).matches(':modal'),dialog);
  const assertTrigger=async()=>{
    assert.ok(await visible(ev,opener),'Commit… remains rendered');
    assert.equal(await text(opener),'Commit…');
    if(await modalOpen()){
      // The background is inert while the modal is open. Check the name source here;
      // Chrome exposes the computed name again when the dialog is closed.
      assert.equal(await ev(selector=>{
        const trigger=document.querySelector(selector);
        return trigger.hasAttribute('aria-labelledby') ? null :
          trigger.getAttribute('aria-label') ?? trigger.textContent.trim();
      },opener),'Commit…');
    }else{
      const {root}=await call('DOM.getDocument',{depth:0});
      const {nodeId}=await call('DOM.querySelector',{nodeId:root.nodeId,selector:opener});
      const {nodes:[trigger]}=await call('Accessibility.getPartialAXTree',{nodeId,fetchRelatives:false});
      assert.equal(trigger.ignored,false);
      assert.equal(trigger.role.value,'button');
      assert.equal(trigger.name.value,'Commit…');
    }
  };
  const openEditor=async(expectedFocus=subject)=>{
    assert.equal(await modalOpen(),false,'editor is closed before opening');await assertTrigger();
    await mouseClick(ev,call,opener);
    assert.equal(await modalOpen(),true,'Commit trigger opens a native modal');
    assert.equal(await active(),expectedFocus);
    assert.equal(await text('#commit-subject-label'),'Subject');
    await assertTrigger();
    assert.ok(await visible(ev,body));
  };
  const closedEditor=async()=>{
    assert.equal(await modalOpen(),false,'editor is closed');
    assert.equal(await visible(ev,dialog),false);
    assert.equal(await active(),opener,'focus returns to the Commit trigger');
    await assertTrigger();
  };
  const openCommand=async()=>mouseClick(ev,call,`${command} summary`);
  const preview=async expectation=>{
    if(!await ev(selector=>document.querySelector(selector).open,command))await openCommand();
    assert.equal(await text('#commit-command'),expectation);
  };
  const noHidden=async label=>assert.deepEqual(await ev(()=>
    [...document.querySelectorAll('#commit-composer[hidden],#commit-composer [hidden]')]
      .filter(el=>el.getClientRects().length).map(el=>el.id||el.localName)),[],`${label}: elements with [hidden] must not render`);
  const insideViewport=async selector=>{
    await settleScroll(ev,selector);
    const geometry=await ev(selector=>{
      const {x,y,width,height,right,bottom}=document.querySelector(selector).getBoundingClientRect();
      return {x,y,width,height,right,bottom,viewport:[innerWidth,innerHeight]};
    },selector);
    assert.ok(geometry.width>0&&geometry.height>0&&geometry.x>=0&&geometry.y>=0&&
      geometry.right<=geometry.viewport[0]&&geometry.bottom<=geometry.viewport[1],`${selector} must be inside the viewport: ${JSON.stringify(geometry)}`);
  };
  const tab=async index=>{
    assert.equal(await modalOpen(),false,'close the editor before switching tabs');
    await mouseClick(ev,call,`#repo-tab-${index}`);
    assert.equal(await text('#repo-tabs [role=tab][aria-selected=true] strong'),['evolcampus-web','evolcampus-api'][index]);
  };
  const commitEnabled=async reason=>{
    assert.equal(await ev(selector=>document.querySelector(selector).getAttribute('aria-disabled'),submit),String(Boolean(reason)));
    assert.equal(await text('#commit-blocked'),reason);
  };
  const history=async()=>shownCount(await text('#history-count'),'commit');
  const staged=async()=>shownCount(await text('#index-summary'),'staged hunk');
  const head=async()=>ev(()=>{
    const row=document.querySelector('#revisions li .revision-meta code').closest('li');
    return {sha:row.querySelector('code').innerText, title:row.querySelector('.revision-title').innerText,
      authorDate:row.querySelector('.revision-meta span').innerText.replace(/\s+/g,' ').trim()};
  });
  const waitText=(selector,expected)=>waitFor(ev,(selector,expected)=>{
    const el=document.querySelector(selector);
    return el.getClientRects().length&&el.innerText.trim().includes(expected);
  },`${selector} to show ${expected}`,selector,expected);
  const stageAndDraft=async()=>{
    await click(ev,'#stage-0');await openEditor();
    await type(subject,draft);await enter(ev,body,details);
    assert.deepEqual(await draftFields(),[draft,details]);
    await assertTrigger();assert.equal(await text(submit),'Commit');
    assert.equal(await staged(),1);
    await commitEnabled('');
    await noHidden('expanded draft');
  };
  const draftFields=async()=>[await value(subject),await value(body)];
  const announcements=async(label,expected,regions)=>{
    const entries=(await readLiveRegions(ev)).filter(({id})=>['feedback','external-announcement','commit-announcement','commit-banner'].includes(id));
    assertPoliteAnnouncements(entries,expected,label);
    assert.deepEqual(entries.map(({id})=>id),regions,`${label}: live region must be outside the modal only after it closes`);
  };
  const modalAnnouncement='commit-announcement', bannerAnnouncement='commit-banner';
  // A refused attempt shows its reason in a banner above Message (the announcement, no close button); '' = no banner.
  const banner=async reason=>{
    assert.equal(await text('#commit-banner'),reason);
    assert.deepEqual(await ev(()=>{
      const region=document.querySelector('#commit-banner'), note=region.querySelector('.commit-banner');
      return {role:region.getAttribute('role'),live:region.getAttribute('aria-live'),
        inside:region.closest('#commit-composer')!==null,above:region.nextElementSibling?.id==='commit-scroll',
        buttons:region.querySelectorAll('button,[role=button]').length,alertIcon:note?.querySelector('use')?.getAttribute('href')??null};
    }),{role:'status',live:null,inside:true,above:true,buttons:0,alertIcon:reason?'#i-alert':null});
  };
  const afterSuccess=async()=>{
    await closedEditor();
    assert.deepEqual(await draftFields(),['','']);
    assert.equal(await text('#commit-draft'),'No message yet');
  };
  const rewordOnly=async()=>{
    await focus(ev,'#commit-amend-mode');
    assert.equal(await active(),'#commit-amend-mode');
    await press(call,'End','End',35);
  };

  for(const [repo,name,hunks] of [[0,'web',0],[0,'web',1],[1,'api',0]]){
    await scenario(`amend and skip hooks are available in the modal for ${name} with ${hunks} staged hunks`,async()=>{
      await tab(repo);
      if(hunks)await click(ev,'#stage-0');
      assert.equal(await staged(),hunks);
      assert.equal(await text('#commit-staged'),hunks?'1 hunk staged':'Nothing staged');
      await openEditor();
      assert.equal(await text('#commit-staged-title'),'Staged changes');
      if(hunks){
        assert.match(await text('#commit-staged-list'),/^src\/features\/progress\/course-progress\.ts Modified · Partially staged /);
        assert.equal(await ev(()=>document.querySelector('#commit-staged-list li').querySelectorAll('button,input,select,textarea,a[href]').length),0);
      } else {
        assert.equal(await text('#commit-staged-note'),'Nothing staged');
        assert.equal(await visible(ev,'#commit-staged-list'),false);
      }
      for(const [selector,label] of [[amend,'Amend previous commit'],[skip,'Skip pre-commit and commit-msg hooks']]){
        assert.ok(await visible(ev,selector));
        assert.equal(await text(`label:has(${selector})`),label);
      }
      assert.equal(await ev(selector=>document.querySelector(selector).disabled,skip),Boolean(repo));
      if(repo)assert.equal(await text('#commit-skip-help'),'This repository has no commit hooks');
      await noHidden(`${name} editor open`);
    });
  }

  await scenario('plain commit blocks until a hunk and a subject are supplied; hooks and history confirm success',async()=>{
    assert.equal(await history(),9);
    await openEditor();await preview(plain);await commitEnabled('Stage changes to commit');await banner('');
    await clearLiveRegions(ev);await activate(submit);assert.equal(await history(),9);
    await banner('Stage changes to commit');assert.equal(await active(),submit,'nothing staged: no control in the editor fixes it, focus stays');
    await announcements('primary button blocked',['Stage changes to commit'],[bannerAnnouncement]);
    await mouseClick(ev,call,'#commit-cancel');await closedEditor();
    await click(ev,'#stage-0');await wait(ev,650);await openEditor();await commitEnabled('Enter a commit subject');await banner('');
    await clearLiveRegions(ev);await activate(submit);
    await banner('Enter a commit subject');assert.equal(await active(),subject,'an empty subject sends focus to Subject');
    await commitEnabled('Enter a commit subject');
    await announcements('primary button blocked',['Enter a commit subject'],[bannerAnnouncement]);
    await type(subject,draft);await banner('');await enter(ev,body,details);await commitEnabled('');await wait(ev,650);
    assert.deepEqual(await draftFields(),[draft,details]);
    await clearLiveRegions(ev);
    await activate(submit);
    await waitText(feedback,'hooks passed (pre-commit, commit-msg)');
    assert.equal(await history(),10);
    const top=await head();
    assert.match(top.sha,/^[0-9a-f]{7,40}$/);
    assert.ok(top.title.startsWith(draft),`new subject is at the top: ${top.title}`);
    assert.match(top.authorDate,/^Example User · (?:Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec) \d{1,2},? \d{2}:\d{2}$/);
    assert.equal(await text(feedback),passed(top.sha));
    await announcements('plain commit',[...running,passed(top.sha)],[modalAnnouncement,modalAnnouncement,'feedback']);
    await afterSuccess();
    await openEditor();
    assert.equal(await text(hookStatus),passed(top.sha));
    await noHidden('successful commit');
  });

  await scenario('local HEAD is prefilled and reword-only replaces it without consuming staged changes',async()=>{
    const before=await head(), total=await history();
    await click(ev,'#stage-0');await openEditor();await click(ev,amend);
    assert.equal(await text('#commit-replaces'),`Replaces ${before.sha} · ${await value(subject)}`);
    assert.ok(before.title.startsWith(await value(subject))&&(await value(subject)).length>0,'subject is taken from the visible HEAD');
    assert.match(await text('#commit-upstream'),/^Not on origin\/.+/);
    assert.equal(await text(submit),'Amend commit');
    await assertTrigger();
    await preview(amended);
    await rewordOnly();await preview(reword);
    assert.equal(await text('#commit-staged-note'),'Reword only · staged changes are not included');
    assert.equal(await visible(ev,'#commit-staged-list'),false);
    await type(subject,'fix: clarify progress calculation');
    const index=await text('#index-summary');
    assert.equal(await staged(),1);
    await noHidden('reword only');
    await activate(submit);await waitText(feedback,'Amended ');
    await afterSuccess();
    await openEditor();await waitText(hookStatus,'Amended ');
    await key('Escape');await closedEditor();
    const after=await head();
    assert.notEqual(after.sha,before.sha);
    assert.ok(after.title.startsWith('fix: clarify progress calculation'));
    assert.equal(await history(),total);
    assert.equal(await text('#index-summary'),index,'reword-only keeps the staged hunk');
    assert.match(await text('#stage-0'),/^Unstage/);
    await noHidden('successful reword');
  });

  for(const amending of [true,false])await scenario(amending?'Amend rejects each early pointer click but accepts fresh Enter':'ordinary Commit accepts an immediate pointer click',async()=>{
    const original=await head(), total=await history();
    await stageAndDraft();await clearLiveRegions(ev);
    if(amending){
      await mouseClick(ev,call,amend);assert.equal(await text(submit),'Amend commit');
      for(const attempt of [1,2]){
        await mouseClick(ev,call,submit);
        assert.deepEqual(await head(),original);assert.equal(await history(),total);
        assert.equal(await modalOpen(),true);await assertConfirmHints(ev,attempt,`early Amend click ${attempt}`);
      }
      await activate(submit);await waitText(feedback,'Amended ');
      assert.equal(await history(),total);assert.notEqual((await head()).sha,original.sha);
    } else {
      await mouseClick(ev,call,submit);
      await waitText(feedback,'hooks passed (pre-commit, commit-msg)');
      assert.equal(await history(),total+1);
    }
    await afterSuccess();
  });

  await scenario('published HEAD explains the force push and never pushes on amend',async()=>{
    await tab(1);const before=await head(),total=await history();
    await openEditor();await click(ev,amend);await preview(amended);
    assert.equal(await text('#commit-replaces'),`Replaces ${before.sha} · ${await value(subject)}`);
    const warning=await text('#commit-upstream');
    assert.equal(await ev(()=>document.querySelector('#commit-upstream use').getAttribute('href')),'#i-alert');
    assert.match(warning,/already on origin\/[^.]+\. Amending replaces it; pushing it afterwards needs a force push, which EvolGit never does without asking\./);
    const upstream=warning.match(/already on (origin\/[^.]+)\./)[1];
    await noHidden('published amend warning');
    await activate(submit);
    // The warning is mandatory. A separate rewrite confirmation, when offered,
    // must keep HEAD intact until confirmed and allow cancelling the rewrite.
    const cancelRewrite=await ev(()=>[...document.querySelectorAll('#commit-composer button:not(#commit-cancel)')]
      .find(button=>button.getClientRects().length&&button.innerText.trim()==='Cancel')?.id);
    if(cancelRewrite){
      assert.deepEqual(await head(),before);
      await noHidden('published rewrite confirmation');
      await activate(`#${cancelRewrite}`);
      assert.deepEqual(await head(),before);
      return;
    }
    assert.match(await text(feedback),new RegExp(`^Amended ${before.sha} → [0-9a-f]+$`));
    await afterSuccess();
    assert.notEqual((await head()).sha,before.sha);
    assert.equal(await history(),total+1,'the published commit remains reachable from origin and the amended commit is new');
    await enter(ev,'#history-filter',upstream,'change');
    assert.equal((await head()).sha,before.sha,'the remote ref still points to the original commit');
  });

  await scenario('skip confirmation names skipped and remaining hooks, including post-rewrite for amend',async()=>{
    await stageAndDraft();await click(ev,skip);
    assert.match(await text('#commit-confirm'),/^Skip hooks for this commit\?/);
    assert.equal(await text('#commit-skip-scope'),`${scope}.`);
    await noHidden('plain skip confirmation');
    await focus(ev,subject);await clearLiveRegions(ev);await key('Enter',2);
    await banner('Confirm whether to skip hooks');assert.equal(await active(),confirm,'a pending confirmation sends focus to its button');
    await announcements('Ctrl+Enter during the skip confirmation',['Confirm whether to skip hooks'],[bannerAnnouncement]);
    await activate(cancel);assert.equal(await checked(skip),false);await banner('');await preview(plain);
    await click(ev,amend);await click(ev,skip);
    assert.equal(await text('#commit-skip-scope'),`${scope}; post-rewrite still runs when amending.`);
    await noHidden('amend skip confirmation');
    await activate(cancel);assert.equal(await checked(skip),false);await preview(amended);
    await click(ev,amend);await click(ev,skip);await activate(confirm);
    assert.equal(await checked(skip),true);
    assert.equal(await text(submit),'Commit · hooks skipped');await preview(noVerify);
    await assertTrigger();
    await click(ev,amend);
    assert.equal(await text(submit),'Amend commit · hooks skipped');
    await preview('git commit --amend --no-verify -F -');
    await assertTrigger();
    await noHidden('confirmed skip with amend');
    await key('Escape');await closedEditor();
  });

  for(const [width,height] of [[1440,900],[1024,640]]){
    await scenario(`pre-commit failure keeps the draft and provides in-viewport recovery at ${width}×${height}`,async()=>{
      const before=await history(),original=await head();
      await demoEvent(ev,'Hook fails (pre-commit)');await stageAndDraft();
      await clearLiveRegions(ev);await activate(submit);
      await waitText(hookStatus,failure('pre-commit'));
      assert.match(await text('#commit-hook-log'),/Unexpected console statement \(no-console\).*Lint failed with 1 error\./);
      assert.equal(await text('#commit-hook-consequence'),'Nothing was committed');
      assert.equal(await history(),before);assert.deepEqual(await head(),original);
      assert.deepEqual(await draftFields(),[draft,details]);
      assert.equal(await text('#commit-hook-retry'),'Retry');
      assert.equal(await text('#commit-hook-skip'),'Commit without hooks…');
      for(const selector of ['#commit-hook-retry','#commit-hook-skip'])await insideViewport(selector);
      await noHidden('pre-commit failure');
      await announcements('pre-commit failure',[running[0],`${failure('pre-commit')} Nothing was committed`],[modalAnnouncement,modalAnnouncement]);
      if(width===1440){
        await clearLiveRegions(ev);await activate('#commit-hook-skip');
        assert.equal(await visible(ev,'#commit-confirm'),false,'early Skip recovery cannot open a confirmation');
        assert.equal(await history(),before);await announcements('early Skip recovery',[],[]);
        await wait(ev,650);await activate('#commit-hook-skip');await noHidden('failure recovery confirmation');
        assert.equal(await text('#commit-skip-scope'),`${scope}.`);
        await activate(cancel);
        assert.equal(await text(hookStatus),failure('pre-commit'));
        assert.equal(await text('#commit-hook-consequence'),'Nothing was committed');
        assert.equal(await checked(skip),false);
        assert.equal(await history(),before);assert.deepEqual(await draftFields(),[draft,details]);
        await noHidden('failure after cancel');
        await activate('#commit-hook-skip');
        await clearLiveRegions(ev);await activate(confirm);
        assert.equal(await history(),before+1,'confirm commits immediately, without running hooks');
        const outcome=skipped((await head()).sha);
        assert.equal(await text(feedback),outcome);
        await announcements('skip recovery',[outcome],['feedback']);
        await afterSuccess();await openEditor();
        for(const selector of [hookStatus,'#commit-hooks','#commit-hook-actions','#commit-confirm'])assert.equal(await visible(ev,selector),false,`${selector} cleared`);
        await noHidden('failure recovered by skipping');
      }
    },width,height);
  }

  await scenario('commit-msg failure announces the outcome and Retry runs the hooks again',async()=>{
    const before=await history();
    await demoEvent(ev,'Hook fails (commit-msg)');await stageAndDraft();
    await clearLiveRegions(ev);await activate(submit);
    await waitText(hookStatus,failure('commit-msg'));
    assert.match(await text('#commit-hook-log'),/pre-commit: passed.*Subject does not match the repository’s commit convention/);
    assert.equal(await text('#commit-hook-consequence'),'Nothing was committed');
    assert.equal(await history(),before);assert.deepEqual(await draftFields(),[draft,details]);
    const failureFeedback=await text('#commit-announcement');
    await noHidden('commit-msg failure');
    await announcements('commit-msg failure',[...running,`${failure('commit-msg')} Nothing was committed`],[modalAnnouncement,modalAnnouncement,modalAnnouncement]);
    await clearLiveRegions(ev);await mouseClick(ev,call,'#commit-hook-retry');
    assert.equal(await text(hookStatus),failure('commit-msg'));assert.equal(await history(),before);
    await announcements('early Retry',[],[]);
    await wait(ev,650);await activate('#commit-hook-retry');
    await waitText(feedback,'hooks passed (pre-commit, commit-msg)');
    assert.equal(await history(),before+1);
    await announcements('retry',[...running,passed((await head()).sha)],[modalAnnouncement,modalAnnouncement,'feedback']);
    await afterSuccess();await openEditor();
    await waitText(hookStatus,'hooks passed (pre-commit, commit-msg)');
    await noHidden('successful retry');
    assert.match(failureFeedback,/commit-msg failed \(exit 1\).*Nothing was committed/,`the modal live region must carry the failure outcome as well as the hook status; got ${JSON.stringify(failureFeedback)}`);
  });

  await scenario('slow hook shows Stop and can be stopped without committing',async()=>{
    const before=await history();
    await demoEvent(ev,setting.hooksAlways);await demoEvent(ev,'Hook runs long');await stageAndDraft();
    await clearLiveRegions(ev);await activate(submit);
    await waitText(hookStatus,'Hook is taking longer than usual');
    assert.equal(await text('#commit-hook-stop'),'Stop');
    assert.match(await text('#commit-hook-log'),/Waiting for lint checks/);
    await noHidden('slow hook');
    await activate('#commit-hook-stop');
    assert.equal(await text(hookStatus),'Hook stopped. Nothing was committed.');
    assert.equal(await visible(ev,'#commit-hook-stop'),false);
    assert.equal(await history(),before);assert.deepEqual(await draftFields(),[draft,details]);
    await announcements('stopped hook',[running[0],'Hook is taking longer than usual','Hook stopped. Nothing was committed.'],
      [modalAnnouncement,modalAnnouncement,modalAnnouncement]);
    await noHidden('stopped hook');
  });

  for(const stop of ['Cancel','Escape'])await scenario(`signed commit waits for the signature and ${stop} stops it without committing`,async()=>{
    const before=await history(),original=await head();
    await demoEvent(ev,'Signing waits for a key');await stageAndDraft();
    await enter(ev,'#commit-sign','on','change');await preview('git commit -S -F -');
    await clearLiveRegions(ev);await activate(submit);
    await waitText(hookStatus,waiting);
    assert.equal(await visible(ev,'#commit-hook-consequence'),false);
    assert.equal(await visible(ev,'#commit-hook-actions'),false);
    assert.equal(await text('#commit-cancel'),'Cancel');
    await commitEnabled('Commit in progress');
    assert.equal(await history(),before);assert.deepEqual(await head(),original);
    await noHidden('waiting for signing');
    await announcements('waiting for signing',[...running,waiting],[modalAnnouncement,modalAnnouncement,modalAnnouncement]);
    if(stop==='Cancel')await activate('#commit-cancel');else await key('Escape');
    assert.equal(await modalOpen(),true,`${stop} stops the commit instead of closing the editor`);
    assert.equal(await text(hookStatus),'Commit stopped. Nothing was committed.');
    assert.equal(await history(),before);assert.deepEqual(await head(),original);
    assert.deepEqual(await draftFields(),[draft,details]);
    await commitEnabled('');
    await announcements('stopped signing',[...running,waiting,'Commit stopped. Nothing was committed.'],
      [modalAnnouncement,modalAnnouncement,modalAnnouncement,modalAnnouncement]);
    await noHidden('stopped signing');
    await key('Escape');await closedEditor();
  });

  for(const [width,height] of [[1440,900],[1024,640]])await scenario(`refused signature is a failure with in-viewport recovery at ${width}×${height}`,async()=>{
    const before=await history(),original=await head();
    await demoEvent(ev,'Signing fails');await stageAndDraft();
    await enter(ev,'#commit-sign','on','change');
    await clearLiveRegions(ev);await activate(submit);
    await waitText(hookStatus,refused);
    assert.equal(await text('#commit-hook-consequence'),signatureError);
    assert.match(await text('#commit-hook-log'),/gpg failed to sign the data.*failed to write commit object/);
    assert.equal(await history(),before);assert.deepEqual(await head(),original);
    assert.deepEqual(await draftFields(),[draft,details]);
    assert.equal(await text('#commit-hook-retry'),'Retry');
    assert.equal(await visible(ev,'#commit-hook-skip'),false,'skipping hooks does not recover a signature failure');
    await insideViewport('#commit-hook-retry');
    await noHidden('refused signature');
    await announcements('refused signature',[...running,waiting,`${refused} ${signatureError}`],[modalAnnouncement,modalAnnouncement,modalAnnouncement,modalAnnouncement]);
    if(width===1440){
      await wait(ev,650);await activate('#commit-hook-retry');
      await waitText(feedback,'hooks passed (pre-commit, commit-msg)');
      assert.equal(await history(),before+1);
      await afterSuccess();
    }
  },width,height);

  await scenario('Confirm before skipping hooks Off: Skip hooks asks nothing and says hooks will be skipped; recovery still asks',async()=>{
    const before=await history();
    await demoEvent(ev,setting.skipAsk);await demoEvent(ev,'Hook fails (pre-commit)');await stageAndDraft();
    await clearLiveRegions(ev);await click(ev,skip);
    assert.equal(await visible(ev,'#commit-confirm'),false,'no confirmation is asked');
    assert.equal(await checked(skip),true);
    assert.equal(await text(submit),'Commit · hooks skipped');await preview(noVerify);
    await announcements('skip without confirmation',['Pre-commit and commit-msg hooks will be skipped.'],[modalAnnouncement]);
    await noHidden('skip without confirmation');
    await clearLiveRegions(ev);await click(ev,skip);assert.equal(await checked(skip),false);await preview(plain);
    await announcements('hooks will run',['Pre-commit and commit-msg hooks will run.'],[modalAnnouncement]);
    await activate(submit);await waitText(hookStatus,failure('pre-commit'));
    await wait(ev,650);await activate('#commit-hook-skip');
    assert.match(await text('#commit-confirm'),/^Skip hooks for this commit\?/,'recovery still asks');
    assert.equal(await checked(skip),false);assert.equal(await history(),before);
    await noHidden('recovery confirmation');
  });

  // Show hook output: "Only when a hook fails" (default), "Always", "Never". The log is the only thing the setting hides.
  for(const [mode,event,shown] of [['Only when a hook fails',null,{refused:true,running:false,other:false}],
    ['Always',setting.hooksAlways,{refused:true,running:true,other:true}],['Never',setting.hooksNever,{refused:false,running:false,other:false}]]){
    const arrange=async hook=>{if(event)await demoEvent(ev,event);await demoEvent(ev,hook);await stageAndDraft();await clearLiveRegions(ev);await activate(submit);};
    const log=async(label,expected)=>{
      assert.equal(await visible(ev,'#commit-hooks'),expected,`${mode}: hook log ${label}`);
      assert.equal(await visible(ev,'#commit-hook-log'),expected,`${mode}: hook log ${label}`);
      await noHidden(`${mode} ${label}`);
    };
    await scenario(`Show hook output ${mode}: a refused commit keeps status, consequence and recovery`,async()=>{
      const before=await history();
      await arrange('Hook fails (pre-commit)');await waitText(hookStatus,failure('pre-commit'));
      await log('after a refusal',shown.refused);
      if(shown.refused)assert.match(await text('#commit-hook-log'),/Unexpected console statement \(no-console\)/);
      assert.equal(await text('#commit-hook-consequence'),'Nothing was committed');
      assert.equal(await text('#commit-hook-retry'),'Retry');assert.equal(await text('#commit-hook-skip'),'Commit without hooks…');
      assert.equal(await history(),before);assert.deepEqual(await draftFields(),[draft,details]);
      await announcements('refusal',[running[0],`${failure('pre-commit')} Nothing was committed`],[modalAnnouncement,modalAnnouncement]);
    });
    await scenario(`Show hook output ${mode}: a running and a stopped hook`,async()=>{
      await arrange('Hook runs long');await waitText(hookStatus,'Hook is taking longer than usual');
      assert.equal(await text('#commit-hook-stop'),'Stop');
      await log('while hooks run',shown.running);
      await activate('#commit-hook-stop');
      assert.equal(await text(hookStatus),'Hook stopped. Nothing was committed.');
      await log('after a stop',shown.other);
    });
    await scenario(`Show hook output ${mode}: a hook notice stays and the log follows the setting`,async()=>{
      const notice='A hook modified files while committing. Check what the commit contains.';
      await arrange('Hook changes files');await waitText(feedback,notice);
      await afterSuccess();await openEditor();
      assert.equal(await text(hookStatus),notice);
      await log('with a hook notice',shown.other);
    });
  }

  await scenario('Warn before amending Off: a published tip says where it is without the force-push warning',async()=>{
    await demoEvent(ev,setting.amendWarn);await tab(1);
    const before=await head();
    await openEditor();await click(ev,amend);
    const note=await text('#commit-upstream');
    assert.match(note,/^This commit is already on origin\/[^.\s]+\.$/);
    assert.equal(await ev(()=>document.querySelector('#commit-upstream use').getAttribute('href')),'#i-info');
    assert.equal(await text('#commit-replaces'),`Replaces ${before.sha} · ${await value(subject)}`);
    await preview(amended);await noHidden('published amend without warning');
  });

  await scenario('Sign-off by default and Sign commits seed new drafts only',async()=>{
    await demoEvent(ev,setting.signoff);await demoEvent(ev,setting.signAlways);
    await openEditor();
    assert.equal(await checked('#commit-signoff'),true);assert.equal(await value('#commit-sign'),'on');
    await preview('git commit -s -S -F -');
    await key('Escape');await closedEditor();
    await demoEvent(ev,setting.signNever);
    await openEditor(subject);
    assert.equal(await value('#commit-sign'),'on','a draft that already exists keeps its options');
    await key('Escape');await closedEditor();
    await tab(1);await openEditor();
    assert.equal(await checked('#commit-signoff'),true);assert.equal(await value('#commit-sign'),'off');
    await preview('git commit -s --no-gpg-sign -F -');
    await key('Escape');await closedEditor();
    await demoEvent(ev,setting.defaults);await tab(0);
    await click(ev,'#stage-0');await openEditor();
    await type(subject,draft);await activate(submit);
    await waitText(feedback,'hooks passed (pre-commit, commit-msg)');
    await afterSuccess();await openEditor();
    assert.equal(await checked('#commit-signoff'),false,'after Commits · Defaults a new draft starts plain');
    assert.equal(await value('#commit-sign'),'follow');await preview(plain);
  });

  await scenario('successful hook that changes files warns the user to check the commit',async()=>{
    const before=await history();
    const notice='A hook modified files while committing. Check what the commit contains.';
    await demoEvent(ev,'Hook changes files');await stageAndDraft();
    await clearLiveRegions(ev);await activate(submit);
    await waitText(feedback,notice);
    assert.equal(await text(feedback),`${passed((await head()).sha)} · ${notice}`);
    assert.equal(await history(),before+1);
    await announcements('hook changed files',[...running,`${passed((await head()).sha)} · ${notice}`],[modalAnnouncement,modalAnnouncement,'feedback']);
    await afterSuccess();await openEditor();
    assert.equal(await text(hookStatus),notice);
    await noHidden('hook changed files');
  });

  await scenario('commit options and co-author validation update the visible preview',async()=>{
    await openEditor();await type(subject,draft);await commitEnabled('Stage changes to commit');
    assert.equal(await visible(ev,'#commit-allow-empty'),false);
    assert.equal(await text('label:has(#commit-signoff)'),'Add Signed-off-by (-s)');
    assert.equal(await text('label[for=commit-sign]'),'Sign');
    const options=await ev(()=>[...document.querySelectorAll('#commit-sign option')].map(option=>option.label));
    assert.deepEqual(options,['Follow Git configuration (signing is off)','Sign this commit','Do not sign this commit']);
    await click(ev,'#commit-signoff');await enter(ev,'#commit-sign','on','change');
    await preview('git commit -s -S -F -');
    await enter(ev,'#commit-sign','off','change');
    await mouseClick(ev,call,`${advanced} summary`);
    await click(ev,'#commit-allow-empty');await commitEnabled('');
    assert.equal(await text('#commit-allow-empty-option'),'Allow empty commit');
    assert.equal(await staged(),0);
    const optionsPreview='git commit -s --no-gpg-sign --allow-empty';
    await preview(`${optionsPreview} -F -`);
    await enter(ev,'#commit-coauthor','Not an email');await click(ev,'#commit-add-coauthor');
    assert.equal(await active(),'#commit-coauthor');
    assert.match(await text('#commit-coauthor-error'),/Enter a name and email: Name <email>\./);
    assert.equal(await text('#commit-coauthors'),'');await preview(`${optionsPreview} -F -`);
    await noHidden('invalid co-author');
    const coauthor='Example User <user@example.invalid>';
    await enter(ev,'#commit-coauthor',coauthor);await click(ev,'#commit-add-coauthor');
    assert.equal(await active(),'#commit-coauthor');
    assert.equal(await text('#commit-coauthor-error'),'');
    assert.equal(await text('#commit-coauthors button'),coauthor);
    assert.equal(await ev(()=>document.querySelector('#commit-coauthors button').getAttribute('aria-label')),`Remove co-author ${coauthor}`);
    await preview(`${optionsPreview} --trailer 'Co-authored-by: ${coauthor}' -F -`);
    await noHidden('valid co-author');
    await click(ev,'#commit-coauthors button');assert.equal(await active(),'#commit-coauthor');
    assert.equal(await text('#commit-coauthors'),'');await preview(`${optionsPreview} -F -`);
    await noHidden('co-author removed');
  });

  for(const [command,target,expected] of [
    ['Git: Commit staged changes',subject,plain],['Git: Amend last commit',subject,amended],['Git: Reword last commit',subject,reword],
    ['Git: Commit without running hooks',confirm,noVerify],
  ])await scenario(`keyboard palette: ${command}`,async()=>{
    await key('p',2);
    assert.equal(await active(),'#command-query');
    await call('Input.insertText',{text:command});
    assert.equal(await text('#command-list [role=option] strong'),command);
    assert.equal(await visible(ev,'#command-list [aria-selected=true]'),false,'a write command is not selected by default');
    await key('Enter');assert.equal(await active(),'#command-query');
    await key('ArrowDown');
    assert.equal(await text('#command-list [aria-selected=true] strong'),command);
    await key('Enter');
    await waitFor(ev,target=>`#${document.activeElement.id}`===target,'focus after running the palette command',target);
    assert.equal(await modalOpen(),true,'palette command opens the modal');
    await preview(expected);
    await noHidden(command);
  });

  await scenario('draft, options and amend mode are independent per repository tab',async()=>{
    await openEditor();await type(subject,draft);await enter(ev,body,details);
    await click(ev,'#commit-signoff');await enter(ev,'#commit-sign','off','change');
    await click(ev,skip);await activate(confirm);
    await preview('git commit --no-verify -s --no-gpg-sign -F -');
    await key('Escape');await closedEditor();
    await tab(1);await openEditor();assert.deepEqual(await draftFields(),['','']);await preview(plain);
    await click(ev,amend);await rewordOnly();await type(subject,'refactor: api draft');
    await preview(reword);await noHidden('api draft');
    await key('Escape');await closedEditor();
    await tab(0);await openEditor(body);assert.deepEqual(await draftFields(),[draft,details]);
    assert.equal(await checked(amend),false);assert.equal(await checked(skip),true);
    await preview('git commit --no-verify -s --no-gpg-sign -F -');await noHidden('restored web draft');
    await key('Escape');await closedEditor();
    await tab(1);await openEditor(body);assert.equal(await value(subject),'refactor: api draft');await preview(reword);
    await noHidden('restored api draft');
  });

  const tabOrder=[subject,body,'#commit-coauthor','#commit-add-coauthor',amend,skip,'#commit-signoff','#commit-sign',
    `${advanced} summary`,`${command} summary`,'#commit-cancel',submit];
  const expectFocus=selector=>ev(selector=>document.activeElement===document.querySelector(selector),selector);
  for(const filled of [false,true])await scenario(`Commit modal Tab order ${filled?'with':'without'} text`,async()=>{
    await openEditor();
    if(filled)await type(subject,draft);
    const tabKey={key:'Tab',code:'Tab',windowsVirtualKeyCode:9};
    for(const selector of tabOrder){
      assert.ok(await expectFocus(selector),`expected focus on ${selector}, got ${await active()}`);
      if(selector===subject)await call('Input.dispatchKeyEvent',{...tabKey,type:'rawKeyDown'});
      else if(selector===body){
        await call('Input.dispatchKeyEvent',{...tabKey,type:'rawKeyDown',autoRepeat:true});
        await call('Input.dispatchKeyEvent',{...tabKey,type:'keyUp'});
      }else await key('Tab');
    }
    assert.equal(await active(),subject,'Tab wraps from Commit to Subject');
    await key('Tab',8);
    assert.equal(await active(),submit,'Shift+Tab wraps from Subject to Commit');
    assert.equal(await modalOpen(),true);
  });

  await scenario('Escape keeps the draft and restores focus; reopening focuses Body when Subject is filled',async()=>{
    await openEditor();
    await type(subject,draft);await type(body,details);
    assert.equal(await text('#commit-draft'),draft);
    await key('Escape');await closedEditor();
    assert.equal(await text('#commit-draft'),draft);
    await openEditor(body);
    assert.deepEqual(await draftFields(),[draft,details]);
  });

  await scenario('Ctrl+Enter opens the modal, reports blocked writes, and commits once when valid',async()=>{
    const initialHead=await head(), total=await history();
    const shortcut=()=>key('Enter',2);
    const invalid=async(reason,hunks,focused)=>{
      await clearLiveRegions(ev);await shortcut();
      assert.equal(await modalOpen(),true,'invalid submission leaves the modal open');
      await commitEnabled(reason);await banner(reason);
      assert.equal(await active(),focused,`${reason}: focus goes to the control that fixes it`);
      await announcements('Ctrl+Enter blocked',[reason],[bannerAnnouncement]);
      assert.equal(await history(),total);
      assert.deepEqual(await head(),initialHead);
      assert.equal(await staged(),hunks);
    };
    assert.equal(await modalOpen(),false);
    assert.equal(await text(opener),'Commit…');
    await shortcut();
    assert.equal(await modalOpen(),true);
    assert.equal(await active(),subject);
    assert.deepEqual(await head(),initialHead);
    await invalid('Stage changes to commit',0,subject);
    await key('Escape');await closedEditor();
    await click(ev,'#stage-0');await wait(ev,650);
    await shortcut();
    assert.equal(await modalOpen(),true);
    assert.equal(await active(),subject);
    await invalid('Enter a commit subject',1,subject);
    await focus(ev,body);await wait(ev,650);
    // The banner already shows this text, so reset the capture first: only a fresh
    // announcement from the retry can satisfy the assertion below.
    await clearLiveRegions(ev);await shortcut();await banner('Enter a commit subject');
    assert.equal(await active(),subject,'a repeated refusal focuses Subject again');
    await announcements('repeated Ctrl+Enter refusal',['Enter a commit subject'],[bannerAnnouncement]);
    await type(subject,draft);await banner('');await type(body,details);
    await key('Escape');await closedEditor();
    await wait(ev,650);await shortcut();
    assert.equal(await modalOpen(),true);
    assert.equal(await active(),body);
    assert.deepEqual(await draftFields(),[draft,details]);
    assert.deepEqual(await head(),initialHead);
    await clearLiveRegions(ev);await shortcut();
    await waitText(feedback,'hooks passed (pre-commit, commit-msg)');
    const top=await head();
    assert.equal(await history(),total+1);
    assert.ok(top.title.startsWith(draft));
    assert.equal(await staged(),0);
    await announcements('Ctrl+Enter success',[...running,passed(top.sha)],[modalAnnouncement,modalAnnouncement,'feedback']);
    await afterSuccess();
    await openEditor();await click(ev,amend);
    assert.deepEqual(await draftFields(),[draft,details],'the committed message is loaded when amending');
  });

  const noHooks='This repository has no commit hooks';
  const skipHelp='prepare-commit-msg and post-commit still run';
  const help='#commit-skip-help';
  const expectHelp=async(label,expected)=>{
    assert.equal(await text(help),expected,`${label}: Skip hooks help`);
    await insideViewport(help);
  };
  const pageLayout=async()=>{
    const g=await ev(()=>{
      const page=document.scrollingElement, column=document.querySelector('#repository-history');
      const modal=document.querySelector('#commit-composer'), trigger=document.querySelector('#commit-trigger');
      return {
        triggerInCommits:column.contains(trigger)&&trigger.contains(document.querySelector('#commit-open')),
        modalInCommits:column.contains(modal), native:modal instanceof HTMLDialogElement,
        triggerHeight:trigger.getBoundingClientRect().height,historyHeight:document.querySelector('#revisions').getBoundingClientRect().height,
        page:[page.scrollWidth,page.scrollHeight,page.scrollLeft,page.scrollTop],viewport:[innerWidth,innerHeight],
      };
    });
    assert.ok(g.triggerInCommits&&!g.modalInCommits&&g.native,JSON.stringify(g));
    const [scrollWidth,scrollHeight,scrollX,scrollY]=g.page;
    assert.ok(scrollWidth<=g.viewport[0]&&scrollHeight<=g.viewport[1]&&!scrollX&&!scrollY,
      `Workbench page must not scroll: ${JSON.stringify(g)}`);
    return g;
  };
  const opensDownward=async(details,content)=>{
    const g=await ev((details,content)=>{
      const wrapper=document.querySelector(details);
      const summary=wrapper.querySelector('summary').getBoundingClientRect();
      const contents=wrapper.querySelector(content).getBoundingClientRect();
      return {open:wrapper.open,summaryBottom:summary.bottom,contentTop:contents.top,contentHeight:contents.height};
    },details,content);
    assert.ok(g.open&&g.contentHeight>0&&g.contentTop>=g.summaryBottom,`${details} must open downward: ${JSON.stringify(g)}`);
  };

  const modalStates=['open','local amend','published amend','skip confirmation','pre-commit hook failure','Advanced open','Command open'];
  for(const [width,height,minBody] of [[1440,900,200],[1024,640,100]]){
    await scenario(`Commit trigger stays compact at ${width}×${height}`,async()=>{
      await insideViewport(opener);
      assert.equal(await visible(ev,dialog),false);
      const g=await pageLayout();
      assert.ok(g.triggerHeight>0&&g.triggerHeight<=100,`trigger is ${g.triggerHeight}px tall`);
      if(width===1024)assert.ok(g.historyHeight>=250,`history is only ${g.historyHeight}px tall with the trigger`);
      const longSubject=`${draft} `.repeat(8).trim();
      const summaryHeight=()=>ev(()=>document.querySelector('#commit-draft').getBoundingClientRect().height);
      const initialHeight=await summaryHeight();
      await openEditor();await type(subject,longSubject);
      await key('Escape');await closedEditor();
      assert.equal(await text('#commit-draft'),longSubject);
      assert.equal(await summaryHeight(),initialHeight,'the draft summary stays on one line');
      assert.equal((await pageLayout()).triggerHeight,g.triggerHeight,'a long draft does not grow the trigger');
    },width,height);

    for(const state of modalStates)await scenario(`Commit modal: ${state} at ${width}×${height}`,async()=>{
      const api=state==='published amend';
      await tab(api?1:0);
      if(!api&&state!=='Advanced open')await click(ev,'#stage-0');
      if(state==='pre-commit hook failure')await demoEvent(ev,'Hook fails (pre-commit)');
      await openEditor();
      assert.equal(await text(`${advanced} summary`),'Advanced');
      assert.equal(await text(`${command} summary`),'Command');
      assert.equal(await visible(ev,'#commit-allow-empty'),false);
      assert.equal(await visible(ev,'#commit-command'),false);
      const bodyHeight=await ev(selector=>document.querySelector(selector).getBoundingClientRect().height,body);
      assert.ok(bodyHeight>=minBody,`Body is ${bodyHeight}px, expected at least ${minBody}px right after opening`);

      if(state==='local amend'||api){
        await click(ev,amend);
        assert.match(await text('#commit-upstream'),api?/already on origin\//:/^Not on origin\//);
      } else if(state==='skip confirmation'){
        await click(ev,skip);
        assert.match(await text('#commit-confirm'),/^Skip hooks for this commit\?/);
      } else if(state==='pre-commit hook failure'){
        await enter(ev,subject,draft);await click(ev,submit);
        await waitText(hookStatus,failure('pre-commit'));
      } else if(state==='Advanced open'){
        await mouseClick(ev,call,`${advanced} summary`);
        await opensDownward(advanced,'#commit-allow-empty-option');
      } else if(state==='Command open'){
        await openCommand();
        await opensDownward(command,'#commit-preview');
      }
      assert.equal(await staged(),api||state==='Advanced open'?0:1);
      await pageLayout();
      await insideViewport(dialog);
      await insideViewport(subject);
      await insideViewport(submit);
      await noHidden(state);
      const issues=await controlLayoutIssues(ev,dialog,['#commit-hook-log','#commit-staged-list']);
      assert.deepEqual(issues,[],'modal controls must not overlap or clip or require extra scroll regions');

      if(api)await expectHelp('Published amend',noHooks);
      else if(state==='skip confirmation')await expectHelp('Skip confirmation',skipHelp);
      else assert.equal(await visible(ev,help),false,'Skip hooks help is not permanent');
      if(state==='skip confirmation'){
        await click(ev,confirm);
        assert.equal(await checked(skip),true);
        assert.equal(await visible(ev,'#commit-confirm'),false);
        await expectHelp('Skip hooks checked without confirmation',skipHelp);
      } else if(state==='pre-commit hook failure'){
        await wait(ev,650);await click(ev,'#commit-hook-skip');
        assert.match(await text('#commit-confirm'),/^Skip hooks for this commit\?/);
        assert.equal(await checked(skip),false,'hook recovery opens confirmation without checking Skip hooks');
        await expectHelp('Skip hooks confirmation without a checked box',skipHelp);
      }
    },width,height);
  }

  assert.deepEqual(errors,[]);
  assert.deepEqual(failures,[],'failing composer scenarios (see individual assertions above)');
});
