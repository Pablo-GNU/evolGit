import assert from 'node:assert/strict';
import {inChrome} from '../lib/browser.mjs';
import {boardURL,click,commitComposerStates,prEditorStateLabels,pullRequestStates,serverPictureStates,stashStates,waitFor,workingTreeStates} from '../lib/helpers.mjs';
import {serverActionStates} from './server-action-states.mjs';
import {conflictsDemo,demoEvent,demoItems,visible,workbenchDemo} from '../lib/demo-events.mjs';
import {connectionSettingsStates,emptyWorkbench,settingsOverlayStates,settingsOverlayThemes} from '../lib/audit-states.mjs';

const failures=[];
let checks=0;
await inChrome(async ({open,size,ev,key,call,errors})=>{
  const load=(file,hash='')=>open(boardURL(file),`?theme=evolgit${hash}`);
  const check=async (state,expected,evaluate=ev)=>{
    if(expected)assert.ok(await visible(evaluate,expected),`${state}: expected ${expected} to be rendered`);
    const offenders=await evaluate(()=>[...document.querySelectorAll('[hidden]')]
      .filter(el=>!el.closest('dialog:not([open])')&&el.getClientRects().length>0&&getComputedStyle(el).display!=='none')
      .map(el=>{
        let selector=el.localName;
        if(el.id)selector+=`#${CSS.escape(el.id)}`;
        else if(el.classList.length)selector+=[...el.classList].map(name=>`.${CSS.escape(name)}`).join('');
        if(!el.id&&el.parentElement?.id)selector=`#${CSS.escape(el.parentElement.id)} > ${selector}`;
        return `${selector}[hidden] ${JSON.stringify((el.innerText??'').replace(/\s+/g,' ').trim().slice(0,120))}`;
      }));
    failures.push(...offenders.map(offender=>`${state}: ${offender}`));
    checks++;
  };
  await size(1440,900);await load('01-workbench.html');
  await check('Workbench initial','#repo-workspace');
  await click(ev,workbenchDemo);
  const events=await demoItems(ev,workbenchDemo);await key('Escape');
  for(const label of events){
    await demoEvent(ev,label);
    await check(`Workbench after ${label}`);
    if(label==='Agent edits files (burst)'){
      await waitFor(ev,()=>!document.querySelector('#burst-status').getClientRects().length,'burst finished');
      await check('Workbench after coalesced update','#outside-updates');
    }
    if(label==='Folder is back'){
      await click(ev,'#retry-repository');
      await check('Workbench after retry restores repository','#files');
    }
  }
  await click(ev,'#open-repository');await check('Workbench Open','#open-repository-dialog:modal');
  await click(ev,'#open-browse');await check('Workbench Open Browse','#open-folders');await key('Escape');
  await click(ev,'#clone-repository');await check('Workbench Clone URL','#clone-url');
  await click(ev,'#clone-browse');await check('Workbench Clone Browse','#clone-folders');
  await click(ev,'#clone-accounts-tab');await check('Workbench Clone accounts source','#clone-accounts-reason');await key('Escape');
  await click(ev,'#repo-tabs [aria-selected=true] + [data-action=close-repo]');
  await check('Workbench close confirmation','#close-repository-dialog:modal');await key('Escape');
  await click(ev,'#notifications-button');await check('Workbench notifications list','#notification-feed');
  await click(ev,'#notification-feed .notification-row');await check('Workbench notifications detail','#notifications-back');await key('Escape');
  await emptyWorkbench(ev);await check('Workbench empty','#repo-empty');

  const prStates=pullRequestStates(demoEvent);
  const newEditorState=label=>Object.values(prEditorStateLabels).includes(label);
  for(const [label,selector,action] of [...commitComposerStates(demoEvent),...stashStates(demoEvent),...prStates,...workingTreeStates,...serverPictureStates]){
    if(newEditorState(label))continue;
    await load('01-workbench.html');await action(ev,call);await check(label,selector);
  }

  for(const [label,selector,action] of prStates.filter(([label])=>newEditorState(label))){
    for(const theme of settingsOverlayThemes){
      await open(boardURL('01-workbench.html'),`?theme=${theme}`);await action(ev,call);
      await check(`${label} ${theme}`,selector);
      const inactive=label===prEditorStateLabels.markdown?'#pr-preview':'#pr-body';
      assert.deepEqual(await ev(selector=>{
        const el=document.querySelector(selector);return [el.hidden,el.getClientRects().length];
      },inactive),[true,0],`${label} ${theme}: inactive editor must have [hidden] and no rendered box`);
    }
  }

  for(const [label,selector,action] of serverActionStates)for(const theme of settingsOverlayThemes){
    await open(boardURL('01-workbench.html'),`?theme=${theme}`);
    await action(ev,call);await check(`${label} ${theme}`,selector);
  }

  await load('02-settings.html');
  const sections=await ev(()=>[...document.querySelectorAll('.category-rail button[aria-controls]')].map(button=>button.getAttribute('aria-controls')));
  for(const section of sections){
    await load('02-settings.html',`#${section}`);
    await check(`Settings #${section}`,`#${section}`);
  }

  for(const [label,action] of connectionSettingsStates){
    await load('02-settings.html');await action(ev);await check(label);
  }

  await load('03-conflicts.html');await check('Conflicts initial','#result');
  await click(ev,conflictsDemo);
  const conflictEvents=await demoItems(ev,conflictsDemo);await key('Escape');
  for(const label of conflictEvents){
    await demoEvent(ev,label,conflictsDemo);
    await check(`Conflicts after ${label}`,'.external-banner');
  }

  await load('04-notifications.html');await check('Inbox initial','#inbox');
  await click(ev,'#inbox .notice[aria-pressed=false]');
  await check('Inbox row selected','#inbox .notice[aria-pressed=true]');
  await click(ev,'#offline');await check('Inbox offline demo','#offline:checked');
  for(const [file,[label,action]] of Object.entries(settingsOverlayStates))for(const theme of settingsOverlayThemes){
    await open(boardURL(file),`?theme=${theme}`);
    const inside=await action(ev,call);
    await check(`${file} ${label} ${theme}`,'#settings-overlay:modal iframe');
    await check(`${file} ${label} ${theme} iframe`,'#settings[open]',inside);
  }
  assert.deepEqual(errors,[]);
});
assert.deepEqual(failures,[],`Elements with [hidden] still rendered:\n${failures.join('\n')}`);
console.log(`PASS: no element with [hidden] is rendered in ${checks} board states`);
