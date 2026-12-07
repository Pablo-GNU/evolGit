import assert from 'node:assert/strict';
import {inChrome} from '../lib/browser.mjs';
import {boardURL,commitComposerStates,pullRequestStates,stashStates,wait,workingTreeStates} from '../lib/helpers.mjs';
import {demoEvent} from '../lib/demo-events.mjs';
import {conflictStates,serverPictureAudits,settingsOverlayStates,settingsStates,workbenchStates} from '../lib/audit-states.mjs';
import {serverActionAudits} from './server-action-states.mjs';

const pageStates=states=>states.map(([label,action,arg])=>[label,ev=>ev(action,arg)]);

const scan=()=>{
  const canvas=document.createElement('canvas');canvas.width=canvas.height=1;
  const ctx=canvas.getContext('2d',{willReadFrequently:true});
  const colors=new Map(),backgrounds=new Map();
  const rgba=color=>{
    if(!colors.has(color)){
      ctx.clearRect(0,0,1,1);ctx.fillStyle=color;ctx.fillRect(0,0,1,1);
      colors.set(color,[...ctx.getImageData(0,0,1,1).data]);
    }
    return colors.get(color);
  };
  const over=(top,bottom)=>top.slice(0,3).map((value,i)=>value*top[3]/255+bottom[i]*(1-top[3]/255));
  // Walk through every translucent background, stopping at an opaque surface.
  const bgOf=el=>{
    if(!el)return [255,255,255];
    if(!backgrounds.has(el)){
      const color=rgba(getComputedStyle(el).backgroundColor);
      backgrounds.set(el,color[3]===255?color.slice(0,3):over(color,bgOf(el.parentElement)));
    }
    return backgrounds.get(el);
  };
  const L=rgb=>{
    const [r,g,b]=rgb.map(x=>x/255).map(x=>x<=.04045?x/12.92:((x+.055)/1.055)**2.4);
    return .2126*r+.7152*g+.0722*b;
  };
  const ratio=(a,b)=>{const [lo,hi]=[L(a),L(b)].sort((x,y)=>x-y);return (hi+.05)/(lo+.05);};
  const bad=new Map();let checked=0;
  for(const el of document.querySelectorAll('body *')){
    if(!el.getClientRects().length||el.closest('dialog:not([open]),:disabled,[aria-disabled="true"]'))continue;
    const text=[...el.childNodes].filter(n=>n.nodeType===Node.TEXT_NODE).map(n=>n.textContent).join(' ').trim();
    if(!text)continue;
    const style=getComputedStyle(el);
    if(style.visibility!=='visible'||+style.opacity===0)continue;
    checked++;
    const bg=bgOf(el),r=ratio(over(rgba(style.color),bg),bg);
    if(r<4.5){
      let selector=el.localName;
      if(el.id)selector+=`#${el.id}`;
      else if(el.classList[0])selector+=`.${el.classList[0]}`;
      const key=`${selector} ${JSON.stringify(text.replace(/\s+/g,' ').slice(0,60))}`;
      bad.set(key,Math.min(bad.get(key)??Infinity,r));
    }
  }
  return {checked,bad:[...bad]};
};

const click=(label,selector)=>[label,target=>document.querySelector(target).click(),selector];
const states={
  '01-workbench.html':[
    ...pageStates([
    ['default',()=>{}],
    click('notifications list','#notifications-button'),
    ['notification detail',()=>{
      document.querySelector('#notifications-button').click();
      document.querySelector('#notification-feed .notification-row').click();
    }],
    click('palette','#open-palette'),
    click('split diff','#split-view'),
    ['ref menu',()=>{
      const b=document.querySelector('#ref-tree button[data-ref]');
      b.dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,button:2,clientX:60,clientY:300}));
      if(document.querySelector('#ref-menu').hidden)throw Error('ref menu did not open');
    }],
    ['hidden ref and ref menu',()=>{
      const ref=()=>[...document.querySelectorAll('#ref-tree button[data-ref]')]
        .find(b=>b.dataset.ref==='Local branches/feature/offline-sync');
      const menu=b=>b.dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,button:2,clientX:60,clientY:300}));
      menu(ref());
      [...document.querySelectorAll('#ref-menu [role=menuitem]')].find(i=>i.textContent.startsWith('Hide branch')).click();
      menu(ref());
      if(!ref().classList.contains('ref-hidden')||document.querySelector('#ref-menu').hidden)throw Error('expected a hidden ref and open menu');
    }],
    ]),
    ...workbenchStates,
    settingsOverlayStates['01-workbench.html'],
    ...serverPictureAudits,
    ...serverActionAudits,
    ...commitComposerStates(demoEvent).map(([label,,action])=>[label,action]),
    ...stashStates(demoEvent).map(([label,,action])=>[label,action]),
    ...workingTreeStates.map(([label,,action])=>[label,action]),
    ...pullRequestStates(demoEvent).map(([label,,action])=>[label,action]),
  ],
  '02-settings.html':[
    ...pageStates(['general','appearance','keyboard','diff-merge','git','accounts','ssh-environments','notifications','about']
      .map(id=>click(id,`.category-rail [aria-controls=${id}]`))),
    ...settingsStates,
  ],
  '03-conflicts.html':[
    ...pageStates([
      ['default',()=>{}],
      click('ours chosen','#result-actions [data-choice=ours]'),
      click('both chosen','#result-actions [data-choice=both]'),
    ]),
    ...conflictStates,
    settingsOverlayStates['03-conflicts.html'],
  ],
  '04-notifications.html':[
    ...pageStates([
      ['default',()=>{}],
      ['row selected',()=>{
        const el=[...document.querySelectorAll('#inbox [data-state]')].find(el=>el.getClientRects().length&&el.closest('[data-id=report]'));
        (el.closest('button,[role=option],li,tr')||el).click();
      }],
      click('offline','#offline'),
    ]),
    settingsOverlayStates['04-notifications.html'],
  ],
};
const themes=['evolgit','latte','frappe','macchiato','mocha'];
const failures=[];
let runs=0;
await inChrome(async ({open,size,ev,call,errors})=>{
  await size(1440,900);
  for(const [file,list] of Object.entries(states)){
    for(const theme of themes){
      for(const state of list){
        const [label,action]=state;
        await open(boardURL(file),`?theme=${theme}`);
        assert.equal(await ev(()=>document.documentElement.dataset.theme),theme);
        const inside=await action(ev,call);
        await wait(ev,40);
        const documents=[[label,ev]];
        if(state===settingsOverlayStates[file]){
          assert.equal(await inside(()=>document.documentElement.dataset.theme),theme);
          documents.push([`${label} iframe`,inside]);
        }
        for(const [name,evaluate] of documents){
          const {checked,bad}=await evaluate(scan);
          assert.ok(checked>0,`${file} | ${theme} | ${name}: no text scanned`);
          for(const [text,ratio] of bad)failures.push(`${file} | ${theme} | ${name}: ${text} — ${ratio.toFixed(3)}:1`);
          runs++;
        }
      }
    }
    console.log(`Scanned ${file}: ${list.length} states × ${themes.length} themes`);
  }
  assert.deepEqual(errors,[]);
});
assert.equal(failures.length,0,`Visible enabled text below 4.5:1:\n${failures.join('\n')}`);
console.log(`PASS: contrast ≥ 4.5:1 in ${runs} board/state/theme combinations`);
