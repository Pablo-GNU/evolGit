import assert from 'node:assert/strict';
import {assertConfirmHints,atCooldownBoundary} from './activation-assertions.mjs';
import {inChrome} from '../lib/browser.mjs';
import {activateBranchPR,boardURL,checkAccountsOverlay,focus,mouseClick,press,prFormatOrder,prMarkdownEditor,prVisualEditor,
  readDescriptionMarkdown,setDescriptionMarkdown,settleScroll,switchDescriptionMode,wait,waitFor,waitForPRTemplate} from '../lib/helpers.mjs';
import {demoEvent,visible,visibleText} from '../lib/demo-events.mjs';
import {assertPoliteAnnouncements,clearLiveRegions,installLiveRegions,liveRegions,readLiveRegions} from '../lib/live-regions.mjs';

const file=boardURL('01-workbench.html');
const title='#pr-title', body=prMarkdownEditor, template='#pr-template', submit='#pr-submit', query='#command-query';
const webBranch='feature/course-progress', apiBranch='chore/request-tracing';
const github='https://github.com/evolcampus/evolcampus-web';
const gitea='https://git.example.test:8443/dev/git/evolcampus/evolcampus-api';
const source='#pr-template-source', request='#pr-request', web='#pr-web';
const requestSection='#pr-request-section', requestSummary='summary#pr-request-label';
const webPost='POST /repos/evolcampus/evolcampus-web';
const initialTitle='Round progress to a whole percent', draftBody='Test progress with 33% & a saved course.';
const githubSource='Template · .github/PULL_REQUEST_TEMPLATE/feature.md · from main (fetched 12 min ago)';
const partial='Created #57 · Reviewers could not be added: example-author has no write access';
const denied='The token cannot create pull requests (403).';
const rejected='Push rejected: the remote has newer commits. Fetch and integrate first.';
const creationFailed='Could not create the pull request.';
const pushedConsequence='The branch was pushed. No pull request was created.';
const checkConnection='Check the connection in Settings › Accounts';
const deniedOutcome=(consequence=pushedConsequence)=>`${denied} ${checkConnection} or open on the web. ${consequence}`;

await inChrome(async ({open,size,ev,key,call,errors})=>{
  const failures=[];
  const rendered=selector=>visible(ev,selector);
  const text=selector=>visibleText(ev,selector);
  const expectText=async(selector,expected)=>assert.equal(await text(selector),expected,selector);
  const attr=(selector,name)=>ev((selector,name)=>document.querySelector(selector).getAttribute(name),selector,name);
  const value=selector=>ev(selector=>document.querySelector(selector).value,selector);
  const enabled=selector=>rendered(`${selector}:not(:disabled,[aria-disabled=true])`);
  const active=selector=>ev(selector=>document.activeElement.matches(selector),selector);
  const focusOn=selector=>waitFor(ev,selector=>document.activeElement.matches(selector),`focus on ${selector}`,selector);
  const show=selector=>ev(selector=>document.querySelector(selector).scrollIntoView({block:'nearest'}),selector);
  const click=async selector=>{await show(selector);await mouseClick(ev,call,selector);};
  const requestOpen=()=>ev(selector=>document.querySelector(selector).open,requestSection);
  const requestText=async()=>{
    if(!await requestOpen())await click(requestSummary);
    assert.equal(await requestOpen(),true,'Request details is open before reading its payload');
    assert.ok(await rendered(request),'the request payload is rendered');
    return text(request); // visibleText reads innerText from rendered elements.
  };
  const enterButton=async selector=>{await focus(ev,selector);await focusOn(selector);await key('Enter');};
  const shortcut=()=>press(call,'p','KeyP',80,3);
  const waitText=(selector,expected)=>waitFor(ev,(selector,expected)=>{
    const el=document.querySelector(selector);
    return el?.getClientRects().length&&el.innerText.replace(/\s+/g,' ').trim()===expected;
  },`${selector} to show ${expected}`,selector,expected);
  const insert=text=>call('Input.insertText',{text});
  const type=async(selector,text)=>{
    await click(selector);await focusOn(selector);await press(call,'a','KeyA',65,2);await insert(text);
    assert.equal(await value(selector),text);
  };
  const choose=async(keyName,code)=>{
    await focus(ev,template);await focusOn(template);await press(call,keyName,keyName,code);
  };
  const markdown=()=>readDescriptionMarkdown(ev);
  const setBody=(text,mode)=>setDescriptionMarkdown(ev,call,text,mode);
  const fields=async()=>[await value(title),await markdown(),await value(template)];
  const showForm=async()=>{await shortcut();await focusOn(title);await waitForPRTemplate(ev);};
  const selectRepo=async index=>{
    await click(`#repo-tab-${index}`);
    await expectText('#repo-tabs [aria-selected=true] strong',['evolcampus-web','evolcampus-api'][index]);
  };
  const options=selector=>ev(selector=>[...document.querySelector(selector).options].map(option=>option.label),selector);
  const bodyStarts=async pattern=>assert.match(await markdown(),pattern);
  const actionColors=()=>ev(()=>['#pr-submit','#pr-web'].map(selector=>{
    const {backgroundColor,color}=getComputedStyle(document.querySelector(selector));
    return [backgroundColor,color];
  }));
  const pressed=selector=>attr(selector,'aria-pressed');
  const checked=selector=>ev(selector=>document.querySelector(selector).checked,selector);
  const pick=(group,name)=>`#pr-${group} button[value="${name}"]`;
  const more='#pr-more summary';
  const example-author=pick('reviewers','example-author'), example-reviewer=pick('reviewers','example-reviewer'), bug=pick('labels','bug');
  const webTitle='#pr-card-title', feedback='#feedback';
  const noHidden=async label=>assert.deepEqual(await ev(()=>[...document.querySelectorAll('[hidden]')]
    .filter(el=>el.getClientRects().length).map(el=>el.id||el.localName)),[],`${label}: elements with [hidden] must not render`);
  const scenario=async(label,test,width=1440,height=900)=>{
    await size(width,height);await open(file,'?theme=evolgit');await installLiveRegions(ev);
    try {
      await test();await noHidden(label);
      console.log(`PASS: ${label}`);
    } catch(error){failures.push(label);console.error(`FAIL: ${label}\n${error.stack}`);}
  };
  const branchMenu=async branch=>{
    await activateBranchPR(ev,call,branch);await focusOn(title);await waitForPRTemplate(ev);
  };
  const link=selector=>ev(selector=>{
    const el=document.querySelector(selector);
    if(!el?.getClientRects().length||!el.matches('a[href]'))throw Error(`Expected a visible link: ${selector}`);
    return {href:el.href,target:el.target,rel:el.rel};
  },selector);
  const accountLink=async (selector,activation)=>{
    const draft=await fields(), note=await text('#pr-failure');
    assert.equal(new URL((await link(selector)).href).searchParams.get('theme'),'evolgit',selector);
    await checkAccountsOverlay(ev,call,selector,activation);
    assert.ok(await rendered('#pr-form'),'PR form stays visible');
    assert.deepEqual(await fields(),draft,'Accounts preserves the PR draft');
    await expectText('#pr-failure',note);
  };
  const announced=async message=>{
    await waitText(feedback,message);
    const entries=await readLiveRegions(ev);
    // Ref counts can also be published when push adds an origin reference.
    const counts=entries.filter(entry=>entry.id==='ref-count');
    if(counts.length){
      assert.equal(counts.length,1);assert.match(counts[0].text,/^\d+ refs?$/);
      assertPoliteAnnouncements(counts,[counts[0].text],message);
    }
    const outcomes=entries.filter(entry=>entry.id!=='ref-count');
    assertPoliteAnnouncements(outcomes,[message],message);
    assert.equal(outcomes[0].id,'feedback');
    assert.equal(await rendered('[role~=alert]'),false,'no duplicate alert region');
  };
  const submitOutcome=async(message,selector=submit)=>{
    await clearLiveRegions(ev);await enterButton(selector);await announced(message);
  };
  const inside=async selector=>{
    await settleScroll(ev,selector);
    const geometry=await ev(selector=>{
      const {top,left,width,height,right,bottom}=document.querySelector(selector).getBoundingClientRect();
      return {top,left,width,height,right,bottom,viewport:[innerWidth,innerHeight]};
    },selector);
    assert.ok(geometry.width>0&&geometry.height>0&&geometry.top>=0&&geometry.left>=0&&
      geometry.right<=geometry.viewport[0]&&geometry.bottom<=geometry.viewport[1],`${selector} must be fully in view: ${JSON.stringify(geometry)}`);
  };
  const fit=async(minDescriptionHeight=100)=>{
    await inside(submit);
    const [page,viewport,scroll,client,height]=await ev(selectors=>{
      const pane=document.querySelector('#pr-scroll');
      const editors=selectors.map(selector=>document.querySelector(selector)).filter(el=>el.checkVisibility());
      if(editors.length!==1)throw Error('Exactly one description editor should be visible');
      return [document.documentElement.scrollWidth,innerWidth,pane.scrollWidth,pane.clientWidth,
        editors[0].getBoundingClientRect().height];
    },[prVisualEditor,body]);
    assert.ok(page<=viewport&&scroll<=client,`horizontal overflow: page ${page}/${viewport}, form ${scroll}/${client}`);
    assert.ok(height>=minDescriptionHeight,`description is ${height}px high; expected at least ${minDescriptionHeight}px`);
  };
  const tabOrder=async (beforeActions=[])=>{
    assert.equal(await requestOpen(),false,'Tab order is checked with Request details closed');
    const editorOrder=await rendered(body)?['#pr-write',body]:['#pr-preview-mode',...prFormatOrder,prVisualEditor];
    const order=['#pr-base',title,template,'#pr-reset-template','#pr-read-template',...editorOrder,
      '#pr-commits-summary',more,requestSummary,...beforeActions,submit,web];
    // Controls in the scrollport are ordered within its content. When moving
    // to the fixed action row, use the scrollport edge, not clipped content.
    const rects=await ev(selectors=>selectors.map(selector=>{
      const el=document.querySelector(selector), {x,y,height,width}=el.getBoundingClientRect();
      const pane=el.closest('#pr-scroll');
      return {selector,x,mid:y+height/2,y,height,width,clipBottom:pane?.getBoundingClientRect().bottom??null};
    }),order);
    for(let i=1;i<rects.length;i++){
      const a=rects[i-1],b=rects[i];
      const follows=a.clipBottom!==null&&b.clipBottom===null ? b.y>=a.clipBottom :
        b.mid>a.mid+8||Math.abs(b.mid-a.mid)<=8&&b.x>a.x;
      assert.ok(b.width>0&&b.height>0&&follows,`visual order: ${JSON.stringify(a)} before ${JSON.stringify(b)}`);
    }
    await focus(ev,'#pr-back');
    for(const selector of order){await key('Tab');assert.ok(await active(selector),`Tab should focus ${selector}; got ${await ev(()=>document.activeElement.outerHTML.slice(0,200))}`);}
    for(const selector of ['#pr-back',...order.slice(0,-1)].reverse()){
      await key('Tab',8);assert.ok(await active(selector),`Shift+Tab should focus ${selector}`);
    }
    await settleScroll(ev,'#pr-scroll');
  };

  await scenario('staging target, shortcut, palette and branch menu open the form and Back/Escape preserve the draft',async()=>{
    await expectText('#stage-target',webBranch);
    await expectText('.toolbar #pr-open','Create pull request…');
    assert.ok(await enabled('#pr-open'));
    assert.equal(await attr('#pr-open','aria-describedby'),'pr-stage-reason');
    await expectText('#pr-stage-reason','Checked when you try');
    await click('#pr-open');await focusOn(title);await waitForPRTemplate(ev);
    await type(title,'Keep this title');await setBody(draftBody);
    await click('#pr-back');await focusOn('#pr-open');assert.equal(await rendered('#pr-form'),false);
    await shortcut();await focusOn(title);assert.deepEqual((await fields()).slice(0,2),['Keep this title',draftBody]);
    await key('Escape');assert.equal(await rendered('#pr-form'),false);
    await key('p',2);await focusOn(query);await insert('Git: Open pull request in browser');
    await expectText('#command-0 strong','Git: Open pull request in browser');
    assert.equal(await attr('#command-0','aria-disabled'),'true');
    assert.match(await text('#command-0'),/No pull request for this branch/);
    assert.equal(await attr(query,'aria-activedescendant'),null);
    await key('Enter');assert.ok(await active(query),'disabled result cannot activate');
    await press(call,'a','KeyA',65,2);await insert('Git: Create pull request…');
    await expectText('#command-0 strong','Git: Create pull request…');
    assert.ok(await enabled('#command-0'));
    assert.equal(await attr(query,'aria-activedescendant'),'command-0');
    await key('Enter');await focusOn(title);assert.equal(await markdown(),draftBody);
    await key('Escape');await activateBranchPR(ev,call,webBranch);await focusOn(title);
    assert.deepEqual((await fields()).slice(0,2),['Keep this title',draftBody]);
  });

  await scenario('GitHub form shows the branch pair, one provider, prefilled title and template, push and web request',async()=>{
    await showForm();await expectText('#pr-head',webBranch);
    await expectText('#pr-head + span','→');assert.equal(await value('#pr-base'),'main');
    await expectText('#pr-context','· evolcampus/evolcampus-web · GitHub');
    assert.deepEqual(await options(template),['feature','bugfix','No template']);
    assert.equal(await value(title),initialTitle);assert.equal(await value(template),'feature');
    await bodyStarts(/^## Summary/);await expectText(source,githubSource);
    await expectText(submit,'Push and create pull request');assert.ok(await enabled(submit));
    assert.match(await requestText(),new RegExp(`^git push -u origin ${webBranch} ${webPost}/pulls `));
    await expectText(web,'Open on the web');
    assert.deepEqual(await link(web),{
      href:`${github}/compare/main...${webBranch}?quick_pull=1&title=${encodeURIComponent(initialTitle)}&body=${encodeURIComponent(await markdown())}`,
      target:'_blank',rel:'noopener noreferrer',
    });
  });

  for(const [width,height,minDescriptionHeight] of [[1440,900,400],[1024,640,115]]){
    await scenario(`Request details starts closed, toggles with Enter and Space, and keeps Submit in view at ${width}×${height}`,async()=>{
      await showForm();
      assert.equal(await requestOpen(),false);
      assert.equal(await rendered(request),false);
      await expectText(requestSummary,'Request details');
      const [rowHeight,summaryHeight]=await ev((section,summary)=>[section,summary].map(selector=>
        document.querySelector(selector).getBoundingClientRect().height),requestSection,requestSummary);
      assert.equal(rowHeight,summaryHeight,'the closed row contains only its summary');
      assert.ok(Math.abs(rowHeight-23)<=1,`the closed row should be one line (about 23px), got ${rowHeight}px`);
      for(const mode of ['visual','markdown']){
        await switchDescriptionMode(ev,call,mode);await fit(minDescriptionHeight);
      }
      await focus(ev,requestSummary);await focusOn(requestSummary);
      for(const [name,toggle] of [['Enter',()=>key('Enter')],['Space',()=>press(call,' ','Space',32)]]){
        await toggle();
        assert.equal(await requestOpen(),true,`${name} opens Request details`);
        assert.equal(await rendered(request),true,`${name} reveals the payload`);
        await inside(submit);
        await toggle();
        assert.equal(await requestOpen(),false,`${name} closes Request details`);
        assert.equal(await rendered(request),false,`${name} hides the payload`);
      }
    },width,height);
  }

  await scenario('untouched templates switch directly and Visual renders headings, tasks and template notes',async()=>{
    await showForm();await choose('End',35);assert.equal(await markdown(),'');
    assert.equal(await rendered('#pr-template-replace'),false);
    assert.equal((await text(prVisualEditor)).trim(),'','No template clears the Visual description');
    await choose('Home',36);await bodyStarts(/^## Summary/);
    assert.equal(await rendered(body),false);
    assert.deepEqual(await ev(()=>[...document.querySelectorAll('#pr-preview :is(h1,h2,h3,h4,h5,h6)')]
      .filter(el=>el.checkVisibility()).map(el=>el.innerText)),['Summary','What changed','How to test']);
    assert.equal(await ev(()=>[...document.querySelectorAll('#pr-preview input[type=checkbox]')].filter(el=>el.checkVisibility()).length),2);
    const [note,description]=await ev(()=>{
      const visual=document.querySelector('#pr-preview');
      const note=[...visual.querySelectorAll('.pr-note')].find(el=>el.innerText.includes('Describe the user-visible change'));
      const copy=visual.cloneNode(true);
      for(const chip of copy.querySelectorAll('.pr-note'))chip.remove();
      return [note?.checkVisibility()&&note.getAttribute('contenteditable')==='false'&&note.innerText,copy.textContent];
    });
    assert.match(note,/Template note: Describe the user-visible change/);
    assert.doesNotMatch(description,/Describe the user-visible change/);
    assert.match(await markdown(),/<!--\s*Describe the user-visible change/);
    await choose('ArrowDown',40);await bodyStarts(/^## Bug/);
    assert.equal(await rendered('#pr-template-replace'),false);
  });

  for(const mode of ['visual','markdown'])await scenario(`typed descriptions are guarded in ${mode}`,async()=>{
    await showForm();await choose('ArrowDown',40);await bodyStarts(/^## Bug/);
    await setBody(draftBody,mode);await choose('Home',36);
    await expectText('#pr-replace-question','Replace the description with the template?');
    assert.equal(await markdown(),draftBody);
    await click('#pr-keep');assert.deepEqual((await fields()).slice(1),[draftBody,'bugfix']);
    assert.equal(await rendered('#pr-template-replace'),false);
    await choose('Home',36);assert.equal(await markdown(),draftBody);
    const replace='#pr-replace';
    await clearLiveRegions(ev);await show(replace);await mouseClick(ev,call,replace,[1,2]);
    assert.equal(await markdown(),draftBody,'early pointer clicks must not overwrite');
    await assertConfirmHints(ev,2,'early Replace clicks');
    const down={type:'keyDown',key:'Enter',code:'Enter',windowsVirtualKeyCode:13,text:'\r'};
    const up={...down,type:'keyUp',text:''};
    await focusOn(replace);
    await call('Input.dispatchKeyEvent',{...down,autoRepeat:true});await call('Input.dispatchKeyEvent',up);
    assert.equal(await markdown(),draftBody,'auto-repeated Enter must not overwrite');
    await focus(ev,title);await focusOn(title);await call('Input.dispatchKeyEvent',down);
    await focus(ev,replace);await focusOn(replace);
    await call('Input.dispatchKeyEvent',{...down,autoRepeat:true});await call('Input.dispatchKeyEvent',up);
    assert.equal(await markdown(),draftBody,'Enter repeated on Replace must not overwrite');
    assert.ok(await rendered('#pr-template-replace'));
    await key('Enter');await bodyStarts(/^## Summary/);assert.equal(await value(template),'feature');
    assert.equal(await rendered('#pr-template-replace'),false);
    assert.ok(await rendered(mode==='visual'?prVisualEditor:body));
  });

  await scenario('unreadable and stale template warnings retain the last fetched copy; Fetch restores freshness',async()=>{
    await demoEvent(ev,'Template unreadable');await showForm();
    await expectText('#pr-template-unreadable','Could not read the template. Using the copy from the last fetch (2 h ago)');
    await bodyStarts(/^## Summary/);
    await demoEvent(ev,'Template stale');
    await expectText('#pr-template-stale','Template is older than 24 h (fetched 2 days ago).');
    await expectText('#pr-refresh-template','Fetch');assert.ok(await enabled('#pr-refresh-template'));
    await click('#pr-refresh-template');assert.equal(await rendered('#pr-template-warning'),false);
    assert.match(await text(source),/fetched just now/);
  });

  await scenario('reviewer and label selections update GitHub request preview; a published head offers the draft action',async()=>{
    await demoEvent(ev,'Pull request: permission denied');await showForm();
    await submitOutcome(deniedOutcome());
    await click(more);await click(example-author);await click(example-reviewer);await click(bug);
    assert.equal(await pressed(example-author),'true');assert.equal(await pressed(example-reviewer),'true');assert.equal(await pressed(bug),'true');
    const preview=await requestText();
    assert.ok(preview.includes(`${webPost}/pulls/{n}/requested_reviewers {"reviewers":["example-author","example-reviewer"]}`),preview);
    assert.ok(preview.includes(`${webPost}/issues/{n}/labels {"labels":["bug"]}`),preview);
    await click('#pr-draft');assert.ok(await checked('#pr-draft'));
    await expectText(submit,'Create draft pull request');assert.match(await requestText(),/"draft":true/);
    assert.doesNotMatch(await requestText(),/^git push /,'the push is not repeated in the draft request');
    assert.equal(await attr(submit,'aria-disabled'),'true','editing the draft does not clear a cached token denial');
  });

  await scenario('the push action is also labelled as draft when GitHub draft mode is on',async()=>{
    await showForm();await click(more);await click('#pr-draft');
    assert.ok(await checked('#pr-draft'));
    assert.match(await requestText(),/^git push .*"draft":true/);
    await expectText(submit,'Push and create draft pull request');
  });

  const stageRecord=async(number,checks,href)=>{
    await expectText('#pr-stage-link',`PR #${number} · Open · Checks ${checks}`);
    assert.deepEqual(await link('#pr-stage-link'),{href,target:'_blank',rel:'noopener noreferrer'});
    assert.equal(await rendered('#pr-open'),false);
  };
  const ghCard=async number=>{
    await expectText('#pr-card-link','Open on GitHub');
    assert.deepEqual(await link('#pr-card-link'),{href:`${github}/pull/${number}`,target:'_blank',rel:'noopener noreferrer'});
  };
  await scenario('create publishes #57 once and replaces the staging and branch controls with PR chips',async()=>{
    await showForm();await submitOutcome('Created pull request #57');
    await expectText(webTitle,`Created #57 · ${webBranch} → main`);await ghCard(57);
    await stageRecord(57,'pending',`${github}/pull/57`);
    await click('#pr-back');
    await expectText(`#ref-tree [data-pr-branch="${webBranch}"]`,'PR #57');
  });

  for(const [width,height] of [[1440,900],[1024,640]]){
    for(const [event,message,outcome] of [
      ['permission denied',denied,deniedOutcome()],
      ['push rejected',rejected,`${rejected} Nothing was created.`],
    ]) await scenario(`${event} preserves the draft and keeps recovery in view at ${width}×${height}`,async()=>{
      await demoEvent(ev,`Pull request: ${event}`);await showForm();await fit();
      if(event==='push rejected')await tabOrder();
      await type(title,'Keep after failure');await setBody(draftBody,width===1024?'markdown':'visual');
      if(event==='push rejected')await tabOrder();
      const before=await actionColors(), pullCount=Number(await text('#view-pulls-count'));
      await submitOutcome(outcome);
      assert.ok(await active(submit),'focus stays on the action that failed');
      if(event==='push rejected'){
        const retry='#pr-failure-retry';
        await clearLiveRegions(ev);await click(retry);
        await focus(ev,width===1440?submit:retry);
        await key('Enter');await key('Enter',width===1440?2:0);
        assert.equal(Number(await text('#view-pulls-count')),pullCount,'early pointer and rapid keys must not create a PR');
        assert.equal(await rendered('#pr-card'),false);
        assertPoliteAnnouncements(await readLiveRegions(ev),[],'ignored Retry and submit');
      }
      assert.deepEqual(await fields(),['Keep after failure',draftBody,'feature']);
      assert.equal(await rendered('#pr-stage-link'),false);
      const pushed=event==='permission denied';
      await expectText('#pr-failure-message',message);
      await expectText('#pr-failure-consequence',pushed?pushedConsequence:'Nothing was created.');
      await expectText(submit,pushed?'Create pull request':'Push and create pull request');
      assert.ok(await ev(live=>{
        const note=document.querySelector('#pr-form #pr-failure'), button=document.querySelector('#pr-submit');
        return note&&!note.closest(live)&&!note.querySelector(live)&&note.getBoundingClientRect().bottom<=button.getBoundingClientRect().top;
      },liveRegions),'in-form note is above the buttons and is not another live region');
      await inside('#pr-failure');await fit();
      if(event==='permission denied'){
        await expectText('#pr-failure',`${denied} ${checkConnection} ${pushedConsequence}`);
        assert.equal(await attr(submit,'aria-disabled'),'true');
        assert.equal(await attr(submit,'aria-describedby'),'pr-failure');
        await expectText('#pr-failure-settings a',checkConnection);
        await accountLink('#pr-failure-settings a',width===1440?'click':'Enter');
        assert.notDeepEqual(before[0],before[1],'the actions are visually distinct');
        // Unlike the focused submit button, these colors should reflect action priority, not focus.
        await focus(ev,title);
        assert.deepEqual(await actionColors(),[before[1],before[0]],'the web fallback takes the primary action styling');
        await tabOrder(['#pr-failure-settings a']);
        assert.doesNotMatch(await requestText(),/^git push /,'permission denial does not undo the push');
      } else {
        await expectText('#pr-failure-retry','Retry');assert.ok(await enabled('#pr-failure-retry'));
        await tabOrder(['#pr-failure-retry']);
        assert.match(await requestText(),/^git push -u origin /,'the rejected push still needs to run');
        await wait(ev,650);
        await submitOutcome('Created pull request #57','#pr-failure-retry');
        await expectText(webTitle,`Created #57 · ${webBranch} → main`);
        assert.equal(Number(await text('#view-pulls-count')),pullCount+1,'deliberate Retry creates exactly one PR');
      }
    },width,height);
  }

  await scenario('422 keeps Submit disabled until the rejected title changes',async()=>{
    const message='The server rejected the pull request title (422).';
    await demoEvent(ev,'Pull request: title rejected');await showForm();await setBody(draftBody);
    const before=Number(await text('#view-pulls-count'));
    await submitOutcome(`${message} ${pushedConsequence}`);
    await expectText('#pr-failure-message',message);
    await expectText('#pr-blocked','Edit the title to try again');
    assert.equal(await enabled(submit),false);
    assert.equal(await rendered('#pr-failure-retry'),false);
    await wait(ev,650);await clearLiveRegions(ev);
    await click(submit);await key('Enter',2);
    assert.equal(await enabled(submit),false,'waiting alone does not unlock the rejected title');
    await expectText('#pr-blocked','Edit the title to try again');
    assert.deepEqual(await fields(),[initialTitle,draftBody,'feature']);
    assert.equal(Number(await text('#view-pulls-count')),before);
    assertPoliteAnnouncements(await readLiveRegions(ev),[],'unchanged rejected title');
    await type(title,'Corrected pull request title');assert.ok(await enabled(submit));
    await submitOutcome('Created pull request #57');
    assert.equal(Number(await text('#view-pulls-count')),before+1);
  });

  await scenario('Create PR cooldown spans 599/601 ms and remembers both rejected titles',async()=>{
    const event='Pull request: title rejected', rejected='The server rejected the pull request title (422).';
    await showForm();await type(title,'PR title A');await demoEvent(ev,event);
    const before=Number(await text('#view-pulls-count'));
    await atCooldownBoundary(ev,async advance=>{
      await enterButton(submit);await expectText('#pr-failure-message',rejected);
      await type(title,'PR title B');assert.equal(await enabled(submit),true);
      await advance(599);await clearLiveRegions(ev);await click(submit);await enterButton(submit);
      assert.equal(Number(await text('#view-pulls-count')),before);assert.equal(await rendered('#pr-card'),false);
      assertPoliteAnnouncements(await readLiveRegions(ev),[],'PR Create at 599 ms');
      await demoEvent(ev,event);
      await advance(601);await enterButton(submit);
      await expectText('#pr-failure-message',rejected);assert.equal(await enabled(submit),false);
      await advance(1202);
      await type(title,'PR title A');await clearLiveRegions(ev);await enterButton(submit);
      assert.equal(await enabled(submit),false,'returning to A is still blocked');
      await expectText('#pr-blocked','Edit the title to try again');
      assert.equal(Number(await text('#view-pulls-count')),before);
      assertPoliteAnnouncements(await readLiveRegions(ev),[],'previously rejected PR title');
      await type(title,'PR title C');await enterButton(submit);
      await expectText(webTitle,`Created #57 · ${webBranch} → main`);
      assert.equal(Number(await text('#view-pulls-count')),before+1);
    });
  });

  await scenario('already-existing PR opens #41 rather than creating a duplicate',async()=>{
    await demoEvent(ev,'Pull request: already exists');await showForm();
    const typedTitle='Keep this draft after viewing the existing pull request';
    await type(title,typedTitle);await setBody(draftBody,'markdown');
    await submitOutcome('A pull request already exists for this branch (#41).');
    await expectText(webTitle,'#41 Show lesson progress in the course header');await ghCard(41);
    await expectText('#pr-card-meta','Open · Checks passing');
    assert.ok(!(await text('#pr-card')).includes(typedTitle),'the existing card does not show the draft title');
    await stageRecord(41,'passing',`${github}/pull/41`);
    assert.equal(await rendered('#pr-form'),false);
    await click('#pr-back');await focusOn(title);
    assert.equal(await rendered('#pr-card'),false);
    assert.deepEqual(await fields(),[typedTitle,draftBody,'feature']);
  });

  await scenario('generic creation failure after push leaves the draft and offers Retry without pushing again',async()=>{
    await demoEvent(ev,'Pull request: creation failed');await showForm();await setBody(draftBody);
    await submitOutcome(`${creationFailed} ${pushedConsequence}`);
    assert.ok(await active(submit));assert.equal(await markdown(),draftBody);
    await expectText('#pr-failure-message',creationFailed);
    await expectText('#pr-failure-consequence',pushedConsequence);
    await expectText('#pr-failure',`${creationFailed} ${pushedConsequence} Retry`);
    await expectText(submit,'Create pull request');
    assert.doesNotMatch(await requestText(),/^git push /,'a failed request does not undo the push');
    await expectText('#pr-failure-retry','Retry');assert.ok(await enabled('#pr-failure-retry'));
  });

  await scenario('partial failure retries only the selected reviewer, leaving just one PR #57',async()=>{
    await demoEvent(ev,'Pull request: reviewers failed');await showForm();await click(more);
    assert.equal(await pressed(example-author),'true','demo already selected example-author');
    await submitOutcome(partial);await expectText('#pr-card-note',partial);
    await expectText('#pr-retry-reviewers','Retry reviewers');
    assert.equal(await text('#pr-reviewer-request'),`${webPost}/pulls/57/requested_reviewers {"reviewers":["example-author"]}`);
    await clearLiveRegions(ev);await click('#pr-retry-reviewers');
    await expectText('#pr-card-note',partial);
    assertPoliteAnnouncements(await readLiveRegions(ev),[],'early Retry reviewers');
    await wait(ev,650);await submitOutcome('Reviewers added to pull request #57','#pr-retry-reviewers');
    await ghCard(57);await stageRecord(57,'pending',`${github}/pull/57`);
    assert.equal(await rendered('#pr-retry-reviewers'),false);assert.equal(await rendered('#pr-card-note'),false);
    await click('#pr-back');
    await expectText(`#ref-tree [data-pr-branch="${webBranch}"]`,'PR #57');
    assert.equal(await ev(()=>[...document.querySelectorAll('#ref-tree [data-pr-branch]')]
      .filter(el=>el.getClientRects().length&&el.innerText.trim()==='PR #57').length),1,'only the originating branch has #57');
    await shortcut();await expectText(webTitle,'#57 Round progress to a whole percent');await ghCard(57);
  });

  await scenario('Gitea keeps its existing PR and can create a second PR with the WIP title',async()=>{
    await selectRepo(1);await stageRecord(41,'passing',`${gitea}/pulls/41`);
    await shortcut();await focusOn(webTitle);await expectText(webTitle,'#41 Add CSV report export');
    assert.equal(await rendered('#pr-form'),false);
    await click('#pr-back');await branchMenu(apiBranch);
    await expectText('#pr-context','· evolcampus/evolcampus-api · Gitea · Self-hosted Gitea');
    assert.ok(await enabled(`${submit}.primary`),'the Gitea push-and-create action is primary and enabled');
    await expectText(submit,'Push and create pull request');
    assert.doesNotMatch(await ev(()=>document.body.textContent),/read.only for pull requests|read.only account/i);
    assert.equal(await attr(submit,'aria-describedby'),'pr-blocked');
    await expectText('#pr-blocked','Checked when you try');
    await expectText(web,'Open on the web');
    assert.deepEqual(await link(web),{href:`${gitea}/compare/main...${apiBranch}`,target:'_blank',rel:'noopener noreferrer'});
    await expectText('#pr-copy','Copy description');assert.ok(await enabled('#pr-copy'));
    assert.match(await text(source),/^Template · \.gitea\/PULL_REQUEST_TEMPLATE\.md · from main/);
    // Capture only writes from the board; don't depend on the host clipboard.
    await ev(()=>{
      window.copiedDescriptions=[];
      Object.defineProperty(navigator,'clipboard',{value:{writeText:async text=>window.copiedDescriptions.push(text)}});
    });
    await submitOutcome('Description copied','#pr-copy');
    assert.deepEqual(await ev(()=>window.copiedDescriptions),[await markdown()]);
    const preview=await requestText();
    assert.deepEqual(preview.match(/POST \S+/g),['POST /api/v1/repos/evolcampus/evolcampus-api/pulls']);
    assert.match(preview,/"allow_maintainer_edit":true/);
    await click(more);await expectText('#pr-draft-label','Draft (adds WIP: to the title)');
    await type(title,'Trace request IDs');await click('#pr-draft');
    assert.ok(await checked('#pr-draft'));
    const wipPreview=await requestText();
    assert.ok(wipPreview.startsWith(`git push -u origin ${apiBranch} `),wipPreview);
    assert.match(wipPreview,/"title":"WIP: Trace request IDs"/);
    assert.doesNotMatch(wipPreview,/"draft":/,'Gitea uses a WIP title instead of a draft flag');
    assert.ok(await enabled(submit),'the Gitea draft remains submittable');
    await submitOutcome('Created pull request #57');
    await expectText(webTitle,`Created #57 · ${apiBranch} → main`);
    await expectText('#pr-card-meta','WIP: Trace request IDs · Open · Checks pending');
    await expectText('#pr-card-link','Open on Gitea');
    assert.deepEqual(await link('#pr-card-link'),{href:`${gitea}/pulls/57`,target:'_blank',rel:'noopener noreferrer'});
    await click('#pr-back');
    await expectText(`#ref-tree [data-pr-branch="${apiBranch}"]`,'PR #57');
    await stageRecord(41,'passing',`${gitea}/pulls/41`);
  });

  await scenario('Gitea 403 reports the push and cached denial stops subsequent submits',async()=>{
    await selectRepo(1);await demoEvent(ev,'Pull request: permission denied');await branchMenu(apiBranch);
    await expectText(submit,'Push and create pull request');
    assert.ok(await enabled(submit));
    const draft=await fields(), before=await actionColors();
    await submitOutcome(deniedOutcome());
    assert.deepEqual(await fields(),draft);
    assert.equal(await rendered('#pr-card'),false);
    await expectText('#pr-failure',`${denied} ${checkConnection} ${pushedConsequence}`);
    await expectText('#pr-failure-settings a',checkConnection);
    await accountLink('#pr-failure-settings a','click');
    await accountLink('#pr-failure-settings a','Enter');
    await expectText(web,'Open on the web');
    assert.ok(await rendered(`${web}.primary`));
    await focus(ev,title);
    assert.deepEqual(await actionColors(),[before[1],before[0]],'Open on the web is emphasised');
    await expectText(submit,'Create pull request');
    assert.equal(await attr(submit,'aria-disabled'),'true');
    assert.equal(await attr(submit,'aria-describedby'),'pr-failure');
    assert.doesNotMatch(await requestText(),/^git push /);
    await clearLiveRegions(ev);
    await enterButton(submit);await click(submit);
    await press(call,'Enter','Enter',13,2);
    assertPoliteAnnouncements(await readLiveRegions(ev),[],'cached denial never retries the request');
    assert.deepEqual(await fields(),draft);
    assert.equal(await rendered('#pr-card'),false);
  });

  await scenario('Gitea template chooser offers the default and No template',async()=>{
    await selectRepo(1);await branchMenu(apiBranch);
    await expectText('#pr-template-label','Template');
    assert.deepEqual(await options(template),['default','No template']);assert.equal(await value(template),'default');
    assert.ok(await enabled(template),'the template chooser must be visible and operable to pick No template');
    await bodyStarts(/^## Description/);
    await choose('End',35);assert.equal(await value(template),'');assert.equal(await markdown(),'');
    await expectText(source,'No template');assert.equal(await rendered('#pr-template-replace'),false);
  });

  await scenario('Open Recent exposes an unsupported origin, without a provider fallback',async()=>{
    await click('#open-repository');
    const recent=await ev(()=>{
      const items=[...document.querySelectorAll('#recent-repositories li')];
      return items.findIndex(li=>li.querySelector('strong').innerText==='evolcampus-docs')+1;
    });
    assert.ok(recent);await click(`#recent-repositories li:nth-child(${recent}) button`);
    await expectText('#repo-tabs [aria-selected=true] strong','evolcampus-docs');
    await expectText('#pr-stage-reason','No provider for origin');assert.equal(await enabled('#pr-open'),false);
    await activateBranchPR(ev,call,'docs/progress-guide');await focusOn(title);
    await expectText('#pr-blocked','No provider for origin');
    assert.equal(await rendered(web),false);
  });

  await scenario('cloning a GitHub URL without an account offers browser fallback and a sign-in reason',async()=>{
    await click('#clone-repository');await type('#clone-url','https://github.com/evolcampus/pr-no-account.git');
    await click('#clone-submit');await waitText('#repo-tabs [aria-selected=true] strong','pr-no-account');
    await activateBranchPR(ev,call,'docs/setup');await focusOn(title);
    await expectText('#pr-blocked','Sign in to GitHub to create pull requests from EvolGit');
    assert.equal(await enabled(submit),false);await expectText(web,'Open on the web');
  });

  await scenario('title, body, template and selected options belong to their own repository tab',async()=>{
    await showForm();await choose('ArrowDown',40);await bodyStarts(/^## Bug/);
    await type(title,'Web draft');await setBody(draftBody,'markdown');
    await click(more);await click(example-reviewer);await click(bug);await click('#pr-draft');
    await selectRepo(1);await branchMenu(apiBranch);
    assert.notEqual(await value(title),'Web draft');await bodyStarts(/^## Description/);
    assert.match(await text(source),/\.gitea\/PULL_REQUEST_TEMPLATE.md/);
    await click(more);assert.equal(await pressed(example-reviewer),'false');assert.equal(await pressed(bug),'false');
    assert.equal(await checked('#pr-draft'),false);
    await type(title,'API draft');await setBody('Trace request IDs.');await click(example-author);
    await selectRepo(0);
    assert.deepEqual(await fields(),['Web draft',draftBody,'bugfix']);
    assert.equal(await pressed(example-reviewer),'true');assert.equal(await pressed(bug),'true');assert.equal(await pressed(example-author),'false');
    assert.equal(await checked('#pr-draft'),true);
    await selectRepo(1);
    assert.deepEqual((await fields()).slice(0,2),['API draft','Trace request IDs.']);
    assert.equal(await pressed(example-author),'true');assert.equal(await pressed(example-reviewer),'false');assert.equal(await pressed(bug),'false');
    assert.equal(await checked('#pr-draft'),false);
  });

  assert.deepEqual(errors,[]);
  assert.deepEqual(failures,[],'failing pull request scenarios (see individual assertions above)');
});
