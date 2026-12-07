import assert from 'node:assert/strict';
import {inChrome} from '../lib/browser.mjs';
import {boardURL,click,enter,focus,press} from '../lib/helpers.mjs';
import {visible,visibleText} from '../lib/demo-events.mjs';
import {assertPoliteAnnouncements,clearLiveRegions,installLiveRegions,readLiveRegions} from '../lib/live-regions.mjs';

await inChrome(async ({open,size,ev,call,errors})=>{
  await size(1440,900);await open(boardURL('02-settings.html'),'#git');
  const text=selector=>visibleText(ev,selector);
  assert.equal(await ev(()=>document.querySelector('.category-rail [aria-current=true]').getAttribute('aria-controls')),'git');
  assert.equal(await text('#auto-refresh-title'),'Auto-refresh');
  const switches=()=>ev(()=>[...document.querySelectorAll('section[aria-labelledby=auto-refresh-title] input')].map(input=>({
    id:input.id,checked:input.checked,role:input.getAttribute('role'),inputClass:input.className,
    labelClass:input.closest('label').className,controlClass:input.parentElement.className,
    state:input.parentElement.innerText.trim(),label:input.closest('label').innerText.replace(/\s+/g,' '),
  })));
  const initial=await switches();
  assert.deepEqual(initial.map(({id,role,checked,state})=>[id,role,checked,state]),[
    ['auto-refresh','switch',true,'On'],['mark-outside-changes','switch',true,'On'],
  ]);
  for(const name of ['inputClass','labelClass','controlClass'])assert.ok(initial[0][name]&&initial[0][name]===initial[1][name],`switches share ${name}`);
  assert.match(initial[0].label,/Refresh automatically/);assert.match(initial[1].label,/Mark changes made outside EvolGit/);
  const interval=()=>ev(()=>{
    const select=document.querySelector('#refresh-interval');
    return [select.selectedOptions[0].label,select.disabled];
  });
  assert.deepEqual(await interval(),['10 seconds',false]);
  assert.equal(await visible(ev,'#refresh-off-reason'),false);
  assert.match(await text('#refresh-watch-help'),/Windows drives accessed from WSL.*network drives.*Linux.*file-watch limit/);
  assert.ok(await visible(ev,'#git [role=status][aria-live=polite]#refresh-status'));
  await installLiveRegions(ev);
  const toggle=async expected=>{
    await clearLiveRegions(ev);
    await ev(()=>{window.beforeToggle=document.activeElement;});
    await press(call,' ','Space',32);
    assert.ok(await ev(()=>document.activeElement===window.beforeToggle),'switch keeps focus');
    assertPoliteAnnouncements(await readLiveRegions(ev),[expected],expected);
  };
  await focus(ev,'#auto-refresh');await toggle('Automatic refresh is off.');
  assert.deepEqual((await switches()).map(({state,checked})=>[state,checked]),[['Off',false],['On',true]]);
  assert.deepEqual(await interval(),['10 seconds',true]);
  assert.equal(await text('#refresh-off-reason'),'Automatic refresh is off');
  // The disabled interval is described by this reason, not a second announcement.
  assert.match(await ev(()=>document.querySelector('#refresh-interval').getAttribute('aria-describedby')),/\brefresh-off-reason\b/);
  await toggle('Automatic refresh is on.');
  assert.deepEqual(await interval(),['10 seconds',false]);
  assert.equal(await visible(ev,'#refresh-off-reason'),false);
  await focus(ev,'#mark-outside-changes');await toggle('Outside-change marks are off.');
  assert.deepEqual((await switches()).map(({state,checked})=>[state,checked]),[['On',true],['Off',false]]);
  await toggle('Outside-change marks are on.');
  assert.deepEqual(await switches(),initial);
  console.log('PASS: #git opens Auto-refresh; both switches use Space and announce politely, interval follows automatic refresh, and watch limits are explained');

  await click(ev,'.category-rail [aria-controls=keyboard]');
  const shortcuts=()=>ev(()=>[...document.querySelectorAll('#shortcut-list > div')].filter(row=>row.getClientRects().length).map(row=>[
    row.querySelector('dt').innerText,row.querySelector('kbd').innerText,
  ]));
  const refresh=['Refresh repository','F5'];
  assert.ok((await shortcuts()).some(([action,key])=>action===refresh[0]&&key===refresh[1]));
  for(const term of refresh){
    await enter(ev,'#shortcut-search',term);
    assert.deepEqual(await shortcuts(),[refresh],`search by ${term}`);
  }
  assert.deepEqual(await ev(()=>[...document.querySelectorAll('button,[role=button]')].filter(button=>
    /demo events/i.test(button.getAttribute('aria-label')||button.innerText)).map(button=>button.id)),[],'no Demo events button in any Settings section');
  assert.deepEqual(errors,[]);
  console.log('PASS: Keyboard lists Refresh repository / F5 and finds it by action and key; no Demo events in Settings');
});
