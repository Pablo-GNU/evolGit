import assert from 'node:assert/strict';
import {assertConfirmHints} from './activation-assertions.mjs';
import {inChrome} from '../lib/browser.mjs';
import {boardURL,click,enter,focus,mouseClick,waitFor} from '../lib/helpers.mjs';
import {conflictsDemo,demoEvent,demoItems,visible,visibleText} from '../lib/demo-events.mjs';
import {assertPoliteAnnouncements,clearLiveRegions,installLiveRegions,liveRegions,readLiveRegions} from '../lib/live-regions.mjs';

const labels=['File changed on disk while resolving','Merge completed outside EvolGit','Merge aborted outside EvolGit'];
const announcements=[
  'src/auth/session.ts changed on disk while you were resolving. The file now differs from the version the merge started from. Choose an option before staging or continuing.',
  'The merge was completed outside EvolGit. Your unsaved result was not applied.',
  'The merge was aborted outside EvolGit.',
];
const file=boardURL('03-conflicts.html');

await inChrome(async ({open,size,ev,key,call,errors})=>{
  const fresh=async()=>{await open(file,'?theme=latte');await installLiveRegions(ev);};
  const text=selector=>visibleText(ev,selector);
  const result=()=>ev(()=>document.querySelector('#result').value);
  const focused=()=>ev(()=>document.activeElement.id);
  const announced=async index=>{
    const entries=await readLiveRegions(ev);
    assertPoliteAnnouncements(entries,[announcements[index]],labels[index]);
    assert.equal(entries[0].role,'status');
  };
  const act=async index=>{
    await clearLiveRegions(ev);
    await demoEvent(ev,labels[index],conflictsDemo);
    assert.equal(await focused(),'demo-trigger','the event itself does not move focus after the menu closes');
    await announced(index);
  };
  const pane=side=>ev(side=>[...document.querySelectorAll(`#lines .pane-lines[data-pane=${side}]`)]
    .filter(el=>el.getClientRects().length&&getComputedStyle(el).visibility==='visible').map(el=>el.innerText).join('\n'),side);
  const panes=async()=>{
    await click(ev,'.center-switch [data-view=base]');
    const base=await pane('base');
    await click(ev,'.center-switch [data-view=result]');
    return {base,ours:await pane('ours'),theirs:await pane('theirs')};
  };
  const blocked=async selector=>{
    const buttons=await ev(selector=>[...document.querySelectorAll(selector)].map(button=>({
      name:button.innerText,visible:button.getClientRects().length>0,
      disabled:button.disabled||button.getAttribute('aria-disabled')==='true',
      reason:(button.getAttribute('aria-describedby')??'').split(/\s+/).map(id=>document.getElementById(id))
        .filter(el=>el?.getClientRects().length).map(el=>el.innerText).join(' '),
    })),selector);
    assert.ok(buttons.length>0,selector);
    for(const button of buttons)assert.ok(button.disabled&&button.visible&&button.reason,JSON.stringify(button));
  };
  const banner=async pattern=>{
    assert.match(await text('.external-banner [role=status]'),pattern);
    assert.equal(await visible(ev,'.external-banner [role=alert]'),false);
    await blocked('#stage,#continue');
  };

  await size(1440,900);await fresh();
  const original=await result(), originalPanes=await panes();
  assert.ok(Object.values(originalPanes).every(Boolean),'each source pane has visible text');
  assert.ok(await visible(ev,`${conflictsDemo}[aria-haspopup=menu]`));
  assert.equal(await text(conflictsDemo),'Demo events');
  await focus(ev,conflictsDemo);await key('Enter');
  assert.deepEqual(await demoItems(ev,conflictsDemo),labels);
  assert.equal(await ev(()=>document.activeElement.innerText),labels[0]);
  await clearLiveRegions(ev);
  await ev(()=>{
    window.eventFocus=[];
    document.addEventListener('focusin',event=>window.eventFocus.push(event.target.id));
  });
  await key('Enter');
  assert.deepEqual(await ev(()=>window.eventFocus),['demo-trigger'],'the keyboard action returns focus; the update does not steal it');
  await announced(0);
  await banner(/changed on disk while you were resolving.*Choose an option before staging or continuing/);
  assert.equal(await text('#keep-result'),'Keep my result');
  assert.equal(await text('#reload-result'),'Reload from disk');
  await click(ev,'#reload-result');
  assert.equal(await visible(ev,'#replace-dialog'),false,'unedited reload applies immediately without a dialog');
  assert.equal(await focused(),'result');
  const diskResult=await result(), diskPanes=await panes();
  assert.notEqual(diskResult,original);
  for(const name of Object.keys(originalPanes))assert.notEqual(diskPanes[name],originalPanes[name],`${name} shows the disk version`);
  assert.equal(await text('#external-summary'),'');
  console.log('PASS: keyboard Demo events, polite file-change status, visible reasons for blocked writes, and immediate unedited reload');

  await fresh();
  const edit='// Keep this manual resolution\n';
  await enter(ev,'#result',edit);
  assert.equal(await ev(()=>document.querySelector('#stage').disabled),false,'a marker-free edit can normally be staged');
  await act(0);await banner(/changed on disk/);
  assert.equal(await result(),edit);
  const askReplace=async()=>{
    await focus(ev,'#reload-result');await key('Enter');
    assert.ok(await ev(()=>document.querySelector('#replace-dialog').matches('dialog:modal')));
    assert.deepEqual(await ev(selector=>[...document.querySelectorAll(`#replace-dialog:is(${selector}), #replace-dialog :is(${selector})`)]
      .map(region=>[region.hasAttribute('data-confirm-hint'),region.getAttribute('role'),region.getAttribute('aria-live')]),liveRegions),
      [[true,'status',null]],'only the pointer hint is live; no assertive or duplicate region');
    assert.equal(await text('#replace-title'),'Replace your result?');
    assert.equal(await ev(()=>document.activeElement.innerText),'Cancel');
  };
  const kept=async()=>{
    await waitFor(ev,()=>!document.querySelector('#replace-dialog').open&&document.activeElement.id==='reload-result','close and return focus to Reload from disk');
    assert.equal(await result(),edit);await banner(/changed on disk/);
  };
  await askReplace();await key('Escape');await kept();
  await askReplace();await key('Enter');await kept();
  await askReplace();assert.equal(await text('#replace-dialog [value=replace]'),'Replace with disk version');
  const replace='#replace-dialog [value=replace]';
  await clearLiveRegions(ev);await mouseClick(ev,call,replace,[1,2]);
  assert.equal(await visible(ev,'#replace-dialog'),true);assert.equal(await result(),edit);
  await assertConfirmHints(ev,2,'early Replace clicks');
  await focus(ev,replace);await key('Enter');
  await waitFor(ev,()=>!document.querySelector('#replace-dialog').open&&document.activeElement.id==='result','disk version focused');
  assert.equal(await result(),diskResult);
  assert.deepEqual(await panes(),diskPanes);
  assert.equal(await text('#external-summary'),'');
  console.log('PASS: edited reload prompts with Cancel focused; Escape and Cancel keep the edit; Replace restores disk panes and focuses Result');

  await fresh();await enter(ev,'#result',edit);
  await act(0);await click(ev,'#keep-result');
  assert.equal(await text('#external-summary'),'');assert.equal(await visible(ev,'#disk-actions'),false);
  assert.equal(await result(),edit);assert.equal(await ev(()=>document.querySelector('#stage').disabled),false);
  console.log('PASS: Keep my result clears the banner and restores normal staging rules');

  for(const [index,verb] of [[1,'completed'],[2,'aborted']]){
    // Leave conflict ranges intact so the choice buttons are visible before the event.
    const unresolvedEdit=edit+original;
    await fresh();await enter(ev,'#result',unresolvedEdit);
    assert.ok(await visible(ev,'#result-actions [data-choice]:enabled'));
    await act(index);
    await banner(new RegExp(`merge was ${verb} outside EvolGit`));
    assert.equal(await ev(()=>document.querySelector('#result').readOnly),true);
    assert.equal(await result(),unresolvedEdit);
    await blocked('#result-actions [data-choice]');
    assert.equal(await text('.back'),'Back to Workbench');
    const href=await ev(()=>{
      const link=document.querySelector('.back');
      if(link.getAttribute('href')!=='01-workbench.html')throw Error(`unexpected initial Workbench link: ${link.href}`);
      link.addEventListener('click',event=>event.preventDefault(),{once:true});
      link.click();
      return link.href;
    });
    assert.equal(href,boardURL('01-workbench.html')+'?theme=latte');
    console.log(`PASS: merge ${verb} outside EvolGit leaves Result read-only, explains disabled choices and writes, preserves focus, and links back with the theme`);
  }
  await size(1024,640);await fresh();await act(0);
  assert.ok(await ev(()=>{
    const banner=document.querySelector('.external-banner');
    return document.documentElement.scrollWidth<=innerWidth&&banner.scrollWidth<=banner.clientWidth&&banner.getBoundingClientRect().right<=innerWidth;
  }),'file-changed banner fits at 1024 × 640');
  assert.deepEqual(errors,[]);
  console.log('PASS: external-change banner fits the narrow editor');
});
