import assert from 'node:assert/strict';
import {boardURL,controlAX,mouseClick,mouseDemoEvent,renderedControlIssues,revealAndClick,waitFor} from './helpers.mjs';
import {visible,visibleText} from './demo-events.mjs';
import {installLiveRegions} from './live-regions.mjs';

export const workbench=boardURL('01-workbench.html');
export const uncheckedPermission='Checked when you try';
export const readOnly='Your role on this repository is read-only';
export const pointerHint='Press again to confirm.';

export function serverScenarios({open,size,ev,errors}){
  const failures=[];
  return {
    async run(label,exercise,width=1440,height=900){
      try {
        await size(width,height);await open(workbench);await installLiveRegions(ev);
        await exercise();console.log(`PASS: ${label}`);
      } catch(error){failures.push(label);console.error(`FAIL: ${label}\n${error.stack}`);}
    },
    finish(){assert.deepEqual(errors,[],'browser errors');assert.deepEqual(failures,[],'failing scenarios');},
  };
}

export async function openRecentRepository(ev,call,name){
  await mouseClick(ev,call,'#open-repository');
  const index=await ev(name=>[...document.querySelectorAll('#recent-repositories li')]
    .findIndex(li=>li.querySelector('strong').innerText.trim()===name),name);
  assert.ok(index>=0,`Recent repository ${name}`);
  await revealAndClick(ev,call,`#recent-repositories li:nth-child(${index+1}) button`);
  assert.equal(await visibleText(ev,'#rail-repo'),name);
}

export const serverDemo=(ev,call,label)=>mouseDemoEvent(ev,call,`Server: ${label}`);

export const waitForVisibleText=(ev,selector,value)=>waitFor(ev,(selector,value)=>{
  const el=document.querySelector(selector);
  return el?.checkVisibility()&&el.innerText.replace(/\s+/g,' ').trim()===value;
},`${selector}: ${value}`,selector,value);

export async function assertServerAction(ev,call,selector,{name,disabled=false,reason}){
  assert.ok(await visible(ev,selector),`${selector} must render`);
  const dom=await ev(selector=>{
    const el=document.querySelector(selector);
    const ids=el.getAttribute('aria-describedby')?.split(/\s+/)??[];
    return {tabIndex:el.tabIndex,native:el.matches(':disabled'),disabled:el.getAttribute('aria-disabled')==='true',
      reasons:ids.map(id=>document.getElementById(id)).filter(el=>el?.checkVisibility()).map(el=>el.innerText)
        .join(' ').replace(/\s+/g,' ').trim()};
  },selector);
  assert.equal(dom.native,false,`${selector}: uses aria-disabled, not native disabled`);
  assert.equal(dom.tabIndex,0,`${selector}: remains in the Tab order`);
  assert.equal(dom.disabled,disabled,`${selector}: aria-disabled`);
  const ax=await controlAX(call,selector);
  assert.equal(ax.role,'button',selector);
  assert.equal(ax.name,name,selector);
  assert.equal(ax.disabled,disabled,`${selector}: accessibility-tree disabled state`);
  for(const [kind,text] of [['visible linked reason',dom.reasons],['accessibility-tree description',ax.description?.replace(/\s+/g,' ').trim()??'']]){
    if(reason instanceof RegExp)assert.match(text,reason,`${selector}: ${kind}`);
    else assert.equal(text,reason??'',`${selector}: ${kind}`);
  }
}

export async function assertServerLayout(ev,label){
  const state=await ev(()=>{
    const visible=el=>el.checkVisibility();
    const panes=[...document.querySelectorAll('#server-browser .server-pane')].filter(visible);
    return {
      hidden:[...document.querySelectorAll('[hidden]')].filter(visible).map(el=>el.id||el.localName),
      panes:panes.map(pane=>({id:pane.id,regions:[pane,...pane.querySelectorAll('*')].filter(el=>
        visible(el)&&!el.matches('input,select,textarea')&&['scroll','auto'].includes(getComputedStyle(el).overflowY)&&el.clientHeight>0).map(el=>el.id||el.localName),
        width:pane.clientWidth,scroll:pane.scrollWidth})),
    };
  });
  assert.deepEqual(state.hidden,[],`${label}: no rendered [hidden] elements`);
  assert.ok(state.panes.length,`${label}: a pane renders`);
  for(const {id,regions,width,scroll} of state.panes){
    assert.equal(regions.length,1,`${label}: ${id} scroll regions: ${regions.join(', ')}`);
    assert.ok(width>0,`${label}: ${id} width`);
    assert.equal(scroll,width,`${label}: ${id} horizontal overflow`);
  }
  assert.deepEqual(await renderedControlIssues(ev,'#server-browser',{minSize:24,clipping:true}),[],`${label}: control geometry`);
}
