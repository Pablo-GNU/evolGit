import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {fileURLToPath} from 'node:url';
import {AXE,axeScan} from '../lib/axe.mjs';
import {settingsOverlayStates,settingsOverlayThemes} from '../lib/audit-states.mjs';
import {inChrome} from '../lib/browser.mjs';
import {boardURL,dismissSettingsOverlay,frameEvaluator,mouseClick,renderedControlIssues,waitFor} from '../lib/helpers.mjs';

const host=process.argv[2]??fileURLToPath(new URL('./settings-sandbox-host.html',import.meta.url));
const settingsSource=readFileSync(new URL(boardURL('02-settings.html')),'utf8');
const viewports=[[1440,900],[1024,640]];
const hidden=()=>[...document.querySelectorAll('[hidden]')].filter(el=>el.getClientRects().length).map(el=>el.id||el.className||el.localName);
let auditRuns=0, incomplete=0;
const violations=[];

await inChrome(async ({open,size,ev,key,call,errors})=>{
  const load=async (source,srcdoc=false)=>{
    await open(host);
    await ev((source,srcdoc)=>{
      const frame=document.createElement('iframe');
      frame.setAttribute('sandbox','allow-scripts');
      frame.title='Sandboxed artboard';
      if(srcdoc)frame.srcdoc=source;
      else frame.src=source;
      document.body.append(frame);
    },source,srcdoc);
    const board=await frameEvaluator(ev,call,'iframe');
    assert.equal(await board(()=>window.origin),'null');
    return board;
  };
  const fit=async (inside,width,height)=>{
    const state=await inside(()=>{
      const dialog=document.querySelector('#settings');
      const {left,top,right,bottom,width,height}=dialog.getBoundingClientRect();
      return {box:[width,height],fits:dialog.checkVisibility()&&left>0&&top>0&&right<=innerWidth&&bottom<=innerHeight,
        scroll:[document.documentElement.scrollWidth,document.documentElement.scrollHeight]};
    });
    assert.ok(state.fits,JSON.stringify(state));
    assert.deepEqual(state.scroll,[width,height]);
    assert.deepEqual(await renderedControlIssues(inside,'#settings',{clipping:true}),[]);
    assert.deepEqual(await inside(hidden),[]);
    return state.box.join('×');
  };
  const audit=async (evaluate,label)=>{
    await evaluate(`()=>{${AXE}\n}`);
    const result=await evaluate(axeScan,true);
    auditRuns++;
    incomplete+=result.incomplete.length;
    for(const entry of result.violations)violations.push({label,...entry});
  };
  for(const [width,height] of viewports){
    await size(width,height);
    for(const [file,[,openOverlay]] of Object.entries(settingsOverlayStates)){
      const boxes=new Set();
      for(const theme of settingsOverlayThemes){
        const url=`${boardURL(file)}?theme=${theme}`;
        const board=await load(url);
        assert.equal(await board(()=>location.href),url);
        const inside=await openOverlay(board,call);
        assert.deepEqual(await inside(()=>[window.origin,location.href,location.search,location.hash]),['null','about:srcdoc','','']);
        await mouseClick(inside,call,'.category-rail [aria-controls=appearance]');
        assert.equal(await inside(()=>document.querySelector('#themes input:checked').value),theme);
        assert.equal(await inside(()=>document.getElementById('appearance').checkVisibility()),true);
        const overflow=await board(()=>document.documentElement.scrollWidth-innerWidth);
        assert.ok(overflow<=0,`host horizontal overflow: ${overflow}px`);
        assert.deepEqual(await board(hidden),[]);
        boxes.add(await fit(inside,width,height));
        await audit(board,`${file} ${width}×${height} ${theme} host`);
        await audit(inside,`${file} ${width}×${height} ${theme} srcdoc`);
        const next=theme==='latte'?'mocha':'latte';
        await mouseClick(inside,call,`label:has(> input[name=theme][value=${next}]) .preset-face`);
        await waitFor(board,next=>document.documentElement.dataset.theme===next,'live theme across opaque origins',next);
        await dismissSettingsOverlay(board,call,'#settings-link');
        assert.equal(await board(()=>location.href),url);
      }
      console.log(`PASS: opaque ${file} at ${width}×${height} (panel ${[...boxes].join(', ')}): 5 themes, live messages and focus return; 0 overlaps/clipping/horizontal overflow/rendered [hidden]`);
    }
    const standaloneSource=settingsSource.replace('<head>',`<head><base href="${boardURL('02-settings.html')}">`);
    const standalone=await load(standaloneSource,true);
    const state=await standalone(()=>{
      const dialog=document.querySelector('#settings');
      return [location.protocol,dialog.matches(':modal'),document.querySelectorAll('iframe').length,
        getComputedStyle(dialog,'::backdrop').backgroundColor,document.getElementById('appearance').checkVisibility()];
    });
    assert.deepEqual(state,['about:',true,0,'rgba(16, 18, 24, 0.3)',true]);
    const {frameTree}=await call('Page.getFrameTree',{},standalone.frameSessionId);
    const standaloneTree=standalone.frameSessionId?frameTree:frameTree.childFrames.find(({frame})=>frame.id===standalone.frameId);
    assert.equal(standaloneTree.frame.id,standalone.frameId);
    assert.ok(!standaloneTree.childFrames?.length);
    const {targetInfos}=await call('Target.getTargets');
    assert.ok(!targetInfos.some(target=>target.parentFrameId===standalone.frameId));
    const box=await fit(standalone,width,height);
    await mouseClick(standalone,call,'#close-settings');
    await key('Escape');
    for(const type of ['mousePressed','mouseReleased']){
      await call('Input.dispatchMouseEvent',{type,x:2,y:2,button:'left',clickCount:1});
    }
    assert.equal(await ev(()=>document.querySelector('iframe').hasAttribute('srcdoc')),true);
    assert.equal(await standalone(()=>document.querySelector('#settings').matches(':modal')),true);
    await mouseClick(standalone,call,'label:has(> input[name=theme][value=latte]) .preset-face');
    assert.equal(await standalone(()=>document.documentElement.dataset.theme),'latte');
    console.log(`PASS: opaque standalone srcdoc at ${width}×${height} (panel ${box}): dim backdrop, 0 nested frames, dialog usable after denied close navigation`);
  }
  assert.deepEqual(errors,[]);
});
console.log(`axe-core: ${auditRuns} document scans, ${violations.length} violations, ${incomplete} incomplete rule results`);
assert.deepEqual(violations,[]);
