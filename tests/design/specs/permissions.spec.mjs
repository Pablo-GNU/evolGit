import assert from 'node:assert/strict';
import {inChrome} from '../lib/browser.mjs';
import {AXE,axeScan} from '../lib/axe.mjs';
import {controlAX,openServerView,press,revealAndClick,typeText,waitFor} from '../lib/helpers.mjs';
import {visible,visibleText} from '../lib/demo-events.mjs';
import {assertPoliteAnnouncements,clearLiveRegions,readLiveRegions} from '../lib/live-regions.mjs';
import {openRecentRepository,readOnly,serverScenarios,uncheckedPermission,workbench} from '../lib/server-actions.mjs';
import {permissionRows} from './permission-rows.mjs';

const dialog='#permissions-dialog', opener='#open-permissions', close='#close-permissions';
const themes=['evolgit','latte','frappe','macchiato','mocha'];
const areas=['Repository','Pull requests','Issues','Branches'];

await inChrome(async chrome=>{
  const {ev,call,open}=chrome, {run,finish}=serverScenarios(chrome);
  const click=selector=>revealAndClick(ev,call,selector);
  const view=(name,n)=>openServerView(ev,call,name,n);
  const shown=selector=>visible(ev,selector);
  const text=selector=>visibleText(ev,selector);
  const key=(key,code,id,mods)=>press(call,key,code,id,mods);
  const focus=selector=>waitFor(ev,s=>document.activeElement.matches(s),`focus on ${selector}`,selector);
  const row=async(area,name)=>{
    const found=(await permissionRows(ev,area)).find(row=>row.name===name);
    assert.ok(found,`${area}: ${name}`);
    return found;
  };
  const palette=async(label,fromModal=false)=>{
    if(fromModal)await key('p','KeyP',80,2);
    else await click('#open-palette');
    await typeText(ev,call,'#command-query',label);
    assert.equal(await text('#command-0 strong'),label);
    await key('ArrowDown','ArrowDown',40);await key('Enter','Enter',13);
  };
  const absent=async()=>{
    assert.equal(await ev(()=>document.querySelector('#server-access,#server-role,#server-access-list')===null),true);
    assert.doesNotMatch(await text('body'),/Your access/i);
  };
  for(const [width,height] of [[1440,900],[1024,640]])await run(`Permissions follows the four tabs at ${width}×${height} and uses outline control styling`,async()=>{
    await view('pulls',38);
    const layout=await ev(()=>{
      const button=document.querySelector('#open-permissions'), tabs=document.querySelector('#repository-views');
      const sample=document.querySelector('#server-refresh'), p=button.getBoundingClientRect(), t=tabs.getBoundingClientRect();
      const style=el=>{const css=getComputedStyle(el);return [css.fontFamily,css.fontSize,css.borderStyle,css.borderColor,css.borderRadius,css.backgroundColor];};
      return {sameRow:p.left>=t.right&&p.top<t.bottom&&p.bottom>t.top,last:tabs.nextElementSibling===button&&button===button.parentElement.lastElementChild,
        rightGap:button.parentElement.getBoundingClientRect().right-p.right,width:p.width,height:p.height,style:style(button),sample:style(sample),
        hasPopup:button.getAttribute('aria-haspopup'),controls:button.getAttribute('aria-controls')};
    });
    assert.ok(layout.last&&layout.sameRow,JSON.stringify(layout));assert.ok(layout.rightGap>=0&&layout.rightGap<=12,JSON.stringify(layout));
    assert.ok(layout.width>=24&&layout.height>=24);assert.deepEqual(layout.style,layout.sample);
    assert.deepEqual([layout.hasPopup,layout.controls],['dialog','permissions-dialog']);
    assert.deepEqual(await controlAX(call,opener),{role:'button',name:'Permissions',description:undefined,disabled:false});
    await absent();await view('issues');await absent();await view('branches');await absent();
  },width,height);

  await run('native modal, four named tables, role, statuses, focus trap and dismissal',async()=>{
    assert.equal(await shown(dialog),false);
    await click(opener);assert.ok(await ev(()=>document.querySelector('#permissions-dialog').matches('dialog:modal[open]')));
    assert.equal(await text('#permissions-title'),'Permissions');
    assert.equal((await controlAX(call,dialog)).role,'dialog');assert.equal((await controlAX(call,dialog)).name,'Permissions');
    assert.equal(await text('.permissions-role'),'Write');
    assert.match(await text('.permissions-checked'),/^Last checked: Based on \d+ answers? from the server and \d+ not yet tried$/);
    const structure=await ev(()=>[...document.querySelectorAll('#permissions-dialog section')].map(section=>{
      const table=section.querySelector('table');
      return [section.querySelector('h3').innerText,table.getAttribute('aria-label'),[...table.tHead.rows[0].cells].map(th=>[th.scope,th.innerText]),
        [...table.tBodies[0].rows].every(tr=>tr.cells.length===3&&tr.cells[0].scope==='row')];
    }));
    assert.deepEqual(structure,areas.map(area=>[area,`${area} permissions`,['Permission','State','Reason'].map(name=>['col',name]),true]));
    for(const area of areas)assert.equal((await controlAX(call,`table[aria-label="${area} permissions"]`)).role,'table');
    await focus(close);await key('Tab','Tab',9);await focus('.permissions-body');
    await key('Tab','Tab',9);await focus(close);await key('Tab','Tab',9,8);await focus('.permissions-body');
    await key('Escape','Escape',27);assert.equal(await shown(dialog),false);await focus(opener);
    await palette('Permissions…');await focus(close);assert.equal(await shown(dialog),true);
    for(const type of ['mousePressed','mouseReleased'])await call('Input.dispatchMouseEvent',{type,button:'left',clickCount:1,x:4,y:4});
    await waitFor(ev,()=>!document.querySelector('#permissions-dialog').open,'backdrop dismisses Permissions');await focus(opener);
    await click(opener);await click(close);assert.equal(await shown(dialog),false);await focus(opener);
  });

  await run('item-specific permission reasons match the control and rendered accessible description',async()=>{
    for(const [name,n,area,checks] of [
      ['pulls',38,'Pull requests',[['Merge','#server-pr-merge','Denied'],['Approve','#server-pr-approve','Unknown · checked when you try']]],
      ['issues',39,'Issues',[['Create','#issue-open','Unknown · checked when you try'],['Comment','#server-issue-comment','Unknown · checked when you try']]],
      ['branches',0,'Branches',[['Delete branch','#branch-detail-0-delete','Denied']]],
    ]){
      await view(name,n);
      const reasons=[];
      for(const [label,control,state] of checks){
        const reason=await text(`${control}-reason`);
        assert.ok(reason,label);assert.equal((await controlAX(call,control)).description,reason,label);
        reasons.push([label,state,reason]);
      }
      await click(opener);
      for(const [label,state,reason] of reasons)assert.deepEqual(await row(area,label),{name:label,state,reason,icon:state==='Denied'?'#i-alert':'#i-info'});
      const {nodes}=await call('Accessibility.getFullAXTree');
      for(const [label,,reason] of reasons)assert.ok(nodes.some(n=>!n.ignored&&n.role?.value==='cell'&&n.name?.value===reason),`${label}: Reason cell in AX tree`);
      await click(close);
    }
  });

  await run('Demo changes update the already-open modal and do not leak across repositories',async()=>{
    await view('pulls',36);await click(opener);
    assert.match(await text('.permissions-connection'),/evolcampus-web · GitHub/);
    assert.equal((await row('Pull requests','Merge')).state,'Granted');
    await clearLiveRegions(ev);await palette('Demo: Server: role downgraded to read',true);
    assert.ok(await shown(dialog));await focus(close);assert.equal(await text('.permissions-role'),'Read');
    assert.deepEqual(await row('Pull requests','Merge'),{name:'Merge',state:'Denied',reason:readOnly,icon:'#i-alert'});
    assertPoliteAnnouncements(await readLiveRegions(ev),[readOnly],'role updated while modal remains open');
    await click(close);await click('#repo-tab-1');await view('pulls',41);await click(opener);
    assert.match(await text('.permissions-connection'),/evolcampus-api · Gitea/);assert.equal(await text('.permissions-role'),'Write');
    assert.equal((await row('Pull requests','Approve')).reason,'You cannot approve your own pull request');
    assert.equal((await row('Pull requests','Comment')).reason,uncheckedPermission);
    await click(close);await click('#repo-tab-0');await click(opener);assert.equal(await text('.permissions-role'),'Read');
  });

  await run('later-opened Read repository and repository without a provider get distinct permission views',async()=>{
    await openRecentRepository(ev,call,'evolcampus-infra');await view('branches',2);await click(opener);
    assert.equal(await text('.permissions-role'),'Read');assert.equal((await row('Branches','View branches')).state,'Granted');
    assert.equal((await row('Branches','Delete branch')).reason,readOnly);
    assert.equal((await row('Issues','Set labels, assignees and milestone')).state,'Denied');
    await click(close);await openRecentRepository(ev,call,'evolcampus-docs');await click(opener);
    assert.equal(await text('.permissions-connection'),'evolcampus-docs');assert.equal(await shown('.permissions-role'),false);
    assert.equal(await text('.permissions-checked'),'No connection: nothing to check');
    assert.equal(await text('.permissions-body'),'No provider for origin');assert.deepEqual(await permissionRows(ev),[]);
  });

  for(const theme of themes)await run(`axe: Permissions dialog in ${theme}`,async()=>{
    await open(workbench,`?theme=${theme}`);await view('pulls',38);await click(opener);
    assert.equal(await ev(()=>document.documentElement.dataset.theme),theme);assert.ok(await shown(dialog));
    await ev(`()=>{${AXE}\n}`);
    assert.deepEqual((await ev(axeScan,false,false,true)).violations,[],theme);
  });
  finish();
});
