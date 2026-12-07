import assert from 'node:assert/strict';
import {assertConfirmHints} from './activation-assertions.mjs';
import {permissionRows} from './permission-rows.mjs';
import {inChrome} from '../lib/browser.mjs';
import {activateServerControl,checkAccountsOverlay,mouseClick,openServerView,press,revealAndClick,selectOption,shownCount,typeText,wait,waitFor} from '../lib/helpers.mjs';
import {visible,visibleText} from '../lib/demo-events.mjs';
import {assertPoliteAnnouncements,clearLiveRegions,readLiveRegions} from '../lib/live-regions.mjs';
import {assertServerAction,assertServerLayout,openRecentRepository,readOnly,serverDemo,serverScenarios,uncheckedPermission,waitForVisibleText} from '../lib/server-actions.mjs';

const comment='#server-issue-comment', close='#server-issue-close', reopen='#server-issue-reopen';
const confirm='#server-action-confirm', cancel='#server-action-cancel', field='#server-action-comment';
const reason='#server-action-reason', heading='#server-action-heading', panel='.server-action-panel';
const details='#server-action-request-details', outcome='#server-action-outcome';
const noWrite='Nothing was changed.';
const token='The token does not allow this (403). Check the connection in Settings › Accounts';
const refused='The provider refused this issue update (422)';
const authorRule='Providers may let authors close their own issues. That exception does not apply to the read-only role in this demo.';
const providers=[
  {provider:'GitHub',number:39,openCount:8,comments:0,linked:38,path:'/repos/evolcampus/evolcampus-web/issues/39'},
  {provider:'Gitea',number:40,openCount:3,comments:1,linked:41,path:'/api/v1/repos/evolcampus/evolcampus-api/issues/40'},
];

await inChrome(async chrome=>{
  const {ev,call}=chrome, {run,finish}=serverScenarios(chrome);
  const click=selector=>revealAndClick(ev,call,selector);
  const key=(selector,k)=>activateServerControl(ev,call,selector,k);
  const typed=value=>typeText(ev,call,field,value);
  const demo=label=>serverDemo(ev,call,label);
  const issues=n=>openServerView(ev,call,'issues',n);
  const text=selector=>visibleText(ev,selector);
  const exact=async(selector,value)=>assert.equal(await text(selector),value,selector);
  const shown=selector=>visible(ev,selector);
  const focusIs=async selector=>assert.ok(await ev(selector=>document.activeElement.matches(selector),selector),`focus on ${selector}`);
  const escape=()=>press(call,'Escape','Escape',27);
  const begin=async selector=>{
    await click(selector);await focusIs(cancel);
    assert.equal(await ev(()=>document.querySelectorAll('.server-action-panel').length),1);
  };
  const action=(selector,name,disabled,reason)=>assertServerAction(ev,call,selector,{name,disabled,reason});
  const clear=()=>clearLiveRegions(ev);
  const once=async message=>assertPoliteAnnouncements(await readLiveRegions(ev),[message],message);
  const onceNothing=async()=>assertPoliteAnnouncements(await readLiveRegions(ev),[],'no issue action announcement');
  const comments=()=>ev(()=>[...document.querySelectorAll('#server-detail .server-comments > li > p')].map(p=>p.innerText));
  const commentCount=async(number,count)=>{
    assert.equal(shownCount(await text('#server-detail section:has(> .server-comments) > :first-child'),'comment'),count);
    const rowCount=await ev(number=>[...document.querySelector(`#server-item-${number} .server-bits`).childNodes]
      .find(node=>node.nodeType===Node.TEXT_NODE&&/^\d+ comments?$/.test(node.textContent.trim()))?.textContent.trim(),number);
    assert.equal(rowCount,`${count} ${count===1?'comment':'comments'}`);
  };
  const openCount=count=>exact('#repository-views[role=tablist] #view-issues[role=tab] #view-issues-count',String(count));
  const state=async(number,name,count)=>{
    await openCount(count);
    await exact('#server-states [aria-pressed=true]',name);
    await exact('#server-detail header .server-mark',name);
    await exact(`#server-item-${number}[aria-current=true] .server-mark`,name);
  };
  const report=async(message,announcement=message)=>{
    await waitForVisibleText(ev,outcome,message);await once(announcement);
  };
  const request=()=>ev(()=>document.querySelector('#server-action-request').innerText);
  const accessLine=async(role,name,state,reason='—')=>{
    await click('#open-permissions');
    assert.equal(await text('.permissions-role'),role);
    const rows=await permissionRows(ev,'Issues');
    const row=rows.find(row=>row.name===name);
    assert.deepEqual(row&&[row.state,row.reason],[state,reason],name);
    await click('#close-permissions');
  };

  for(const {provider,number,openCount:count,comments:initial,linked,path} of providers)
    await run(`${provider} Write: comment, close and reopen with exact counts and provider previews`,async()=>{
      if(provider==='Gitea')await click('#repo-tab-1');
      await issues(number);await exact('#server-provider',provider);
      await state(number,'Open',count);await commentCount(number,initial);
      await action(comment,'Comment…',false,uncheckedPermission);
      await action(close,'Close issue…',false,uncheckedPermission);
      await accessLine('Write','Comment','Unknown · checked when you try',uncheckedPermission);
      await begin(comment);await exact(heading,`Add comment #${number}`);
      assert.equal(await ev(selector=>document.querySelector(selector).required,field),true);
      const before=await comments();
      for(const value of ['', '   ']){
        await typed(value);await action(confirm,'Add comment',true,'Write a comment');
        await clear();await key(confirm);await focusIs(confirm);await onceNothing();
        assert.deepEqual(await comments(),before);await commentCount(number,initial);
      }
      const added=`A new ${provider} comment`;
      await typed(added);await action(confirm,'Add comment',false);
      await clear();await key(confirm);await report(`Commented on issue #${number}`);
      assert.deepEqual(await comments(),[...before,added]);await commentCount(number,initial+1);
      assert.equal(await shown(panel),false);await focusIs(comment);
      await action(comment,'Comment…',false);await accessLine('Write','Comment','Granted');
      await begin(close);await exact(heading,`Close issue #${number}?`);
      assert.match(await text(panel),/The provider records you as the person who closed it\./);
      assert.match(await text(panel),/Closing this issue does not merge or close the linked pull request\./);
      assert.match(await text('#server-detail .server-detail-group:has(a[href*="/pull"])'),new RegExp(`Pull request #${linked}\\b`));
      assert.equal(await shown(`${details}[open]`),false);
      await click(`${details} > summary`);
      if(provider==='GitHub'){
        assert.deepEqual(await ev(selector=>[...document.querySelector(selector).options].map(option=>[option.text,option.value]),reason),
          [['Completed','completed'],['Not planned','not_planned']]);
        assert.equal(await request(),`PATCH ${path}\n${JSON.stringify({state:'closed',state_reason:'completed'},null,2)}`);
        await selectOption(ev,call,reason,'not_planned');
      } else assert.equal(await shown(reason),false);
      assert.equal(await request(),`PATCH ${path}\n${JSON.stringify(provider==='GitHub'?{state:'closed',state_reason:'not_planned'}:{state:'closed'},null,2)}`);
      await clear();await key(confirm);await report(`Closed issue #${number}`);await state(number,'Closed',count-1);
      assert.match(await text('#server-detail header'),/Closed by Example User/);
      await action(reopen,'Reopen issue…',false);await accessLine('Write','Reopen','Granted');
      await begin(reopen);await exact(heading,`Reopen issue #${number}?`);assert.equal(await shown(reason),false);
      assert.match(await text(panel),/The provider records you as the person who reopened it\./);
      await click(`${details} > summary`);assert.equal(await request(),`PATCH ${path}\n${JSON.stringify({state:'open'},null,2)}`);
      await clear();await key(confirm,' ');await report(`Reopened issue #${number}`);await state(number,'Open',count);
      assert.match(await text('#server-detail header'),/Reopened by Example User/);
      assert.deepEqual(await comments(),[...before,added]);await commentCount(number,initial+1);
      await click('#server-states [data-filter=Closed]');assert.equal(await shown(`#server-item-${number}`),false);
    });

  await run('later-opened Read repository keeps denied Comment, Close and Reopen visible and inert',async()=>{
    await openRecentRepository(ev,call,'evolcampus-infra');await issues(14);
    await state(14,'Open',1);
    for(const [selector,name,why] of [[comment,'Comment…',readOnly],[close,'Close issue…',`${readOnly}. ${authorRule}`]]){
      await action(selector,name,true,why);await key(selector);await click(selector);assert.equal(await shown(panel),false);
    }
    await accessLine('Read','Comment','Denied',readOnly);
    await accessLine('Read','Close','Denied',`${readOnly}. ${authorRule}`);
    await click('#server-states [data-filter=Closed]');await click('#server-item-13');await state(13,'Closed',1);
    await action(comment,'Comment…',true,readOnly);
    await action(reopen,'Reopen issue…',true,`${readOnly}. ${authorRule}`);
    await key(reopen);await click(reopen);assert.equal(await shown(panel),false);await state(13,'Closed',1);
  });

  await run('one issue panel, Cancel focus, Escape returns, and a real pointer double-click does not write',async()=>{
    await issues(39);await begin(comment);await typed('Unsubmitted');
    await begin(close);await exact(heading,'Close issue #39?');assert.equal(await ev(selector=>document.querySelector(selector).value,field),'');
    await escape();await focusIs(close);assert.equal(await shown(panel),false);
    await begin(close);await clear();
    await mouseClick(ev,call,confirm,[1,2]);await assertConfirmHints(ev,2,'two early Close issue clicks');
    assert.match(await text(panel),/Press again to confirm\./);await state(39,'Open',8);
    await commentCount(39,0);assert.equal(await shown(outcome),false);
    await clear();await key(confirm);await report('Closed issue #39');await state(39,'Closed',7);
  });

  await run('stale and refreshing issue reviews are rejected before writing',async()=>{
    await issues(39);await begin(close);await typed('Stale comment');
    await demo('issue changed');await clear();await key(confirm);
    const stale='This issue changed since you opened it. Review it again.';
    await report(stale,`${stale} ${noWrite}`);await state(39,'Open',8);await commentCount(39,0);
    assert.equal(await shown(panel),false);await focusIs(close);
    await action(close,'Close issue…',false,uncheckedPermission);
    await clear();await click(close);
    assert.equal(await shown(panel),false,'early Close cannot reopen a stale review');
    await state(39,'Open',8);await onceNothing();
    await wait(ev,650);await begin(close);await typed('Refresh must not post this');await demo('slow response');await clear();await key(confirm);
    const refreshing='The list is refreshing. Review again when it finishes.';
    await report(refreshing,`${refreshing} ${noWrite}`);await state(39,'Open',8);await commentCount(39,0);
    await clear();await key(confirm);await onceNothing();await state(39,'Open',8);
    await wait(ev,650);
    await waitFor(ev,()=>document.querySelector('#server-results').getAttribute('aria-busy')==='false','issue refresh completes');
    await escape();await begin(close);await clear();await key(confirm);await report('Closed issue #39');
    await state(39,'Closed',7);await commentCount(39,0);
  });

  for(const [trigger,name] of [[comment,'Comment…'],[close,'Close issue…']])
    await run(`role downgrade closes ${name} without posting or changing state`,async()=>{
      await issues(39);await begin(trigger);await typed('Do not write this');
      await clear();await demo('role downgraded to read');
      const revoked='Your role changed: this action is no longer allowed.';
      await report(revoked,`${revoked} ${readOnly} ${noWrite}`);
      assert.equal(await shown(panel),false);await focusIs(trigger);
      await action(trigger,name,true,trigger===close?`${readOnly}. ${authorRule}`:readOnly);
      await clear();await key(trigger);await click(trigger);await onceNothing();
      assert.equal(await shown(panel),false);await state(39,'Open',8);await commentCount(39,0);
    });

  for(const [event,status,message] of [['token cannot close issues',403,'The token does not allow this (403).'],['issue update refused',422,refused]])
    await run(`issue update ${status} publishes an in-context refusal and updates the capability`,async()=>{
      await issues(39);await demo(event);
      await action(close,'Close issue…',false,uncheckedPermission);
      await accessLine('Write','Close','Unknown · checked when you try',uncheckedPermission);
      await begin(close);await typed('Provider must not post this');await clear();await key(confirm);
      const note=status===403?`${message} ${noWrite} Check the connection in Settings › Accounts`:`${message} ${noWrite}`;
      await report(message,note);assert.match(await text('#server-action-result'),/Nothing was changed\./);
      assert.equal(await shown(panel),false);await state(39,'Open',8);await commentCount(39,0);
      const denial=status===403?token:refused;
      await action(close,'Close issue…',true,denial);await accessLine('Write','Close','Denied',denial);
      await action(comment,'Comment…',false,uncheckedPermission);
      if(status===403)await checkAccountsOverlay(ev,call,'#server-issue-close-reason a','Enter');
      await click('#server-item-40');
      await action(close,'Close issue…',status===403,status===403?token:uncheckedPermission);
    });

  await run('issue panel drafts, selection, counts and capabilities are independent across tabs',async()=>{
    await issues(39);await begin(comment);await typed('Web draft');
    await click('#repo-tab-1');await issues(40);await state(40,'Open',3);await begin(close);
    await typed('API note');
    await click('#repo-tab-0');await state(39,'Open',8);await exact(heading,'Add comment #39');
    assert.equal(await ev(selector=>document.querySelector(selector).value,field),'Web draft');
    await click('#repo-tab-1');await exact(heading,'Close issue #40?');
    assert.equal(await ev(selector=>document.querySelector(selector).value,field),'API note');
    await clear();await key(confirm);await report('Closed issue #40');await state(40,'Closed',2);await commentCount(40,2);
    await click('#repo-tab-0');await state(39,'Open',8);await exact(heading,'Add comment #39');
    await action(close,'Close issue…',false,uncheckedPermission);await commentCount(39,0);
    assert.equal(await ev(selector=>document.querySelector(selector).value,field),'Web draft');
  });

  for(const [width,height] of [[1440,900],[1024,640]])
    await run(`issue detail, panels, denials and long text fit at ${width}×${height}`,async()=>{
      await issues(39);await assertServerLayout(ev,'issue detail');
      await begin(close);await click(`${details} > summary`);await assertServerLayout(ev,'issue close with request details');await escape();
      await begin(comment);await assertServerLayout(ev,'issue comment');
      const long='W'.repeat(1000);
      await typed(long);await key(confirm);assert.equal((await comments()).at(-1),long);
      // There is no issue-title editing control; inject only the response text for the layout check.
      await ev(long=>{
        for(const selector of ['#server-item-title','#server-item-39 .server-row-title strong'])document.querySelector(selector).textContent=long;
      },long);
      await assertServerLayout(ev,'1000-character issue title and published comment');
      await demo('role downgraded to read');await accessLine('Read','Close','Denied',`${readOnly}. ${authorRule}`);
      await assertServerLayout(ev,'issue denials');
    },width,height);
  finish();
});
