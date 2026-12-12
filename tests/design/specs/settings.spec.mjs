import assert from 'node:assert/strict';
import {inChrome} from '../lib/browser.mjs';
import {boardURL,focus,mouseClick,press,renderedControlIssues,settleScroll,wait,waitForWorkbenchReturn} from '../lib/helpers.mjs';
import {visibleText} from '../lib/demo-events.mjs';
import {assertPoliteAnnouncements,installLiveRegions,readLiveRegions} from '../lib/live-regions.mjs';

await inChrome(async ({open,size,ev,key,call,errors})=> {
  await size(1440,900);
  // Settings sections
  await open(boardURL('02-settings.html'),'#notifications');
  const landing=await ev(()=>({open:document.querySelector('#settings').open,current:document.querySelector('.category-rail [aria-current=true]')?.getAttribute('aria-controls'),sections:[...document.querySelectorAll('.category-rail button')].map(b=>b.textContent.trim()),visible:[...document.querySelectorAll('.settings-section')].filter(s=>!s.hidden).map(s=>s.id)}));
  console.log('settings',JSON.stringify(landing));
  assert.equal(landing.open,true);assert.equal(landing.current,'notifications');assert.deepEqual(landing.visible,['notifications']);
  const sections=['general','appearance','keyboard','diff-merge','git','accounts','ssh-environments','notifications','about'];
  assert.ok(landing.sections.length>=sections.length);
  for(const id of sections){
    const ok=await ev(id=>{document.querySelector(`.category-rail [aria-controls=${id}]`).click();const s=document.getElementById(id);return !s.hidden&&s.getClientRects().length>0&&document.querySelector('.settings-content').scrollTop===0&&(id==='about'||s.querySelectorAll('input,select,button').length>0);},id);
    assert.equal(ok,true,`section ${id}`);
  }
  await mouseClick(ev,call,'.category-rail [aria-controls=appearance]');
  for(const [width,height] of [[1440,900],[1024,640]]){
    await size(width,height);
    const appearance=await ev(()=>{
      const section=document.querySelector('#appearance');
      const cards=[...section.querySelectorAll('.preset')].filter(card=>card.getClientRects().length);
      return {
        themes:cards.map(card=>card.querySelector('.preset-name').firstChild.textContent.trim()),
        selected:cards.filter(card=>card.querySelector('input').checked).map(card=>card.querySelector('input').value),
        groups:[...section.querySelectorAll('legend, figcaption, h3')].filter(el=>el.getClientRects().length).map(el=>el.textContent.trim()),
        retired:/accent/i.test(section.textContent)||[section,...section.querySelectorAll('*')].some(el=>
          [...el.attributes].some(({name,value})=>/accent/i.test(name)||/accent/i.test(value))),
        renderedHidden:[...document.querySelectorAll('[hidden]')].filter(el=>el.getClientRects().length).map(el=>el.id||el.localName),
      };
    });
    assert.deepEqual(appearance,{
      themes:['EvolGit','Latte','Frappé','Macchiato','Mocha'],
      selected:['evolgit'],
      groups:['Color theme','Live diff preview','Profile pictures'],
      retired:false,
      renderedHidden:[],
    });
    assert.deepEqual(await renderedControlIssues(ev,'#settings',{clipping:true}),[],`Appearance layout at ${width}×${height}`);
    console.log(`PASS Appearance ${width}×${height}: five presets, three groups, no retired controls, overlap, clipping, horizontal overflow or rendered [hidden]`);
  }
  await size(1440,900);
  await ev(()=>document.querySelector('.category-rail [aria-controls=notifications]').click());
  const fx=await ev(()=>{const root=document.querySelector('#notifications');const boxes=[...root.querySelectorAll('input[type=checkbox]')];const sel=[...root.querySelectorAll('select')];boxes[0]?.click();if(sel[0]){sel[0].selectedIndex=(sel[0].selectedIndex+1)%sel[0].options.length;sel[0].dispatchEvent(new Event('change',{bubbles:true}));}return {controls:boxes.length+sel.length,webhookNote:/webhook/i.test(root.textContent),running:/while.*running|running/i.test(root.textContent),shared:/main/.test(root.textContent)};});
  console.log('notifications settings',JSON.stringify(fx));
  assert.ok(fx.controls>=3&&fx.webhookNote&&fx.running&&fx.shared);
  await open(boardURL('02-settings.html'),'?theme=latte#notifications');
  await ev(()=>localStorage.setItem('evolgit-desktop.appearance',JSON.stringify({theme:'latte',accent:'#5783a8'})));
  await open(boardURL('02-settings.html'),'#notifications');
  assert.deepEqual(await ev(()=>window.evolgitTheme.current()),{theme:'latte'},'only the theme is read from older appearance data');
  await key('Escape');
  await waitForWorkbenchReturn(ev,'latte');
  console.log('PASS 5: all nine settings sections reachable, deep link works, notification controls and explanations present');

  assert.deepEqual(errors,[]);
});

await inChrome(async ({open,size,ev,key,errors})=> {
  await size(1440,900);await open(boardURL('02-settings.html'),'#accounts');
  const go=id=>ev(id=>document.querySelector(`.category-rail [aria-controls=${id}]`).click(),id);
  const btn=(prefix)=>`[...document.querySelectorAll('#settings button')].find(b=>(b.getAttribute('aria-label')||b.textContent).trim().startsWith(${JSON.stringify(prefix)}))`;
  const click=prefix=>ev(`()=>${btn(prefix)}.click()`);
  const rows=id=>ev(id=>document.getElementById(id).textContent.replace(/\s+/g,' ').trim(),id);
  const dialog=()=>ev(()=>{const d=document.getElementById('fixture-confirm');return {open:d.open,text:d.textContent.replace(/\s+/g,' ').trim()};});
  const focusLabel=()=>ev(()=>{const a=document.activeElement;return (a.getAttribute('aria-label')||a.textContent||a.id).replace(/\s+/g,' ').trim().slice(0,60);});

  // Credentials are entered only in the dedicated connection dialog.
  const secrets=await ev(()=>[...document.querySelectorAll('#settings input')].filter(i=>i.type==='password'||/token|secret|passphrase|password/i.test([i.name,i.id,i.placeholder,i.getAttribute('aria-label'),i.labels?.[0]?.textContent].join(' '))).length);
  assert.equal(secrets,0,'no credential field in the main Settings sections');
  assert.match(await visibleText(ev,'#accounts'),/GitHub.*Connected.*Self-hosted Gitea.*Connected/s);
  assert.equal(await visibleText(ev,'#add-connection'),'Add connection…');

  // SSH & Environments
  await go('ssh-environments');
  const sshBefore=await rows('ssh-environments');
  await click('Test connection (Windows)');
  const pending=await rows('ssh-environments');
  assert.match(pending,/testing|checking|pending/i,'a pending state is shown first');
  await wait(ev,1600);
  const done=await rows('ssh-environments');
  assert.notEqual(done,pending);assert.ok(/no key|agent not running|unreachable|failed|succeeded|authenticated|ok/i.test(done),'a fixture result replaces the pending state');
  await click('Unload (Windows)');await wait(ev,60);
  assert.ok(await ev(`()=>!!${btn('Load key into agent (Windows)')}`),'toggle flips to Load after unloading');
  await click('Generate ed25519 key… (Windows');
  const gen=await dialog();
  console.log('keygen dialog:',gen.text.slice(0,200));
  assert.ok(gen.open&&/ssh-keygen/.test(gen.text)&&/ed25519/.test(gen.text)&&/Windows/.test(gen.text),'dialog previews the command for that environment');
  assert.ok(/not run|nothing (is )?(run|execute)|preview/i.test(gen.text),'dialog says nothing executes');
  await key('Escape');await wait(ev,60);
  assert.equal((await dialog()).open,false);
  assert.match(await focusLabel(),/Generate ed25519 key… \(Windows/,'focus returns to the generate button');
  assert.match(sshBefore,/mnt\/c/i,'the /mnt/c warning is kept');
  console.log('PASS: SSH & Environments — pending→result, key toggle, per-environment command preview, Escape focus');

  await size(740,680);await open(boardURL('02-settings.html'),'#accounts');
  assert.equal(await ev(()=>document.documentElement.scrollWidth<=innerWidth&&document.querySelector('#settings').getBoundingClientRect().right<=innerWidth),true,'compact layout does not overflow');
  assert.deepEqual(errors,[]);
  console.log('PASS: compact layout and no runtime exceptions');
});

await inChrome(async ({open,size,ev,errors,call})=> {
  const go=id=>ev(id=>document.querySelector(`.category-rail [aria-controls=${id}]`).click(),id);
  const text=id=>ev(id=>document.getElementById(id).innerText.replace(/\s+/g,' ').trim(),id); // visible text only
  const sw=name=>`document.querySelector('input[aria-label="Use with EvolGit for ${name}"]')||[...document.querySelectorAll('#ssh-environments input[type=checkbox]')].find(i=>(i.labels?.[0]?.textContent||'').includes('Use with EvolGit for ${name}'))`;
  const visible=expr=>ev(`()=>{const e=${expr};return !!e&&e.getClientRects().length>0;}`);
  const dialog=()=>ev(()=>{const d=document.getElementById('fixture-confirm');return {open:d.open,text:d.textContent.replace(/\s+/g,' ').trim()};});
  const focusLabel=()=>ev(()=>{const a=document.activeElement;return (a.getAttribute('aria-label')||a.labels?.[0]?.textContent||a.textContent||a.id).replace(/\s+/g,' ').trim().slice(0,80);});

  await size(1440,900);await open(boardURL('02-settings.html'));

  // About (S13)
  await go('about');
  const about=await ev(()=>{const s=document.getElementById('about');const a=[...s.querySelectorAll('a[href^="https://github.com"]')];return {n:a.length,href:a[0]?.href,target:a[0]?.target,rel:a[0]?.rel,copyBtn:!!document.getElementById('copy-repository-url'),text:s.textContent};});
  assert.equal(about.n,1);assert.equal(about.href,'https://github.com/Pablo-GNU/evolGit');assert.equal(about.target,'_blank');assert.match(about.rel,/noopener/);
  assert.equal(about.copyBtn,false);assert.doesNotMatch(about.text,/Copy repository URL|system browser|Theme references/i);
  assert.match(about.text,/MIT License/);
  assert.equal(await ev(()=>!!document.querySelector('#about img.evolgit-logo')),false);
  console.log('PASS About: plain external link, no copy button, no browser note, no theme references, MIT');

  // WSL inventory (S14)
  await go('ssh-environments');
  const initial=await text('ssh-environments');
  for(const d of ['Ubuntu','Debian','Alpine'])assert.match(initial,new RegExp(d),`${d} is listed`);
  assert.match(initial,/Running/);assert.match(initial,/Stopped/);assert.match(initial,/WSL 1/);assert.match(initial,/WSL 2/);assert.match(initial,/Default/);
  assert.equal(await visible(sw('docker-desktop')),false,'tool-owned distribution is hidden by default');
  for(const d of ['Ubuntu','Debian','Alpine'])assert.equal(await ev(`()=>(${sw(d)}).checked`),false,`${d} starts off (opt-in)`);
  const environmentNames=selector=>ev(selector=>[...document.querySelectorAll(selector)].map(row=>row.innerText.trim()),selector);
  const sshNames=await environmentNames('#ssh-statuses dt, #wsl-list [data-wsl-name]');
  assert.ok(sshNames.includes('Windows')&&sshNames.includes('Ubuntu'));
  assert.ok(!sshNames.includes('Linux'),'SSH & Environments has no stand-alone Linux row on a Windows host');
  console.log('PASS inventory: all user distributions listed with state, version and default; tool-owned hidden; all opt-in');

  // Agent repair (user decision 2026-12-08: keep the app's extra button and add it to the board)
  const repair=name=>`[...document.querySelectorAll('#wsl-list li')].find(li=>li.querySelector('[data-wsl-name]').textContent==='${name}')?.querySelector('[data-wsl-repair]')`;
  const repairInfo=name=>ev(`()=>{const b=${repair(name)};if(!b||!b.getClientRects().length)return null;const li=b.closest('li');return {text:b.textContent.trim(),name:b.getAttribute('aria-label'),disabled:b.disabled,tab:b.tabIndex,before:!!(b.compareDocumentPosition(li.querySelector('input'))&Node.DOCUMENT_POSITION_FOLLOWING),agent:li.querySelector('[data-wsl-agent]').textContent,state:li.querySelector('[data-wsl-state]').textContent,on:li.querySelector('input').checked};}`);
  const ubuntu=await repairInfo('Ubuntu'),debian=await repairInfo('Debian'),alpine=await repairInfo('Alpine');
  assert.ok(ubuntu&&debian&&alpine,'Install and Reinstall controls are rendered on the distribution rows');
  assert.equal(ubuntu.text,'Install agent');assert.match(ubuntu.agent,/Not installed/);
  assert.equal(debian.text,'Reinstall agent');assert.match(debian.agent,/Update available/);
  assert.equal(alpine.text,'Reinstall agent');assert.match(alpine.agent,/^Failed/);
  assert.equal(ubuntu.name,'Install agent (Ubuntu)','the control names its distribution');
  assert.equal(debian.name,'Reinstall agent (Debian)');
  for(const r of [ubuntu,debian,alpine]){assert.equal(r.disabled,false);assert.ok(r.tab>=0,'keyboard reachable');assert.ok(r.before,'reached before the switch in Tab order');}
  assert.equal(await repairInfo('docker-desktop'),null,'a tool-owned distribution has no repair control');
  // Escape leaves the row untouched and returns focus to the control
  await ev(`()=>(${repair('Ubuntu')}).click()`);await wait(ev,80);
  const rd=await dialog();console.log('repair dialog:',rd.text.slice(0,260));
  assert.ok(rd.open&&/Install agent in Ubuntu/.test(rd.text)&&/start Ubuntu if it is stopped/.test(rd.text)&&/version 0\.1\.0/.test(rd.text)&&/~\/\.local\/share\/evolgit\/agent\/0\.1\.0\/evolgit-agent/.test(rd.text),'confirmation says what will happen');
  await press(call,'Escape','Escape',27);await wait(ev,80);
  assert.equal((await dialog()).open,false);
  assert.match((await repairInfo('Ubuntu')).agent,/Not installed/,'Escape changes nothing');
  assert.equal(await ev(()=>document.activeElement.textContent.trim()),'Install agent','focus returns to the control');
  // Confirm installs without enabling; a stopped distribution is started
  await ev(`()=>(${repair('Debian')}).click()`);await wait(ev,80);
  assert.match((await dialog()).text,/Reinstall agent in Debian/);
  await ev(()=>[...document.querySelectorAll('#fixture-confirm button')].find(b=>/confirm/i.test(b.textContent)).click());await wait(ev,120);
  assert.equal(await repairInfo('Debian'),null,'the control disappears once the agent is current');
  const debianRow=await ev(()=>{const li=[...document.querySelectorAll('#wsl-list li')].find(li=>li.querySelector('[data-wsl-name]').textContent==='Debian');return {agent:li.querySelector('[data-wsl-agent]').textContent,state:li.querySelector('[data-wsl-state]').textContent,on:li.querySelector('input').checked,focus:document.activeElement===li.querySelector('input')};});
  assert.deepEqual(debianRow,{agent:'Installed · 0.1.0',state:'Running',on:false,focus:true},'agent installed, distribution started, not enabled, focus moved to the switch');
  assert.match(await ev(()=>document.getElementById('wsl-scan-status').textContent),/Debian/,'the result is announced politely');
  await ev(`()=>(${repair('Alpine')}).click()`);await wait(ev,80);
  await ev(()=>[...document.querySelectorAll('#fixture-confirm button')].find(b=>/confirm/i.test(b.textContent)).click());await wait(ev,120);
  assert.equal(await repairInfo('Alpine'),null);
  assert.match(await text('ssh-environments'),/Alpine[^]*Installed · 0\.1\.0/);
  console.log('PASS agent repair: Install/Reinstall on the right rows, labelled and keyboard reachable; Escape cancels; Confirm installs and starts without enabling');

  // Agent not checked (user decision 2026-12-08: «Comprobarlo si está en marcha»)
  const fedora=()=>ev(()=>{const li=[...document.querySelectorAll('#wsl-list li')].find(li=>li.querySelector('[data-wsl-name]').textContent==='Fedora');if(!li||!li.getClientRects().length)return null;const p=li.querySelector('[data-wsl-agent]').closest('p');const hint=p.querySelector('[data-wsl-agent-hint]');return {agent:li.querySelector('[data-wsl-agent]').textContent,line:p.textContent.replace(/\s+/g,' ').trim(),hint:!!hint&&hint.getClientRects().length>0,state:li.querySelector('[data-wsl-state]').textContent,on:li.querySelector('input').checked,repair:[...li.querySelectorAll('[data-wsl-repair]')].some(b=>b.getClientRects().length)};});
  const unchecked=await fedora();
  assert.ok(unchecked,'a stopped, not enabled distribution is listed');
  assert.equal(unchecked.state,'Stopped');assert.equal(unchecked.on,false);
  assert.equal(unchecked.agent,'Not checked');assert.match(unchecked.line,/^Agent: Not checked/);
  assert.equal(unchecked.hint,true,'a hint is visible');assert.match(unchecked.line,/^Agent: Not checked · Press Rescan while it is running to check it\.$/);
  assert.equal(unchecked.repair,false,'an unknown agent state offers no repair');
  for(const name of ['Debian','Alpine','Ubuntu'])assert.doesNotMatch(await ev(`()=>[...document.querySelectorAll('#wsl-list li')].find(li=>li.querySelector('[data-wsl-name]').textContent==='${name}').textContent`),/Not checked|checked when/,`${name} has a checked agent state`);
  // enabling starts the distribution and checks the agent
  await ev(`()=>(${sw('Fedora')}).click()`);await wait(ev,80);
  await ev(()=>[...document.querySelectorAll('#fixture-confirm button')].find(b=>/confirm/i.test(b.textContent)).click());await wait(ev,120);
  const checked=await fedora();
  assert.equal(checked.state,'Running');assert.doesNotMatch(checked.line,/Not checked|checked when/);assert.match(checked.agent,/^Installed/);
  await ev(`()=>(${sw('Fedora')}).click()`);await wait(ev,80);assert.equal(await ev(`()=>(${sw('Fedora')}).checked`),false,'restore: Fedora is off again');
  console.log('PASS agent not checked: a stopped, not enabled distribution shows "Agent: Not checked" with a hint, no repair; enabling checks it');

  // Git section is derived from the same model
  await go('git');
  const gitNames=await environmentNames('#git-executables [data-git-environment]');
  assert.ok(gitNames.includes('Windows'));
  assert.ok(!gitNames.includes('Linux'),'Git executable by environment has no stand-alone Linux row on a Windows host');
  assert.match(await text('git'),/No WSL distribution enabled/);
  assert.doesNotMatch(await text('git'),/\/usr\/bin\/git/);
  await ev(()=>[...document.querySelectorAll('#git button')].find(b=>/Manage WSL distributions/i.test(b.textContent)).click());await wait(ev,80);
  assert.equal(await ev(()=>document.querySelector('.category-rail [aria-current=true]').getAttribute('aria-controls')),'ssh-environments','the shortcut jumps to the WSL subsection');

  // Escape on the confirmation leaves the switch off and returns focus
  await ev(`()=>(${sw('Ubuntu')}).click()`);await wait(ev,80);
  const d=await dialog();console.log('enable dialog:',d.text.slice(0,200));
  assert.ok(d.open&&/agent/i.test(d.text)&&/start/i.test(d.text)&&/Ubuntu/.test(d.text),'confirm explains agent installation and that a stopped distribution is started');
  await press(call,'Escape','Escape',27);await wait(ev,80);
  assert.equal((await dialog()).open,false);
  assert.equal(await ev(`()=>(${sw('Ubuntu')}).checked`),false,'Escape leaves it off');
  assert.match(await focusLabel(),/Use with EvolGit for Ubuntu/,'focus returns to the switch');
  // Confirm enables and updates both sections
  await ev(`()=>(${sw('Ubuntu')}).click()`);await wait(ev,80);
  await ev(()=>[...document.querySelectorAll('#fixture-confirm button')].find(b=>/confirm|enable/i.test(b.textContent)).click());await wait(ev,120);
  assert.equal(await ev(`()=>(${sw('Ubuntu')}).checked`),true);
  const afterEnable=await text('ssh-environments');assert.match(afterEnable,/Installed/);assert.match(afterEnable,/\/usr\/bin\/git/);
  await go('git');
  const gitEnabled=await text('git');assert.match(gitEnabled,/Ubuntu/);assert.match(gitEnabled,/\/usr\/bin\/git/);assert.doesNotMatch(gitEnabled,/No WSL distribution enabled/);
  assert.equal(await ev(()=>!![...document.querySelectorAll('#git input[type=radio], #git select')].length),true,'executable choice exists per environment');
  console.log('PASS enable: Escape cancels with focus return; Confirm installs agent, Git section gains the Ubuntu row');

  // Disable: not destructive, removes the row, agent stays installed
  await go('ssh-environments');
  await ev(`()=>(${sw('Ubuntu')}).click()`);await wait(ev,80);
  assert.equal((await dialog()).open,false,'disabling needs no confirmation');
  assert.equal(await ev(`()=>(${sw('Ubuntu')}).checked`),false);
  assert.match(await text('ssh-environments'),/leaves its agent installed/i,'one line states the agent stays installed');
  await go('git');assert.match(await text('git'),/No WSL distribution enabled/);
  console.log('PASS disable: no dialog, row removed from Git, agent stays installed');

  // Tool-owned
  await go('ssh-environments');
  await ev(()=>document.getElementById('wsl-show-tool').click());await wait(ev,80);
  assert.equal(await visible(sw('docker-desktop')),true);
  assert.equal(await ev(`()=>(${sw('docker-desktop')}).disabled`),true,'tool-owned distribution cannot be enabled');
  assert.match(await text('ssh-environments'),/Managed by Docker Desktop/);
  await ev(()=>document.getElementById('wsl-show-tool').click());await wait(ev,80);
  assert.equal(await visible(sw('docker-desktop')),false);
  console.log('PASS tool-owned: hidden by default, labelled and not enableable when shown');

  // Rescan and empty states
  await ev(()=>document.getElementById('wsl-rescan').click());
  assert.match(await text('ssh-environments'),/scanning|reading|checking/i,'pending state first');
  await wait(ev,1500);
  assert.match(await text('ssh-environments'),/Found \d+ distributions?/i,'result line after rescan');
  assert.ok(await ev(()=>!!document.querySelector('#ssh-environments [aria-live]')),'rescan result is announced');
  await ev(()=>{const s=document.getElementById('wsl-scenario');s.selectedIndex=1;s.dispatchEvent(new Event('change',{bubbles:true}));});await wait(ev,80);
  let empty=await text('ssh-environments');assert.match(empty,/WSL isn.t installed on this PC/);
  assert.equal(await ev(()=>[...document.querySelectorAll('#ssh-environments button')].find(b=>/Install WSL/.test(b.textContent)).disabled),true);
  assert.equal(await visible(sw('Ubuntu')),false);
  await ev(()=>{const s=document.getElementById('wsl-scenario');s.selectedIndex=2;s.dispatchEvent(new Event('change',{bubbles:true}));});await wait(ev,80);
  empty=await text('ssh-environments');assert.match(empty,/No distributions installed/i);
  assert.equal(await ev(()=>[...document.querySelectorAll('#ssh-environments button')].find(b=>/Install a distribution/.test(b.textContent)).disabled),true);
  await ev(()=>{const s=document.getElementById('wsl-scenario');s.selectedIndex=0;s.dispatchEvent(new Event('change',{bubbles:true}));});await wait(ev,80);
  assert.equal(await visible(sw('Ubuntu')),true,'normal scenario restores the list');
  console.log('PASS rescan and empty states');

  // WSL present but listing failed (user decision 2026-12-08: «Distinguir los dos casos (recomendado)»)
  const scenario=value=>ev(value=>{const s=document.getElementById('wsl-scenario');s.value=value;s.dispatchEvent(new Event('change',{bubbles:true}));},value);
  const failedState=()=>ev(()=>{const f=document.getElementById('wsl-list-failed'),m=document.getElementById('wsl-missing');const vis=e=>!!e&&e.getClientRects().length>0;const r=document.getElementById('wsl-rescan');return {options:[...document.querySelectorAll('#wsl-scenario option')].map(o=>o.textContent),failed:vis(f),missing:vis(m),list:vis(document.getElementById('wsl-list')),text:f.innerText.replace(/\s+/g,' ').trim(),error:f.querySelector('[data-wsl-error]')?.textContent.replace(/\s+/g,' ').trim(),rescan:vis(r)&&!r.disabled&&!r.hasAttribute('aria-disabled'),install:[...f.querySelectorAll('button')].length,status:document.getElementById('wsl-scan-status').textContent};});
  await scenario('list-failed');await wait(ev,80);
  let failed=await failedState();
  assert.ok(failed.options.some(o=>/couldn.t be listed/i.test(o)),'the demo selector offers the list-failed scenario');
  assert.equal(failed.failed,true);assert.equal(failed.missing,false,'it is a different state from "WSL isn\'t installed"');assert.equal(failed.list,false);
  assert.match(failed.text,/WSL couldn.t be listed/);assert.doesNotMatch(failed.text,/isn.t installed/);
  assert.ok(failed.error&&failed.error.length>10&&failed.text.includes(failed.error),'the real error text is shown under the heading');
  assert.equal(failed.rescan,true,'Rescan stays available');assert.equal(failed.install,0,'no Install WSL action: WSL exists');
  assert.match(failed.status,/couldn.t list/i,'the status line says the listing failed');
  await ev(()=>document.getElementById('wsl-rescan').click());await wait(ev,100);
  assert.match((await failedState()).status,/Rescanning/);await wait(ev,1000);
  failed=await failedState();assert.equal(failed.failed,true,'Rescan on a persistent failure shows it again');assert.equal(failed.rescan,true);
  await scenario('missing-wsl');await wait(ev,80);
  failed=await failedState();assert.equal(failed.failed,false);assert.equal(failed.missing,true,'wsl.exe missing keeps the install state');
  await scenario('normal');await wait(ev,80);
  failed=await failedState();assert.equal(failed.failed,false);assert.equal(failed.missing,false);assert.equal(failed.list,true);
  console.log('PASS WSL list failed: separate from not installed, real error text, Rescan available, other scenarios unchanged');

  await go('git');
  assert.deepEqual(await ev(()=>[...document.querySelectorAll('#git > section > h3')]
    .filter(heading=>heading.getClientRects().length).map(heading=>heading.innerText.trim()).slice(-3)),['Commits','Stash','Pull requests']);
  const stashSwitches=()=>ev(()=>[...document.querySelectorAll('#stash-settings label')].map(row=>[
    row.querySelector('.group-title').innerText.trim(),row.querySelector('input').checked,
    [...row.querySelectorAll('.refresh-state')]
      .find(state=>state.getClientRects().length)?.innerText.trim(),
  ]));
  assert.deepEqual(await stashSwitches(),[
    ['Confirm before dropping a stash',true,'On'],
    ['Include untracked files by default',false,'Off'],
    ['Restore staged state when applying (--index)',false,'Off'],
  ]);
  assert.deepEqual(await ev(()=>[...document.querySelectorAll('#stash-settings .help')]
    .filter(note=>note.getClientRects().length).map(note=>note.innerText.trim())),[
    'Git keeps the stash when pop or apply stops on a conflict.',
    'Stashes belong to the repository and are shared by all its worktrees.',
  ]);
  await installLiveRegions(ev);
  await focus(ev,'#confirm-drop-stash');await settleScroll(ev,'#confirm-drop-stash');
  assert.equal(await ev(()=>document.activeElement.id),'confirm-drop-stash');
  await press(call,' ','Space',32);
  assert.deepEqual((await stashSwitches())[0],['Confirm before dropping a stash',false,'Off']);
  const publication=await readLiveRegions(ev);
  assertPoliteAnnouncements(publication,['Confirm before dropping a stash: Off.'],'stash confirmation switch');
  assert.equal(publication[0].id,'stash-settings-status');

  await go('keyboard');await focus(ev,'#shortcut-search');await settleScroll(ev,'#shortcut-search');
  assert.equal(await ev(()=>document.activeElement.id),'shortcut-search');
  const stashShortcuts=['Stash changes','Pop latest stash','Apply latest stash','Show stashes'];
  for(const [query,matches] of [['stash',stashShortcuts],['pop',[stashShortcuts[1]]],
    ['apply',[stashShortcuts[2]]],['Ctrl+Shift+S',[stashShortcuts[0]]]]){
    await press(call,'a','KeyA',65,2);await call('Input.insertText',{text:query});
    assert.deepEqual(await ev(()=>[...document.querySelectorAll('#shortcut-list dt')]
      .filter(action=>action.getClientRects().length).map(action=>action.innerText.trim())),matches,query);
  }
  assert.deepEqual(await ev(()=>[...document.querySelectorAll('#shortcut-list kbd')]
    .filter(key=>key.getClientRects().length).map(key=>key.innerText.trim())),['Ctrl+Shift+S']);
  console.log('PASS: Stash Settings defaults, keyboard switch announcement and shortcut search');

  const prShortcuts=[['Create pull request…','Ctrl+Alt+P',''],['Open pull request in browser','','Command palette']];
  const viewShortcuts=[['View: Workspace','Ctrl+1','Command palette'],['View: Pull requests','Ctrl+2','Command palette'],
    ['View: Issues','Ctrl+3','Command palette']];
  const shortcutRows=()=>ev(()=>[...document.querySelectorAll('#shortcut-list > div')]
    .filter(row=>row.getClientRects().length).map(row=>[
      row.querySelector('dt').innerText.trim(),row.querySelector('kbd:not(:has(samp))')?.innerText.trim()??'',
      row.querySelector('samp')?.innerText.trim()??'',
    ]));
  for(const [query,matches] of [
    ['pull',[viewShortcuts[1],...prShortcuts]],['request',[viewShortcuts[1],...prShortcuts]],['PR',prShortcuts],
    ['workspace',[viewShortcuts[0]]],['issues',[viewShortcuts[2]]],['view',viewShortcuts],['Ctrl+2',[viewShortcuts[1]]],
  ]){
    await press(call,'a','KeyA',65,2);await call('Input.insertText',{text:query});
    assert.deepEqual(await shortcutRows(),matches,query);
  }
  await press(call,'a','KeyA',65,2);await press(call,'Backspace','Backspace',8);
  const allKeys=(await shortcutRows()).map(([,key])=>key);
  for(const [,key] of viewShortcuts)assert.equal(allKeys.filter(candidate=>candidate===key).length,1,`${key} is unique`);
  await go('git');
  assert.deepEqual(await ev(()=>[...document.querySelectorAll('#pull-request-settings label')].map(row=>[
    row.querySelector('.group-title').innerText.trim(),row.querySelector('input').checked,
    [...row.querySelectorAll('.refresh-state')].find(state=>state.getClientRects().length)?.innerText.trim(),
  ])),[
    ['Create as draft by default',false,'Off'],
    ['Open the pull request in the browser after creating',false,'Off'],
  ]);
  assert.equal(await visibleText(ev,'#pull-request-template-help'),'Templates are read from the default branch of the remote, not from your working tree.');

  await go('accounts');
  const {nodes}=await call('Accessibility.getFullAXTree');
  assert.ok(!nodes.some(node=>!node.ignored&&node.role?.value==='switch'&&/create pull requests/i.test(node.name?.value??'')),
    'the server decides whether a connection can create pull requests; there is no account permission switch');
  assert.doesNotMatch(await visibleText(ev,'#accounts'),/Allow EvolGit to create pull requests|\bRead-only\b/i);
  assert.match(await visibleText(ev,'#accounts'),/If the server refuses an action, EvolGit says so and keeps your work\./);
  console.log('PASS: Pull request Settings defaults, shortcut search and no per-account creation switch');

  await go('keyboard');await focus(ev,'#shortcut-search');
  const repositoryShortcuts=[['Open repository','Ctrl+O'],['Clone repository','Ctrl+Shift+O'],
    ['Previous repository tab','Alt+PageUp'],['Next repository tab','Alt+PageDown'],['Close repository tab','Ctrl+W']];
  const shortcutDetails=()=>ev(()=>[...document.querySelectorAll('#shortcut-list > div')].filter(row=>row.getClientRects().length)
    .map(row=>[row.querySelector('dt').innerText.trim(),[...row.querySelectorAll('kbd')].map(key=>key.innerText.trim())]));
  for(const [action,key] of repositoryShortcuts){
    const row=(await shortcutDetails()).find(([label])=>label===action);
    assert.ok(row,`Keyboard lists ${action}: ${JSON.stringify(await shortcutDetails())}`);
    assert.equal(row[1][0],key,`${action} key`);
  }
  assert.deepEqual((await shortcutDetails()).find(([label])=>label==='Close repository tab')[1],['Ctrl+W','Delete'],
    'closing a tab lists both of its keys');
  for(const [action,key] of repositoryShortcuts)for(const term of [action,key]){
    await press(call,'a','KeyA',65,2);await call('Input.insertText',{text:term});
    assert.deepEqual((await shortcutDetails()).map(([label])=>label),[action],`search by ${term}`);
  }
  await press(call,'a','KeyA',65,2);await press(call,'Backspace','Backspace',8);
  console.log('PASS: Keyboard lists open, clone, previous/next tab and close tab with their keys and finds each by action and key');

  // Regression of the earlier sections
  for(const id of ['general','appearance','keyboard','diff-merge','accounts','notifications','about'])
    assert.ok(await ev(id=>{document.querySelector(`.category-rail [aria-controls=${id}]`).click();const s=document.getElementById(id);return !s.hidden&&s.getClientRects().length>0;},id),`section ${id}`);

  await size(740,680);await open(boardURL('02-settings.html'));await go('ssh-environments');
  assert.equal(await ev(()=>document.documentElement.scrollWidth<=innerWidth&&document.querySelector('#settings').getBoundingClientRect().right<=innerWidth),true,'no overflow at 740 px');
  assert.deepEqual(errors,[]);
  console.log('PASS: narrow layout and no runtime exceptions');
});
