import {click} from './helpers.mjs';

export const workbenchDemo='#demo-events';
export const conflictsDemo='#demo-trigger';

export const visible=(ev,selector)=>ev(selector=>{
  const el=document.querySelector(selector);
  return !!el?.getClientRects().length&&getComputedStyle(el).display!=='none';
},selector);

export const visibleText=(ev,selector)=>ev(selector=>{
  const el=document.querySelector(selector);
  return el?.getClientRects().length ? el.innerText.replace(/\s+/g,' ').trim() : '';
},selector);

// Read menu labels through the same controls users see, not prototype callbacks.
export const demoItems=(ev,trigger)=>ev(trigger=>{
  const menu=document.getElementById(document.querySelector(trigger).getAttribute('aria-controls'));
  if(!menu.matches('[role="menu"]')||!menu.getClientRects().length)throw Error('Demo events menu is not visible');
  return [...menu.querySelectorAll('[role="menuitem"]')].map(item=>item.innerText.trim());
},trigger);

export async function demoEvent(ev,label,trigger=workbenchDemo){
  await click(ev,trigger);
  await ev((trigger,label)=>{
    const menu=document.getElementById(document.querySelector(trigger).getAttribute('aria-controls'));
    const item=[...menu.querySelectorAll('[role="menuitem"]')].find(item=>item.innerText.trim()===label);
    if(!item?.getClientRects().length||item.getAttribute('aria-disabled')==='true')throw Error(`Demo event is not available: ${label}`);
    item.click();
  },trigger,label);
}
