import {inChrome} from '../lib/browser.mjs';
import {boardURL,wait} from '../lib/helpers.mjs';
import assert from 'node:assert/strict';
// Opens each board directly (top-level, not inside the sandboxed canvas) and clicks its external links.
await inChrome(async ({open,size,ev,call,events,errors})=> {
 await size(1440,900);
 for (const [board,pick,expected] of [
   ['04-notifications.html',()=>{const el=[...document.querySelectorAll('#inbox [data-state]')].find(e=>e.getClientRects().length&&e.closest('[data-id=course]'));(el.closest('button,[role=option],li,tr')||el).click();},'https://gitea.evolcampus.example/evolcampus/evolcampus-web/actions/runs/184'],
   ['04-notifications.html',()=>{const el=[...document.querySelectorAll('#inbox [data-state]')].find(e=>e.getClientRects().length&&e.closest('[data-id=report]'));(el.closest('button,[role=option],li,tr')||el).click();},'https://github.example/evolcampus/evolcampus-api/actions/runs/92'],
   ['02-settings.html',()=>document.querySelector('.category-rail [aria-controls=about]').click(),'https://github.com/Pablo-GNU/evolGit']
 ]) {
  await open(boardURL(board));
  await ev(`(${pick})`);await wait(ev,150);
  const before=(await call('Target.getTargets')).targetInfos.filter(t=>t.type==='page').length;
  let requestedURL;
  events.once('Page.windowOpen',({url})=>{requestedURL=url;});
  const link=await ev(href=>{const a=[...document.querySelectorAll('a')].find(x=>x.href===href&&x.getClientRects().length);if(!a)return null;a.click();return {href:a.href,target:a.target,rel:a.rel};},expected);
  assert.ok(link,`the link is visible: ${expected}`);
  await wait(ev,700);
  const after=(await call('Target.getTargets')).targetInfos.filter(t=>t.type==='page');
  const popup=after.find(t=>t.openerId);
  console.log(board,JSON.stringify({pagesBefore:before,pagesAfter:after.length,link,popup:popup&&{url:popup.url.slice(0,80),canAccessOpener:popup.canAccessOpener}}));
  assert.equal(requestedURL,expected,'Chrome requested the correct address without contacting the host');
  assert.equal(after.length,before+1,'clicking opens exactly one new tab');
  assert.equal(popup?.canAccessOpener,false,'the new tab cannot reach window.opener (noopener)');
  assert.ok(await ev(()=>location.href.startsWith('file://')),'the board itself stays where it was');
  for(const t of after.filter(t=>t.openerId))await call('Target.closeTarget',{targetId:t.targetId});
 }
 assert.deepEqual(errors,[]);
 console.log('PASS: each external link opens one new tab with no access to the opener, and the board stays put');
});
