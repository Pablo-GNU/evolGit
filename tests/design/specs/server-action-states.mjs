import {openServerView,revealAndClick,activateServerControl,serverActionStates as legacyStates,wait,waitFor} from '../lib/helpers.mjs';

// The shared library is outside this migration's edit surface. Replace only
// its three obsolete setups, leaving every other audit state in the matrix.
const changed={
  'Your access open':['Permissions open','#permissions-dialog[open]',async(ev,call)=>{
    await openServerView(ev,call,'pulls',36);
    await revealAndClick(ev,call,'#open-permissions');
  }],
  'Branch delete panel':['Branch delete panel','#branch-review-heading',async(ev,call)=>{
    await openServerView(ev,call,'branches',2);
    await waitFor(ev,()=>document.querySelector('#server-detail .server-bits[aria-busy=false]'),
      'ahead/behind counts before branch review');
    await revealAndClick(ev,call,'#branch-detail-2-delete');
  }],
  'Branch Restore strip':['Branch Restore strip','#branch-restore',async(ev,call)=>{
    await openServerView(ev,call,'branches',5);
    await revealAndClick(ev,call,'#branch-detail-5-delete');
    await wait(ev,650); // The audit needs the post-confirmation state, not the guard interval.
    await activateServerControl(ev,call,'#branch-confirm');
    await waitFor(ev,()=>document.querySelector('#branch-restore')?.checkVisibility(),'Branch Restore strip');
  }],
};
export const serverActionStates=legacyStates.map(state=>changed[state[0]]??state);
export const serverActionAudits=serverActionStates.map(([label,,setup])=>[label,setup]);
