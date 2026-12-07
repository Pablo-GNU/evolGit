import assert from 'node:assert/strict';
import {AXE,axeScan} from '../lib/axe.mjs';
import {inChrome} from '../lib/browser.mjs';
import {boardURL,commitComposerStates,prEditorStateLabels,pullRequestStates,stashStates,wait,workingTreeStates} from '../lib/helpers.mjs';
import {demoEvent} from '../lib/demo-events.mjs';
import {conflictStates,connectionSettingsStates,serverPictureAudits,settingsOverlayStates,settingsStates,workbenchStates} from '../lib/audit-states.mjs';
import {serverActionAudits} from './server-action-states.mjs';
const themes=['evolgit','latte','frappe','macchiato','mocha'];
const prAudits=pullRequestStates(demoEvent).map(([label,,action])=>[label,action]);
const editorAudits=prAudits.filter(([label])=>Object.values(prEditorStateLabels).includes(label));
const workingTreeAudits=workingTreeStates.map(([label,,action])=>[label,action]);
const click=sel=>`()=>document.querySelector(${JSON.stringify(sel)}).click()`;
const settingsSections=['general','appearance','keyboard','diff-merge','git','accounts','ssh-environments','notifications','about'];
const states={
  '01-workbench.html':[
    ['default',`()=>{}`],
    ['notifications list',click('#notifications-button')],
    ['notification detail',`()=>{document.querySelector('#notifications-button').click();document.querySelector('#notification-feed .notification-row').click();}`],
    ['palette',click('#open-palette')],
    ['ref menu',`()=>{const b=[...document.querySelectorAll('#ref-tree button[data-ref]')].find(x=>x.getAttribute('data-ref')==='Local branches/release/1.8');const r=b.getBoundingClientRect();b.dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,button:2,buttons:2,clientX:r.left+30,clientY:r.top+10}));}`],
    ['one branch hidden',`()=>{const b=[...document.querySelectorAll('#ref-tree button[data-ref]')].find(x=>x.getAttribute('data-ref')==='Local branches/feature/offline-sync');const r=b.getBoundingClientRect();b.dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,button:2,buttons:2,clientX:r.left+30,clientY:r.top+10}));setTimeout(()=>[...document.querySelectorAll('#ref-menu [role=menuitem]')].find(i=>/^Hide branch/.test(i.textContent)).click(),50);}`],
    ['split diff',click('#split-view')],
    ...workbenchStates,
    settingsOverlayStates['01-workbench.html'],
    ...commitComposerStates(demoEvent).map(([label,,action])=>[label,action]),
    ...stashStates(demoEvent).map(([label,,action])=>[label,action]),
    ...workingTreeAudits,
    ...serverPictureAudits,
    ...serverActionAudits,
    ...prAudits,
  ],
  '02-settings.html':[
    ...settingsSections.map(id=>[`section ${id}`,`()=>document.querySelector('.category-rail [aria-controls=${id}]').click()`]),
    ...settingsStates,
  ],
  '03-conflicts.html':[
    ['default',`()=>{}`],
    ['ours chosen',click('#result-actions [data-choice=ours]')],
    ['base view',`()=>document.querySelector('.center-switch [data-view=base]').click()`],
    ...conflictStates,
    settingsOverlayStates['03-conflicts.html'],
  ],
  '04-notifications.html':[
    ['default',`()=>{}`],
    ['row selected',`()=>{const el=[...document.querySelectorAll('#inbox [data-state]')].find(e=>e.getClientRects().length&&e.closest('[data-id=course]'));(el.closest('button,[role=option],li,tr')||el).click();}`],
    ['no-run row',`()=>{const el=[...document.querySelectorAll('#inbox [data-state]')].find(e=>e.getClientRects().length&&e.closest('[data-id=browser]'));(el.closest('button,[role=option],li,tr')||el).click();}`],
    ['offline demo',click('#offline')],
    settingsOverlayStates['04-notifications.html']
  ]
};
const results=[];
await inChrome(async ({open,size,ev,call,errors})=> {
  await size(1440,900);
  for(const [file,list] of Object.entries(states)){
    for(const [index,theme] of themes.entries()){
      // Preserve the established audit matrix; exercise the new states in every theme.
      for(const state of index<2?list:list.filter(state=>workingTreeAudits.includes(state)||connectionSettingsStates.includes(state)||serverPictureAudits.includes(state)||serverActionAudits.includes(state)||editorAudits.includes(state)||state===settingsOverlayStates[file])){
        const [label,fn]=state;
        const overlay=state===settingsOverlayStates[file];
        await open(boardURL(file),`?theme=${theme}`);
        await ev(`()=>{window.evolgitTheme.apply(${JSON.stringify(theme)})}`);
        const {exceptionDetails}=await call('Runtime.evaluate',{expression:AXE});
        assert.ok(!exceptionDetails,`axe-core injection failed: ${JSON.stringify(exceptionDetails)}`);
        const inside=typeof fn==='string'?await ev(`(${fn})`):await fn(ev,call);
        await wait(ev,250);
        results.push({file,theme,state:label,...await ev(axeScan,overlay,editorAudits.includes(state),serverActionAudits.includes(state))});
        if(overlay){
          assert.equal(await inside(()=>document.documentElement.dataset.theme),theme);
          await inside(`()=>{${AXE}\n}`);
          results.push({file,theme,state:`${label} iframe`,...await inside(axeScan,true)});
        }
      }
    }
    console.log('Audited',file);
  }
  assert.deepEqual(errors,[]);
});
const group=new Map();
for(const r of results)for(const v of r.violations){const k=`${r.file} | ${v.id} (${v.impact})`;const g=group.get(k)??{help:v.help,states:new Set(),nodes:0,sample:v.targets[0]};g.states.add(`${r.state}/${r.theme}`);g.nodes=Math.max(g.nodes,v.nodes);group.set(k,g);}
console.log(`runs: ${results.length} | violating runs: ${results.filter(r=>r.violations.length).length}`);
for(const [k,g] of group)console.log(`\n${k}: ${g.help}\n  worst-case nodes: ${g.nodes}; in ${g.states.size} runs, e.g. ${[...g.states].slice(0,3).join(', ')}\n  sample: ${g.sample}`);
const inc=new Map();for(const r of results)for(const v of r.incomplete)inc.set(`${r.file} | ${v.id}`,(inc.get(`${r.file} | ${v.id}`)??0)+v.nodes);
console.log('\nneeds review (incomplete):',JSON.stringify([...inc.entries()].slice(0,20)));
assert.equal(group.size,0,'axe-core found violations (see rules, states and sample selectors above)');
console.log(`PASS: axe-core found no violations in ${results.length} board/state/theme combinations`);
