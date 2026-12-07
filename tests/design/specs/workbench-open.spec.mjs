import assert from 'node:assert/strict';
import {inChrome} from '../lib/browser.mjs';
import {boardURL,click,enter,focus,press,waitFor} from '../lib/helpers.mjs';

await inChrome(async ({open,size,ev,key,call,errors})=>{
  const dialog='#open-repository-dialog';
  const openDialog=()=>click(ev,'#open-repository');
  const checkLink=href=>{
    const url=new URL(href);
    assert.ok(url.pathname.endsWith('/02-settings.html'),href);
    assert.equal(url.hash,'#ssh-environments');
    assert.equal(url.searchParams.get('theme'),'frappe');
  };
  const recentRows=()=>ev(()=>[...document.querySelectorAll('#recent-repositories li')].map(li=>{
    const b=li.querySelector('button');
    const link=li.querySelector('a');
    return {name:b.querySelector('strong').textContent,path:b.querySelector('code').textContent,text:b.innerText,disabled:b.disabled,link:link?.href,linkName:link?.textContent};
  }));
  const recent=name=>ev(name=>[...document.querySelectorAll('#recent-repositories button')].find(b=>b.querySelector('strong').textContent===name).click(),name);
  const tabs=()=>ev(()=>[...document.querySelectorAll('#repo-tabs [role="tab"] strong')].map(e=>e.textContent));
  const current=()=>ev(()=>document.querySelector('#repo-tabs [aria-selected="true"] strong')?.textContent);
  const fixture=()=>ev(()=>({
    rail:document.querySelector('#rail-repo').textContent,path:document.querySelector('#rail-path').textContent,
    revisions:[...document.querySelectorAll('#revisions .revision-meta code')].map(e=>e.textContent),
    file:document.querySelector('#diff-file').textContent,patch:document.querySelector('#diff').innerText,
    refs:[...document.querySelectorAll('#ref-tree button[data-ref]')].map(e=>e.dataset.ref),
    worktrees:document.querySelector('#worktrees').innerText,
    hidden:[...document.querySelectorAll('#ref-tree .ref-hidden[data-ref]')].map(e=>e.dataset.ref),
  }));
  const validate=async(path,pattern,enabled,label='Open')=>{
    await enter(ev,'#open-path',path);
    const result=await ev(()=>{
      const status=document.querySelector('#open-validation'), submit=document.querySelector('#open-submit');
      return {text:status.innerText,polite:status.getAttribute('aria-live')??(status.getAttribute('role')==='status'?'polite':null),
        enabled:!submit.disabled,label:submit.textContent};
    });
    assert.match(result.text,pattern,path);
    assert.deepEqual([result.enabled,result.label,result.polite],[enabled,label,'polite'],`${path}: ${JSON.stringify(result)}`);
    return result.text;
  };
  const browse=()=>click(ev,'#open-browse');
  const folders=()=>ev(()=>[...document.querySelectorAll('#open-folders button')].map(b=>({label:b.querySelector('code').textContent,kind:b.querySelector('.meta').textContent})));
  const chooseFolder=label=>ev(label=>[...document.querySelectorAll('#open-folders button')].find(b=>b.querySelector('code').textContent===label).click(),label);
  const alt=dir=>press(call,dir,dir,dir==='PageUp'?33:34,1);

  await size(1440,900);await open(boardURL('01-workbench.html'),'?theme=frappe');
  const initial=await tabs(), original=await fixture();
  await openDialog();
  assert.deepEqual(await ev(()=>[...document.querySelectorAll('dialog:modal')].map(d=>document.getElementById(d.getAttribute('aria-labelledby')).textContent)),['Open repository']);
  const rows=await recentRows();
  const byName=Object.fromEntries(rows.map(row=>[row.name,row]));
  const web=byName['evolcampus-web'],api=byName['evolcampus-api'],docs=byName['evolcampus-docs'],infra=byName['evolcampus-infra'],legacy=byName['evolcampus-legacy'];
  assert.ok(web&&api&&docs&&infra&&legacy,'expected Recent fixtures');
  assert.equal(new Set(rows.map(r=>`${r.path} ${r.name}`)).size,rows.length);
  for(const row of rows.filter(r=>!r.disabled))assert.match(row.text,initial.includes(row.name)?/Open tab$/:/Closed$/);
  assert.equal(legacy.disabled,true);assert.match(legacy.text,/Debian[\s\S]*Distribution not enabled/);
  assert.equal(legacy.linkName,'Enable in Settings');checkLink(legacy.link);
  await recent(api.name);
  assert.equal(await current(),api.name);assert.deepEqual(await tabs(),initial);
  const originalApi=await fixture();
  console.log('PASS: separate Open dialog, Recent flags and themed enable link; open repositories are not duplicated');

  await openDialog();
  await validate(docs.path,/Ready to open/,true);
  await validate(api.path,/Already open/,true,'Go to tab');
  const subfolder=await validate(`${docs.path}\\guide`,/Ready to open[\s\S]*Repository root:/,true);
  assert.ok(subfolder.includes(`Repository root: ${docs.path}`),subfolder);
  await browse();
  const windows=await folders();
  for(const {kind,pattern} of [{kind:'Not a repository',pattern:/Not a Git repository/},{kind:'Folder not found',pattern:/Folder not found/}]){
    const item=windows.find(f=>f.kind===kind);assert.ok(item,`Browse lists a ${kind} fixture`);
    await chooseFolder(item.label);
    const value=await ev(()=>document.querySelector('#open-path').value);
    assert.ok(value.endsWith(`\\${item.label}`),value);
    await validate(value,pattern,false);
    await key('Enter');assert.equal(await ev(selector=>document.querySelector(selector).open,dialog),true,'invalid path cannot be submitted');
    await browse();
  }
  await chooseFolder(docs.name);
  assert.equal(await ev(()=>document.querySelector('#open-path').value),docs.path);
  assert.equal(await ev(()=>document.querySelector('#open-browse').getAttribute('aria-expanded')),'false');
  await enter(ev,'#open-environment','ubuntu','change');
  const mounted=docs.path.replace(/^([A-Z]):/i,(_,drive)=>`/mnt/${drive.toLowerCase()}`).replaceAll('\\','/');
  await validate(mounted,/Ready to open[\s\S]*Slow path/,true);
  await browse();
  const worktree=(await folders()).find(f=>f.kind==='Worktree');assert.ok(worktree,'Browse lists a worktree');
  await chooseFolder(worktree.label);
  assert.equal(await ev(()=>document.querySelector('#open-path').value),worktree.label);
  assert.ok((await validate(worktree.label,/Worktree of .* opens the repository with this worktree selected/,true)).includes(web.name));
  await key('Enter');
  assert.equal(await current(),web.name);
  const branch=await ev(path=>[...document.querySelectorAll('#worktrees button')].find(b=>b.querySelector('code')?.textContent===path).querySelector('strong').textContent,worktree.label);
  assert.deepEqual(await ev(()=>['stage-target','detail-heading','feedback'].map(id=>document.getElementById(id).textContent)),
    [branch,'Working tree',`Switched to ${web.name} · ${branch}`],'the staging worktree opens as the working tree, not read-only history');
  await openDialog();
  const debian=`\\\\wsl.localhost\\Debian\\home\\example-author\\src\\${legacy.name}`;
  await validate(debian,/Debian is not enabled/,false);
  checkLink(await ev(()=>document.querySelector('#open-validation a').href));
  assert.equal(await ev(()=>document.querySelector('#open-environment option:checked').disabled),true);
  await key('Escape');
  await waitFor(ev,()=>!document.querySelector('#open-repository-dialog').open&&document.activeElement.id==='open-repository','Open Escape and focus return');
  console.log('PASS: Location validation, Browse, worktree resolution, polite announcements, Enter and Escape');

  await openDialog();await recent(docs.name);
  assert.equal(await current(),docs.name);
  const newTab=await fixture();
  assert.deepEqual([newTab.rail,newTab.path],[docs.name,docs.path]);
  for(const part of ['revisions','file','patch','worktrees']){
    assert.ok(newTab[part].length>0,`${part} exists in the new tab`);
    assert.notDeepEqual(newTab[part],original[part],`${part} differs from Web`);
    assert.notDeepEqual(newTab[part],originalApi[part],`${part} differs from API`);
  }
  assert.ok(newTab.refs.some(ref=>ref.includes('docs/progress-guide')),'the new tab has its own named ref');
  const shared='origin/main';
  assert.ok([original,originalApi,newTab].every(f=>f.refs.includes(shared)),'same remote ref name exists across repositories');
  await ev(ref=>{
    const b=document.querySelector(`#ref-tree button[data-ref="${ref}"]`);
    const {left,top}=b.getBoundingClientRect();
    b.dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,button:2,clientX:left+10,clientY:top+10}));
    [...document.querySelectorAll('#ref-menu [role="menuitem"]')].find(i=>i.textContent.startsWith('Hide remote branch')).click();
  },shared);
  assert.deepEqual((await fixture()).hidden,[...newTab.hidden,shared]);
  const all=await tabs();
  assert.deepEqual(all.filter(name=>name!==docs.name),initial);
  assert.equal(all.filter(name=>name===docs.name).length,1);
  const position=all.indexOf(docs.name);
  for(const [dir,step] of [['PageDown',1],['PageUp',-1]]){
    for(let i=1;i<=all.length;i++){
      await alt(dir);
      const name=all[(position+i*step+all.length)%all.length];
      assert.equal(await current(),name,`${dir}, step ${i}`);
      assert.deepEqual((await fixture()).hidden,name===docs.name?[...newTab.hidden,shared]:(name===web.name?original:originalApi).hidden);
    }
  }
  console.log('PASS: closed Recent opens a working tab; its ref visibility is independent during keyboard cycling');

  await size(1024,640);await openDialog();
  assert.equal(await ev(()=>{
    const d=document.querySelector('#open-repository-dialog');
    return d.matches(':modal')&&document.documentElement.scrollWidth<=innerWidth&&d.scrollWidth<=d.clientWidth&&d.getBoundingClientRect().right<=innerWidth;
  }),true,'Open has no horizontal overflow at 1024 × 640');
  await focus(ev,'#open-path');
  await enter(ev,'#open-path','');
  await enter(ev,'#open-environment','ubuntu','change');
  await validate(infra.path,/Ready to open/,true);
  await key('Enter');
  assert.equal(await current(),infra.name);
  assert.deepEqual(errors,[]);
  console.log('PASS: Open fits at 1024 × 640 and Enter submits a ready path');
});
