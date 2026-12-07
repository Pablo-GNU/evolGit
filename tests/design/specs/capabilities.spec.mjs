import assert from 'node:assert/strict';
import {permissionRows} from './permission-rows.mjs';
import {inChrome} from '../lib/browser.mjs';
import {activateServerControl,checkAccountsOverlay,controlAX,mouseDemoEvent,openServerView,press,revealAndClick,typeText,waitFor} from '../lib/helpers.mjs';
import {visible,visibleText} from '../lib/demo-events.mjs';
import {assertPoliteAnnouncements,clearLiveRegions,readLiveRegions} from '../lib/live-regions.mjs';
import {assertServerAction,openRecentRepository,readOnly,serverDemo,serverScenarios,uncheckedPermission} from '../lib/server-actions.mjs';

const merge='#server-pr-merge', approve='#server-pr-approve';
const failing='Required checks are failing', reviews='Needs 1 approving review(s) (you have 0)';
const draft='Draft pull requests cannot be merged';
const token='The token does not allow this (403). Check the connection in Settings › Accounts';
const computing='The provider is still checking whether this can be merged';
const actions=[['approve','Approve'],['requestChanges','Request changes'],['comment','Comment'],['merge','Merge…'],['close','Close pull request…']];

await inChrome(async chrome=>{
  const {ev,call}=chrome, {run,finish}=serverScenarios(chrome);
  const pulls=n=>openServerView(ev,call,'pulls',n);
  const click=selector=>revealAndClick(ev,call,selector);
  const key=(selector,k)=>activateServerControl(ev,call,selector,k);
  const demo=label=>serverDemo(ev,call,label);
  const action=(selector,name,disabled,reason)=>assertServerAction(ev,call,selector,{name,disabled,reason});
  const normalize=text=>text.replace(/\s+/g,' ').trim();
  const paletteOptions=async()=>{
    const options=await ev(()=>[...document.querySelectorAll('#palette[open] #command-list [role=option]')]
      .filter(option=>option.checkVisibility())
      .map(option=>({
        id:option.id,label:option.querySelector('strong').innerText,text:option.innerText,
        hint:option.querySelector('.meta').innerText,shortcut:option.querySelector('kbd')?.innerText,
        disabled:option.getAttribute('aria-disabled')==='true',
      })));
    assert.ok(options.length,'palette has visible options');
    for(const option of options){
      const {id,label,text,hint,shortcut,disabled}=option;
      const ax=await controlAX(call,`#${id}`);
      assert.equal(ax.role,'option',label);
      assert.equal(ax.disabled,disabled,label);
      const name=normalize(ax.name??'');
      // WCAG 2.5.3 Label in Name: every option's visible label must occur in its accessible name.
      assert.ok(normalize(label)&&name.toLowerCase().includes(normalize(label).toLowerCase()),
        `Label in Name: ${JSON.stringify(name)} must contain ${JSON.stringify(label)}`);
      assert.ok(name.includes(normalize(text)),`${label}: name ${JSON.stringify(name)} must contain visible text ${JSON.stringify(normalize(text))}`);
      const description=normalize(ax.description??'');
      if(disabled)assert.ok(normalize(hint)&&description.includes(normalize(hint)),
        `${label}: description ${JSON.stringify(description)} must contain denial hint ${JSON.stringify(hint)}`);
      if(shortcut)assert.ok(description.includes(normalize(shortcut)),
        `${label}: description ${JSON.stringify(description)} must contain shortcut ${shortcut}`);
      option.description=ax.description;
    }
    return options;
  };
  const deniedOption=async(label,reason,shortcut)=>{
    await typeText(ev,call,'#command-query',label.replace(/…$/,''));
    const option=(await paletteOptions()).find(option=>option.label===label);
    assert.ok(option,`visible palette option: ${label}`);
    assert.equal(option.disabled,true,`${label}: disabled`);
    assert.equal(normalize(option.hint),reason,`${label}: visible reason`);
    assert.equal(option.shortcut,shortcut,`${label}: visible shortcut`);
    assert.equal(option.description,[reason,shortcut].filter(Boolean).join(' · '),`${label}: accessible description`);
  };
  const mergeOptions=async(methods,deletesByDefault)=>{
    await click(merge);
    assert.deepEqual(await ev(()=>({methods:[...document.querySelectorAll('[data-server-method]:enabled')].map(radio=>radio.value),
      deletesByDefault:document.querySelector('#server-delete-branch').checked})),{methods,deletesByDefault});
    await press(call,'Escape','Escape',27);
  };
  const access=async(role,expected)=>{
    const opener='#open-permissions', dialog='#permissions-dialog';
    assert.equal(await visible(ev,opener),true);
    assert.equal(await visible(ev,dialog),false);
    const exposed=async()=>{
      const {nodes}=await call('Accessibility.getFullAXTree');
      return nodes.some(n=>!n.ignored&&n.role?.value==='rowheader'&&n.name?.value==='Create pull requests');
    };
    assert.equal(await exposed(),false,'closed dialog hides permission rows from the AX tree');
    await click(opener);
    assert.equal(await visibleText(ev,'#permissions-title'),'Permissions');
    assert.equal(await visibleText(ev,`${dialog} .server-chip.permissions-role`),role);
    const rows=await permissionRows(ev);
    assert.ok(rows.length>0);
    for(const {name,state,reason,icon} of rows){
      const status=state.startsWith('Unknown')?'Unknown':state==='Allowed'?'Granted':state==='Not allowed in this repository'?'Denied':state;
      assert.equal(icon,`#i-${{Granted:'check',Denied:'alert',Unknown:'info'}[status]}`,name);
      if(!['Granted','Allowed','Not allowed in this repository'].includes(state))assert.notEqual(reason,'—',`${name}: reason required`);
    }
    for(const check of expected){
      const [area,line]=Array.isArray(check)?check:['Pull requests',check];
      assert.ok((await permissionRows(ev,area)).some(({name,state,reason})=>{
        const text=`${name}: ${state.replace(/ · checked when you try$/,'')}${reason==='—'?'':` · ${reason}`}`;
        return line instanceof RegExp?line.test(text):text===line;
      }),`${area}: ${line}`);
    }
    assert.equal(await exposed(),true);
    await key('#close-permissions',' ');
    assert.equal(await visible(ev,dialog),false,'Space on Close closes the native dialog');
    assert.equal(await exposed(),false);
  };

  await run('GitHub Write permissions distinguishes granted, denied and unknown per PR',async()=>{
    await pulls(36);
    assert.equal(await visibleText(ev,'#server-provider'),'GitHub');
    await access('Write',['Merge: Granted',`Approve: Unknown · ${uncheckedPermission}`,['Repository',`Create pull requests: Unknown · ${uncheckedPermission}`]]);
    await action(merge,'Merge…',false);
    assert.match(await visibleText(ev,'.server-readiness'),/Checks: Passing .*Approvals 1 of 1 .*Branch protection: Protected base/);
    await mergeOptions(['merge','squash'],false);
    await click('#server-item-38');
    await access('Write',[/^Merge: Denied · .*Required checks are failing/,`Approve: Unknown · ${uncheckedPermission}`]);
    await action(approve,'Approve',false,uncheckedPermission);
    await action(merge,'Merge…',true,/Required checks are failing/);
    const readiness=await visibleText(ev,'.server-readiness');
    for(const message of [failing,'Approvals 0 of 1',reviews])assert.ok(readiness.includes(message),message);
    await key(merge);
    assert.equal(await visible(ev,'#server-action-heading'),false);
    await click('#server-item-34');
    // Compare both the visible reason and AX description with the same ordered list.
    await action(merge,'Merge…',true,[draft,'Required checks are still running',reviews].join(' · '));
  });

  await run('merge description exposes every visible blocking requirement to assistive technology',async()=>{
    await pulls(38);
    const ax=await controlAX(call,merge);
    for(const reason of [failing,reviews]){
      assert.ok((await visibleText(ev,'.server-readiness')).includes(reason));
      assert.ok(ax.description?.includes(reason),`Merge description ${JSON.stringify(ax.description)} must include ${reason}`);
    }
  });

  await run('Gitea Write permissions and object rules distinguish own PR and pending checks',async()=>{
    await click('#repo-tab-1');await pulls(41);
    assert.equal(await visibleText(ev,'#server-provider'),'Gitea');
    assert.match(await visibleText(ev,'#server-detail header'),/opened by Example User/);
    const own='You cannot approve your own pull request';
    await access('Write',[`Approve: Denied · ${own}`,'Merge: Granted']);
    await action(approve,'Approve',true,own);
    await action(merge,'Merge…',false);
    await mergeOptions(['merge','squash','rebase'],true);
    await click('#server-item-39');
    await action(merge,'Merge…',true,'Required checks are still running');
  });

  await run('later-opened Read repository denies each visible write and explains all create entry points',async()=>{
    await openRecentRepository(ev,call,'evolcampus-infra');await openServerView(ev,call,'branches',2);await pulls(12);
    await access('Read',[
      ...['Approve','Request changes','Comment','Merge','Close'].map(name=>`${name}: Denied · ${readOnly}`),
      ['Repository',`Create pull requests: Denied · ${readOnly}`],['Branches',`Delete branch: Denied · ${readOnly}`],
      ['Issues',`Comment: Denied · ${readOnly}`],['Issues',`Close: Denied · ${readOnly}`],
    ]);
    for(const [id,name] of actions){
      const selector=`#server-pr-${id}`;
      await action(selector,name,true,readOnly);await key(selector);
      assert.equal(await visible(ev,'#server-action-heading'),false);
    }
    await click('#view-workspace');
    await action('#pr-open','Create pull request…',true,readOnly);
    const explains=async(label,activate)=>{
      await clearLiveRegions(ev);await activate();
      assert.equal(await visible(ev,'#pull-request'),false,`${label}: no create panel`);
      return [label,await visibleText(ev,'#feedback'),(await readLiveRegions(ev)).map(x=>x.text)];
    };
    const observed=[];
    observed.push(await explains('Create button',()=>click('#pr-open')));
    observed.push(await explains('Ctrl+Alt+P',()=>press(call,'p','KeyP',80,3)));
    await press(call,'p','KeyP',80,2);
    await paletteOptions();
    await deniedOption('Git: Create pull request…',readOnly,'Ctrl+Alt+P');
    await press(call,'ArrowDown','ArrowDown',40);
    observed.push(await explains('Palette',()=>press(call,'Enter','Enter',13)));
    assert.deepEqual(observed,['Create button','Ctrl+Alt+P','Palette'].map(label=>[label,readOnly,[readOnly]]));
  });

  await run('palette names contain all visible text and descriptions retain denial reasons and shortcuts',async()=>{
    await click('#open-palette');
    const options=await paletteOptions();
    for(const [label,shortcut] of [['Preferences: Open Settings','Ctrl+,'],['Notifications: Mark all read',undefined]]){
      const option=options.find(option=>option.label===label);
      assert.ok(option,`visible palette option: ${label}`);
      assert.equal(option.disabled,false,`${label}: enabled`);
      assert.equal(option.shortcut,shortcut,`${label}: visible shortcut`);
    }
    await deniedOption('Git: Open pull request in browser','No pull request for this branch');
    await press(call,'Escape','Escape',27);
    await mouseDemoEvent(ev,call,'Repository deleted in a terminal');
    await click('#open-palette');
    await paletteOptions();
    const missing='Repository not found · The folder is missing.';
    for(const [label,shortcut] of [['Git: Stash changes…','Ctrl+Shift+S'],['Git: Pop latest stash'],['Git: Apply latest stash'],
      ['Git: Discard all changes…'],['View: Branches','Ctrl+4'],['View: Pull requests','Ctrl+2']]){
      await deniedOption(label,label.startsWith('View:')?`${missing} · evolcampus-web`:missing,shortcut);
    }
  });

  await run('merge 403 is cached as an action-specific token denial with an Accounts overlay link',async()=>{
    await pulls(36);await demo('token cannot merge');
    await action(merge,'Merge…',false,uncheckedPermission);
    await access('Write',[`Merge: Unknown · ${uncheckedPermission}`]);
    await click(merge);await clearLiveRegions(ev);await key('#server-action-confirm');
    assert.equal(await visible(ev,'#server-action-heading'),false);
    await action(merge,'Merge…',true,token);
    await action(approve,'Approve',false,uncheckedPermission);
    assert.equal(await visibleText(ev,'#server-action-outcome'),'The token does not allow this (403).');
    assertPoliteAnnouncements(await readLiveRegions(ev),['The token does not allow this (403). Nothing was changed. Check the connection in Settings › Accounts'],'403');
    await access('Write',[`Merge: Denied · ${token}`]);
    await checkAccountsOverlay(ev,call,'#server-pr-merge-reason a','Enter');
  });

  await run('role downgrade closes open merge and create panels and re-evaluates controls',async()=>{
    await pulls(36);await click(merge);await demo('role downgraded to read');
    assert.equal(await visible(ev,'#server-action-heading'),false);
    assert.match(await visibleText(ev,'#server-action-result'),/Your role on this repository is read-only Nothing was changed\./);
    for(const [id,name] of actions)await action(`#server-pr-${id}`,name,true,readOnly);
    await access('Read',[`Merge: Denied · ${readOnly}`]);
    await click('#repo-tab-1');await click('#view-workspace');
    // The existing PR on api is a separate read action; web's downgrade does not affect api.
    await pulls(41);await action(merge,'Merge…',false);
  });

  await run('role downgrade invalidates an open Create pull request draft without submitting it',async()=>{
    await click('#pr-open');await demo('role downgraded to read');
    assert.equal(await visible(ev,'#pull-request'),false);
    assert.equal(await visibleText(ev,'#feedback'),readOnly);
    await action('#pr-open','Create pull request…',true,readOnly);
  });

  await run('mergeability computing temporarily blocks activation and re-checks once',async()=>{
    await pulls(36);await demo('pull request changed');
    await action(merge,'Merge…',true,computing);
    assert.match(await visibleText(ev,'.server-readiness'),new RegExp(computing));
    await access('Write',[`Merge: Unknown · ${computing}`]);
    await key(merge);assert.equal(await visible(ev,'#server-action-heading'),false);
    await clearLiveRegions(ev);
    await waitFor(ev,()=>document.querySelector('#server-pr-merge:not([aria-disabled=true])'),'merge re-check completes');
    await action(merge,'Merge…',false);
    await click('#server-item-38');await click('#server-item-36');
    assertPoliteAnnouncements(await readLiveRegions(ev),['Merge is available for pull request #36.'],'merge re-check');
    await access('Write',['Merge: Granted']);
  });

  await run('changed PR with unknown permission enables Merge after computing, without dropping its hint',async()=>{
    await pulls(36);await demo('token cannot merge');
    await action(merge,'Merge…',false,uncheckedPermission);
    await demo('pull request changed');
    assert.equal(await visible(ev,'#server-action-heading'),false,'Merge was never opened');
    await action(merge,'Merge…',true,computing);
    await access('Write',[`Merge: Unknown · ${computing}`]);
    await waitFor(ev,()=>!document.querySelector('.server-readiness').innerText.includes('The provider is still checking'),
      'provider completes its mergeability check');
    await action(merge,'Merge…',false,uncheckedPermission);
    await access('Write',[`Merge: Unknown · ${uncheckedPermission}`]);
    await key(merge);assert.equal(await visible(ev,'#server-action-heading'),true);
  });
  finish();
});
