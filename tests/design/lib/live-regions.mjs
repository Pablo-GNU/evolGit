import assert from 'node:assert/strict';

export const liveRegions='[aria-live=polite i],[aria-live=assertive i],[role~=status i],[role~=alert i],[role~=log i]';

// Record DOM publications, not actual screen-reader speech. Start after navigation
// so existing status text isn't mistaken for a response to the next action.
export const installLiveRegions=ev=>ev(selector=>{
  const log=[];
  let previous=new Map();
  const normalize=text=>text.replace(/\s+/g,' ').trim();
  const textOf=node=>normalize(node.innerText??node.textContent??'');
  function collect(records){
    const writes=new Map();
    for(const {type,target,addedNodes} of records){
      if(type==='attributes')continue;
      const region=(target.nodeType===Node.ELEMENT_NODE?target:target.parentElement)?.closest(selector);
      if(!region)continue;
      const text=type==='characterData'?textOf(target):normalize([...addedNodes].map(node=>node.textContent).join(' '));
      if(!text||text!==textOf(target))continue;
      const targets=writes.get(region)??new Map();
      targets.set(target,(targets.get(target)??0)+1);
      writes.set(region,targets);
    }
    const current=new Map();
    for(const region of document.querySelectorAll(selector)){
      const role=region.getAttribute('role')?.trim().toLowerCase().split(/\s+/)[0]??'';
      const politeness=region.getAttribute('aria-live')?.trim().toLowerCase()||(role==='alert'?'assertive':'polite');
      if(!['polite','assertive'].includes(politeness)||region.closest('[hidden],[aria-hidden=true i],[inert]')||
        !region.getClientRects().length||getComputedStyle(region).visibility!=='visible')continue;
      const text=textOf(region);
      const value=JSON.stringify([text,politeness,role]);
      current.set(region,value);
      // Coalesce writes to different parts of one message, but keep repeated
      // publications to the same target, even within a single observer batch.
      const copies=Math.max(Number(previous.get(region)!==value),...(writes.get(region)?.values()??[]));
      if(text)for(let i=0;i<copies;i++)log.push({text,politeness,role,id:region.id,timestamp:performance.now()});
    }
    previous=current;
  }
  collect([]);
  log.length=0;
  const observer=new MutationObserver(collect);
  observer.observe(document,{subtree:true,childList:true,characterData:true,attributes:true,
    attributeFilter:['role','aria-live','aria-hidden','hidden','inert','class','style']});
  window.liveRegionLog={
    read(){const pending=observer.takeRecords();if(pending.length)collect(pending);return log;},
    clear(){this.read();log.length=0;},
  };
},liveRegions);

export const readLiveRegions=ev=>ev(()=>window.liveRegionLog.read());
export const clearLiveRegions=ev=>ev(()=>window.liveRegionLog.clear());

export function assertPoliteAnnouncements(entries,expected,label){
  assert.deepEqual(entries.map(({text})=>text),expected,`${label}: announcements (once each, in order)`);
  for(const entry of entries){
    assert.equal(entry.politeness,'polite',`${label}: ${entry.text}`);
    assert.notEqual(entry.role,'alert',`${label}: ${entry.text} must not use role=alert`);
  }
}
