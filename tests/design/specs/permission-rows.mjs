// Read rendered cells, not the capability model or the text of hidden tables.
export const permissionRows=(ev,area)=>ev(area=>[...document.querySelectorAll('#permissions-dialog[open] tbody tr')]
  .filter(row=>!area||row.closest('table').getAttribute('aria-label')===`${area} permissions`)
  .map(row=>{
    const clean=text=>text.replace(/\s+/g,' ').trim();
    const [label,state,reason]=row.cells;
    return {name:clean(label.innerText),state:clean(state.querySelector('.permissions-state').innerText),
      reason:clean(reason.innerText),icon:state.querySelector('svg[aria-hidden=true] use')?.getAttribute('href')};
  }),area);
