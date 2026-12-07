import assert from 'node:assert/strict';
import {inChrome} from '../lib/browser.mjs';
import {boardURL,waitFor,waitForWorkbenchReturn} from '../lib/helpers.mjs';

const sections=['general','appearance','keyboard','diff-merge','git','accounts','ssh-environments','notifications','about'];
const board=boardURL('02-settings.html');
await inChrome(async ({open,size,ev,key,errors})=>{
  const theme='macchiato';
  const query=`?${new URLSearchParams({theme})}`;
  const check=async(id,hash)=>{
    const state=await ev(()=>{
      const dialog=document.querySelector('#settings');
      return {modal:dialog.matches(':modal'),scroll:dialog.querySelector('.settings-content').scrollTop,
        current:[...dialog.querySelectorAll('.category-rail [aria-current="true"]')].map(e=>e.getAttribute('aria-controls')),
        visible:[...dialog.querySelectorAll('.settings-section')].filter(s=>!s.hidden&&s.getClientRects().length).map(s=>s.id),
        theme:document.documentElement.dataset.theme,query:location.search,hash:location.hash};
    });
    assert.deepEqual(state,{modal:true,scroll:0,current:[id],visible:[id],theme,query,hash},`Settings route ${hash||'(empty)'}`);
  };
  const go=async(hash,id)=>{
    await ev(hash=>{location.hash=hash;},hash);
    await waitFor(ev,(hash,id)=>location.hash===hash&&document.querySelector(`.category-rail [aria-controls="${id}"][aria-current="true"]`)&&document.querySelector('#settings').open,
      `Settings hashchange to ${hash||'(empty)'}`,hash,id);
    await check(id,hash);
  };

  await size(1024,640);
  for(const id of sections){
    await open(board,`${query}#${id}`);
    await check(id,`#${id}`);
  }
  for(const hash of ['#unknown-section','']){
    await open(board,query+hash);await check('appearance',hash);
  }
  console.log('PASS: all nine Settings hash routes on load and Appearance fallback for unknown or empty hashes');

  for(const id of sections)await go(`#${id}`,id);
  await go('#accounts','accounts');
  assert.ok(await ev(()=>{
    const panel=document.querySelector('.settings-content');panel.scrollTop=panel.scrollHeight;
    return panel.scrollTop>0;
  }),'scroll Accounts before switching sections');
  await go('#unknown-section','appearance');
  await go('#git','git');
  await go('','appearance');
  await go('#keyboard','keyboard');
  await key('Escape');
  await waitForWorkbenchReturn(ev,theme);
  assert.deepEqual(errors,[]);
  console.log('PASS: hashchange switches sections and resets scroll; Escape returns to Workbench with the selected theme');
});
