import assert from 'node:assert/strict';
import {inChrome} from '../lib/browser.mjs';
import {boardURL,click,dismissSettingsOverlay,enter,focus,press,shownCount,waitFor,waitForSettingsOverlay} from '../lib/helpers.mjs';

await inChrome(async ({open,size,ev,key,call,errors})=>{
  const web='evolcampus-web', api='evolcampus-api';
  const close=name=>`#repo-tabs button[aria-label="Close ${name}"]`;
  const select=name=>ev(name=>[...document.querySelectorAll('#repo-tabs [role="tab"]')].find(t=>t.querySelector('strong').textContent===name).click(),name);
  const tabs=()=>ev(()=>[...document.querySelectorAll('#repo-tabs [role="tab"] strong')].map(e=>e.textContent));
  const selected=()=>ev(()=>document.querySelector('#repo-tabs [aria-selected="true"] strong')?.textContent);
  const focusedTab=()=>ev(()=>document.activeElement.matches('#repo-tabs [role="tab"]')?document.activeElement.querySelector('strong').textContent:null);
  const active=()=>ev(()=>document.activeElement.id);
  const state=id=>ev(id=>document.getElementById(id).matches(':modal'),id);
  const closeDialog='close-repository-dialog';
  const summary=()=>ev(()=>document.querySelector('#index-summary').textContent);
  const copy=()=>ev(()=>{
    const dialog=document.querySelector('#close-repository-dialog');
    const title=document.getElementById(dialog.getAttribute('aria-labelledby')).textContent;
    return {modal:dialog.matches(':modal'),title,text:document.querySelector('#close-repository-copy').innerText.trim().split('\n').filter(Boolean)};
  });
  const changed=()=>ev(()=>document.querySelectorAll('#files > li').length);
  const filesLine=n=>n===1?'1 changed file stays as it is.':`${n} changed files stay as they are.`;
  const confirm=async(name,lines)=>assert.deepEqual(await copy(),{modal:true,title:`Close ${name}?`,text:['Nothing is deleted from disk.',...lines]});
  const page=dir=>press(call,dir,dir,dir==='PageUp'?33:34,1);

  await size(1440,900);
  await open(boardURL('01-workbench.html'),'?theme=mocha');
  const header=await ev(()=>{
    const ids=['open-repository','clone-repository','open-palette','notifications-button','settings-link'];
    const controls=ids.map(id=>document.getElementById(id));
    const row=document.querySelector('header .wordmark').closest('.titlebar');
    return controls.map(el=>{
      const {top,bottom,width}=el.getBoundingClientRect();
      return {id:el.id,inHeader:row.contains(el),top,bottom,width};
    });
  });
  const notification=header.find(e=>e.id==='notifications-button');
  for(const item of header){
    assert.ok(item.inHeader&&item.width>0&&Math.max(item.top,notification.top)<Math.min(item.bottom,notification.bottom),
      `${item.id} is not in the Notifications band: ${JSON.stringify(item)}`);
  }
  const initial=await tabs();
  assert.ok(initial.includes(web)&&initial.includes(api));
  const strip=await ev(()=>[...document.querySelectorAll('#repo-tabs :is(button,a,input,select,[role="button"],[tabindex])')].map(e=>e.matches('button[role="tab"],button[data-action="close-repo"]')));
  assert.deepEqual(strip,initial.flatMap(()=>[true,true]),'the repository strip contains only a tab and its close control per repository');
  assert.equal(await ev(()=>[...document.querySelectorAll('button,[role="button"]')].some(b=>[b.getAttribute('aria-label'),b.textContent.trim()].includes('Close tab'))),false);
  for(const [id,dialog,shortcut] of [
    ['open-repository','open-repository-dialog',['o','KeyO',79,2]],
    ['clone-repository','clone-repository-dialog',['O','KeyO',79,10]],
    ['open-palette','palette',['p','KeyP',80,2]],
    ['notifications-button','notifications-dialog',['n','KeyN',78,1]],
  ]){
    await focus(ev,`#${id}`);
    await press(call,...shortcut);
    assert.equal(await state(dialog),true,`${id} opens its dialog by shortcut`);
    await key('Escape');
    await waitFor(ev,(dialog,id)=>!document.getElementById(dialog).open&&document.activeElement.id===id,`Escape from ${dialog} to ${id}`,dialog,id);
  }
  console.log('PASS: global actions share the main header band; shortcuts and Escape focus return work');

  const controls=await ev(()=>[...document.querySelectorAll('#repo-tabs [role="tab"]')].map(tab=>{
    const b=[...tab.parentElement.children].find(el=>el.getAttribute('aria-label')===`Close ${tab.querySelector('strong').textContent}`);
    const rect=b?.getBoundingClientRect();
    return {name:tab.querySelector('strong').textContent,button:b?.tagName==='BUTTON'&&!tab.contains(b),size:rect?.width>=24&&rect?.height>=24,stop:b?.tabIndex,selected:tab.getAttribute('aria-selected')==='true'};
  }));
  assert.deepEqual(controls.map(c=>c.name),initial);
  for(const c of controls)assert.deepEqual([c.button,c.size,c.stop],[true,true,c.selected?0:-1],`Close ${c.name}: ${JSON.stringify(c)}`);
  const next=initial[(initial.indexOf(web)+1)%initial.length];
  await focus(ev,close(web));
  await page('PageDown');assert.equal(await focusedTab(),next);
  await focus(ev,close(next));
  await page('PageUp');assert.equal(await focusedTab(),web);
  const webCount=await changed();
  const paused=await ev(()=>[...document.querySelectorAll('#worktrees button')].find(b=>b.textContent.includes('Merge paused')).querySelector('strong').textContent);
  assert.ok(webCount>0&&paused.startsWith('hotfix/'));
  const webCopy=[filesLine(webCount),`The merge in ${paused} stays paused.`];
  await focus(ev,close(web));await key('Enter');
  await confirm(web,webCopy);
  await key('Escape');
  assert.equal(await state(closeDialog),false);
  assert.equal(await ev(()=>document.activeElement.getAttribute('aria-label')),`Close ${web}`);
  assert.deepEqual(await tabs(),initial);
  await select(api);
  const apiCount=await changed();assert.ok(apiCount>0);
  await click(ev,close(api));await confirm(api,[filesLine(apiCount)]);
  await key('Escape');
  assert.equal(await ev(()=>document.activeElement.getAttribute('aria-label')),`Close ${api}`);
  console.log(`PASS: close controls, tab cycling and Escape; ${webCopy.join(' ')}`);

  await select(web);
  const baseline=shownCount(await summary(),'staged hunk');
  await click(ev,'[data-action="stage-hunk"]');
  const staged=await summary();
  assert.equal(shownCount(staged,'staged hunk'),baseline+1);
  await select(api);await focus(ev,'#repo-tabs [role="tab"][aria-selected="true"]');
  await press(call,'Delete','Delete',46);
  await confirm(api,[filesLine(apiCount)]);
  assert.equal(await active(),'close-repository-cancel');
  await key('Enter');
  assert.equal(await state(closeDialog),false);
  assert.deepEqual(await tabs(),initial,'Enter on Cancel keeps every repository tab');
  assert.equal(await ev(()=>document.activeElement.getAttribute('aria-label')),`Close ${api}`);
  await focus(ev,'#repo-tabs [role="tab"][aria-selected="true"]');
  await press(call,'Delete','Delete',46);
  await confirm(api,[filesLine(apiCount)]);
  await key('Tab');assert.equal(await active(),'close-repository-confirm');
  await key('Enter');
  assert.equal(await state(closeDialog),false);
  assert.deepEqual(await tabs(),initial.filter(name=>name!==api));
  const apiPosition=initial.indexOf(api);
  const neighbour=initial[apiPosition+1]??initial[apiPosition-1];
  assert.equal(await selected(),neighbour);assert.equal(await focusedTab(),neighbour);
  await select(web);
  assert.equal(await summary(),staged,'closing another tab preserves the surviving tab’s staged hunk');

  for(const name of (await tabs()).filter(name=>name!==web)){
    await click(ev,close(name));
    assert.equal(await active(),'close-repository-cancel');
    await key('Tab');assert.equal(await active(),'close-repository-confirm');
    await key('Enter');
  }
  await select(web);
  await click(ev,'#open-palette');
  await enter(ev,'#command-query','Repository: Close current');
  assert.equal(await ev(()=>document.querySelector('#command-list [aria-selected="true"] strong')?.textContent),'Repository: Close current');
  await key('Enter');await confirm(web,webCopy);
  assert.equal(await active(),'close-repository-cancel');
  await key('Tab');assert.equal(await active(),'close-repository-confirm');
  await key('Enter');
  assert.deepEqual(await tabs(),[]);
  assert.equal(await ev(()=>document.querySelector('#repo-empty h1').innerText),'No repository open');
  assert.equal(await active(),'empty-open');
  await click(ev,'#empty-clone');assert.equal(await state('clone-repository-dialog'),true);
  await key('Escape');
  await click(ev,'#empty-open');assert.equal(await state('open-repository-dialog'),true);
  const recent=await ev(web=>{
    const row=[...document.querySelectorAll('#recent-repositories button')].find(b=>b.querySelector('strong').textContent===web);
    const text=row.innerText;
    row.click();
    return text;
  },web);
  assert.match(recent,/Closed/);
  assert.deepEqual(await tabs(),[web]);assert.equal(await focusedTab(),web);
  assert.ok(await ev(()=>document.querySelector('#diff .patch-row').getClientRects().length>0),'reopened tab renders a diff');
  console.log('PASS: Delete and palette confirmation, neighbour focus, independent staging, and empty-state recovery');

  await focus(ev,'#settings-link');
  assert.equal(await ev(()=>document.querySelector('#settings-link').href),`${boardURL('02-settings.html')}?theme=mocha`);
  const url=await ev(()=>location.href);
  await press(call,',','Comma',188,2);
  const inside=await waitForSettingsOverlay(ev,call,'appearance');
  assert.equal(await inside(()=>location.href),'about:srcdoc');
  assert.equal(await inside(()=>document.documentElement.dataset.theme),'mocha');
  assert.equal(await ev(()=>location.href),url);
  await dismissSettingsOverlay(ev,call,'#settings-link');
  assert.equal(await ev(()=>location.href),url);
  assert.deepEqual(errors,[]);
  console.log('PASS: Ctrl+, opens and focuses the themed Settings iframe without navigation; Escape returns focus');

  await open(boardURL('01-workbench.html'),'?theme=mocha');await size(700,640);
  const openRecent=async name=>{
    await click(ev,'#open-repository');
    await ev(name=>[...document.querySelectorAll('#recent-repositories button')].find(b=>b.querySelector('strong').textContent===name).click(),name);
  };
  for(const name of ['evolcampus-docs','evolcampus-infra'])await openRecent(name);
  const tabsStrip=await ev(()=>{
    const list=document.querySelector('#repo-tabs');
    const style=getComputedStyle(list);
    const items=[...list.querySelectorAll('.repo-tab-item')];
    return {tabs:items.length,wrap:style.flexWrap,overflowX:style.overflowX,scroll:list.scrollWidth,client:list.clientWidth,
      renderedTop:new Set(items.map(item=>Math.round(item.getBoundingClientRect().top))).size};
  });
  assert.deepEqual([tabsStrip.tabs,tabsStrip.renderedTop,tabsStrip.wrap],[4,1,'nowrap'],JSON.stringify(tabsStrip));
  assert.ok(['auto','scroll'].includes(tabsStrip.overflowX)&&tabsStrip.scroll>tabsStrip.client,JSON.stringify(tabsStrip));
  assert.equal(await ev(()=>[...document.querySelectorAll('#repo-tabs [role="tab"]')].filter(tab=>tab.tabIndex===0).length),1,'one tab is in the tab order');
  for(const [shortcuts,title] of await ev(()=>[...document.querySelectorAll('#repo-tabs .repo-tab-item')].map(item=>{
    const tab=item.querySelector('[role="tab"]');
    return [tab.getAttribute('aria-keyshortcuts'),tab.title];
  }))){
    assert.match(shortcuts,/(?:^| )Control\+W(?: |$)/,shortcuts);
    assert.match(title,/Ctrl\+W/,title);
  }
  const reveal=()=>ev(()=>{
    const list=document.querySelector('#repo-tabs');
    const item=document.querySelector('#repo-tabs [role="tab"][aria-selected="true"]').parentElement;
    const box=item.getBoundingClientRect(),view=list.getBoundingClientRect();
    return {active:item.querySelector('strong').textContent,scrollLeft:list.scrollLeft,
      inside:box.left>=view.left-1&&box.right<=view.right+1};
  });
  await focus(ev,'#repo-tabs [role="tab"][aria-selected="true"]');
  await press(call,'End','End',35);
  const last=await reveal();
  assert.equal(last.active,'evolcampus-infra');
  assert.ok(last.scrollLeft>0,JSON.stringify(last));
  assert.equal(last.inside,true,JSON.stringify(last));
  await press(call,'Home','Home',36);
  const first=await reveal();
  assert.equal(first.active,'evolcampus-web');
  assert.equal(first.inside,true,JSON.stringify(first));
  console.log('PASS: one-line scrolling repository strip with no tab limit, the active tab in view and every tab reachable');

  const tabNames=await tabs();
  const draftLine='Its unsaved commit message will be lost.';
  const closeCopy=()=>ev(()=>document.querySelector('#close-repository-copy').innerText.trim().split('\n').filter(Boolean));
  const closeByShortcut=async()=>{
    await focus(ev,'#repo-tabs [role="tab"][aria-selected="true"]');
    await press(call,'w','KeyW',87,2);
    await waitFor(ev,()=>document.querySelector('#close-repository-dialog').open,'the Ctrl+W close confirmation');
    assert.equal(await active(),'close-repository-cancel','Ctrl+W focuses Cancel');
    return closeCopy();
  };
  assert.equal((await closeByShortcut()).includes(draftLine),false,'a tab without a draft never mentions losing one');
  await key('Escape');
  assert.deepEqual(await tabs(),tabNames);
  await click(ev,'#commit-open');
  await enter(ev,'#commit-message','Slice 4 draft subject');
  await key('Escape');
  const withDraft=await closeByShortcut();
  assert.ok(withDraft.includes(draftLine),withDraft.join(' | '));
  assert.equal(withDraft.at(-1),draftLine,'the draft line follows the merge line');
  await key('Escape');
  await click(ev,'#repo-tab-1');
  assert.equal((await closeByShortcut()).includes(draftLine),false,'another tab has no draft');
  await key('Escape');
  assert.deepEqual(errors,[]);
  console.log('PASS: Ctrl+W opens the same confirmation and the draft line shows only for the tab with a draft');
});
