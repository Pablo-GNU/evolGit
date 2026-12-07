import assert from 'node:assert/strict';
import {assertConfirmHints} from './activation-assertions.mjs';
import {inChrome} from '../lib/browser.mjs';
import {boardURL,enter,focus,mouseClick,press,waitFor} from '../lib/helpers.mjs';
import {conflictsDemo,demoEvent} from '../lib/demo-events.mjs';
import {clearLiveRegions,installLiveRegions} from '../lib/live-regions.mjs';
await inChrome(async ({open,size,ev,errors})=> {
  await size(1440,900); await open(boardURL('03-conflicts.html'));
  const first=await ev(()=>{
    const result=document.querySelector('textarea#result');
    return {visible:Boolean(result?.getClientRects().length),editable:result?.readOnly===false,contains:result?.value.includes('export function isSessionExpired('),custom:!!document.querySelector('[data-choice="custom"]')};
  });
  console.log('Initial result:',first);
  assert.deepEqual(first,{visible:true,editable:true,contains:true,custom:false});
  assert.equal(await ev(()=>document.querySelector('#stage').disabled),true);
  const input=(search,change)=>ev((search,change)=>{
    const e=document.querySelector('#result');const original=e.value; e.value=original.replace(search,change);
    if(e.value===original)throw Error('Missing fixture text: '+search);
    e.dispatchEvent(new Event('input',{bubbles:true}));
  },search,change);
  const choose=(selector)=>ev(selector=>document.querySelector(selector).click(),selector);
  await input('const MINUTE_MS','// Review by the team\nconst MINUTE_MS');
  await choose('[data-choice=ours]');
  assert.ok(await ev(()=>document.querySelector('#result').value.includes('// Review by the team\nconst MINUTE_MS')),'side choice keeps edits outside its block');
  await input('session.lastSeenAt > now','session.lastSeenAt >= now');
  await choose('#next'); await choose('[data-choice=both]');
  assert.deepEqual(await ev(()=>{const v=document.querySelector('#result').value;return [v.includes('session.lastSeenAt >= now'),v.includes('session.idleLimitMs'),v.includes('const maxAgeMs'),document.querySelector('#stage').disabled,document.querySelector('#continue').disabled];}),[true,true,true,false,true]);
  await input('  return idleMs >= IDLE_LIMIT_MS;', '=======\n  return idleMs >= IDLE_LIMIT_MS;');
  assert.equal(await ev(()=>document.querySelector('#stage').disabled),true,'markers anywhere in the file block staging');
  await input('=======\n','');
  await size(740,680);
  assert.equal(await ev(()=>document.querySelector('#result').getClientRects().length>0 && document.documentElement.scrollWidth<=740),true);
  const before=await ev(()=>document.querySelector('#result').value);
  await choose('.pane-switch [data-view=base]');
  assert.equal(await ev(()=>document.querySelector('#result').getClientRects().length===0),true);
  await choose('.pane-switch [data-view=result]');
  assert.equal(await ev(()=>document.querySelector('#result').value),before);
  await choose('#stage');
  assert.deepEqual(await ev(()=>[document.querySelector('#result').readOnly,document.querySelector('#continue').disabled,document.querySelector('#result').value]),[true,false,before]);
  assert.deepEqual(errors,[]);
  console.log('PASS: full-file editor, preset handling outside manual edits, marker check, Base round trip and explicit staging.');
});

const file=boardURL('03-conflicts.html');
await inChrome(async ({open,size,ev,key,call,errors})=>{
  await size(1440,900);await open(file);
  const ours='[data-choice=ours]';
  const resolution=()=>ev(()=>({
    result:document.querySelector('#result').value,
    side:document.querySelector('[data-choice][aria-pressed=true]')?.dataset.choice,
  }));
  for(const side of ['theirs','both']){
    const target=`[data-choice=${side}]`;
    const enterDown={key:'Enter',code:'Enter',windowsVirtualKeyCode:13,type:'keyDown',text:'\r'};
    await focus(ev,ours);await call('Input.dispatchKeyEvent',enterDown);
    const chosen=await resolution();assert.equal(chosen.side,'ours','fresh Enter selects Ours');
    await focus(ev,target);assert.equal(await ev(s=>document.activeElement.matches(s),target),true);
    await call('Input.dispatchKeyEvent',{...enterDown,autoRepeat:true});
    await call('Input.dispatchKeyEvent',{...enterDown,type:'keyUp',text:''});
    assert.deepEqual(await resolution(),chosen,`held Enter from Ours cannot select ${side}`);

    const heldSpace={key:' ',code:'Space',windowsVirtualKeyCode:32};
    await focus(ev,ours);await call('Input.dispatchKeyEvent',{...heldSpace,type:'rawKeyDown'});
    await focus(ev,target);
    await call('Input.dispatchKeyEvent',{...heldSpace,type:'rawKeyDown',autoRepeat:true});
    await call('Input.dispatchKeyEvent',{...heldSpace,type:'keyUp'});
    assert.deepEqual(await resolution(),chosen,`Space from Ours cannot select ${side}`);

    await press(call,'Enter','Enter',13);
    const changed=await resolution();
    assert.equal(changed.side,side,`fresh Enter immediately selects ${side}`);
    assert.notEqual(changed.result,chosen.result);
  }
  console.log('PASS: held Enter and Space cannot change Ours to Theirs or Both; fresh Enter can.');

  await open(file);await installLiveRegions(ev);
  const draft='// Unsaved resolution\n';
  const dialog='#replace-dialog', cancel=`${dialog} [value=cancel]`, replace=`${dialog} [value=replace]`, reload='#reload-result';
  const result=()=>ev(()=>document.querySelector('#result').value);
  const isOpen=()=>ev(s=>document.querySelector(s).open,dialog);
  const active=selector=>ev(s=>document.activeElement.matches(s),selector);
  const preserved=async label=>{
    assert.equal(await isOpen(),true,label);assert.equal(await result(),draft,label);
  };
  const closedAt=selector=>waitFor(ev,(dialog,selector)=>!document.querySelector(dialog).open&&document.activeElement.matches(selector),
    `Replace dialog closed and focus on ${selector}`,dialog,selector);
  const down={key:'Enter',code:'Enter',windowsVirtualKeyCode:13,type:'keyDown',text:'\r'};
  const space={key:' ',code:'Space',windowsVirtualKeyCode:32};

  await enter(ev,'#result',draft);
  await demoEvent(ev,'File changed on disk while resolving',conflictsDemo);
  await focus(ev,reload);await call('Input.dispatchKeyEvent',down);
  assert.ok(await active(cancel),'Reload opens the dialog on Cancel');
  await key('Tab');assert.ok(await active(replace));
  await call('Input.dispatchKeyEvent',{...down,autoRepeat:true});
  await call('Input.dispatchKeyEvent',{...down,type:'keyUp',text:''});
  await preserved('held Enter from Reload must not replace');

  await focus(ev,cancel);await call('Input.dispatchKeyEvent',{...space,type:'rawKeyDown'});
  await key('Tab');assert.ok(await active(replace));
  await call('Input.dispatchKeyEvent',{...space,type:'keyUp'});
  await preserved('Space begun on Cancel and released on Replace must not replace');
  await clearLiveRegions(ev);await mouseClick(ev,call,replace,[1,2]);
  await preserved('early pointer clicks must not replace');
  await assertConfirmHints(ev,2,'early Replace clicks');
  await key('Enter');await closedAt('#result');
  assert.notEqual(await result(),draft,'fresh Enter on Replace loads the disk version');

  await enter(ev,'#result',draft);
  await demoEvent(ev,'File changed on disk while resolving',conflictsDemo);
  await mouseClick(ev,call,reload);await mouseClick(ev,call,cancel);
  await closedAt(reload);assert.equal(await result(),draft,'immediate Cancel preserves the draft');
  await mouseClick(ev,call,'#keep-result');
  assert.equal(await ev(()=>document.querySelector('#external-summary').innerText),'');
  assert.equal(await result(),draft,'Keep my result clears the warning without writing');
  assert.deepEqual(errors,[]);
  console.log('PASS: Reload from disk guards held keys and early clicks, not fresh Enter, Cancel or Keep.');
});
await inChrome(async ({open,size,ev,errors})=> {
  await size(1440,900);await open(file);
  const view=()=>ev(()=>{
    const $=s=>document.querySelector(s);
    const controls=$('.pane-heads #result-actions');
    const result=$('.result-document');
    const legs=[...document.querySelectorAll('#merge-links path')];
    const range=$('#result-range');
    const center=controls?.getBoundingClientRect();const column=result.getBoundingClientRect();
    return {options:[...(controls?.querySelectorAll('button')??[])].map(b=>b.textContent),centered:!!center&&Math.abs(center.left-column.left)<24&&Math.abs(center.right-column.right)<24,curves:legs.map(e=>e.getAttribute('d')??''),visible:!!legs[0]?.getClientRects().length,top:range?.getBoundingClientRect().top??null,height:range?.getBoundingClientRect().height??null};
  });
  const initial=await view();console.log('Initial center:',{options:initial.options,centered:initial.centered,paths:initial.curves.length,highlight:initial.height});
  assert.deepEqual(initial.options,['Ours','Theirs','Both']);assert.equal(initial.centered,true);assert.equal(initial.visible,true);assert.equal(initial.curves.length,2);assert.ok(initial.curves.every(d=>/C.+Z$/.test(d)));assert.ok(initial.height>20);
  await ev(()=>{
    const editor=document.querySelector('#result');editor.setRangeText('// Review note\n',0,0);editor.dispatchEvent(new Event('input',{bubbles:true}));
  });
  const shifted=await view();assert.ok(shifted.top>initial.top);assert.notDeepEqual(shifted.curves,initial.curves);
  await ev(()=>document.querySelector('#result-actions [data-choice=theirs]').click());
  assert.deepEqual(await ev(()=>{const e=document.querySelector('#result');return [e.value.startsWith('// Review note\n'),e.value.includes('if (session.revoked) return true;'),e.readOnly,e===document.activeElement];}),[true,true,false,true]);
  const after=await view();assert.ok(after.height<initial.height);
  await ev(()=>document.querySelector('#next').click());
  const next=await view();assert.notDeepEqual(next.curves,after.curves);
  await size(740,680);
  assert.deepEqual(await ev(()=>[document.documentElement.scrollWidth<=740,!document.querySelector('#merge-links').getClientRects().length,!!document.querySelector('#result-actions [data-choice=both]').getClientRects().length]),[true,true,true]);
  await ev(()=>{document.querySelector('#previous').click();document.querySelector('#next').click();});
  assert.equal(await ev(()=>{
    const area=document.querySelector('#result-range').getBoundingClientRect();
    const editor=document.querySelector('#editor').getBoundingClientRect();
    const toolbar=document.querySelector('.pane-heads').getBoundingClientRect();
    return area.top>=toolbar.bottom&&area.top<editor.bottom-22;
  }),true,'narrow navigation reveals the destination below the pinned controls');
  await ev(()=>document.querySelector('.pane-switch [data-view=base]').click());
  assert.equal(await ev(()=>document.querySelector('#result').getClientRects().length),0);
  await ev(()=>document.querySelector('#result-actions [data-choice=both]').click());
  assert.deepEqual(await ev(()=>[document.querySelector('#result').getClientRects().length,document.querySelector('#stage').disabled]),[1,false]);
  assert.deepEqual(errors,[]);
  console.log('PASS: centered controls and source ribbons, tracked destination, editable result, intact Base and compact actions.');
});

await inChrome(async ({open,size,ev,errors})=> {
  await size(1440,900);await open(boardURL('03-conflicts.html'));
  for(const theme of ['evolgit','latte','frappe','macchiato','mocha']) {
    const palette=await ev(theme=>{
      window.evolgitTheme.apply(theme);
      const canvas=document.createElement('canvas');canvas.width=canvas.height=1;
      const ctx=canvas.getContext('2d',{willReadFrequently:true});
      const parse=color=>{ctx.clearRect(0,0,1,1);ctx.fillStyle=color;ctx.fillRect(0,0,1,1);return Array.from(ctx.getImageData(0,0,1,1).data).slice(0,3);};
      const read=(selector,prop)=>parse(getComputedStyle(document.querySelector(selector)).getPropertyValue(prop));
      const view=side=>{
        const block=`[data-hunk="0"] [data-pane="${side}"]`;
        return {
          bg:read(`${block} .line`,'background-color'),
          label:read(`.pane-heading[data-pane=${side}] .pane-role`,'color'),
          line:read(`${block} code`,'color'),
          comment:read(`${block} .syntax-comment`,'color'),
          gutter:read(`${block} .line-no`,'color'),
          ribbon:read(`#merge-links [data-side=${side}]`,'stroke'),
          action:read(`#result-actions [data-choice=${side}]`,'color'),
        };
      };
      const selectors=['#merge-links [data-side=ours]','#merge-links [data-side=theirs]'];
      if(!selectors.every(s=>document.querySelector(s)))return {error:'Ribbons have no independent side colors',original:getComputedStyle(document.querySelector('#merge-links path')).stroke};
      return {ours:view('ours'),theirs:view('theirs'),center:read('#result-range','border-top-color')};
    },theme);
    console.log(theme,JSON.stringify(palette));
    assert.ok(!palette.error,theme+': '+palette.error);
    const green=([r,g,b])=>g>r+6&&g>b+6;
    const blue=([r,g,b])=>b>r+6&&b>g+6;
    for (const [part,color] of [['ours',green],['theirs',blue]]) {
      for(const field of ['bg','label','ribbon','action'])assert.ok(color(palette[part][field]),`${theme} ${part} ${field}`);
      const luma=rgb=>rgb.map(n=>n/255).map(n=>n<=.04045?n/12.92:((n+.055)/1.055)**2.4).reduce((a,b,i)=>a+b*[.2126,.7152,.0722][i],0);
      for(const field of ['line','comment','gutter']) {
        const [low,high]=[luma(palette[part].bg),luma(palette[part][field])].sort((a,b)=>a-b);
        assert.ok((high+.05)/(low+.05)>=4.5,`${theme} ${part} ${field} contrast`);
      }
    }
    assert.ok(!green(palette.center)&&!blue(palette.center),`${theme} unresolved result stays amber`);
  }
  assert.deepEqual(errors,[]);
  console.log('PASS: green Ours / blue Theirs throughout all themes.');
});
