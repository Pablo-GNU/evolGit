import assert from 'node:assert/strict';
import {inChrome} from '../lib/browser.mjs';
import {boardURL,mouseClick,mouseDemoEvent,press,renderedControlIssues,revealAndClick,typeText,
  stashRows,waitForPRTemplate,waitForServerLoad} from '../lib/helpers.mjs';

const workbench='01-workbench.html', settings='02-settings.html', conflicts='03-conflicts.html', inbox='04-notifications.html';
const themes=['evolgit','latte','frappe','macchiato','mocha'];
const photos=new Set(['Example Author','Example Reviewer','Example User','project-user']);
const initials=new Map([['Example Author','EA'],['Example Reviewer','ER'],['Example User','EU'],['project-user','PU'],
  ['Example Contributor','EC'],['Example Builder','EB'],['Example Maintainer','EM'],['EvolGit Demo','ED']]);
const aliases={'example-author':'Example Author','example-reviewer':'Example Reviewer','example-contributor':'Example Contributor','example-maintainer':'Example Maintainer','example-builder':'Example Builder','example-user':'Example User'};
const identity=label=>aliases[label]??label.split(' <')[0];

await inChrome(async ({open,size,ev,call,events,errors})=>{
  const failures=[], network=[], identities=new Map();
  events.on('Network.requestWillBeSent',({request:{url}})=>{if(/^https?:\/\//i.test(url))network.push(url);});
  events.on('Network.webSocketCreated',({url})=>network.push(url));
  await call('Network.enable');await call('Accessibility.enable');
  const visit=(file,theme='evolgit')=>open(boardURL(file),`?theme=${theme}`);
  const click=selector=>mouseClick(ev,call,selector);
  const reveal=selector=>revealAndClick(ev,call,selector);
  const demo=label=>mouseDemoEvent(ev,call,`Pictures: ${label}`);
  const area=(section)=>reveal(`.category-rail [aria-controls=${section}]`);
  const escapeKey=()=>press(call,'Escape','Escape',27);
  const tab=()=>press(call,'Tab','Tab',9);
  const scenario=async(label,check)=>{
    try{await check();console.log(`PASS: ${label}`);}
    catch(error){failures.push(label);console.error(`FAIL: ${label}\n${error.stack}`);}
  };
  const offline=async file=>{
    assert.deepEqual(network,[],`${file}: no network requests observed by Chrome`);
    const records=await ev(()=>({images:[...document.images].map(img=>img.getAttribute('src')).filter(src=>/^https?:/i.test(src)),
      resources:performance.getEntriesByType('resource').filter(entry=>entry.initiatorType==='img'||/^https?:/i.test(entry.name))
        .map(entry=>[entry.initiatorType,entry.name])}));
    assert.deepEqual(records,{images:[],resources:[]},`${file}: no remote <img> or image performance entries`);
  };
  const noNamedImages=async label=>{
    const {nodes}=await call('Accessibility.getFullAXTree');
    assert.deepEqual(nodes.filter(node=>!node.ignored&&node.role?.value==='image'&&node.name?.value)
      .map(node=>node.name.value),[],`${label}: portraits and initials have no image name`);
  };
  const badges=selector=>ev(selector=>{
    const root=document.querySelector(selector);
    if(!root?.checkVisibility())throw Error(`Avatar surface is not rendered: ${selector}`);
    const count=el=>[...el.querySelectorAll('.profile-person')].filter(person=>person.checkVisibility()).length;
    if(!count(root))return [];
    const luminance=rgb=>{
      const [r,g,b]=rgb.match(/[\d.]+/g).slice(0,3).map(Number).map(c=>c/255)
        .map(c=>c<=.04045?c/12.92:((c+.055)/1.055)**2.4);
      return .2126*r+.7152*g+.0722*b;
    };
    return [...root.querySelectorAll('.profile-person')].filter(person=>person.checkVisibility()).map(person=>{
      const badge=person.querySelector('.profile-avatar'), name=person.querySelector('.profile-name');
      const img=badge?.querySelector('img');
      const rect=el=>{const {x,y,width,height}=el.getBoundingClientRect();return [x,y,width,height];};
      if(!badge||!name?.checkVisibility())throw Error(`Missing visible name or avatar for ${person.innerText}`);
      const pseudo=getComputedStyle(badge,'::before');
      const [lo,hi]=[luminance(pseudo.color),luminance(pseudo.backgroundColor)].sort((a,b)=>a-b);
      return {label:name.innerText.trim(),portrait:img?.getAttribute('src')??null,alt:img?.getAttribute('alt')??null,
        photoVisible:!!img?.checkVisibility(),naturalWidth:img?.naturalWidth??0,shown:badge.checkVisibility(),
        hiddenFromAX:badge.getAttribute('aria-hidden')==='true',focusable:badge.tabIndex>=0||!!img&&img.tabIndex>=0,
        initials:pseudo.content.replace(/^['"]|['"]$/g,''),color:[pseudo.color,pseudo.backgroundColor],
        contrast:(hi+.05)/(lo+.05),position:[rect(badge),rect(name)],nameOffset:rect(name)[0]-rect(person)[0]};
    });
  },selector);
  const inspect=async(selector,names,{fallback=false,theme='evolgit',unresolved=[]}={})=>{
    const actual=await badges(selector);
    for(const name of names)assert.ok(actual.some(person=>identity(person.label)===name),`${selector}: ${name} is visible next to a badge`);
    for(const badge of actual){
      const name=identity(badge.label), label=`${selector}: ${name} (${theme})`;
      assert.ok(initials.has(name),`${label}: unrecognized fixture author`);
      assert.equal(badge.shown,true,label);assert.equal(badge.hiddenFromAX,true,label);assert.equal(badge.focusable,false,label);
      assert.equal(badge.initials,initials.get(name),label);
      assert.ok(badge.nameOffset>0&&badge.position[1][2]>0,`${label}: text next to the badge`);
      assert.ok(badge.contrast>=4.5,`${label}: initials contrast ${badge.contrast.toFixed(2)}:1`);
      const hasPhoto=photos.has(name)&&!unresolved.includes(name);
      if(hasPhoto){
        assert.match(badge.portrait,/^data:image\/svg\+xml[;,]/,label);
        assert.equal(badge.alt,'',`${label}: decorative image`);
        assert.equal(badge.photoVisible,!fallback,label);
        if(!fallback)assert.ok(badge.naturalWidth>0,`${label}: image actually loaded`);
      } else {
        assert.equal(badge.portrait,null,`${label}: monogram, not an image`);
        assert.equal(badge.photoVisible,false,label);
      }
      const prior=identities.get(name)??{color:badge.color,portrait:badge.portrait};
      assert.deepEqual(badge.color,prior.color,`${label}: stable monogram colors`);
      if(hasPhoto&&prior.portrait)assert.equal(badge.portrait,prior.portrait,`${label}: identical portrait across surfaces`);
      identities.set(name,{color:prior.color,portrait:prior.portrait??badge.portrait});
    }
    await noNamedImages(selector);
    return actual;
  };
  const credits=async(selector)=>{
    const {root}=await call('DOM.getDocument',{depth:0});
    const {nodeIds}=await call('DOM.querySelectorAll',{nodeId:root.nodeId,selector});
    const {nodes}=await call('Accessibility.getFullAXTree');
    const controls=[];
    for(const nodeId of nodeIds){
      const {node}=await call('DOM.describeNode',{nodeId});
      const value=nodes.find(entry=>entry.backendDOMNodeId===node.backendNodeId&&!entry.ignored);
      if(value&&['link','button'].includes(value.role?.value))controls.push([value.role.value,value.name?.value]);
    }
    return controls;
  };
  const rowRects=selector=>ev(selector=>[...document.querySelectorAll(selector)].filter(el=>el.checkVisibility()).map(row=>{
    const {x,y,width,height}=row.getBoundingClientRect();return [x,y,width,height];
  }),selector);
  const near=(off,on,label)=>{
    assert.equal(on.length,off.length,label);
    for(let i=0;i<off.length;i++)for(let j=0;j<off[i].length;j++){
      assert.ok(Math.abs(off[i][j]-on[i][j])<=1,`${label} row ${i}: ${off[i]} → ${on[i]}`);
    }
  };
  const hidden=async selector=>{
    const actual=await badges(selector);
    assert.ok(actual.length>0,`${selector}: names remain on screen`);
    assert.ok(actual.every(person=>!person.shown&&!person.photoVisible&&Math.abs(person.nameOffset)<.5),
      `${selector}: off leaves no visible badge or reserved gap`);
  };
  const layout=async selector=>assert.deepEqual(await renderedControlIssues(ev,selector),[],`${selector}: no overlaps or horizontal overflow`);

  await scenario('the same portraits and monograms appear in history, commit and ref inspectors, and stashes',async()=>{
    await size(1440,900);await visit(workbench);
    await inspect('#revisions',['Example Author','Example Reviewer','Example Contributor']);
    const commit=await ev(()=>`#${[...document.querySelectorAll('#revisions button')].find(row=>row.innerText.includes('Example Author')).id}`);
    await reveal(commit);await inspect('#repository-inspector',['Example Author']);
    await reveal('#worktrees .location[data-branch="hotfix/session-timeout"]');await inspect('#repository-inspector',['Example Reviewer']);
    await inspect('#stashes-list',['Example User','Example Author','Example Reviewer']);
    for(const [index,name] of [[1,'Example User'],[2,'Example Author'],[3,'Example Reviewer']]){
      await reveal(`${stashRows}:nth-child(${index}) button.location`);await inspect('#repository-inspector',[name]);
    }
    await offline(workbench);
  });

  await scenario('server PR and issue authors, reviewers, assignees and commenters reuse the same credits',async()=>{
    await visit(workbench);await click('#view-pulls');await waitForServerLoad(ev);
    await inspect('#server-list',['Example Author','Example Reviewer','Example Contributor']);
    await reveal('#server-item-38');await inspect('#server-detail',['Example Author','Example Reviewer','Example Contributor','Example User']);
    const groups=await ev(()=>[...document.querySelectorAll('#server-detail section')].map(section=>[section.firstElementChild.innerText,
      [...section.querySelectorAll('.profile-name')].map(name=>name.innerText.trim())]));
    assert.deepEqual(groups.filter(([,names])=>names.length),[
      ['Reviewers',['Example User','Example Reviewer']],['Assignees',['Example Author']],['5 comments',['Example Reviewer','Example Contributor','Example Author']],
    ]);
    const controls='#server-list button:has(.profile-name)';
    const on=await credits(controls);assert.equal(on.length,3);assert.match(on[0][1],/Example Author/);
    await demo('hide');await hidden('#server-list');assert.deepEqual(await credits(controls),on,'PR row accessible names are unchanged');
    await demo('show');assert.deepEqual(await credits(controls),on);
    await click('#view-issues');await waitForServerLoad(ev);
    await inspect('#server-list',['Example Author','Example Reviewer','Example Contributor','Example User']);
    await reveal('#server-item-39');await inspect('#server-detail',['Example Author']);
    await reveal('#server-item-40');await inspect('#server-detail',['Example Reviewer','Example Contributor','Example User']);
    const issues=await credits(controls);assert.equal(issues.length,8);assert.match(issues[0][1],/Example Reviewer/);
    await demo('hide');await hidden('#server-list');assert.deepEqual(await credits(controls),issues,'issue row accessible names are unchanged');
    await demo('show');await offline(workbench);
  });

  await scenario('PR pickers and co-author chips preserve visible and accessible names',async()=>{
    await visit(workbench);await click('#pr-open');await waitForPRTemplate(ev);
    await reveal('#pr-more summary');
    await inspect('#pr-reviewers',['Example Author','Example Reviewer','Example Contributor']);
    await inspect('#pr-assignees',['Example Maintainer','Example Builder']);
    const picks='#pr-reviewers button,#pr-assignees button';
    const names=await credits(picks);
    assert.deepEqual(names.map(([,name])=>name),['example-author','example-reviewer','example-contributor','example-maintainer','example-builder']);
    await demo('hide');await hidden('#pr-reviewers');await hidden('#pr-assignees');assert.deepEqual(await credits(picks),names);
    await demo('fail to load');await inspect('#pr-reviewers',['Example Author','Example Reviewer','Example Contributor'],{fallback:true});
    assert.deepEqual(await credits(picks),names,'failed photos do not change picker names');
    await demo('show');await escapeKey();
    await click('#commit-open');
    const example=['Example User <user@example.invalid>','EvolGit Demo <demo@example.test>'];
    for(const label of example){
      await typeText(ev,call,'#commit-coauthor',label);await reveal('#commit-add-coauthor');
    }
    await inspect('#commit-coauthors',['Example User','EvolGit Demo']);
    assert.deepEqual(await credits('#commit-coauthors button'),example.map(label=>['button',`Remove co-author ${label}`]));
    await offline(workbench);
  });

  await scenario('notifications, conflicts and settings reuse the fixtures without networking',async()=>{
    await visit(inbox);await inspect('#inbox',['Example Author','Example Maintainer','Example Contributor']);
    const listNames=await credits('#inbox .notice');assert.ok(listNames.some(([,name])=>name.includes('Example Author')));
    for(const [id,name] of [['course','Example Author'],['report','Example Maintainer'],['browser','Example Contributor']]){
      await reveal(`#inbox .notice[data-id=${id}]`);await inspect('#detail-author',[name]);
    }
    await offline(inbox);
    await visit(conflicts);await inspect('#editor',['Example Reviewer','Example Contributor']);
    await reveal('.center-switch [data-view=base]');await inspect('#base-author',['Example Reviewer']);await offline(conflicts);
    await visit(settings);await area('accounts');await inspect('#account-instances',['project-user','Example User']);
    await area('git');await inspect('#effective-author',['Example User']);await offline(settings);
  });

  await scenario('Settings Appearance switch removes and restores pictures in its connection cards',async()=>{
    await visit(settings);await area('accounts');const on=await inspect('#account-instances',['project-user','Example User']);
    const toggle=async checked=>{
      await area('appearance');
      const control='label:has(#show-profile-pictures)';
      const label=await ev(selector=>document.querySelector(selector).innerText,control);
      assert.match(label,/Show profile pictures next to user names/);
      await reveal(control);
      assert.equal(await ev(()=>document.querySelector('#show-profile-pictures').checked),checked);
      await area('accounts');
    };
    await toggle(false);await hidden('#account-instances');await toggle(true);
    assert.deepEqual(await inspect('#account-instances',['project-user','Example User']),on);await offline(settings);
  });

  for(const [width,height] of [[1440,900],[1024,640]]){
    await scenario(`pictures toggle and failure preserve geometry and Tab stops at ${width}×${height}`,async()=>{
      await size(width,height);await visit(workbench);
      const rows=`#revisions > li,${stashRows}`;
      const buttons='#revisions button:has(.profile-name),#stashes-list button:has(.profile-name)';
      const on=await rowRects(rows), names=await credits(buttons);
      assert.ok(names.length>0,'name-bearing controls are exposed');
      await inspect('#revisions',['Example Author','Example Reviewer','Example Contributor']);
      const tabPath=async()=>{
        await reveal('#history-filter');await escapeKey();
        const path=[];
        for(let i=0;i<5;i++){
          await tab();path.push(await ev(()=>[document.activeElement.id,!!document.activeElement.closest('.profile-avatar')]));
        }
        assert.ok(path.every(([,avatar])=>!avatar),'Tab never lands on an avatar');
        return path;
      };
      const enabledPath=await tabPath();
      await demo('hide');await hidden('#revisions');await hidden('#stashes-list');
      near(on.map(rect=>[rect[3]]),(await rowRects(rows)).map(rect=>[rect[3]]),'row heights off vs on');
      assert.deepEqual(await credits(buttons),names,'history and stash button names unchanged');
      assert.deepEqual(await tabPath(),enabledPath,'pictures do not add a Tab stop');
      await demo('show');
      near(on.map(rect=>[rect[3]]),(await rowRects(rows)).map(rect=>[rect[3]]),'show restores row heights');
      const beforeFailure=await rowRects(rows);
      const beforeBadges=await badges('#revisions');
      await demo('fail to load');
      const fallback=await inspect('#revisions',['Example Author','Example Reviewer','Example Contributor'],{fallback:true});
      await inspect('#stashes-list',['Example User','Example Author','Example Reviewer'],{fallback:true});
      near(beforeFailure,await rowRects(rows),'failed photos retain row geometry');
      near(beforeBadges.flatMap(person=>person.position),fallback.flatMap(person=>person.position),'fallback retains avatar and text geometry');
      // Tab-path probing can scroll rows behind the intentionally sticky Working tree row.
      // Measure the main view from its initial scroll position.
      await visit(workbench);
      await layout('body');await click('#view-pulls');await waitForServerLoad(ev);await reveal('#server-item-38');await layout('body');
      await demo('fail to load');await inspect('#server-detail',['Example User','Example Author','Example Reviewer'],{fallback:true});
      if(width===1440)await inspect('#server-list',['Example Author','Example Reviewer','Example Contributor'],{fallback:true});
      await offline(workbench);
    });
    for(const [file,views] of [[settings,[['#appearance',()=>area('appearance')],['#accounts',()=>area('accounts')]]],
      [conflicts,[['body',async()=>{}],['body',()=>reveal(`${width===1440?'.center-switch':'.pane-switch'} [data-view=base]`)]]],
      [inbox,[['body',async()=>{}],['body',()=>reveal('#inbox .notice[data-id=report]')]]]]){
      await scenario(`${file} main views fit at ${width}×${height}`,async()=>{
        await visit(file);
        for(const [selector,show] of views){await show();await layout(selector);}
        await offline(file);
      });
    }
  }

  for(const theme of themes)await scenario(`rendered initials meet 4.5:1 contrast in ${theme}`,async()=>{
    await size(1440,900);await visit(workbench,theme);
    assert.equal(await ev(()=>document.documentElement.dataset.theme),theme);
    await demo('fail to load');await inspect('#revisions',['Example Contributor','Example Author','Example Reviewer'],{theme,fallback:true});
    await inspect('#stashes-list',['Example User'],{theme,fallback:true});
    await click('#pr-open');await waitForPRTemplate(ev);await reveal('#pr-more summary');
    await inspect('#pr-assignees',['Example Builder','Example Maintainer'],{theme,fallback:true});
    await offline(workbench);
  });
  assert.deepEqual(errors,[]);
  assert.deepEqual(failures,[],'failing avatar scenarios');
  assert.deepEqual([...identities.keys()].sort(),[...initials.keys()].sort(),'all eight fixtures exercised');
});
