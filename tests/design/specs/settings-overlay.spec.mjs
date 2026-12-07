import assert from 'node:assert/strict';
import {assertConfirmHints,atCooldownBoundary} from './activation-assertions.mjs';
import {inChrome} from '../lib/browser.mjs';
import {boardURL,checkAccountsOverlay,dismissSettingsOverlay,focus,frameEvaluator,mouseClick,press,
  readDescriptionMarkdown,renderedControlIssues,revealAndClick,setDescriptionMarkdown,settingsFrame,typeText,waitFor,waitForPRTemplate,
  waitForSettingsOverlay,waitForWorkbenchReturn} from '../lib/helpers.mjs';
import {demoEvent,visibleText} from '../lib/demo-events.mjs';
import {clearLiveRegions,installLiveRegions} from '../lib/live-regions.mjs';

const workbench='01-workbench.html', conflicts='03-conflicts.html', inbox='04-notifications.html';
const settings='02-settings.html', header='#settings-link', background='#workbench-background';
const viewports=[[1440,900],[1024,640]];
const closeMethods=['Escape','X','backdrop'];
const themeQuery=(theme='evolgit')=>`?${new URLSearchParams({theme})}`;
const hiddenRendered=()=>[...document.querySelectorAll('[hidden]')].filter(el=>el.getClientRects().length).map(el=>el.id||el.className||el.localName);
const documentSize=()=>[document.documentElement.scrollWidth,document.documentElement.scrollHeight];
const faults=[];

await inChrome(async ({open,size,ev,key,call,events,errors})=>{
  const requests=[], consoleErrors=[], frameContexts=new Map();
  events.on('Runtime.executionContextCreated',({context})=>{
    if(context.auxData?.isDefault)frameContexts.set(context.auxData.frameId,context.uniqueId);
  });
  events.on('Network.requestWillBeSent',({request})=>{
    if(!/^(?:file|data|about):/.test(request.url))requests.push(request.url);
  });
  events.on('Runtime.consoleAPICalled',({type,args})=>{
    if(type==='error'||type==='assert')consoleErrors.push(args.map(arg=>arg.value??arg.description).join(' '));
  });
  events.on('Log.entryAdded',({entry})=>{if(entry.level==='error')consoleErrors.push(entry.text);});
  await call('Network.enable');await call('Log.enable');
  const run=async (label,fn)=>{
    try {await fn();console.log(`PASS: ${label}`);}
    catch(error){faults.push(`${label}\n${error.stack}`);}
  };
  const click=selector=>mouseClick(ev,call,selector);
  const reveal=selector=>revealAndClick(ev,call,selector);
  const chord=()=>press(call,',','Comma',188,2);
  const load=(file,query=themeQuery())=>open(boardURL(file),query);
  const overlay=section=>waitForSettingsOverlay(ev,call,section);
  const marker=()=>ev(()=>{window.settingsOverlayMarker='same page';});
  const snapshot=()=>ev(()=>{
    const attr=(selector,name)=>document.querySelector(selector)?.getAttribute(name)??null;
    const value=selector=>document.querySelector(selector)?.value??null;
    return {href:location.href,timeOrigin:performance.timeOrigin,marker:window.settingsOverlayMarker,
      repo:document.querySelector('#repo-tabs [aria-selected=true]')?.id??null,
      view:document.querySelector('#repository-views [aria-selected=true]')?.id??attr('#workspace','data-view'),
      panels:[...document.querySelectorAll('#files [aria-expanded=true]')].map(el=>el.id),
      result:value('#result'),notice:attr('#notices [aria-pressed=true]','data-id'),filter:attr('#filters [aria-pressed=true]','data-filter'),
      noticeRepo:value('#repository'),noticeDetail:document.querySelector('#detail-check')?.innerText??null,
      scroll:[scrollX,scrollY,...['.inspector-scroll','#revisions','#editor','#result','#notices','#detail']
        .map(selector=>document.querySelector(selector)).filter(Boolean).map(el=>[el.scrollLeft,el.scrollTop])],
    };
  });
  const point=async (x,y)=>{
    for(const type of ['mousePressed','mouseReleased'])await call('Input.dispatchMouseEvent',{type,x,y,button:'left',clickCount:1});
  };
  const insideClick=async (inside,selector)=>{
    await inside(selector=>document.querySelector(selector).scrollIntoView({block:'nearest',inline:'nearest',behavior:'instant'}),selector);
    // The full-window frame shares the parent's origin in viewport coordinates, not its security origin.
    await mouseClick(inside,call,selector);
  };
  const close=async (inside,method,opener)=>{
    if(method==='Escape')return dismissSettingsOverlay(ev,call,opener);
    if(method==='X')await insideClick(inside,'#close-settings');
    else {
      assert.equal(await inside(()=>document.elementFromPoint(2,2)===document.body),true,'backdrop point is outside the Settings panel');
      await point(2,2);
    }
    await waitFor(ev,opener=>!document.querySelector('#settings-overlay').open&&document.activeElement.matches(opener),
      `${method} closes Settings and returns focus to ${opener}`,opener);
  };
  const checkFrame=async inside=>{
    const frame=await ev(selector=>{
      const el=document.querySelector(selector), box=el.getBoundingClientRect();
      return {title:el.title,src:el.getAttribute('src'),srcdoc:el.hasAttribute('srcdoc'),dialogName:el.parentElement.getAttribute('aria-label'),
        modal:el.parentElement.matches('dialog:modal'),box:[box.x,box.y,box.width,box.height],
        viewport:[0,0,innerWidth,innerHeight],intercepts:document.elementFromPoint(2,2)===el};
    },settingsFrame);
    assert.equal(frame.title,'Settings');assert.equal(frame.dialogName,'Settings');assert.equal(frame.modal,true);
    const {nodes}=await call('Accessibility.getFullAXTree');
    for(const role of ['dialog','iframe']){
      assert.ok(nodes.some(node=>!node.ignored&&node.role?.value.toLowerCase()===role&&node.name?.value==='Settings'),
        `Chrome accessibility tree exposes a named Settings ${role}`);
    }
    assert.equal(frame.intercepts,true,'overlay covers the underlying board');
    assert.deepEqual(frame.box,frame.viewport);
    assert.equal(frame.src,null);assert.equal(frame.srcdoc,true);
    assert.deepEqual(await inside(()=>[location.href,location.search,location.hash]),['about:srcdoc','','']);
    const show=await inside(()=>{
      const dialog=document.querySelector('#settings'), {left,top,right,bottom,width,height}=dialog.getBoundingClientRect();
      const {backgroundColor,position,top:insetTop,right:insetRight,bottom:insetBottom,left:insetLeft}=getComputedStyle(document.body,'::before');
      return {name:document.getElementById(dialog.getAttribute('aria-labelledby')).innerText.trim(),
        visible:width>0&&height>0&&left>0&&top>0&&right<=innerWidth&&bottom<=innerHeight,
        backdrop:[position,insetTop,insetRight,insetBottom,insetLeft],backgroundColor,
        viewport:[innerWidth,innerHeight]};
    });
    assert.equal(show.name,'Settings');assert.ok(show.visible,'the Settings panel fits');
    assert.deepEqual(show.backdrop,['fixed','0px','0px','0px','0px'],'dim layer covers the full iframe');
    assert.match(show.backgroundColor,/^rgba\([^)]*, 0\.[0-9]+\)$/,'backdrop dims without replacing the underlying board');
    assert.deepEqual(await inside(documentSize),show.viewport,'iframe does not add page scrollbars');
    assert.deepEqual(await ev(hiddenRendered),[]);assert.deepEqual(await inside(hiddenRendered),[]);
    assert.deepEqual(await renderedControlIssues(inside,'#settings',{clipping:true}),[]);
  };

  for(const [width,height] of viewports)for(const file of [workbench,conflicts,inbox])for(const method of closeMethods){
    await run(`${file} ${width}×${height}: ${method} preserves the underlying board`,async()=>{
      await size(width,height);await load(file);await marker();
      if(file===workbench){
        // The Web fixture has the longer working tree at the wide viewport.
        if(width===1440){await click('#repo-tab-1');await click('#repo-tab-0');}
        else await click('#repo-tab-1');
        await click('#expand-all');
        await ev(()=>{for(const selector of ['.inspector-scroll','#revisions'])document.querySelector(selector).scrollTop=72;});
      } else if(file===conflicts){
        await click(width===1024?'.pane-switch [data-view=base]':'.center-switch [data-view=base]');
        await ev(()=>{document.querySelector('#editor').scrollTop=72;});
      } else {
        await click('#notices .notice[data-id=report]');
        await ev(()=>window.scrollTo(0,40));
      }
      const initial=await snapshot(), originalSize=await ev(documentSize);
      if(file===workbench){
        assert.equal(initial.repo,width===1440?'repo-tab-0':'repo-tab-1');
        assert.equal(initial.view,'view-workspace');assert.ok(initial.panels.length>1);
        assert.ok(initial.scroll.slice(2).some(([,top])=>top>0),'an underlying pane was scrolled');
      }
      if(file===conflicts){assert.equal(initial.view,'base');assert.ok(initial.scroll[2][1]>0);}
      if(file===inbox)assert.equal(initial.notice,'report');
      const section=file===inbox?'notifications':'appearance';
      await click(header);const inside=await overlay(section);
      const hash=file===inbox?'#notifications':'';
      assert.equal(await ev(selector=>document.querySelector(selector).href,header),`${boardURL(settings)}${themeQuery()}${hash}`);
      assert.deepEqual(await snapshot(),initial,'opening does not navigate, reload, scroll, or change the selection');
      assert.deepEqual(await ev(documentSize),originalSize,'overlay does not add scrollbars to the parent');
      await checkFrame(inside);
      await close(inside,method,header);
      assert.deepEqual(await snapshot(),initial,'closing leaves the same underlying view');
    });
  }

  const prAccount='#pr-failure-settings a', serverAccount='#server-message a';
  for(const [width,height] of viewports){
    await run(`typed PR and 403 Accounts recovery stay intact at ${width}×${height}`,async()=>{
      await size(width,height);await load(workbench);await marker();
      await demoEvent(ev,'Pull request: permission denied');
      await click('#pr-open');await waitForPRTemplate(ev);
      await typeText(ev,call,'#pr-title','Preserve my draft');
      await setDescriptionMarkdown(ev,call,'Typed description',width===1440?'visual':'markdown');
      await reveal('#pr-submit');
      await waitFor(ev,()=>document.querySelector('#pr-failure-message').innerText.includes('(403)'), 'PR permission denial');
      const draft=async()=>[await readDescriptionMarkdown(ev),...await ev(()=>[document.querySelector('#pr-title').value,
        document.querySelector('#pr-failure').innerText,document.querySelector('#pr-form').checkVisibility(),window.settingsOverlayMarker,
        location.href,document.querySelector('#pr-body').hidden])];
      const before=await draft();
      assert.deepEqual(before.slice(0,2),['Typed description','Preserve my draft']);
      assert.equal(before.at(-1),width===1440,'draft is in the requested editor mode');
      await click(header);const inside=await overlay('appearance');
      assert.deepEqual(await draft(),before);
      await close(inside,'Escape',header);
      assert.deepEqual(await draft(),before);
      await checkAccountsOverlay(ev,call,prAccount,width===1440?'click':'Enter');
      assert.deepEqual(await draft(),before);
    });
    await run(`commit dialog and its draft survive a nested Settings overlay at ${width}×${height}`,async()=>{
      await size(width,height);await load(workbench);await marker();await click('#commit-open');
      await typeText(ev,call,'#commit-message','Keep this commit subject');
      await typeText(ev,call,'#commit-body','Keep the body too');
      const commit=()=>ev(()=>[document.querySelector('#commit-composer').matches(':modal'),document.querySelector('#commit-message').value,
        document.querySelector('#commit-body').value,window.settingsOverlayMarker,location.href]);
      const before=await commit();assert.deepEqual(before.slice(0,3),[true,'Keep this commit subject','Keep the body too']);
      await chord();const inside=await overlay('appearance');assert.deepEqual(await commit(),before);
      await close(inside,'Escape','#commit-body');assert.deepEqual(await commit(),before);
    });
  }

  await run('Workbench shortcut, command palette, Clone, Notifications and Server entry points',async()=>{
    await size(1440,900);await load(workbench);await marker();
    const href=await ev(()=>location.href);
    const openFrom=async (selector,action,section,opener=selector)=>{
      await action();const inside=await overlay(section);
      assert.equal(await ev(()=>location.href),href);
      await close(inside,'Escape',opener);
    };
    await openFrom(header,async()=>{await focus(ev,header);await chord();},'appearance');
    await openFrom('#open-palette',async()=>{
      await click('#open-palette');await typeText(ev,call,'#command-query','Open Settings');
      assert.match(await ev(()=>document.querySelector('#command-list').innerText),/Preferences: Open Settings/);
      await key('Enter');
    },'appearance');
    assert.equal(await ev(()=>document.querySelector('#palette').open),false);
    await click('#clone-repository');
    await openFrom('#clone-environment-settings a',()=>reveal('#clone-environment-settings a'),'ssh-environments');
    assert.equal(await ev(()=>document.querySelector('#clone-repository-dialog').matches(':modal')),true);await key('Escape');
    await click('#notifications-button');await reveal('#notification-feed .notification-row');
    const notifications='#notification-detail a[href*="02-settings.html"]';
    await openFrom(notifications,()=>reveal(notifications),'notifications');
    assert.equal(await ev(()=>document.querySelector('#notifications-dialog').matches(':modal')),true);
    await click('#notifications-close');
    await demoEvent(ev,'Server: no permission');
    await waitFor(ev,selector=>document.querySelector(selector)?.checkVisibility(),'server 403 recovery',serverAccount);
    await checkAccountsOverlay(ev,call,serverAccount,'Enter');
    assert.equal(await ev(()=>window.settingsOverlayMarker),'same page');
  });
  await run('Conflicts keyboard shortcut opens Appearance and returns focus to the editor',async()=>{
    await load(conflicts);await focus(ev,'#result');
    const before=await snapshot();
    await chord();await overlay('appearance');
    await dismissSettingsOverlay(ev,call,'#result');
    assert.deepEqual(await snapshot(),before);
  });
  await run('Inbox shortcut and Manage watched branches link reach their own sections',async()=>{
    await load(inbox);const href=await ev(()=>location.href);
    await focus(ev,header);await chord();await overlay('appearance');await dismissSettingsOverlay(ev,call,header);
    const rows=()=>ev(()=>document.querySelectorAll('#notices .notice').length);
    for(let count=await rows();count>0;count--){
      await reveal('#notices .notice');await reveal('#dismiss');
      assert.equal(await rows(),count-1);
    }
    await reveal('#watch-settings');await overlay('notifications');await dismissSettingsOverlay(ev,call,'#watch-settings');
    assert.equal(await ev(()=>location.href),href);assert.equal(await rows(),0);
  });

  await run('Tab and Shift+Tab traverse and wrap within Settings (50 presses)',async()=>{
    await size(1024,640);await load(workbench);await click(header);const inside=await overlay('appearance');
    for(const modifiers of [0,8]){
      const stops=new Set();
      for(let i=0;i<25;i++){
        await key('Tab',modifiers);
        assert.ok(await ev(selector=>document.activeElement.matches(selector),settingsFrame),`Tab ${i+1}, modifiers ${modifiers} escaped the iframe`);
        const stop=await inside(()=>{
          const el=document.activeElement;
          return el.closest('#settings')&&el.checkVisibility()?el.id||el.getAttribute('aria-controls')||el.outerHTML.slice(0,110):null;
        });
        assert.ok(stop,`Tab ${i+1} must land inside Settings`);stops.add(stop);
      }
      assert.ok(stops.size>9,'focus traverses multiple controls in both directions');
    }
    await close(inside,'Escape',header);
  });

  await run('Ready/init waits for the Settings window and rejects foreign or malformed ready messages',async()=>{
    await size(1440,900);await load(inbox,themeQuery('mocha'));
    await ev(()=>{
      window.readyProbe=[];
      addEventListener('message',event=>{
        if(event.data?.type!=='evolgit:settings:ready')return;
        const actual=event.source===document.querySelector('#settings-overlay iframe').contentWindow;
        window.readyProbe.push([actual,Object.keys(event.data).length===1]);
      });
      // Gate the child's real ready message so neither startup speed nor load
      // order can let initialization beat the invalid messages in this test.
      const embed=document.querySelector('#settings-embed');
      const source=JSON.parse(embed.textContent);
      const ready="post({type: 'evolgit:settings:ready'});";
      const gated=source.replace(ready,`document.addEventListener('release-settings-ready', () => ${ready.slice(0,-1)}, {once: true});`);
      if(source===gated)throw Error('Missing ready announcement');
      embed.textContent=JSON.stringify(gated);
    });
    assert.equal(await ev(selector=>document.querySelector(selector),settingsFrame),null,'lazy frame');
    await click(header);
    const inside=await frameEvaluator(ev,call,settingsFrame);
    await inside(()=>{
      window.initProbe=[];
      addEventListener('message',event=>window.initProbe.push([event.source===parent,event.data]));
      parent.postMessage({type:'evolgit:settings:ready',extra:true},'*');
    });
    await ev(()=>window.postMessage({type:'evolgit:settings:ready'},'*'));
    await waitFor(ev,()=>window.readyProbe.length===2,'foreign and malformed ready messages');
    assert.deepEqual((await ev(()=>window.readyProbe)).sort(),[[false,true],[true,false]]);
    assert.deepEqual(await inside(()=>window.initProbe),[]);
    assert.equal(await inside(()=>document.querySelector('.category-rail [aria-current=true]').getAttribute('aria-controls')),'appearance');

    await ev(()=>{document.documentElement.dataset.profilePictures='off';});
    await inside(()=>document.dispatchEvent(new Event('release-settings-ready')));
    await waitFor(ev,()=>window.readyProbe.length===3,'valid ready from Settings');
    assert.deepEqual(await ev(()=>window.readyProbe.at(-1)),[true,true]);
    await overlay('notifications');
    assert.deepEqual(await inside(()=>window.initProbe),[[true,{
      type:'evolgit:settings:init',section:'notifications',theme:'mocha',pictures:false,
    }]]);
    assert.equal(await inside(()=>document.querySelector('#themes input:checked').value),'mocha');
    assert.equal(await inside(()=>document.querySelector('#show-profile-pictures').checked),false);
    await close(inside,'Escape',header);
    await click(header);
    assert.equal((await overlay('notifications')).frameId,inside.frameId,'reopens the same frame');
    await close(inside,'Escape',header);
  });

  for(const file of [workbench,conflicts,inbox])await run(`${file}: live appearance and avatars, invalid message rejection`,async()=>{
    await size(1440,900);await load(file);
    if(file===inbox)await click('#notices .notice[data-id=report]');
    const openAppearance=async()=>{
      if(file===inbox){await focus(ev,header);await chord();}else await click(header);
      return overlay('appearance');
    };
    let inside=await openAppearance();
    assert.equal(await inside(()=>document.querySelector('#themes input:checked').value),'evolgit');
    assert.match(await inside(()=>document.querySelector('#themes label:has(input[value=evolgit])').innerText),/^EvolGit\b/);
    assert.doesNotMatch(await inside(()=>document.querySelector('#appearance').innerText),/Share this look|Copy as prompt/);
    const themeState=()=>ev(()=>window.evolgitTheme.current());
    const picture='evolgit:settings:pictures', appearance='evolgit:settings:appearance', end='evolgit:settings:close', go='evolgit:settings:goto';
    const init={type:'evolgit:settings:init',section:'accounts',theme:'latte',pictures:false};
    const avatars=()=>ev(()=>[...document.querySelectorAll('.profile-avatar')].filter(e=>e.checkVisibility()).length);
    const baseline=await avatars();assert.ok(baseline>0,'visible parent avatars before switching');
    await inside(data=>parent.postMessage(data,'*'),{type:appearance,theme:'frappe'});
    await waitFor(ev,()=>document.documentElement.dataset.theme==='frappe','valid theme-only message from the Settings iframe');
    await ev(()=>{
      window.overlayReceipts=[];
      addEventListener('message',event=>window.overlayReceipts.push(event.source===document.querySelector('#settings-overlay iframe').contentWindow));
    });
    // Send through real postMessage channels; wait until the host actually received every case.
    const malformed=[null,'appearance',[appearance,'latte'],{type:'evolgit:settings:unexpected',theme:'latte'},
      {type:appearance,theme:'not-a-theme'},{type:appearance,accent:'#5783a8'},
      {type:appearance,theme:'latte',extra:true},{type:picture,value:'false'},
      {type:picture,value:false,extra:true},{type:end,extra:true},{type:go,section:'accounts'}];
    await inside(messages=>{for(const data of messages)parent.postMessage(data,'*');},malformed);
    await ev(data=>window.postMessage(data,'*'),{type:appearance,theme:'latte'});
    await waitFor(ev,length=>window.overlayReceipts.length>=length,'all malformed and foreign messages received',malformed.length+1);
    assert.deepEqual((await ev(()=>window.overlayReceipts)).sort(),[false,...malformed.map(()=>true)]);
    assert.deepEqual(await themeState(),{theme:'frappe'});assert.equal(await avatars(),baseline);
    assert.ok(await ev(()=>document.querySelector('#settings-overlay').matches(':modal')));
    await inside(()=>{
      window.gotoReceipts=[];
      addEventListener('message',event=>window.gotoReceipts.push(event.source===parent));
    });
    await inside(data=>window.postMessage(data,'*'),init);
    await ev(messages=>{
      const frame=document.querySelector('#settings-overlay iframe').contentWindow;
      for(const data of messages)frame.postMessage(data,'*');
    },[{type:go,section:'invalid'},{type:go,section:'accounts',extra:true},{type:go,section:4},{type:picture,value:'false'},
      {...init,section:false},{...init,theme:'invalid'},{...init,pictures:'false'},{...init,extra:true}]);
    await waitFor(inside,()=>window.gotoReceipts.length===9,'invalid host-to-Settings messages received');
    assert.deepEqual((await inside(()=>window.gotoReceipts)).sort(),[false,...Array(8).fill(true)]);
    assert.equal(await inside(()=>document.querySelector('.category-rail [aria-current=true]').getAttribute('aria-controls')),'appearance');
    assert.equal(await inside(()=>document.querySelector('#show-profile-pictures').checked),true);

    const toggle='label:has(#show-profile-pictures)';
    await insideClick(inside,toggle);
    await waitFor(ev,()=>document.documentElement.dataset.profilePictures==='off','live picture setting off');assert.equal(await avatars(),0);
    await insideClick(inside,toggle);
    await waitFor(ev,()=>document.documentElement.dataset.profilePictures==='on','live picture setting on');assert.equal(await avatars(),baseline);

    for(const theme of ['latte','frappe','macchiato','mocha','evolgit']){
      await insideClick(inside,`label:has(> input[name=theme][value=${theme}]) .preset-face`);
      assert.equal(await inside(()=>document.querySelector('#themes input:checked').value),theme);
      await waitFor(ev,theme=>document.documentElement.dataset.theme===theme,`live parent theme ${theme}`,theme);
      await close(inside,'Escape',header);
      assert.deepEqual(await themeState(),{theme});assert.equal(await avatars(),baseline);
      if(theme!=='evolgit')inside=await openAppearance();
    }
  });

  for(const [width,height] of viewports)for(const method of closeMethods)await run(`Standalone ${width}×${height}: real background and ${method} return`,async()=>{
    await size(width,height);await load(settings,`${themeQuery('macchiato')}#appearance`);
    const frame=await ev(selector=>{
      const el=document.querySelector(selector);
      el.focus();
      return {title:el.title,inert:el.inert,hidden:el.getAttribute('aria-hidden'),tabIndex:el.tabIndex,
        focusable:document.activeElement===el,src:el.src,modal:document.querySelector('#settings').matches(':modal')};
    },background);
    assert.deepEqual(frame,{title:'Workbench (background)',inert:true,hidden:'true',tabIndex:-1,focusable:false,
      src:`${boardURL(workbench)}${themeQuery('macchiato')}`,modal:true});
    const behind=await frameEvaluator(ev,call,background);
    assert.deepEqual(await behind(()=>[new URL(location.href).pathname.split('/').at(-1),document.querySelector('#repo-tabs [aria-selected=true]')?.id,
      document.querySelector('#repository-views [aria-selected=true]')?.id]),[workbench,'repo-tab-0','view-workspace']);
    assert.deepEqual(await ev(()=>[...document.querySelectorAll('a,h1,h2,h3')].filter(el=>{
      const text=el.textContent.trim();
      return (el.matches('a')&&text==='Workbench')||
        (!el.closest('#settings')&&/^(?:Worktrees|Commits|Diff)$/.test(text));
    }).map(el=>el.textContent.trim())),[],'no retired Workbench link or simulated background headings');
    assert.deepEqual(await ev(hiddenRendered),[]);
    await click('label:has(> input[name=theme][value=latte]) .preset-face');
    assert.equal(await ev(()=>document.documentElement.dataset.theme),'latte');
    if(method==='Escape')await key('Escape');
    else if(method==='X')await click('#close-settings');
    else {
      assert.equal(await ev(()=>document.elementFromPoint(2,2)===document.querySelector('#settings')),true,'native dialog backdrop covers the real Workbench');
      await point(2,2);
    }
    await waitForWorkbenchReturn(ev,'latte');
  });

  for(const input of ['pointer','keyboard'])for(const embedded of [false,true])await run(`${embedded?'Embedded':'Standalone'} Settings: Reconnect after ${input} Sign out`,async()=>{
    await size(1440,900);await load(embedded?workbench:settings,`${themeQuery()}${embedded?'':'#accounts'}`);
    let doc=ev, clock=ev;
    if(embedded){
      await click(header);doc=await overlay('appearance');
      await insideClick(doc,'.category-rail [aria-controls=accounts]');
      // DOM inspection uses an isolated world; pin the clock the board actually reads.
      const uniqueContextId=frameContexts.get(doc.frameId);
      assert.ok(doc.frameSessionId||uniqueContextId,'Settings iframe has a default execution context');
      clock=async (fn,...args)=>{
        const {result,exceptionDetails}=await call('Runtime.evaluate',{
          expression:`(${fn})(...${JSON.stringify(args)})`,returnByValue:true,
          ...(doc.frameSessionId?{}:{uniqueContextId}),
        },doc.frameSessionId);
        if(exceptionDetails)throw Error(exceptionDetails.exception?.description??exceptionDetails.text);
        return result.value;
      };
    }
    await installLiveRegions(doc);
    const signOut='#connection-sign-out', reconnect='#connection-authorize', status='#connection-auth-status';
    await atCooldownBoundary(clock,async advance=>{
      await insideClick(doc,'#account-instances > li:first-child [data-connection-edit]');
      const signOutAt=650; // Let the Edit connection panel's Sign out guard expire first.
      await advance(signOutAt);
      if(input==='pointer')await insideClick(doc,signOut);
      else {
        await focus(doc,signOut);await key('Enter');
      }
      assert.equal(await visibleText(doc,signOut),'');
      assert.equal(await visibleText(doc,reconnect),'Reconnect');
      assert.ok(await doc(s=>document.activeElement.matches(s),reconnect),'sign-out focuses Reconnect');
      assert.equal(await visibleText(doc,status),'','authorization is idle after Sign out');
      await clearLiveRegions(doc);await advance(signOutAt+599);
      await insideClick(doc,reconnect);
      if(input==='keyboard'){
        assert.equal(await visibleText(doc,status),'Waiting for you to authorize…','pointer Reconnect starts authorization after keyboard Sign out');
      }else{
        assert.equal(await visibleText(doc,status),'','early pointer Reconnect must not start authorization');
        await assertConfirmHints(doc,1,'early Reconnect');
        await key('Enter');
        assert.equal(await visibleText(doc,status),'Waiting for you to authorize…','fresh Enter starts authorization inside the pointer guard');
      }
    });
  });

  await run('Internal board links carry only the selected theme',async()=>{
    await size(1440,900);await load(settings,`${themeQuery('macchiato')}#notifications`);
    const follow=async(selector,file)=>{
      await reveal(selector);
      const href=boardURL(file)+themeQuery('macchiato');
      await waitFor(ev,href=>location.href===href&&document.readyState==='complete'&&
        document.documentElement.dataset.theme==='macchiato',`navigation to ${href}`,href);
    };
    await follow('#ci-inbox',inbox);
    await follow('a[href^="01-workbench.html"]',workbench);
    await follow('#merge-link',conflicts);
    await follow('a.back',workbench);
    await click('#notifications-button');
    await follow('#full-inbox',inbox);
  });

  if(requests.length)faults.push(`Unexpected network requests: ${JSON.stringify(requests)}`);
  if(consoleErrors.length||errors.length)faults.push(`Console errors: ${JSON.stringify([...consoleErrors,...errors])}`);
});
if(faults.length)throw Error(faults.join('\n\n'));
