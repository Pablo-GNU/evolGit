// Run the same fixture states in the axe and computed-contrast audits.
import assert from 'node:assert/strict';
import {click,enter,mouseClick,serverActionStates,serverPictureStates,waitFor,waitForSettingsOverlay} from './helpers.mjs';
import {conflictsDemo,demoEvent,visible} from './demo-events.mjs';

// Header defaults differ: the inbox opens its own Settings section.
export const settingsOverlayStates=Object.fromEntries([
  ['01-workbench.html','appearance'],
  ['03-conflicts.html','appearance'],
  ['04-notifications.html','notifications'],
].map(([file,section])=>[file,['Settings overlay',async (ev,call)=>{
  await mouseClick(ev,call,'#settings-link');
  return waitForSettingsOverlay(ev,call,section);
}]]));
export const settingsOverlayThemes=['evolgit','latte','frappe','macchiato','mocha'];

const open=(ev,kind)=>click(ev,`#${kind}-repository`);
const selectRecent=(ev,name)=>ev(name=>{
  const row=[...document.querySelectorAll('#recent-repositories button')].find(b=>b.querySelector('strong').textContent===name);
  row.click();
  if(document.querySelector('#rail-repo').textContent!==name)throw Error(`Recent did not open ${name}`);
},name);
const openURL=async ev=>{
  await open(ev,'clone');
  await enter(ev,'#clone-url','https://git.example.test/owner/audit-fixture.git');
};
const start=async(ev,outcome)=>{
  await openURL(ev);
  await enter(ev,'#clone-outcome',outcome,'change');
  await click(ev,'#clone-submit');
};

const startHostKey=async(ev,outcome)=>{
  await openURL(ev);
  await enter(ev,'#clone-outcome',outcome,'change');
  await click(ev,'#clone-submit');
  await waitFor(ev,()=>document.querySelector('#clone-host-key-dialog').matches(':modal'),'host key confirmation');
};

export const emptyWorkbench=ev=>ev(()=>{
  for(const b of document.querySelectorAll('#repo-tabs [data-action="close-repo"]')){
    document.querySelector(`#${b.id}`).click();
    document.querySelector('#close-repository-confirm').click();
  }
  if(document.querySelector('#repo-empty').hidden)throw Error('expected Workbench empty state');
});

export const workbenchStates=[
  ['Open with Recent focused',async ev=>{
    await open(ev,'open');
    // Recent activations navigate immediately; the dialog's selection is keyboard focus.
    if(!await ev(()=>document.activeElement.matches('#recent-repositories button:not(:disabled)')))throw Error('Recent row is not focused');
  }],
  ['Open with invalid path',async ev=>{
    await open(ev,'open');
    await enter(ev,'#open-path','C:\\src\\notes');
    if(!await ev(()=>document.querySelector('#open-validation').textContent.includes('Not a Git repository')))throw Error('expected Open validation error');
  }],
  ['Clone from URL',openURL],
  ['Clone accounts source disabled',async ev=>{
    await open(ev,'clone');
    assert.ok(await visible(ev,'#clone-accounts-reason'),'the disabled accounts source explains itself');
  }],
  ['Clone host key confirmation',ev=>startHostKey(ev,'hostkey')],
  ['Clone host key changed',ev=>startHostKey(ev,'hostkey-changed')],
  ['Clone with invalid folder',async ev=>{
    await openURL(ev);
    await enter(ev,'#clone-path','C:\\src\\invalid<name');
    if(!await ev(()=>document.querySelector('#clone-validation').textContent.includes('invalid characters')))throw Error('expected Clone validation error');
  }],
  ['Clone running',async ev=>{
    await start(ev,'success');
    await waitFor(ev,()=>!document.querySelector('#clone-meter').hidden,'visible Clone progressbar');
  }],
  ['Clone failure',async ev=>{
    await start(ev,'auth');
    await waitFor(ev,()=>document.querySelector('#clone-result').textContent.startsWith('Authentication failed'),'Clone authentication failure');
  }],
  ['Close repository confirmation',ev=>click(ev,'#repo-tabs [aria-selected="true"] + [data-action="close-repo"]')],
  ['No repository open',emptyWorkbench],
  ...['evolcampus-docs','evolcampus-infra'].map(name=>[`Recent tab ${name}`,async ev=>{
    await open(ev,'open');await selectRecent(ev,name);
  }]),
  ['Newly cloned tab',async ev=>{
    await start(ev,'success');
    await waitFor(ev,()=>document.querySelector('#rail-repo').textContent==='audit-fixture','newly cloned Workbench tab');
  }],
];

// Also exercised by the narrow-layout spec. Assert setup so audits can't scan a closed surface.
export const workbenchOverlays=[
  ['Updated outside EvolGit popover','#outside-details',async ev=>{
    await demoEvent(ev,'Commit made in a terminal');await click(ev,'#outside-updates');
  }],
  ['Limited watching popover','#limited-details',async ev=>{
    await demoEvent(ev,'Network path');await click(ev,'#limited-watch');
  }],
  ['Not found panel','#repo-missing',ev=>demoEvent(ev,'Repository deleted in a terminal')],
  ['Demo events menu','#demo-menu',ev=>click(ev,'#demo-events')],
];

const openState=([label,selector,action])=>[label,async ev=>{
  await action(ev);
  assert.ok(await visible(ev,selector),`${label}: expected ${selector} to be rendered`);
}];
workbenchStates.push(
  ...workbenchOverlays.map(openState),
  openState(['Still busy with details','#lock-details',async ev=>{
    await demoEvent(ev,'Git is busy (stays busy)');await click(ev,'#stage-file');
    await waitFor(ev,()=>document.querySelector('#write-message').innerText.includes('Still busy'),'Still busy');
    await click(ev,'#show-lock-details');
  }]),
  openState(['Diff drift','#diff .update-badge',async ev=>{
    await demoEvent(ev,'Change a file right before staging');await click(ev,'#stage-file');
    assert.match(await ev(()=>document.querySelector('#write-message').innerText),/changed on disk/);
  }]),
);

export const serverPictureAudits=serverPictureStates.map(([label,selector,action])=>[label,async(ev,call)=>{
  await action(ev,call);
  assert.ok(await visible(ev,selector),`${label}: expected ${selector} to be rendered`);
}]);

export const serverActionAudits=serverActionStates.map(([label,,action])=>[label,action]);

const diskEvent=ev=>demoEvent(ev,'File changed on disk while resolving',conflictsDemo);
export const replaceResult=['Replace your result dialog','#replace-dialog:modal',async ev=>{
  await enter(ev,'#result','// Local resolution');await diskEvent(ev);await click(ev,'#reload-result');
}];
export const conflictStates=[
  ['File changed on disk','#disk-actions',diskEvent],
  replaceResult,
  ...['completed','aborted'].map(verb=>[`Merge ${verb} outside EvolGit`,'#result[readonly]',
    ev=>demoEvent(ev,`Merge ${verb} outside EvolGit`,conflictsDemo)]),
].map(openState);

const section=(ev,id)=>click(ev,`.category-rail [aria-controls="${id}"]`);
const accounts=ev=>section(ev,'accounts');
const addConnection=async ev=>{await accounts(ev);await click(ev,'#add-connection');};
const nextConnection=ev=>click(ev,'#connection-next');
const deviceCode=async ev=>{await addConnection(ev);await nextConnection(ev);};
const githubToken=async ev=>{
  await deviceCode(ev);await enter(ev,'#connection-method','token','change');
};
const checkConnection=async ev=>{
  await githubToken(ev);await enter(ev,'#connection-token','fixture-sample');await nextConnection(ev);
};
const selfHosted=async ev=>{
  await addConnection(ev);await click(ev,'[name=connection-provider][value=self]');await nextConnection(ev);
  await enter(ev,'#connection-server-url','https://git-new.example.test:9443/ci/git');
};
const probeServer=async (ev,outcome)=>{
  await selfHosted(ev);await enter(ev,'#connection-server-demo',outcome,'change');
  await click(ev,'#connection-check-server');
};
export const connectionSettingsStates=[
  ['Accounts connection list','#account-instances .connection-card',accounts],
  ['Connection guide: Provider','#connection-guide:modal .connection-providers',addConnection],
  ['Connection guide: GitHub device code','#connection-device-code',deviceCode],
  ['Connection guide: GitHub token','#connection-token',githubToken],
  ['Connection guide: self-hosted server check','#connection-server-probe',ev=>probeServer(ev,'detected')],
  ['Connection guide: CA missing certificate','#connection-ca-warning',async ev=>{
    await probeServer(ev,'certificate');await click(ev,'#connection-ca-trust');
  }],
  ['Connection guide: review CA before trusting','#connection-ca-apply',async ev=>{
    await probeServer(ev,'certificate');await click(ev,'#connection-ca-trust');await click(ev,'#connection-ca-choose');
  }],
  ['Connection guide: CA certificate chosen','#connection-ca-trusted',async ev=>{
    await probeServer(ev,'certificate');await click(ev,'#connection-ca-trust');
    await click(ev,'#connection-ca-choose');await click(ev,'#connection-ca-apply');
  }],
  ['Connection guide: Check success','#connection-check-capabilities',checkConnection],
  ['Connection guide: Check failure','#connection-check-problem',async ev=>{
    await checkConnection(ev);await enter(ev,'#connection-check-demo','permission','change');
  }],
  ['Connection guide: Done','#connection-display-name',async ev=>{
    await checkConnection(ev);await nextConnection(ev);
  }],
  ['Connection guide: edit browser sign-in','#connection-sign-out',async ev=>{
    await accounts(ev);await click(ev,'#account-instances > li:first-child [data-connection-edit]');
  }],
  ['Connection guide: edit self-hosted token','#connection-token-current',async ev=>{
    await accounts(ev);await click(ev,'#account-instances > li:nth-child(2) [data-connection-edit]');await nextConnection(ev);
  }],
  ['Accounts remove confirmation','#account-instances [data-connection-keep]:focus',async ev=>{
    await accounts(ev);await click(ev,'#account-instances [data-connection-remove]');
  }],
  ['Appearance: Profile pictures','#profile-pictures',ev=>section(ev,'appearance')],
  ['Appearance: clear picture cache confirmation','#cancel-picture-cache:focus',async ev=>{
    await section(ev,'appearance');await click(ev,'#clear-picture-cache');
  }],
].map(openState);

export const settingsStates=[
  ...connectionSettingsStates,
  ['WSL including tool-owned distributions',async ev=>{
    await section(ev,'ssh-environments');await click(ev,'#wsl-show-tool');
  }],
  ['WSL listing failed',async ev=>{
    await section(ev,'ssh-environments');
    await ev(()=>{const s=document.getElementById('wsl-scenario');s.value='list-failed';s.dispatchEvent(new Event('change',{bubbles:true}));});
  }],
  openState(['Auto-refresh switched off','#refresh-off-reason',async ev=>{
    await section(ev,'git');await click(ev,'#auto-refresh');
  }]),
];
