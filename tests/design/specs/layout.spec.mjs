import assert from 'node:assert/strict';
import {inChrome} from '../lib/browser.mjs';
import {boardFiles,boardURL,click,commitComposerStates,enter,prEditorStateLabels,pullRequestStates,renderedControlIssues,serverPictureStates,stashStates,waitFor,workingTreeStates} from '../lib/helpers.mjs';
import {serverActionStates} from './server-action-states.mjs';
import {demoEvent} from '../lib/demo-events.mjs';
import {assertServerLayout} from '../lib/server-actions.mjs';
import {emptyWorkbench,replaceResult,settingsOverlayStates,settingsOverlayThemes,workbenchOverlays} from '../lib/audit-states.mjs';

await inChrome(async ({open,size,ev,call,errors})=>{
  for(const [width,height] of [[900,640],[1024,640],[1280,720]]){
    await size(width,height);
    for(const file of boardFiles()){
      await open(boardURL(file));
      const [scroll,viewport]=await ev(()=>[document.documentElement.scrollWidth,innerWidth]);
      assert.ok(scroll<=viewport,`${file} at ${width} × ${height}: scroll width ${scroll} exceeds viewport ${viewport}`);
      console.log(`PASS: ${file} has no horizontal overflow at ${width} × ${height}`);
    }
  }
  await size(1024,640);
  const prStates=pullRequestStates(demoEvent);
  const narrowStates={
    '01-workbench.html':[
      ['Open','#open-repository-dialog',ev=>click(ev,'#open-repository')],
      ['Clone','#clone-repository-dialog',ev=>click(ev,'#clone-repository')],
      ['Clone host key','#clone-host-key-dialog',async ev=>{
        await click(ev,'#clone-repository');
        await enter(ev,'#clone-url','https://git.example.test/owner/layout-fixture.git');
        await enter(ev,'#clone-outcome','hostkey','change');
        await click(ev,'#clone-submit');
        await waitFor(ev,()=>document.querySelector('#clone-host-key-dialog').open,'the host key confirmation');
      }],
      ['empty Workbench','#repo-empty',emptyWorkbench],
      ...workbenchOverlays,
      ...commitComposerStates(demoEvent).map(([label,selector,action])=>[label,selector==='#commit-open'?'#commit-trigger':'#commit-composer',action]),
      ...stashStates(demoEvent),
      ...workingTreeStates.map(([label,,action])=>[label,'.inspector-scroll',action]),
      ...prStates.map(([label,,action])=>[label,'#pull-request',action]),
      ...serverPictureStates.map(([label,selector,action])=>[label,selector==='#revisions'?selector:'#server-browser',action]),
    ],
    '03-conflicts.html':[replaceResult],
  };
  for(const [file,states] of Object.entries(narrowStates))for(const [name,selector,action] of states){
    await open(boardURL(file));
    await action(ev,call);
    const geometry=await ev(selector=>{
      const area=document.querySelector(selector);
      const content=area.querySelector('.acquire-body,#commit-scroll,#pr-form:not([hidden]) #pr-scroll')??area;
      const {left,right,width}=area.getBoundingClientRect();
      return {left,right,width,scroll:document.documentElement.scrollWidth,viewport:innerWidth,
        contentScroll:content.scrollWidth,contentWidth:content.clientWidth};
    },selector);
    assert.ok(geometry.width>0&&geometry.left>=0&&geometry.right<=geometry.viewport&&geometry.scroll<=geometry.viewport&&geometry.contentScroll<=geometry.contentWidth,
      `${name} at 1024 × 640: ${JSON.stringify(geometry)}`);
    console.log(`PASS: ${name} has no horizontal overflow at 1024 × 640`);
  }
  for(const theme of settingsOverlayThemes)for(const [label,,action] of prStates.filter(([label])=>Object.values(prEditorStateLabels).includes(label))){
    await open(boardURL('01-workbench.html'),`?theme=${theme}`);await action(ev,call);
    const context=`${label} ${theme} at 1024 × 640`;
    assert.deepEqual(await renderedControlIssues(ev,'#pr-form',{minSize:24,clipping:true}),[],context);
    console.log(`PASS: ${context} has no clipped or overlapping controls`);
  }
  for(const [file,[label,action]] of Object.entries(settingsOverlayStates))for(const theme of settingsOverlayThemes){
    await open(boardURL(file),`?theme=${theme}`);
    const pageSize=()=>ev(()=>[document.documentElement.scrollWidth,document.documentElement.scrollHeight]);
    const before=await pageSize();
    const inside=await action(ev,call);
    const context=`${file} ${label} ${theme} at 1024 × 640`;
    assert.deepEqual(await pageSize(),before,`${context}: overlay must not add page overflow`);
    const geometry=await inside(()=>{
      const {x,y,right,bottom,width,height}=document.querySelector('#settings').getBoundingClientRect();
      return {x,y,right,bottom,width,height,viewport:[innerWidth,innerHeight],
        document:[document.documentElement.scrollWidth,document.documentElement.scrollHeight]};
    });
    const [width,height]=geometry.viewport;
    assert.ok(geometry.x>=0&&geometry.y>=0&&geometry.right<=width&&geometry.bottom<=height&&geometry.width>0&&geometry.height>0,
      `${context}: Settings does not fit: ${JSON.stringify(geometry)}`);
    assert.deepEqual(geometry.document,geometry.viewport,`${context}: no iframe page scrollbars`);
    assert.deepEqual(await renderedControlIssues(inside,'#settings',{clipping:true}),[],context);
    console.log(`PASS: ${context} fits with no clipped or overlapping controls`);
  }
  const serverFailures=[];
  for(const [width,height] of [[1440,900],[1024,640]]){
    await size(width,height);
    for(const theme of settingsOverlayThemes)for(const [label,,action] of serverActionStates){
      const context=`${label} ${theme} at ${width} × ${height}`;
      try {
        await open(boardURL('01-workbench.html'),`?theme=${theme}`);await action(ev,call);
        await assertServerLayout(ev,context);console.log(`PASS: ${context}`);
      } catch(error){serverFailures.push(`${context}: ${error.message}`);}
    }
  }
  assert.deepEqual(errors,[]);
  assert.deepEqual(serverFailures,[],'server action layout failures');
});
