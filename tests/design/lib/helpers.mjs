import assert from 'node:assert/strict';
import {fileURLToPath} from 'node:url';
import {readdirSync} from 'node:fs';

export const repoRoot=fileURLToPath(new URL('../../../',import.meta.url));
export const boardDir=new URL('design/evolgit-desktop/',new URL('../../../',import.meta.url));
export const boardURL=file=>new URL(file,boardDir).href;
export const boardFiles=()=>readdirSync(boardDir).filter(file=>file.endsWith('.html')).sort();
export const wait=(ev,ms=120)=>ev(ms=>new Promise(r=>setTimeout(r,ms)),ms);
export const click=(ev,selector)=>ev(selector=>document.querySelector(selector).click(),selector);
export const focus=(ev,selector)=>ev(selector=>document.querySelector(selector).focus(),selector);
export const enter=(ev,selector,value,event='input')=>ev((selector,value,event)=>{
  const field=document.querySelector(selector);
  field.value=value;
  field.dispatchEvent(new Event(event,{bubbles:true}));
},selector,value,event);

export async function waitFor(ev,predicate,label,...args){
  const result=await ev(`async (...args)=>{
    const test=(${predicate}), deadline=performance.now()+5000;
    do {
      if(test(...args))return true;
      await new Promise(resolve=>requestAnimationFrame(resolve));
    } while(performance.now()<deadline);
    return false;
  }`,...args);
  assert.ok(result,`Timed out waiting for ${label}`);
}

export async function press(call,key,code,windowsVirtualKeyCode,modifiers=0){
  const down=key==='Enter'?{type:'keyDown',text:'\r'}:{type:'rawKeyDown'};
  const params={key,code,windowsVirtualKeyCode,modifiers};
  await call('Input.dispatchKeyEvent',{...params,...down});
  await call('Input.dispatchKeyEvent',{...params,type:'keyUp'});
}

export async function typeText(ev,call,selector,text){
  await focus(ev,selector);
  assert.ok(await ev(selector=>document.activeElement.matches(selector),selector),`${selector} must take focus before typing`);
  await press(call,'a','KeyA',65,2);
  if(text)await call('Input.insertText',{text});
  else await press(call,'Backspace','Backspace',8);
}

export async function selectOption(ev,call,selector,value){
  await focus(ev,selector);
  const [values,current]=await ev(selector=>{
    const select=document.querySelector(selector);
    if(select!==document.activeElement)throw Error(`${selector} must take focus before selecting an option`);
    return [[...select.options].filter(option=>!option.hidden&&!option.disabled).map(option=>option.value),select.value];
  },selector);
  const from=values.indexOf(current), to=values.indexOf(value);
  assert.ok(from>=0&&to>=0,`${selector}: expected enabled options ${current} and ${value}`);
  const key=to>from?'ArrowDown':'ArrowUp';
  for(let i=0;i<Math.abs(to-from);i++)await press(call,key,key,to>from?40:38);
  assert.equal(await ev(selector=>document.querySelector(selector).value,selector),value,selector);
}

export async function settleScroll(ev,selector){
  await ev(async selector=>{
    const elements=[document.scrollingElement];
    for(let el=document.querySelector(selector);el;el=el.parentElement)elements.push(el);
    const position=()=>elements.map(el=>`${el.scrollLeft},${el.scrollTop}`).join(';');
    let last=position(),stable=0;
    const deadline=performance.now()+5000;
    while(stable<3){
      await new Promise(resolve=>requestAnimationFrame(resolve));
      const current=position();
      stable=current===last?stable+1:0;
      last=current;
      if(performance.now()>deadline)throw Error(`Scroll did not settle around ${selector}`);
    }
  },selector);
}

// A DOM .click() on an input does not move browser focus.
export async function mouseClick(ev,call,selector,clickCounts=[1]){
  await settleScroll(ev,selector);
  const point=await ev(selector=>{
    const el=document.querySelector(selector);
    const {x,y,width,height}=el.getBoundingClientRect();
    const point={x:x+width/2,y:y+height/2};
    if(!el.contains(document.elementFromPoint(point.x,point.y)))throw Error(`${selector} cannot be clicked at ${JSON.stringify(point)}`);
    return point;
  },selector);
  for(const clickCount of clickCounts)for(const type of ['mousePressed','mouseReleased']){
    await call('Input.dispatchMouseEvent',{...point,type,button:'left',clickCount});
  }
}

// Use CDP to inspect frame DOM without changing Chrome's origin checks.
export async function frameEvaluator(ev,call,selector){
  const src=await ev(selector=>{
    const frame=document.querySelector(selector);
    return frame.hasAttribute('srcdoc')?'about:srcdoc':frame.src;
  },selector);
  const expected=new URL(src);
  expected.hash='';
  const deadline=Date.now()+5000;
  let frameId, sessionId=ev.frameSessionId;
  do {
    const {frameTree}=await call('Page.getFrameTree',{},sessionId);
    const parentId=ev.frameId??frameTree.frame.id;
    const children=tree=>tree.frame.id===parentId?tree.childFrames:
      tree.childFrames?.map(children).find(Boolean);
    frameId=children(frameTree)?.find(({frame})=>frame.url.split('#')[0]===expected.href)?.frame.id;
    if(!frameId){
      // Chrome can isolate sandboxed frames in another renderer process.
      const {targetInfos}=await call('Target.getTargets');
      const target=targetInfos.find(t=>t.type==='iframe'&&t.parentFrameId===parentId&&t.url.split('#')[0]===expected.href);
      if(target){
        ({sessionId}=await call('Target.attachToTarget',{targetId:target.targetId,flatten:true}));
        ({frameTree:{frame:{id:frameId}}}=await call('Page.getFrameTree',{},sessionId));
      } else await wait(ev,25);
    }
  } while(!frameId&&Date.now()<deadline);
  assert.ok(frameId,`${selector}: frame did not load ${src}`);
  const {executionContextId}=await call('Page.createIsolatedWorld',{frameId,worldName:'design-tests'},sessionId);
  const inside=async (fn,...args)=>{
    const {result,exceptionDetails}=await call('Runtime.evaluate',{
      contextId:executionContextId,expression:`(${fn})(...${JSON.stringify(args)})`,
      awaitPromise:true,returnByValue:true,userGesture:true,
    },sessionId);
    if(exceptionDetails)throw Error(exceptionDetails.exception?.description??exceptionDetails.text);
    return result.value;
  };
  await waitFor(inside,()=>document.readyState==='complete',`${selector} document load`);
  return Object.assign(inside,{frameId,frameSessionId:sessionId});
}

export const settingsFrame='#settings-overlay iframe';

export async function waitForSettingsOverlay(ev,call,section){
  await waitFor(ev,()=>!!document.querySelector('#settings-overlay:modal iframe'),'native Settings overlay');
  assert.ok(await ev(selector=>document.querySelector(selector).matches('iframe[srcdoc]:not([src])'),settingsFrame),
    'Settings iframe loads srcdoc, not a URL');
  const inside=await frameEvaluator(ev,call,settingsFrame);
  await waitFor(inside,section=>document.querySelector('#settings[open] .category-rail [aria-current=true]')?.getAttribute('aria-controls')===section
    &&document.getElementById(section)?.checkVisibility(),`Settings › ${section}`,section);
  await waitFor(ev,selector=>document.activeElement.matches(selector),'focus in the Settings iframe',settingsFrame);
  await waitFor(inside,()=>document.activeElement.matches('#settings button'),'focus on a Settings control');
  return inside;
}

export async function dismissSettingsOverlay(ev,call,opener){
  await press(call,'Escape','Escape',27);
  await waitFor(ev,selector=>!document.querySelector('#settings-overlay').open&&document.activeElement.matches(selector),
    `Settings closes and returns focus to ${opener}`,opener);
}

export async function checkAccountsOverlay(ev,call,selector,activation){
  const [href,target]=await ev(selector=>{
    const anchor=document.querySelector(selector);
    if(!anchor.matches('a[href]')||!anchor.checkVisibility())throw Error(`Expected a visible anchor: ${selector}`);
    return [anchor.href,anchor.target];
  },selector);
  const url=new URL(href);
  assert.equal(url.pathname,new URL(boardURL('02-settings.html')).pathname,href);
  assert.equal(url.hash,'#accounts',href);
  assert.equal(target,'',`${selector} uses the current board on normal activation`);
  const before=await ev(()=>location.href);
  if(activation==='Enter'){
    await focus(ev,selector);
    assert.ok(await ev(selector=>document.activeElement.matches(selector),selector),`${selector} is focusable before Enter`);
    await press(call,'Enter','Enter',13);
  } else await revealAndClick(ev,call,selector);
  await waitForSettingsOverlay(ev,call,'accounts');
  assert.equal(await ev(()=>location.href),before,'Accounts must not navigate the underlying board');
  await dismissSettingsOverlay(ev,call,selector);
  assert.equal(await ev(()=>location.href),before,'closing Accounts must not navigate the board');
}

export async function waitForWorkbenchReturn(ev,theme){
  const url=new URL(boardURL('01-workbench.html'));
  url.search=new URLSearchParams({theme});
  await waitFor(ev,href=>location.href===href&&!!document.querySelector('#repo-tabs'),
    `Workbench at ${url.href}`,url.href);
  assert.deepEqual(await ev(()=>window.evolgitTheme.current()),{theme});
}

// Probe rendered controls even when a clipping ancestor hides part of their box.
export const controlLayoutIssues=(ev,selector,allowedScroll=[])=>ev((selector,allowedScroll)=>{
  const root=document.querySelector(selector);
  const name=el=>el.id?`#${el.id}`:el.localName+(el instanceof HTMLLabelElement&&el.control?.id?`[labels #${el.control.id}]`:'');
  const box=({left,top,right,bottom})=>[left,top,right,bottom];
  const controls=[...root.querySelectorAll('input,select,textarea,button,label,summary,a[href],[tabindex]')]
    .filter(el=>el.checkVisibility({opacityProperty:true,visibilityProperty:true}))
    // A fully clipped native switch is a focus proxy; its visible label is the hit target.
    .filter(el=>!(el.matches('input[type=checkbox][role=switch]')&&el.labels?.length&&getComputedStyle(el).clipPath==='inset(50%)'))
    .map(el=>({el,rect:el.getBoundingClientRect()})).filter(({rect})=>rect.width>0&&rect.height>0);
  const issues=[];
  for(const [index,{el,rect}] of controls.entries()){
    for(const {el:other,rect:otherRect} of controls.slice(index+1)){
      if(el.contains(other)||other.contains(el)||el.control===other||other.control===el)continue;
      if(rect.left<otherRect.right&&rect.right>otherRect.left&&rect.top<otherRect.bottom&&rect.bottom>otherRect.top){
        issues.push(`${name(el)} ${box(rect)} overlaps ${name(other)} ${box(otherRect)}`);
      }
    }
    for(let ancestor=el.parentElement;ancestor;ancestor=ancestor.parentElement){
      const {overflowX,overflowY}=getComputedStyle(ancestor);
      const bounds=ancestor.getBoundingClientRect();
      if((overflowX!=='visible'&&(rect.left<bounds.left||rect.right>bounds.right))||
         (overflowY!=='visible'&&(rect.top<bounds.top||rect.bottom>bounds.bottom))){
        issues.push(`${name(el)} ${box(rect)} clipped by ${name(ancestor)} ${box(bounds)} (overflow ${overflowX}/${overflowY})`);
      }
    }
  }
  for(const el of [root,...root.querySelectorAll('*')]){
    if(allowedScroll.some(selector=>el.matches(selector)))continue;
    const {overflowX,overflowY}=getComputedStyle(el);
    for(const [axis,overflow,scroll,client] of [
      ['horizontal',overflowX,el.scrollWidth,el.clientWidth],
      ['vertical',overflowY,el.scrollHeight,el.clientHeight],
    ]){
      if(scroll>client&&['auto','scroll'].includes(overflow)){
        issues.push(`${name(el)} is a ${axis} scroll region (${scroll}px content, ${client}px client)`);
      }
    }
  }
  return issues;
},selector,allowedScroll);

// The same public commit states are scanned by the layout and accessibility audits.
export const commitComposerStates=demoEvent=>{
  const trigger='#commit-open', modal='#commit-composer';
  const open=(ev,call)=>mouseClick(ev,call,trigger);
  const closed=async ev=>assert.equal(await ev(()=>document.querySelector('#commit-body').getClientRects().length),0);
  const withAmend=async (ev,call)=>{
    await open(ev,call);await click(ev,'#commit-amend');
  };
  const published=async (ev,call)=>{
    await click(ev,'#repo-tab-1');await withAmend(ev,call);
    await settleScroll(ev,'#commit-upstream');
    assert.match(await ev(()=>{
      const warning=document.querySelector('#commit-upstream');
      return warning.getClientRects().length?warning.innerText:'';
    }),/already on origin\//);
  };
  const confirmSkip=async (ev,call)=>{
    await open(ev,call);await click(ev,'#commit-skip-hooks');
  };
  const withHook=(event,selector)=>async (ev,call)=>{
    await demoEvent(ev,event);
    await click(ev,'#stage-0');await open(ev,call);
    await enter(ev,'#commit-message','fix: exercise the commit composer');
    await click(ev,'#commit-submit');
    await waitFor(ev,selector=>!!document.querySelector(selector).getClientRects().length,event,selector);
  };
  const hookFailure=withHook('Hook fails (pre-commit)','#commit-hook-retry');
  return [
    ['composer collapsed',trigger,closed],
    ['composer expanded with amend','#commit-amend-target',withAmend],
    ['composer published amend','#commit-amend-target',published],
    ['composer skip confirmation','#commit-confirm',confirmSkip],
    ['composer hook failure','#commit-hook-retry',hookFailure],
    ['composer slow hook','#commit-hook-stop',withHook('Hook runs long','#commit-hook-stop')],
    ['commit trigger',trigger,closed],
    ['commit modal open','#commit-body',open],
    ['commit modal amend','#commit-amend-target',withAmend],
    ['commit modal published amend','#commit-upstream',published],
    ['commit modal skip confirmation','#commit-confirm',confirmSkip],
    ['commit modal hook failure','#commit-hook-retry',hookFailure],
    ['commit modal advanced open','#commit-allow-empty',async (ev,call)=>{
      await open(ev,call);await mouseClick(ev,call,'#commit-options summary');
    }],
    ['commit modal command open','#commit-command',async (ev,call)=>{
      await open(ev,call);await mouseClick(ev,call,'#commit-command-details summary');
    }],
  ].map(([label,selector,action])=>[label,selector,async (ev,call)=>{
    await action(ev,call);
    assert.equal(await ev((modal,isTrigger)=>document.querySelector(modal).matches(':modal')===!isTrigger,modal,selector===trigger),
      true,`${label}: expected the dialog to be ${selector===trigger?'closed':'modal'}`);
    await settleScroll(ev,selector);
    assert.ok(await ev(selector=>!!document.querySelector(selector).getClientRects().length,selector),`${label}: expected ${selector} to be rendered`);
  }]);
};

// Reach the Working tree audit states using the same controls as the focused spec.
export const workingTreeStates=[
  ['working tree default','#diff',[]],
  ['working tree expanded all','#file-2[aria-expanded=true]',['#expand-all']],
  ['working tree collapsed all','#file-0[aria-expanded=false]',['#collapse-all']],
  ['discard file confirmation','#file-confirm-0 .tree-confirm',['#discard-file-0']],
  ['new file deletion opt-in','#file-confirm-2 .tree-confirm',['#discard-file-2']],
  ['slice 5 unavailable actions','#discard-all-reason',[]],
  ['discard all confirmation (checkbox checked)','#discard-untracked:checked',['#discard-all','#discard-untracked']],
  ['discard undo strip','#undo-discard',['#discard-file-0','#confirm-discard']],
].map(([label,selector,buttons])=>[label,selector,async (ev,call)=>{
  if(selector==='#discard-all-reason')await mouseDemoEvent(ev,call,'Toggle slice 5 availability');
  for(const button of buttons){
    if(button==='#confirm-discard'){
      // A pointer click this soon is guarded; a deliberate keyboard confirmation is not.
      await focus(ev,button);
      await press(call,'Enter','Enter',13);
    } else await revealAndClick(ev,call,button);
  }
  await waitFor(ev,selector=>!!document.querySelector(selector)?.getClientRects().length,label,selector);
  await settleScroll(ev,selector);
}]);

export const stashRows='#stashes-list > .stash-row';

// Reach each stash audit state through the board's visible controls.
export const stashStates=demoEvent=>[
  ['stash composer','#stash-composer'],
  ['stash detail','#stash-detail'],
  ['stash drop confirmation','#stash-drop-confirm','#stash-drop'],
  ['stash conflict banner','#stash-conflicts','#stash-pop','Stash pop conflicts'],
  ['stash branch form','#stash-branch-form','#stash-branch'],
].map(([label,selector,button,event])=>[label,selector,async (ev,call)=>{
  if(selector==='#stash-composer')await mouseClick(ev,call,'#stash-open');
  else {
    if(event)await demoEvent(ev,event);
    await focus(ev,`${stashRows}:first-child > button.location`);
    await press(call,'Enter','Enter',13);
    if(button){
      await focus(ev,button);
      await press(call,'Enter','Enter',13);
    }
  }
  await waitFor(ev,selector=>!!document.querySelector(selector).getClientRects().length,label,selector);
  await settleScroll(ev,selector);
}]);

export async function revealAndClick(ev,call,selector){
  await ev(selector=>document.querySelector(selector).scrollIntoView({block:'nearest',inline:'nearest'}),selector);
  await mouseClick(ev,call,selector);
}

export async function mouseDemoEvent(ev,call,label){
  await mouseClick(ev,call,'#demo-events');
  const selector=await ev(label=>{
    const items=[...document.querySelectorAll('#demo-menu > [role=menuitem]')];
    const index=items.findIndex(item=>item.innerText.trim()===label&&item.getAttribute('aria-disabled')!=='true');
    if(index<0)throw Error(`Demo event is not available: ${label}`);
    return `#demo-menu > :nth-child(${index+1})`;
  },label);
  await revealAndClick(ev,call,selector);
}

export const waitForServerLoad=ev=>waitFor(ev,()=>{
  const results=document.querySelector('#server-results');
  return results.getAttribute('aria-busy')==='false'&&!!results.getClientRects().length&&!!results.querySelector('.server-row');
},'the loaded server list');

export async function openServerView(ev,call,view,item){
  await mouseClick(ev,call,`#view-${view}`);
  await waitForServerLoad(ev);
  if(item!==undefined)await revealAndClick(ev,call,`#${view==='branches'?'branch':'server'}-item-${item}`);
}

export async function activateServerControl(ev,call,selector,key='Enter'){
  await focus(ev,selector);
  assert.ok(await ev(selector=>document.activeElement.matches(selector),selector),`${selector} must take keyboard focus`);
  await press(call,key,key==='Enter'?'Enter':'Space',key==='Enter'?13:32);
}

export async function controlAX(call,selector){
  const {root}=await call('DOM.getDocument');
  const {nodeId}=await call('DOM.querySelector',{nodeId:root.nodeId,selector});
  assert.ok(nodeId,selector);
  const {nodes:[node]}=await call('Accessibility.getPartialAXTree',{nodeId,fetchRelatives:false});
  assert.ok(node&&!node.ignored,`${selector} is exposed in the accessibility tree`);
  return {role:node.role.value,name:node.name?.value,description:node.description?.value,
    disabled:node.properties?.find(({name})=>name==='disabled')?.value.value===true};
}

// Common public setup for the focused spec and the state audits.
export const serverPictureStates=[
  ['server view PRs list+detail','#server-item-title',async(ev,call)=>{
    await mouseClick(ev,call,'#view-pulls');await waitForServerLoad(ev);
    await mouseClick(ev,call,'#server-item-38');
  }],
  ['server view issues','#server-item-title',async(ev,call)=>{
    await mouseClick(ev,call,'#view-issues');await waitForServerLoad(ev);
    await mouseClick(ev,call,'#server-item-40');
  }],
  ...[
    ['rate limited','#server-refresh:disabled','rate limited'],
    ['no permission','#server-message a','no permission'],
    ['loading','#server-results[aria-busy=true] #server-skeleton','slow response'],
  ].map(([label,selector,event])=>[`server view ${label}`,selector,async(ev,call)=>{
    await mouseClick(ev,call,'#view-pulls');await waitForServerLoad(ev);
    await mouseDemoEvent(ev,call,`Server: ${event}`);
  }]),
  ['avatars photo+monogram in history','#revisions',async ev=>{
    assert.ok(await ev(()=>document.querySelector('#revisions .profile-avatar img')?.checkVisibility()&&
      [...document.querySelectorAll('#revisions .profile-avatar:not(:has(img))')].some(el=>el.checkVisibility())),
    'history shows a photo and a monogram');
  }],
  ['pictures hidden','#revisions',async(ev,call)=>{
    await mouseDemoEvent(ev,call,'Pictures: hide');
    assert.ok(await ev(()=>!document.querySelector('#revisions .profile-avatar')?.checkVisibility()),'pictures are hidden');
  }],
];

// Public setups shared by all five audits. These are separate from the legacy
// server/picture states so their established audit matrix stays intact.
export const serverActionStates=[
  ['Your access open','#server-access[open] > summary','pulls',36,'#server-access > summary'],
  ['PR merge panel','#server-action-heading','pulls',36,'#server-pr-merge'],
  ['PR review panel','#server-action-heading','pulls',36,'#server-pr-requestChanges'],
  ['PR close panel','#server-action-heading','pulls',36,'#server-pr-close'],
  ['PR denied reasons','#server-pr-merge[aria-disabled=true]','pulls',38],
  ['Issue comment panel','#server-action-comment','issues',39,'#server-issue-comment'],
  ['Issue close panel','#server-action-reason','issues',39,'#server-issue-close'],
  ['Issue denied reasons','#server-issue-close[aria-disabled=true]','issues',39],
  ['Branches list','#branch-item-0','branches'],
  ['Branch delete panel','#branch-review-heading','branches',null,'#branch-2-delete'],
  ['Branch bulk review','#branch-review-heading','branches',null,'#branch-bulk'],
  ['Branch Restore strip','#branch-restore','branches',null,'#branch-5-delete',true],
].map(([label,selector,view,item,trigger,remove])=>[label,selector,async(ev,call)=>{
  await openServerView(ev,call,view,item??undefined);
  if(label==='Branch delete panel')await waitFor(ev,()=>document.querySelector('#server-list li[data-branch="2"] [aria-busy=false]'),
    'ahead/behind counts before branch review');
  if(label==='Issue denied reasons')await mouseDemoEvent(ev,call,'Server: role downgraded to read');
  if(trigger)await revealAndClick(ev,call,trigger);
  if(remove)await activateServerControl(ev,call,'#branch-confirm');
  await waitFor(ev,selector=>document.querySelector(selector)?.checkVisibility(),label,selector);
}]);

// Compare controls in document coordinates before scrolling, and reveal every
// control before testing clipping so off-screen content in a scroll pane is valid.
export const renderedControlIssues=(ev,selector,{minSize=0,clipping=false}={})=>ev((selector,minSize,clipping)=>{
  const root=document.querySelector(selector);
  if(!root?.checkVisibility())throw Error(`No rendered layout root: ${selector}`);
  const name=el=>el.id?`#${el.id}`:`${el.localName} ${el.innerText.trim().replace(/\s+/g,' ').slice(0,55)}`;
  const intersects=(a,b)=>Math.max(a.left,b.left)<Math.min(a.right,b.right)-.5&&Math.max(a.top,b.top)<Math.min(a.bottom,b.bottom)-.5;
  const actions=[...root.querySelectorAll('button,a[href],input,select,textarea,summary,[tabindex],label:has(input[role=switch])')]
    .filter(el=>el.checkVisibility({opacityProperty:true,visibilityProperty:true})&&
      !el.matches('input[role=switch][type=checkbox],.server-body input:disabled'));
  const visibleBox=(el,rect)=>{
    const area={left:Math.max(0,rect.left),top:Math.max(0,rect.top),right:Math.min(innerWidth,rect.right),bottom:Math.min(innerHeight,rect.bottom)};
    for(let p=el.parentElement;p;p=p.parentElement){
      const css=getComputedStyle(p), bounds=p.getBoundingClientRect();
      if(css.overflowX!=='visible'){area.left=Math.max(area.left,bounds.left);area.right=Math.min(area.right,bounds.right);}
      if(css.overflowY!=='visible'){area.top=Math.max(area.top,bounds.top);area.bottom=Math.min(area.bottom,bounds.bottom);}
    }
    return area;
  };
  const boxes=actions.map(el=>{
    const rect=el.getBoundingClientRect();return [el,rect,visibleBox(el,rect)];
  });
  const problems=[];
  if(document.documentElement.scrollWidth>innerWidth)problems.push(`Page scroll width ${document.documentElement.scrollWidth} exceeds ${innerWidth}`);
  for(const [index,[el,rect,visible]] of boxes.entries()){
    if(rect.width<minSize-.5||rect.height<minSize-.5)problems.push(`${name(el)}: ${rect.width}×${rect.height} below ${minSize}px`);
    for(const [other,,bounds] of boxes.slice(index+1)){
      if(!el.contains(other)&&!other.contains(el)&&intersects(visible,bounds))problems.push(`${name(el)} overlaps ${name(other)}`);
    }
  }
  for(const el of [root,...root.querySelectorAll('*')]){
    if(el.checkVisibility()&&el.clientWidth>0&&el.scrollWidth>el.clientWidth+1&&['auto','scroll'].includes(getComputedStyle(el).overflowX)){
      problems.push(`${name(el)}: horizontal scroll ${el.scrollWidth} > ${el.clientWidth}`);
    }
  }
  if(clipping)for(const el of actions){
    el.scrollIntoView({block:'nearest',inline:'nearest',behavior:'instant'});
    const r=el.getBoundingClientRect();
    if(r.left<-.5||r.top<-.5||r.right>innerWidth+.5||r.bottom>innerHeight+.5)problems.push(`${name(el)} clips at viewport`);
    for(let p=el.parentElement;p;p=p.parentElement){
      const rect=p.getBoundingClientRect(), css=getComputedStyle(p), left=rect.left+p.clientLeft, top=rect.top+p.clientTop;
      // clientWidth/Height and scroll offsets are integer pixels; use a one-pixel
      // tolerance when comparing them to fractional layout coordinates.
      if((css.overflowX!=='visible'&&(r.left<left-1||r.right>left+p.clientWidth+1))||
        (css.overflowY!=='visible'&&(r.top<top-1||r.bottom>top+p.clientHeight+1))){
        problems.push(`${name(el)} clipped by ${name(p)}: [${r.left}, ${r.top}, ${r.right}, ${r.bottom}] outside [${left}, ${top}, ${left+p.clientWidth}, ${top+p.clientHeight}]`);
      }
    }
  }
  return problems;
},selector,minSize,clipping);

export async function activateBranchPR(ev,call,branch){
  const menuButton=`#ref-tree button[aria-label="Visibility options for ${branch}"]`;
  await ev(selector=>document.querySelector(selector).scrollIntoView({block:'nearest'}),menuButton);
  await mouseClick(ev,call,menuButton);
  const action=await ev(()=>{
    const items=[...document.querySelectorAll('#ref-menu [role=menuitem]')];
    const i=items.findIndex(item=>item.getClientRects().length&&!item.matches(':disabled,[aria-disabled=true]')&&item.innerText.trim()==='Create pull request…');
    if(i<0)throw Error(`No enabled Create pull request… action in menu: ${items.map(item=>item.innerText).join(' | ')}`);
    return `#ref-menu [role=menuitem]:nth-child(${i+1})`;
  });
  await mouseClick(ev,call,action);
}

export const prVisualEditor='#pr-preview[contenteditable="true"][role="textbox"][aria-label="Description (visual editor)"]';
export const prMarkdownEditor='#pr-body';
export const prFormatControl=format=>`#pr-formatting [data-format="${format}"]`;
export const prFormatOrder=[
  ...['bold','italic','strikeThrough','code','link'].map(prFormatControl),'#pr-heading-format',
  ...['insertUnorderedList','insertOrderedList','task','quote','fence'].map(prFormatControl),
];

export const waitForPRTemplate=ev=>waitFor(ev,(editor,body)=>
  Boolean(document.querySelector(editor)?.checkVisibility()&&document.querySelector(body).value.startsWith('##')),
  'the pull request template in the Visual description',prVisualEditor,prMarkdownEditor);

export const readDescriptionMarkdown=ev=>ev(selector=>document.querySelector(selector).value,prMarkdownEditor);

export async function switchDescriptionMode(ev,call,mode){
  assert.ok(['visual','markdown'].includes(mode),`Unknown description mode: ${mode}`);
  const editor=mode==='visual'?prVisualEditor:prMarkdownEditor;
  if(await ev(selector=>document.querySelector(selector).checkVisibility(),editor))return;
  await revealAndClick(ev,call,mode==='visual'?'#pr-preview-mode':'#pr-write');
  await waitFor(ev,selector=>document.activeElement.matches(selector)&&document.activeElement.checkVisibility(),
    `focus in the ${mode} description`,editor);
}

export async function setDescriptionMarkdown(ev,call,text,mode='visual'){
  await switchDescriptionMode(ev,call,'markdown');
  await typeText(ev,call,prMarkdownEditor,text);
  assert.ok(await ev((selector,text)=>document.querySelector(selector).value===text,prMarkdownEditor,text),
    `Expected the complete typed Markdown (${text.length} code units)`);
  await switchDescriptionMode(ev,call,mode);
}

export const prRefusedStatus='#pr-preview + .pr-edit-status';
export const prRefusedMessage='The selection includes a template note or a Markdown-only block. Switch to Markdown to edit it.';
export const prEditorStateLabels={markdown:'PR Markdown editor',link:'PR Visual link form open',refused:'PR Visual edit refused'};

// Set only the endpoints; the attempted edit goes through Chrome's input pipeline.
export const selectAcrossProtectedBlock=ev=>ev(()=>{
  const editor=document.querySelector('#pr-preview');
  editor.focus();
  const range=document.createRange();
  const textNode=block=>[...block.childNodes].find(node=>node.nodeType===Node.TEXT_NODE&&node.length>0);
  range.setStart(textNode(editor.firstElementChild),1);
  range.setEnd(textNode(editor.lastElementChild),1);
  const selection=getSelection();
  selection.removeAllRanges();selection.addRange(range);
});

// Each audit starts with a fresh board and reaches the PR state through public controls.
export const pullRequestStates=demoEvent=>[
  ['PR form with template',prVisualEditor],
  ['PR Visual description rendered','#pr-preview .pr-note','#pr-preview h2:first-child'],
  [prEditorStateLabels.markdown,prMarkdownEditor,'#pr-write'],
  [prEditorStateLabels.link,'#pr-link-tools',prFormatControl('link')],
  [prEditorStateLabels.refused,prRefusedStatus],
  ['PR request details open','#pr-request-section[open] #pr-request','#pr-request-label'],
  ['PR permission denied','#pr-failure-settings a','#pr-submit','Pull request: permission denied'],
  ['PR push rejected','#pr-failure','#pr-submit','Pull request: push rejected'],
  ['PR existing card','#pr-card'],
  ['PR Gitea enabled form','#pr-submit:not(:disabled,[aria-disabled=true])',null,null,'chore/request-tracing'],
  ['PR partial failure card','#pr-card-note','#pr-submit','Pull request: reviewers failed'],
  ['PR template unreadable','#pr-template-unreadable',null,'Template unreadable'],
].map(([label,selector,button,event,branch])=>[label,selector,async (ev,call)=>{
  if(event)await demoEvent(ev,event);
  if(selector==='#pr-card'){
    await mouseClick(ev,call,'#repo-tab-1');
    await press(call,'p','KeyP',80,3);
  } else if(branch){
    await mouseClick(ev,call,'#repo-tab-1');
    await activateBranchPR(ev,call,branch);
    await waitForPRTemplate(ev);
  } else {
    await mouseClick(ev,call,'#pr-open');
    await waitForPRTemplate(ev);
    if(button)await revealAndClick(ev,call,button);
  }
  if(label===prEditorStateLabels.refused){
    await setDescriptionMarkdown(ev,call,'One\n\n<!-- note -->\n\nTwo');
    await selectAcrossProtectedBlock(ev);
    await press(call,'b','KeyB',66,2);
    assert.equal(await ev(selector=>document.querySelector(`${selector} > span`).innerText,selector),prRefusedMessage);
  }
  await waitFor(ev,selector=>!!document.querySelector(selector)?.getClientRects().length,label,selector);
  await settleScroll(ev,selector);
}]);

export function shownCount(text,label){
  const match=String(text).match(new RegExp(`^(\\d+) ${label}s?\\b`));
  assert.ok(match,`Expected a ${label} count, got ${JSON.stringify(text)}`);
  return Number(match[1]);
}

export const withHidden=(baseline,hidden)=>`${baseline} · ${hidden} hidden`;

// Compare commit IDs reached through the actual history filter, not fixture totals.
export async function exclusiveCommits(ev,ref){
  return ev(ref=>{
    const filter=document.querySelector('#history-filter');
    const before=filter.value;
    const commitsFor=key=>{
      filter.value=key;
      filter.dispatchEvent(new Event('change',{bubbles:true}));
      return [...document.querySelectorAll('#revisions li .revision-meta code')].map(code=>code.textContent);
    };
    const keys=[...filter.options].map(option=>option.value).filter(Boolean);
    const own=commitsFor(ref);
    const others=new Set(keys.filter(key=>key!==ref).flatMap(commitsFor));
    commitsFor(before);
    return own.filter(sha=>!others.has(sha));
  },ref);
}
