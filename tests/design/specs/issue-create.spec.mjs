import assert from 'node:assert/strict';
import {atCooldownBoundary} from './activation-assertions.mjs';
import {inChrome} from '../lib/browser.mjs';
import {AXE,axeScan} from '../lib/axe.mjs';
import {checkAccountsOverlay,controlAX,focus,openServerView,press,revealAndClick,selectOption,typeText,wait,waitFor} from '../lib/helpers.mjs';
import {visible,visibleText} from '../lib/demo-events.mjs';
import {assertPoliteAnnouncements,clearLiveRegions,readLiveRegions} from '../lib/live-regions.mjs';
import {openRecentRepository,serverDemo,serverScenarios,uncheckedPermission} from '../lib/server-actions.mjs';

const opener='#issue-open', composer='#issue-compose', title='#issue-title', body='#issue-body', visual='#issue-preview';
const chooser='#issue-template', request='#issue-request', more='#issue-more > summary';
const count='#view-issues-count', submit='#issue-submit', retry='#issue-failure-retry', failure='#issue-failure';
const command='Git: New issue…';
const repoFixtures=[
  {provider:'GitHub',repo:'web',route:'/repos/evolcampus/evolcampus-web/issues',milestone:'v1.8',folder:'.github',labels:['bug','documentation'],
    templates:[['bug_report.md','## Describe the bug\n\n<!-- What happened? -->\n\n## Steps to reproduce\n\n1. \n2. \n\n## Expected behaviour\n\n## Screenshots\n\n- [ ] I checked for existing issues\n','bug'],
      ['feature_request.md','## Problem\n\n## Proposal\n\n## Alternatives\n','enhancement']],webForm:'accessibility.yml'},
  {provider:'Gitea',repo:'api',route:'/api/v1/repos/evolcampus/evolcampus-api/issues',milestone:'v2.5',folder:'.gitea',labels:[2,3],
    templates:[['bug.md','## Bug\n\n<!-- Describe the unexpected behaviour -->\n\n## Steps to reproduce\n\n1. \n2. \n','bug'],
      ['task.md','## Task\n\n## Acceptance criteria\n\n- [ ] \n',null]]},
];

await inChrome(async chrome=>{
  const {ev,call}=chrome, {run,finish}=serverScenarios(chrome);
  const click=selector=>revealAndClick(ev,call,selector);
  const shown=selector=>visible(ev,selector);
  const text=selector=>visibleText(ev,selector);
  const key=(key,code,id,mods)=>press(call,key,code,id,mods);
  const enterEvent=(type,autoRepeat=false)=>call('Input.dispatchKeyEvent',{
    type,key:'Enter',code:'Enter',windowsVirtualKeyCode:13,...(type==='keyDown'?{text:'\r',autoRepeat}:{}),
  });
  const typed=(selector,value)=>typeText(ev,call,selector,value);
  const pick=(selector,value)=>selectOption(ev,call,selector,value);
  const value=selector=>ev(s=>document.querySelector(s).value,selector);
  const focusIs=selector=>waitFor(ev,s=>document.activeElement.matches(s),`focus on ${selector}`,selector);
  const issues=()=>openServerView(ev,call,'issues');
  const started=async()=>{assert.equal(await shown(composer),true);await focusIs(title);};
  const load=()=>waitFor(ev,()=>!document.querySelector('#issue-template-source').innerText.startsWith('Reading template'),'initial issue template finishes loading');
  const read=()=>ev(s=>document.querySelector(s).innerText,request);
  const payload=async()=>JSON.parse((await read()).split('\n')[1]);
  const options=()=>ev(s=>[...document.querySelector(s).options].map(({value,text,disabled})=>[value,text,disabled]),chooser);
  const setOptions=async()=>{await click('#issue-labels [value=documentation]');await click('#issue-assignees [value=example-maintainer]');await pick('#issue-milestone','1');};
  const palette=async()=>{
    await click('#open-palette');await typed('#command-query',command);
    assert.equal(await text('#command-0 strong'),command);await key('ArrowDown','ArrowDown',40);
  };
  const success=async(before,draftTitle)=>{
    assert.equal(await shown(composer),false,'successful creation returns to Issues list and detail');
    const selection=await ev(()=>[...document.querySelectorAll('#server-list [aria-current=true]')].map(e=>[Number(e.dataset.number),e.querySelector('.server-row-title strong').innerText]));
    assert.equal(selection.length,1);const [[number,selected]]=selection;assert.ok(number>0);assert.equal(selected,draftTitle);
    assert.equal(await text('#server-item-title'),draftTitle);await focusIs('#server-item-title');
    assert.match(await text('#server-detail header'),new RegExp(`Created #${number}\\b`));
    assert.equal(await text(`#server-item-${number} .server-mark`),'Open');
    assert.equal(Number(await text(count)),before+1);
    assert.equal(await ev(t=>[...document.querySelectorAll('#server-list .server-row-title strong')].filter(e=>e.innerText===t).length,draftTitle),1);
    assertPoliteAnnouncements(await readLiveRegions(ev),[`Created issue #${number}`],'creation');
  };

  await run('header, palette and Ctrl+Alt+I open the same draft; title is required and Escape returns focus',async()=>{
    assert.equal(await shown(opener),false);await issues();
    assert.deepEqual(await controlAX(call,opener),{role:'button',name:'New issue…',description:uncheckedPermission,disabled:false});
    assert.equal(await ev(s=>document.querySelector(s).getAttribute('aria-keyshortcuts'),opener),'Control+Alt+I');
    const before=await text(count);await click(opener);await started();await load();
    for(const invalid of ['', '   ']){
      await typed(title,invalid);assert.equal(await text('#issue-blocked'),'Enter a title');
      assert.deepEqual(await controlAX(call,submit),{role:'button',name:'Create issue',description:'Enter a title',disabled:true});
      await clearLiveRegions(ev);await click(submit);await key('Enter','Enter',13);await key('Enter','Enter',13,2);
      assert.equal(await shown(composer),true);assert.equal(await text(count),before);
      assert.deepEqual(await readLiveRegions(ev),[]);
    }
    await typed(title,'Draft shared by entry points');await key('Escape','Escape',27);
    assert.equal(await shown(composer),false);await focusIs(opener);
    await click('#view-workspace');await palette();assert.equal((await controlAX(call,'#command-0')).disabled,false);
    await key('Enter','Enter',13);await started();assert.equal(await value(title),'Draft shared by entry points');
    await click('#issue-back');await focusIs(opener);await click('#view-workspace');await key('i','KeyI',73,3);
    await started();assert.equal(await value(title),'Draft shared by entry points');
  });

  for(const f of repoFixtures)await run(`${f.provider}: chooser, exact template round trips, defaults, Replace/Keep and Blank issue`,async()=>{
    if(f.repo==='api')await click('#repo-tab-1');await issues();await click(opener);await started();await load();
    assert.match(await text('#issue-context'),new RegExp(`evolcampus-${f.repo} · ${f.provider}`));
    assert.deepEqual(await options(),[...f.templates.map(([name])=>[name,name,false]),...(f.webForm?[[f.webForm,f.webForm,true]]:[]),['','Blank issue',false]]);
    assert.equal(await shown('#issue-template-web'),Boolean(f.webForm));
    if(f.webForm){
      assert.equal(await text('#issue-template-web-reason'),'This issue form is edited on the web');
      assert.match((await controlAX(call,chooser)).description,/This issue form is edited on the web/);
      assert.deepEqual(await ev(()=>{
        const a=document.querySelector('#issue-template-web');return [a.innerText,a.getAttribute('href'),a.target,a.rel];
      }),['Open on GitHub','https://github.com/evolcampus/evolcampus-web/issues/new?template=accessibility.yml','_blank','noopener noreferrer']);
    }
    await click('#issue-request-label');
    for(const [name,source,label] of f.templates){
      await pick(chooser,name);assert.match(await text('#issue-template-source'),new RegExp(`${f.folder}/ISSUE_TEMPLATE/${name} · from main`));
      assert.equal(await shown(visual),true);assert.match(await text(visual),new RegExp(source.match(/^## (.+)$/m)[1]));
      assert.equal((await payload()).body,source);
      for(let i=0;i<3;i++){
        await click('#issue-write');assert.equal(await shown(visual),false);assert.equal(await value(body),source);
        assert.equal(await ev(()=>document.querySelector('#issue-write').getAttribute('aria-pressed')),'true');
        await click('#issue-preview-mode');assert.equal(await shown(body),false);assert.equal((await payload()).body,source);
      }
      await click(more);
      assert.deepEqual(await ev(()=>[...document.querySelectorAll('#issue-labels [aria-pressed=true]')].map(e=>e.value)),label?[label]:[]);
      assert.equal(await ev(()=>document.querySelectorAll('#issue-assignees [aria-pressed=true]').length),0);
      assert.equal(await value('#issue-milestone'),'');await click(more);
    }
    await typed(title,'Template guard');await click('#issue-write');const local='## Keep this\n\nHand-edited  \n';await typed(body,local);
    await pick(chooser,f.templates[0][0]);
    assert.match(await text('#issue-template-replace'),/Replace the description with the template\?/);
    await focusIs('#issue-keep');
    assert.equal(await text('#issue-blocked'),'Template replacement pending');assert.equal((await controlAX(call,submit)).disabled,true);
    assert.equal(await value(body),local);await click('#issue-keep');await focusIs(chooser);
    assert.equal(await value(chooser),f.templates[1][0]);assert.equal(await value(body),local);
    await pick(chooser,f.templates[0][0]);await click('#issue-replace');
    assert.equal(await value(body),local,'immediate pointer click must not overwrite the draft');
    await focusIs('#issue-replace');
    await enterEvent('keyDown',true);await enterEvent('keyUp');
    assert.equal(await value(body),local,'auto-repeated Enter must not replace the draft');
    await focus(ev,title);await focusIs(title);await enterEvent('keyDown');
    await focus(ev,'#issue-replace');await focusIs('#issue-replace');
    await enterEvent('keyDown',true);await enterEvent('keyUp');
    assert.equal(await value(body),local,'Enter repeated on Replace must not replace the draft');
    assert.equal(await shown('#issue-template-replace'),true);
    // The 600 ms guard is pointer-only: a fresh Enter on Replace works now.
    await key('Enter','Enter',13);await focusIs(chooser);
    assert.equal(await value(body),f.templates[0][1]);assert.equal(await shown('#issue-template-replace'),false);
    await pick(chooser,'');assert.equal(await value(body),'');assert.equal((await payload()).body,'');
    await click(more);assert.equal(await ev(()=>document.querySelectorAll('#issue-labels [aria-pressed=true]').length),0);
  });

  for(const f of repoFixtures)await run(`${f.provider}: metadata, exact request, newly selected issue and single announcement`,async()=>{
    if(f.repo==='api')await click('#repo-tab-1');await issues();const before=Number(await text(count));
    await click('#server-states [data-filter=Closed]');await click(opener);await load();
    const heading=`New ${f.provider} issue`;await typed(title,`  ${heading}  `);await click(more);
    for(const s of ['#issue-labels [value=bug]','#issue-labels [value=documentation]','#issue-assignees [value=example-maintainer]'])
      assert.equal((await controlAX(call,s)).disabled,false,s);
    assert.deepEqual(await ev(()=>[...document.querySelector('#issue-milestone').options].map(e=>e.innerText)),['None',f.milestone]);
    await setOptions();await click('#issue-request-label');
    const expected={title:heading,body:f.templates[0][1],labels:f.labels,assignees:['example-maintainer'],milestone:1};
    assert.equal(await read(),`POST ${f.route}\n${JSON.stringify(expected)}`);
    await clearLiveRegions(ev);
    if(f.repo==='api')await click(submit);else{await click(title);await key('Enter','Enter',13,2);}
    await success(before,heading);
    const detail=await text('#server-detail');
    for(const field of ['bug','documentation','Example Maintainer',f.milestone])assert.ok(detail.includes(field),field);
    assert.notEqual(await text('#server-states [aria-pressed=true]'),'Closed');
    await click(opener);await started();assert.equal(await value(title),'');
  });

  await run('Read access can submit a Blank issue but metadata is disabled and omitted',async()=>{
    await openRecentRepository(ev,call,'evolcampus-infra');await issues();const before=Number(await text(count));
    await click(opener);await started();assert.deepEqual(await options(),[['','Blank issue',false]]);
    assert.equal(await text('#issue-template-source'),'No issue template in main');
    await typed(title,'Read issue');await click(more);
    const why=await text('#issue-options-reason');assert.match(why,/^Setting labels, assignees and milestones needs triage or write access\./);
    for(const s of ['#issue-labels','#issue-assignees']){
      const n=await ev(s=>document.querySelectorAll(`${s} [data-issue-pick]`).length,s);assert.ok(n>0);
      for(let i=2;i<=n+1;i++){
        const choice=`${s} button:nth-child(${i})`;const ax=await controlAX(call,choice);
        assert.equal(ax.disabled,true);assert.equal(ax.description,why);await click(choice);await key('Enter','Enter',13);
        assert.equal(await ev(s=>document.querySelector(s).getAttribute('aria-pressed'),choice),'false');
      }
    }
    assert.equal((await controlAX(call,'#issue-milestone')).disabled,true);assert.equal((await controlAX(call,'#issue-milestone')).description,why);
    await click('#issue-request-label');assert.deepEqual(await payload(),{title:'Read issue',body:''});
    await clearLiveRegions(ev);await click(submit);await success(before,'Read issue');
  });

  await run('no provider gates header, palette and shortcut without opening a draft',async()=>{
    await openRecentRepository(ev,call,'evolcampus-docs');await click('#view-issues');
    const reason='No provider for origin';
    assert.deepEqual(await controlAX(call,opener),{role:'button',name:'New issue…',description:reason,disabled:true});
    assert.equal(await text('#issue-open-reason'),reason);
    for(const activate of [()=>click(opener),()=>key('i','KeyI',73,3),async()=>{
      await palette();const ax=await controlAX(call,'#command-0');assert.equal(ax.disabled,true);assert.match(ax.description,/No provider for origin/);
      await key('Enter','Enter',13);
    }]){
      await activate();assert.equal(await shown(composer),false);assert.equal(await text('#feedback'),reason);
    }
  });

  await run('Gitea Read again keeps a user-selected label instead of resetting template defaults',async()=>{
    await click('#repo-tab-1');await issues();await click(opener);await load();
    await click(more);await click('#issue-labels [value=documentation]');await click('#issue-request-label');
    const labels=()=>ev(()=>[...document.querySelectorAll('#issue-labels [aria-pressed=true]')].map(e=>e.value));
    assert.deepEqual(await labels(),['bug','documentation']);
    await click('#issue-read-template');
    assert.equal(await text('#issue-template-source'),'Reading template…');await load();
    assert.deepEqual(await labels(),['bug','documentation']);
    assert.deepEqual((await payload()).labels,[2,3]);
  });

  await run('Read template cannot carry Enter over to Replace; Markdown Enter inserts newlines',async()=>{
    await issues();await click(opener);await load();await click('#issue-write');
    const template=await value(body), read='#issue-read-template', replace='#issue-replace';
    const local='First line\n\nLast line';
    await typed(body,'First line');await key('Enter','Enter',13);await key('Enter','Enter',13);
    await call('Input.insertText',{text:'Last line'});
    assert.equal(await value(body),local,'Enter inserts real newlines in the textarea');
    await focus(ev,read);await focusIs(read);await enterEvent('keyDown');
    await focusIs('#issue-keep');await focus(ev,replace);await focusIs(replace);
    await enterEvent('keyDown',true);
    assert.equal(await shown('#issue-template-replace'),true,'Enter repeated on Replace cannot confirm it');
    assert.equal(await value(body),local,'held Enter leaves the edited description alone');
    await enterEvent('keyUp');
    await key('Enter','Enter',13);await load();
    assert.equal(await shown('#issue-template-replace'),false);
    assert.equal(await value(body),template,'fresh Enter reads and replaces with the selected template');
  });

  for(const [event,message] of [
    ['unreachable','The server could not be reached.'],['rate limited','The server rate limit was reached.'],
  ])await run(`Server: ${event} refuses Create without losing the open draft`,async()=>{
    await issues();const before=await text(count);await click(opener);await load();
    const draftTitle=`Draft while ${event}`,draftBody='Pending description\n';
    await typed(title,draftTitle);await click('#issue-write');await typed(body,draftBody);
    await serverDemo(ev,call,event);await clearLiveRegions(ev);await click(submit);
    assert.equal(await shown(composer),true);assert.equal(await value(title),draftTitle);assert.equal(await value(body),draftBody);
    assert.equal(await text(count),before);
    assert.equal(await text('#issue-failure-message'),message);assert.equal(await text('#issue-failure-consequence'),'Nothing was created.');
    assertPoliteAnnouncements(await readLiveRegions(ev),[`${message} Nothing was created.`],event);
    await click('#issue-back');
    assert.equal(await ev(t=>[...document.querySelectorAll('#server-list .server-row-title strong')].some(e=>e.innerText===t),draftTitle),false);
  });

  for(const [status,event,message,blocked,canRetry,titleHint] of [
    [403,'token cannot create issues','The token cannot create issues (403).',true,false],
    [404,'no permission','The repository was not found or is no longer visible (404).',false,true],
    [410,'issues disabled','Issues are disabled in this repository',true,false],
    [422,'issue title rejected','The server rejected the issue title (422). Edit the title and try again.',false,false,'Edit the title to try again'],
  ])await run(`${status} preserves title, description, mode, template and metadata without creating an issue`,async()=>{
    await issues();const before=Number(await text(count));await click(opener);await load();
    const draftTitle=`Kept ${status}`,draftBody='## Draft\n\nUnsaved details  \n';
    await typed(title,draftTitle);await click('#issue-write');await typed(body,draftBody);
    await click(more);await setOptions();await click('#issue-request-label');const snapshot=await read();
    await serverDemo(ev,call,event);await clearLiveRegions(ev);
    if(blocked)await click(submit);
    else{await focus(ev,title);await focusIs(title);await enterEvent('keyDown');}
    assert.equal(await text('#issue-failure-message'),message);assert.equal(await text('#issue-failure-consequence'),'Nothing was created.');
    assert.equal(await shown(retry),canRetry);assert.equal((await controlAX(call,submit)).disabled,blocked||Boolean(titleHint));
    if(titleHint)assert.equal(await text('#issue-blocked'),titleHint);
    assert.equal(Number(await text(count)),before);
    assert.deepEqual((await readLiveRegions(ev)).map(x=>x.text),[`${message} Nothing was created.`]);
    const intact=async()=>{
      assert.equal(await shown(composer),true);assert.equal(await value(title),draftTitle);assert.equal(await shown(body),true);
      assert.equal(await value(body),draftBody);assert.equal(await value(chooser),'bug_report.md');
      // When Issues are disabled, the capability gate hides the stored metadata and omits it from the preview.
      if(status===410){
        assert.deepEqual(await payload(),{title:draftTitle,body:draftBody});
        assert.equal(await text('#issue-options-reason'),message);
        assert.equal((await controlAX(call,'#issue-milestone')).disabled,true);
      }else assert.equal(await read(),snapshot);
      assert.equal(await value('#issue-milestone'),status===410?'':'1');
      for(const s of ['#issue-labels [value=bug]','#issue-labels [value=documentation]','#issue-assignees [value=example-maintainer]']){
        assert.equal(await ev(s=>document.querySelector(s).getAttribute('aria-pressed'),s),String(status!==410));
        assert.equal((await controlAX(call,s)).disabled,status===410);
      }
    };
    await intact();
    if(status===403){await checkAccountsOverlay(ev,call,'#issue-failure-settings a','Enter');await intact();}
    else assert.equal(await shown('#issue-failure-settings a'),false);
    if(blocked){
      await clearLiveRegions(ev);await click(submit);await key('Enter','Enter',13);await intact();assert.equal(Number(await text(count)),before);
      assert.deepEqual(await readLiveRegions(ev),[]);
    } else {
      // A repeated physical activation must not automatically retry the failed write.
      await clearLiveRegions(ev);await click(canRetry?retry:submit);
      assert.equal(Number(await text(count)),before);assert.equal(await shown(composer),true);
      assert.deepEqual(await readLiveRegions(ev),[]);
      await wait(ev,750); // Held Enter must stay inert even after the 600 ms failure guard expires.
      if(titleHint){
        assert.equal((await controlAX(call,submit)).disabled,true,'waiting alone does not unlock the rejected title');
        assert.equal(await text('#issue-blocked'),titleHint);
        await click(submit);await intact();assert.equal(Number(await text(count)),before);
        await typed(title,'Corrected title');assert.equal(await shown(failure),false);
        assert.equal((await controlAX(call,submit)).disabled,false);
      }
      await focus(ev,submit);await focusIs(submit);
      await enterEvent('keyDown',true);
      assert.equal(Number(await text(count)),before,'Enter repeated on Submit must not create after failure');
      assert.equal(await shown(composer),true);assert.deepEqual(await readLiveRegions(ev),[]);
      if(canRetry){
        await enterEvent('keyUp');
        await focus(ev,retry);await focusIs(retry);
        await key('Enter','Enter',13);
      } else {
        // No keyup from the failed attempt: the first fresh Ctrl+Enter must submit.
        await key('Enter','Enter',13,2);
      }
      await success(before,canRetry?draftTitle:'Corrected title');
    }
  });

  await run('Create issue cooldown spans 599/601 ms and remembers both rejected titles',async()=>{
    await issues();const before=Number(await text(count));await click(opener);await load();
    const event='issue title rejected', rejected='The server rejected the issue title (422). Edit the title and try again.';
    const enterSubmit=async()=>{await focus(ev,submit);await focusIs(submit);await key('Enter','Enter',13);};
    await typed(title,'Issue title A');await serverDemo(ev,call,event);
    await atCooldownBoundary(ev,async advance=>{
      await enterSubmit();assert.equal(await text('#issue-failure-message'),rejected);
      await typed(title,'Issue title B');assert.equal((await controlAX(call,submit)).disabled,false);
      await advance(599);await clearLiveRegions(ev);await click(submit);await enterSubmit();
      assert.equal(Number(await text(count)),before);assert.equal(await shown(composer),true);
      assertPoliteAnnouncements(await readLiveRegions(ev),[],'issue Create at 599 ms');
      await serverDemo(ev,call,event);
      await advance(601);await enterSubmit();
      assert.equal(await text('#issue-failure-message'),rejected,'B reaches the provider at 601 ms');
      assert.equal((await controlAX(call,submit)).disabled,true);
      await advance(1202);
      await typed(title,'Issue title A');await clearLiveRegions(ev);await enterSubmit();
      assert.equal((await controlAX(call,submit)).disabled,true,'returning to A is still blocked');
      assert.equal(await text('#issue-blocked'),'Edit the title to try again');
      assert.equal(Number(await text(count)),before);
      assertPoliteAnnouncements(await readLiveRegions(ev),[],'previously rejected issue title');
      await typed(title,'Issue title C');await enterSubmit();await success(before,'Issue title C');
    });
  });

  await run('repository tabs retain their own draft, mode, template and issue count',async()=>{
    await issues();const webCount=await text(count);await click(opener);await load();await typed(title,'Web draft');
    await click('#issue-write');await typed(body,'Web only\n');
    await click('#repo-tab-1');await issues();const apiCount=Number(await text(count));await click(opener);await load();await typed(title,'API draft');
    await pick(chooser,'task.md');assert.equal(await shown(visual),true);
    await click('#repo-tab-0');assert.equal(await value(title),'Web draft');assert.equal(await value(body),'Web only\n');
    assert.equal(await value(chooser),'bug_report.md');assert.equal(await text(count),webCount);
    await click('#repo-tab-1');assert.equal(await value(title),'API draft');assert.equal(await value(chooser),'task.md');assert.equal(await shown(visual),true);
    await clearLiveRegions(ev);await click(submit);await success(apiCount,'API draft');
    await click('#repo-tab-0');assert.equal(await value(title),'Web draft');assert.equal(await value(body),'Web only\n');assert.equal(await text(count),webCount);
  });

  for(const mode of ['Visual','Markdown'])await run(`axe: issue creation with a template in ${mode}`,async()=>{
    await issues();await click(opener);await load();await typed(title,'Audit issue');
    if(mode==='Markdown')await click('#issue-write');
    await click(more);await click('#issue-request-label');assert.equal(await shown(mode==='Visual'?visual:body),true);
    await ev(`()=>{${AXE}\n}`);assert.deepEqual((await ev(axeScan,false,true,true)).violations,[],mode);
  });
  finish();
});
