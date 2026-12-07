import assert from 'node:assert/strict';
import {inChrome} from '../lib/browser.mjs';
import {boardURL} from '../lib/helpers.mjs';
await inChrome(async ({open,size,ev,errors})=> {
  await size(1440,900);await open(boardURL('04-notifications.html'),'?theme=evolgit');
  const rows=()=>ev(()=>[...document.querySelectorAll('#inbox [role=option],#inbox li,#inbox tr,#inbox button[data-state],#inbox [data-state]')].filter(e=>e.getClientRects().length).map(e=>e.textContent.replace(/\s+/g,' ').trim().slice(0,110)));
  const all=await rows();console.log('inbox',JSON.stringify(all));
  assert.ok(all.some(t=>/failed/i.test(t)&&/course-progress/.test(t)));assert.ok(all.some(t=>/passed/i.test(t)&&/report-export/.test(t)));assert.ok(all.some(t=>/stale|unavailable/i.test(t)));
  assert.ok(!all.some(t=>/\bmain\b/.test(t)&&/pending|failed|passed/i.test(t)),'shared main is not monitored');
  await ev(()=>document.querySelector('[data-filter=failed]').click());
  const failed=await rows();assert.ok(failed.length>0&&failed.every(t=>!/passed/i.test(t)));
  await ev(()=>document.querySelector('[data-filter=all]').click());
  await ev(()=>document.querySelector('#mark-all').click());
  await ev(()=>document.querySelector('[data-filter=unread]').click());
  assert.ok(await ev(()=>document.querySelector('#empty-inbox,#no-results')&&[...document.querySelectorAll('#empty-inbox,#no-results')].some(e=>e.getClientRects().length)),'unread view empties after mark-all-read');
  await ev(()=>document.querySelector('[data-filter=all]').click());
  const pollBefore=await ev(()=>document.querySelector('#polling').textContent.replace(/\s+/g,' ').trim());
  await ev(()=>{const o=document.querySelector('#offline');o.click();});
  const pollAfter=await ev(()=>document.querySelector('#polling').textContent.replace(/\s+/g,' ').trim());
  assert.notEqual(pollAfter,pollBefore,'offline demo changes the polling status');
  assert.ok((await rows()).some(t=>/stale/i.test(t)),'offline shows stale rows distinct from failed');
  await ev(()=>document.querySelector('#toast-show').click());
  assert.ok(await ev(()=>{const t=document.querySelector('#toast');return !!t&&!t.hidden&&t.getClientRects().length>0;}),'toast preview visible');
  const settingsHref=await ev(()=>document.querySelector('a[href*="02-settings.html"]').getAttribute('href'));
  assert.ok(/02-settings\.html\?[^#]*#notifications$|02-settings\.html#notifications/.test(settingsHref),settingsHref);
  console.log('PASS 4: inbox filters, read state, stale vs failed, polling status, toast, settings route',settingsHref);

  assert.deepEqual(errors,[]);
});

await inChrome(async ({open,size,ev,call,errors})=>{
  await size(1440,900);await open(boardURL('04-notifications.html'),'?theme=evolgit');
  await call('Accessibility.enable');
  for(const [id,provider,path] of [
    ['course','Gitea','https://gitea.evolcampus.example/evolcampus/evolcampus-web/actions/runs/184'],
    ['report','GitHub','https://github.example/evolcampus/evolcampus-api/actions/runs/92'],
    ['browser','Gitea',null],
    ['report','GitHub','https://github.example/evolcampus/evolcampus-api/actions/runs/92'],
  ]){
    const detail=await ev(id=>{
      const row=document.querySelector(`#inbox .notice[data-id="${id}"]`);
      row.click();
      const shown=el=>!el.hidden&&el.getClientRects().length>0;
      const link=document.querySelector('#run-link');
      const button=document.querySelector('#run-disabled');
      const control=shown(link)?link:button;
      const desc=document.getElementById(control.getAttribute('aria-describedby'));
      const label=control.innerText.trim();
      return {repo:row.querySelector('[data-field=repo]').textContent,
        detailRepo:document.querySelector('#detail-repo').textContent,
        visible:[link,button].filter(shown).length,tag:control.tagName,label,
        href:control.getAttribute('href'),target:control.target,rel:control.rel,
        disabled:control.disabled,ariaDisabled:control.getAttribute('aria-disabled'),
        reason:desc&&shown(desc)?desc.innerText.trim():null};
    },id);
    assert.equal(detail.repo,detail.detailRepo,`${id}: detail follows the row`);
    assert.equal(detail.visible,1,`${id}: one visible run control`);
    assert.equal(detail.label,`Open run on ${provider}`,`${id}: label follows the provider`);
    const {nodes}=await call('Accessibility.getFullAXTree');
    const role=path?'link':'button';
    const run=nodes.filter(n=>!n.ignored&&n.role?.value===role&&n.name?.value===detail.label);
    assert.equal(run.length,1,`${id}: visible run label equals its accessible name`);
    if(path){
      assert.equal(detail.tag,'A',id);assert.equal(detail.href,path,id);
      assert.equal(detail.target,'_blank',id);assert.match(detail.rel,/\bnoopener\b/,id);
    }else{
      assert.equal(detail.tag,'BUTTON',id);assert.equal(detail.href,null,id);
      assert.equal(detail.disabled,true,id);assert.equal(detail.ariaDisabled,'true',id);
      assert.match(detail.reason??'',/provider returned none/i,`${id}: described by the visible reason`);
      assert.equal(run[0].description?.value,detail.reason,`${id}: visible reason equals the accessible description`);
    }
  }
  assert.deepEqual(errors,[]);
  console.log('PASS: inbox run links follow their row and provider; no-run button has a visible description');
});
