import {assertPoliteAnnouncements,readLiveRegions} from '../lib/live-regions.mjs';

// Each early pointer attempt publishes synchronously; the suffix makes consecutive hints distinct.
export async function assertConfirmHints(ev,count,label){
  const entries=(await readLiveRegions(ev)).map(entry=>({...entry,text:entry.text.replace(/\u200b$/,'')}));
  assertPoliteAnnouncements(entries,Array(count).fill('Press again to confirm.'),label);
}

// Pin only the monotonic reading, not input, rendering or timers, so both sides
// of the boundary are exact even when trusted CDP input takes several frames.
export async function atCooldownBoundary(ev,test){
  const start=await ev(()=>{
    const start=performance.now();
    Object.defineProperty(performance,'now',{configurable:true,value:()=>start});
    return start;
  });
  try {
    await test(ms=>ev(now=>Object.defineProperty(performance,'now',{value:()=>now}),start+ms));
  } finally {
    await ev(()=>delete performance.now);
  }
}
