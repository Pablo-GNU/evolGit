import assert from 'node:assert/strict';
import {inChrome} from '../lib/browser.mjs';
import {boardURL,click,enter,focus,mouseClick,press,waitFor} from '../lib/helpers.mjs';
import {assertPoliteAnnouncements,clearLiveRegions,installLiveRegions,readLiveRegions} from '../lib/live-regions.mjs';

await inChrome(async ({open,size,ev,key,call,errors})=>{
  const value=selector=>ev(selector=>document.querySelector(selector).value,selector);
  const text=selector=>ev(selector=>document.querySelector(selector).innerText,selector);
  const url=str=>enter(ev,'#clone-url',str);
  const path=str=>enter(ev,'#clone-path',str);
  const environment=id=>enter(ev,'#clone-environment',id,'change');
  const outcome=id=>enter(ev,'#clone-outcome',id,'change');
  const submit=()=>click(ev,'#clone-submit');
  const modal=()=>ev(()=>document.querySelector('#clone-repository-dialog').matches(':modal'));
  const inputs=()=>ev(()=>['clone-url','clone-path','clone-environment','clone-outcome'].map(id=>document.getElementById(id).value));
  const tabs=()=>ev(()=>[...document.querySelectorAll('#repo-tabs [role="tab"] strong')].map(e=>e.textContent));
  const destination=async(pattern,enabled,label='Clone')=>{
    const s=await ev(()=>{
      const button=document.querySelector('#clone-submit');
      return {text:document.querySelector('#clone-validation').innerText,enabled:!button.disabled,label:button.textContent};
    });
    assert.match(s.text,pattern);
    assert.deepEqual([s.enabled,s.label],[enabled,label],JSON.stringify(s));
  };
  const settingsLink=async(selector,section)=>{
    const target=new URL(await ev(selector=>document.querySelector(selector).href,selector));
    assert.ok(target.pathname.endsWith('/02-settings.html'),target.href);
    assert.deepEqual([target.hash,target.searchParams.get('theme')],[`#${section}`,'macchiato']);
  };
  const checkSelected=async index=>assert.deepEqual(await ev(()=>[...document.querySelectorAll('[role="tablist"][aria-label="Clone source"] [role="tab"]')].map(tab=>[
    tab.textContent,tab.getAttribute('aria-selected'),tab.tabIndex,!document.getElementById(tab.getAttribute('aria-controls')).hidden,
  ])),['From URL','From my accounts'].map((name,i)=>[name,String(i===index),i===index?0:-1,i===index]));
  const facts=()=>ev(()=>Object.fromEntries([...document.querySelectorAll('#clone-source-facts div')].map(row=>[row.querySelector('dt').textContent,row.querySelector('dd').textContent])));
  const accountRows=()=>ev(()=>[...document.querySelectorAll('#account-repositories button')].map(b=>({name:b.querySelector('strong').textContent,marker:b.lastElementChild.textContent})));
  const accountRepo=name=>ev(name=>[...document.querySelectorAll('#account-repositories button')].find(b=>b.querySelector('strong').textContent===name).click(),name);
  const keysLine=async env=>{
    const mentions=await ev(()=>{
      const dialog=document.querySelector('#clone-repository-dialog');
      const words=/\b(keys?|credentials?|tokens?|passwords?|passphrases?|keychain)\b/i;
      const walker=document.createTreeWalker(dialog,NodeFilter.SHOW_TEXT);
      const matches=[];
      for(let node=walker.nextNode();node;node=walker.nextNode()){
        if(words.test(node.textContent)){
          const el=node.parentElement;
          matches.push({text:node.textContent.trim(),muted:getComputedStyle(el).color===getComputedStyle(el).getPropertyValue('--muted').trim().replace(/^#([\da-f]{2})([\da-f]{2})([\da-f]{2})$/i,(_,r,g,b)=>`rgb(${[r,g,b].map(n=>parseInt(n,16)).join(', ')})`),visible:el.getClientRects().length>0});
        }
      }
      const attrs=[...dialog.querySelectorAll('*')].flatMap(el=>['aria-label','title','placeholder'].map(attr=>el.getAttribute(attr))).filter(str=>words.test(str??''));
      return {matches,attrs,passwordFields:dialog.querySelectorAll('input[type="password"]').length};
    });
    assert.deepEqual(mentions,{matches:[{text:`Uses the SSH keys and credentials of ${env}`,muted:true,visible:true}],attrs:[],passwordFields:0});
  };

  await size(1440,900);await open(boardURL('01-workbench.html'),'?theme=macchiato');
  const initialTabs=await tabs();
  await click(ev,'#clone-repository');
  assert.deepEqual(await ev(()=>[...document.querySelectorAll('dialog:modal')].map(d=>document.getElementById(d.getAttribute('aria-labelledby')).textContent)),['Clone repository']);
  await checkSelected(0);
  for(const [input,host,repo,transport] of [
    ['https://git.example.test/owner/sample.git','git.example.test','sample','HTTPS'],
    ['git@git.example.test:owner/sample.git','git.example.test','sample','SSH'],
    ['ssh://git.example.test:2222/owner/sample.git','git.example.test:2222','sample','SSH'],
    ['http://git.example.test/owner/sample.git','git.example.test','sample','HTTP'],
  ]){
    await url(input);
    assert.deepEqual(await facts(),{Host:host,'Owner / repository':`owner/${repo}`,Transport:transport});
    assert.match(await text('#clone-source-status'),transport==='HTTP'?/Unencrypted connection · HTTP/:/Repository URL recognized/);
    await destination(/Destination available/,true);
  }
  await url('not a repository URL');
  assert.match(await text('#clone-source-status'),/cannot contain spaces/);
  assert.deepEqual(await facts(),{});
  assert.equal(await ev(()=>document.querySelector('#clone-submit').disabled),true);
  await focus(ev,'#clone-url-tab');await press(call,'ArrowRight','ArrowRight',39);
  await checkSelected(1);
  assert.equal(await ev(()=>document.activeElement.id),'clone-accounts-tab');
  await press(call,'ArrowLeft','ArrowLeft',37);await checkSelected(0);
  await press(call,'ArrowRight','ArrowRight',39);await checkSelected(1);
  console.log('PASS: separate Clone dialog, keyboard source tabs, URL parsing and HTTP warning');

  const all=await accountRows();
  const docs=all.find(r=>r.name==='evolcampus-docs'),web=all.find(r=>r.name==='evolcampus-web');
  assert.equal(docs?.marker,'Cloned · Windows');assert.equal(web?.marker,'Cloned · WSL · Ubuntu');
  assert.ok(all.some(r=>r.marker==='Not cloned'));
  assert.equal(await text('#account-results'),`${all.length} of ${all.length} repositories`);
  await enter(ev,'#clone-filter','docs');
  const filtered=all.filter(r=>r.name.includes('docs'));
  assert.deepEqual(await accountRows(),filtered);
  assert.equal(await text('#account-results'),`${filtered.length} of ${all.length} repositories`);
  await enter(ev,'#clone-filter','zz-no-repository');
  assert.deepEqual(await accountRows(),[]);
  assert.match(await text('#account-results'),/^0 repositories match the filter$/);
  await click(ev,'#clear-clone-filter');assert.deepEqual(await accountRows(),all);
  await enter(ev,'#clone-account','','change');
  assert.deepEqual(await accountRows(),[]);assert.match(await text('#account-results'),/No repositories.*Choose an account/);
  await enter(ev,'#clone-account','github','change');
  const github=await accountRows();assert.ok(github.some(r=>r.name==='evolcampus-api'&&r.marker==='Cloned · Windows'));
  assert.notDeepEqual(github,all);
  await enter(ev,'#clone-account','gitea','change');
  const next=all.find(r=>r.marker==='Not cloned');
  await accountRepo(next.name);
  assert.equal(await ev(()=>document.querySelector('#account-repositories [aria-pressed="true"] strong')?.textContent),next.name);
  await click(ev,'#clone-browse');
  const root=await ev(()=>[...document.querySelectorAll('#clone-folders button')].find(b=>b.querySelector('.meta').textContent==='Folder').querySelector('code').textContent);
  assert.equal(await value('#clone-path'),`${root}\\${next.name}`);
  await click(ev,'#clone-browse');
  console.log('PASS: account choice, counts, filters, empty states, clone markers and default destination name');

  assert.deepEqual(await ev(()=>[...document.querySelectorAll('#clone-environment option')].map(o=>[o.textContent,o.disabled])),[
    ['Windows',false],['WSL · Ubuntu',false],['WSL · Debian · Not enabled',true],
  ]);
  assert.equal(await text('#clone-environment-settings a'),'Enable in Settings');
  await settingsLink('#clone-environment-settings a','ssh-environments');
  await keysLine('Windows');
  await path(`${root}\\${docs.name}`);
  await destination(/Folder exists and is not empty · Nothing is overwritten/,false);
  await path(`${root}\\invalid<name`);await destination(/without invalid characters/,false);
  await path(`${root}\\missing-parent\\${next.name}`);await destination(/Parent folder is missing · It will be created/,true);
  await environment('ubuntu');await keysLine('WSL · Ubuntu');
  await path(`/mnt/c/src/${next.name}`);await destination(/Slow path.*mounted Windows drives/,true);
  await path(`\\\\wsl.localhost\\Debian\\home\\example-author\\src\\${next.name}`);await destination(/Debian is not enabled/,false);
  await keysLine('WSL · Debian');
  await environment('windows');await accountRepo(docs.name);
  await destination(/Already cloned here/,true,'Open');
  assert.ok(!initialTabs.includes(docs.name));
  await submit();assert.equal(await modal(),false);
  assert.equal(await ev(()=>document.querySelector('#repo-tabs [aria-selected="true"] strong').textContent),docs.name);
  const beforeClone=await tabs();
  assert.equal(beforeClone.length,initialTabs.length+1);
  console.log('PASS: destination validation, themed WSL link, one muted keys line, and Open for an existing clone');

  await click(ev,'#clone-repository');await click(ev,'#clone-url-tab');
  const repo='t19-clone-fixture';
  await url(`https://git.example.test/owner/${repo}.git`);
  await installLiveRegions(ev);
  for(const [id,message,nextStep] of [
    ['auth',/^Authentication failed for git\.example\.test/,/Check account in Settings/],
    ['network',/^Network unreachable\./,/Check your connection, then try again/],
    ['missing',/^Repository not found or no access\./,/Check the URL or select another repository/],
  ]){
    await outcome(id);const before=await inputs();
    await submit();
    await waitFor(ev,()=>!document.querySelector('#clone-submit').hidden&&document.querySelector('#clone-submit').textContent==='Try again',`Clone demo failure: ${id}`);
    const retryAfter=await ev(()=>performance.now()+650);
    assert.equal(await modal(),true);assert.deepEqual(await inputs(),before);
    const result=await text('#clone-result');assert.match(result,message);assert.match(result,nextStep);
    if(id==='auth'){
      await settingsLink('#clone-result a','accounts');
      await clearLiveRegions(ev);await mouseClick(ev,call,'#clone-submit');
      assert.equal(await text('#clone-result'),result,'early Try again keeps the failure');
      assert.equal(await ev(()=>document.querySelector('#clone-submit').matches(':enabled:not([hidden])')),true,'early Try again does not restart progress');
      assertPoliteAnnouncements(await readLiveRegions(ev),[],'early Try again');
    }
    await keysLine('Windows');
    await waitFor(ev,retryAfter=>performance.now()>=retryAfter,'clone retry cooldown to expire',retryAfter);
  }
  console.log('PASS: demo failures keep inputs, explain what happened, and offer a next step and Try again');

  await outcome('success');const beforeStop=await inputs();
  await ev(()=>{
    const live=document.querySelector('#clone-milestone');
    const meter=document.querySelector('[role="progressbar"]');
    const trace={milestones:[],values:[]};
    window.cloneTrace=trace;
    new MutationObserver(()=>trace.milestones.push(live.textContent)).observe(live,{childList:true,subtree:true,characterData:true});
    new MutationObserver(()=>trace.values.push(Number(meter.getAttribute('aria-valuenow')))).observe(meter,{attributes:true,attributeFilter:['aria-valuenow']});
  });
  await submit();
  assert.equal(await ev(()=>document.querySelector('#clone-milestone').getAttribute('role')),'status');
  assert.equal(await ev(()=>document.querySelector('[role="progressbar"]').getClientRects().length>0),true);
  await waitFor(ev,()=>document.querySelector('#clone-milestone').textContent==='Resolving deltas','last clone milestone');
  const trace=await ev(()=>window.cloneTrace);
  assert.equal(trace.values[0],0);
  assert.ok(trace.values.length>trace.milestones.length&&trace.values.every((n,i)=>i===0||n>trace.values[i-1]),JSON.stringify(trace));
  assert.deepEqual(trace.milestones,['Counting objects','Receiving objects','Resolving deltas']);
  await click(ev,'#clone-stop');
  const stopped=async()=>{
    assert.equal(await modal(),true);assert.deepEqual(await inputs(),beforeStop);
    assert.equal(await text('#clone-result'),'Clone stopped');
    assert.equal(await text('#clone-milestone'),'');
    assert.equal(await ev(()=>document.querySelector('#clone-submit').matches(':enabled:not([hidden])')),true);
  };
  await stopped();
  await call('Emulation.setEmulatedMedia',{features:[{name:'prefers-reduced-motion',value:'reduce'}]});
  await submit();
  await waitFor(ev,()=>Number(document.querySelector('[role="progressbar"]').getAttribute('aria-valuenow'))>0,'progress to advance in reduced motion');
  assert.deepEqual(await ev(()=>{
    const b=document.querySelector('#clone-fill'),s=getComputedStyle(b);
    return [matchMedia('(prefers-reduced-motion: reduce)').matches,s.animationName,s.transitionDuration,b.getAnimations().length];
  }),[true,'none','0s',0]);
  await key('Escape');await stopped();
  console.log('PASS: progress increases, only milestones are announced, Stop and Escape keep inputs, and reduced motion disables animation');

  const finalPath=await value('#clone-path');
  await submit();
  await waitFor(ev,()=>!document.querySelector('#clone-repository-dialog').open,'successful clone');
  const afterClone=await tabs();
  assert.deepEqual(afterClone.filter(name=>name!==repo),beforeClone);
  assert.equal(afterClone.filter(name=>name===repo).length,1);
  assert.equal(await ev(()=>document.activeElement.matches('#repo-tabs [role="tab"][aria-selected="true"]')&&document.activeElement.querySelector('strong').textContent),repo);
  assert.equal(await text('#feedback'),`Cloned ${repo} to ${finalPath}`);
  assert.equal(await ev(()=>document.querySelector('#feedback').getAttribute('role')),'status');
  await click(ev,'#open-repository');
  const recent=await ev(repo=>[...document.querySelectorAll('#recent-repositories button')].find(b=>b.querySelector('strong').textContent===repo)?.innerText,repo);
  assert.match(recent,/Open tab/);assert.ok(recent.includes(finalPath));
  assert.deepEqual(errors,[]);
  console.log('PASS: successful clone opens and focuses a new tab, announces its path, and appears in Open Recent');
});
