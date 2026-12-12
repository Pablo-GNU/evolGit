import assert from 'node:assert/strict';
import {inChrome} from '../lib/browser.mjs';
import {focus,revealAndClick,boardURL,click,commitComposerStates,controlAX,enter,press,prEditorStateLabels,prRefusedMessage,pullRequestStates,serverPictureStates,stashStates,wait,workingTreeStates} from '../lib/helpers.mjs';
import {serverActionStates} from './server-action-states.mjs';
import {settingsOverlayThemes} from '../lib/audit-states.mjs';
import {assertServerAction,readOnly,uncheckedPermission} from '../lib/server-actions.mjs';
import {liveRegions} from '../lib/live-regions.mjs';
import {conflictsDemo,demoEvent,demoItems,workbenchDemo} from '../lib/demo-events.mjs';
await inChrome(async ({open,size,ev,key,call})=> {
  await call('Accessibility.enable');
  const ax=async(includeIgnored=false)=>{
    const {nodes}=await call('Accessibility.getFullAXTree');
    return nodes.filter(n=>includeIgnored||!n.ignored).map(n=>({id:n.nodeId,parent:n.parentId,children:n.childIds??[],ignored:n.ignored,role:n.role?.value,name:(n.name?.value||'').replace(/\s+/g,' ').trim(),description:(n.description?.value||'').replace(/\s+/g,' ').trim(),value:n.value?.value,props:Object.fromEntries((n.properties||[]).map(p=>[p.name,p.value?.value]))}));
  };
  const find=(nodes,role,re)=>nodes.filter(n=>n.role===role&&re.test(n.name));
  const report=(label,list)=>console.log(`${label}: ${JSON.stringify(list.slice(0,3).map(n=>({role:n.role,name:n.name.slice(0,70),description:n.description.slice(0,70),props:n.props})))}`);
  await size(1440,900);

  // ---- 01 Workbench
  await open(boardURL('01-workbench.html'),'?theme=evolgit');
  let t=await ax();
  const btn=find(t,'button',/^Notifications/);assert.equal(btn.length,1,'one global Notifications button');
  report('notifications button',btn);
  const unread=await ev(()=>document.querySelector('#notifications-badge').textContent.trim());
  assert.match(unread,/^\d+$/);
  assert.match(btn[0].name,new RegExp(`^Notifications,? ${unread} unread$`),'the unread count is part of the name');
  assert.equal(btn[0].props.hasPopup,'dialog');
  assert.equal(btn[0].props.expanded,false);
  assert.equal(btn[0].props.keyshortcuts,'Alt+N');
  for(const [role,name,shortcut] of [
    ['button',/^Open repository$/,'Control+O'],
    ['button',/^Clone repository$/,'Control+Shift+O'],
    ['button',/^Commands Ctrl\+P$/,'Control+P'],
    ['link',/^Settings$/,'Control+,'],
  ]){
    const nodes=find(t,role,name);
    assert.equal(nodes.length,1,`${role} ${name}`);
    assert.equal(nodes[0].props.keyshortcuts,shortcut,`${name} shortcut`);
  }
  const repos=await ev(()=>[...document.querySelectorAll('#repo-tabs [role="tab"] strong')].map(e=>e.textContent));
  for(const repo of repos)assert.equal(t.filter(n=>n.role==='button'&&n.name===`Close ${repo}`).length,1,`Close ${repo} is a named button`);
  const modal=async name=>{
    const nodes=(await ax()).filter(n=>n.role==='dialog'&&n.name===name);
    assert.equal(nodes.length,1,`${name} is exposed as a named dialog`);
    assert.equal(nodes[0].props.modal,true,`${name} is modal`);
  };
  await click(ev,'#open-palette');await modal('Command Palette');await key('Escape');
  await click(ev,'#open-repository');await modal('Open repository');await key('Escape');
  await click(ev,'#clone-repository');await modal('Clone repository');
  t=await ax();
  assert.equal(find(t,'tablist',/^Clone source$/).length,1);
  for(const [name,selected,disabled] of [[/^From URL$/,true,false],[/^From my accounts$/,false,true]]){
    const tab=find(t,'tab',name);
    assert.equal(tab.length,1);
    assert.equal(tab[0].props.selected,selected);
    assert.equal(Boolean(tab[0].props.disabled),disabled,`${name} disabled state`);
  }
  assert.match(find(t,'tab',/^From my accounts$/)[0].description,/Unavailable until a connection exists/,
    'the disabled accounts source explains itself');
  await enter(ev,'#clone-url','https://git.example.test/owner/ax-fixture.git');
  await click(ev,'#clone-submit');
  const progress=find(await ax(),'progressbar',/^Clone progress$/);
  assert.equal(progress.length,1);
  assert.deepEqual([progress[0].props.valuemin,progress[0].props.valuemax],[0,100]);
  assert.equal(typeof progress[0].value,'number');
  await key('Escape');await key('Escape');
  await click(ev,'#repo-tabs [data-action="close-repo"]');await modal(`Close ${repos[0]}?`);await key('Escape');
  console.log('PASS: header shortcuts, close controls, named modal dialogs, Clone tabs and progressbar are exposed');

  // open the list
  await ev(()=>document.querySelector('#notifications-button').click());await wait(ev,200);
  t=await ax();
  const dlg=find(t,'dialog',/Notifications/);report('notifications dialog',dlg);assert.ok(dlg.length>=1,'the list is exposed as a named dialog');
  assert.ok(dlg.some(n=>n.props.modal===true),'Notifications is exposed as modal');
  const rows=t.filter(n=>/Course progress CI failed|Report export tests passed|Merge paused|Could not refresh/.test(n.name)&&n.role==='button');
  console.log('notification rows exposed:',rows.length,rows.map(r=>r.name.slice(0,110)));
  const domRows=await ev(()=>[...document.querySelectorAll('#notification-feed .notification-row')].map(row=>row.title));
  assert.ok(domRows.length>0,'the fixture exposes notification rows');
  const namedRows=t.filter(n=>n.role==='button'&&domRows.some(title=>n.name.includes(title)));
  assert.equal(namedRows.length,domRows.length,'each DOM row is named in the accessibility tree');
  for(const title of domRows)assert.ok(namedRows.some(row=>row.name.includes(title)),title);
  for(const r of namedRows)assert.match(r.name,/(?:\d+ min ago|just now)/i,'row name carries the time');
  for(const r of rows)assert.ok(/evolcampus-(web|api)/.test(r.name),`row name carries the repository: ${r.name}`);
  for(const r of rows)assert.ok(/(Failed|Passed|Paused|Stale)/.test(r.name),`row name carries the state in text: ${r.name}`);
  // detail: run link and disabled control
  const open_=async re=>{await ev(()=>{document.querySelector('#notifications-back')?.click();});await ev(re=>{[...document.querySelectorAll('#notification-feed .notification-row')].find(r=>new RegExp(re).test(r.textContent)).click();},re);await wait(ev,200);return ax();};
  t=await open_('Course progress CI');let link=find(t,'link',/Open run on Gitea/);report('failed run link',link);assert.equal(link.length,1);
  t=await open_('Could not refresh');
  const dis=find(t,'button',/Open run on Gitea/);report('no-run control',dis);assert.equal(dis.length,1);assert.equal(dis[0].props.disabled,true,'exposed as disabled');assert.match(dis[0].description,/unavailable|No run link/,'the reason is its description');
  await ev(()=>document.querySelector('#notifications-dialog').close());

  // ref tree menu + live status
  await focus(ev,'#ref-tree button[data-ref="Local branches/feature/offline-sync"]');await press(call,'F10','F10',121,8);
  t=await ax();
  const menu=find(t,'menu',/^Ref tree$/);report('menu',menu);assert.equal(menu.length,1,'a named menu');
  assert.equal(find(t,'group',/^Visibility options for (feature\/)?offline-sync$/).length,1,'ref visibility group is named');
  const items=t.filter(n=>n.role==='menuitem');console.log('menu items:',items.map(i=>i.name+(i.props.disabled?' [disabled]':'')));
  assert.ok(items.some(i=>/^Hide branch/.test(i.name)&&!i.props.disabled));assert.ok(items.some(i=>/^Show all/.test(i.name)&&i.props.disabled===true),'Show all exposed as disabled while nothing is hidden');
  await revealAndClick(ev,call,'#app-menu [data-cmd=hide-ref]');
  t=await ax();
  const status=t.filter(n=>/Hid feature\/offline-sync/.test(n.name));report('status after hiding',status);
  const live=await ev(()=>{const s=document.querySelector('#visibility-status');return {live:s.getAttribute('aria-live'),atomic:s.getAttribute('aria-atomic'),text:s.textContent};});
  console.log('live region:',JSON.stringify(live));assert.equal(live.live,'polite');assert.match(live.text,/Hid feature\/offline-sync/);
  const hiddenRow=t.filter(n=>n.role==='button'&&/offline-sync/.test(n.name)&&/Hidden/.test(n.name));report('hidden tree row',hiddenRow);assert.ok(hiddenRow.length>=1,'the hidden state is part of the row name');
  const undo=find(t,'button',/^Undo/);assert.equal(undo.length,1);

  // External updates, watch limits and missing repositories.
  await open(boardURL('01-workbench.html'),'?theme=evolgit');
  const assertMenu=async trigger=>{
    const buttons=find(await ax(),'button',/^Demo events$/);
    assert.equal(buttons.length,1);
    assert.equal(buttons[0].props.hasPopup,'menu');assert.equal(buttons[0].props.expanded,false);
    await click(ev,trigger);
    const labels=await demoItems(ev,trigger), nodes=await ax();
    assert.equal(find(nodes,'menu',/^Demo events$/).length,1);
    assert.deepEqual(find(nodes,'menuitem',/./).map(item=>item.name),labels);
    assert.equal(find(nodes,'button',/^Demo events$/)[0].props.expanded,true);
    await key('Escape');
  };
  const assertStatus=async pattern=>{
    const nodes=await ax(true), byId=new Map(nodes.map(node=>[node.id,node]));
    const containingStatus=text=>{
      for(let node=byId.get(text.parent);node;node=byId.get(node.parent)){
        if(['status','alert'].includes(node.role))return node;
      }
    };
    if(Array.isArray(pattern)){
      const [first,...rest]=pattern.map(fragment=>find(nodes,'StaticText',fragment).map(containingStatus));
      assert.ok(first?.some(status=>status?.role==='status'&&status.props.live==='polite'&&rest.every(matches=>matches.includes(status))),
        `messages ${pattern.join(', ')} are exposed inside the same polite status`);
      return;
    }
    const status=find(nodes,'StaticText',pattern).map(containingStatus).find(Boolean);
    assert.equal(status?.role,'status',`message ${pattern} is exposed inside a status, not an alert`);
    assert.equal(status.props.live,'polite');
  };
  await assertMenu(workbenchDemo);
  for(const [event,id,panel,name] of [
    ['Commit made in a terminal','#outside-updates','outside-details',/^Updated outside EvolGit · \d+ changes?$/],
    ['Network path','#limited-watch','limited-details',/^Auto-refresh limited · checks every 10 s$/],
  ]){
    await demoEvent(ev,event);
    let chip=find(await ax(),'button',name);
    assert.equal(chip.length,1,`${name} has a meaningful button name`);
    assert.equal(chip[0].props.expanded,false);
    assert.equal(await ev(id=>document.querySelector(id).getAttribute('aria-controls'),id),panel);
    await click(ev,id);
    chip=find(await ax(),'button',name);
    assert.equal(chip[0].props.expanded,true);
    assert.ok(chip[0].props.controls,`${name} exposes its control relationship`);
    await key('Escape');
  }
  await demoEvent(ev,'Repository deleted in a terminal');
  t=await ax();
  const missing=find(t,'tab',/Not found/);
  assert.equal(missing.length,1,'only the missing tab includes Not found in its accessible name');
  assert.equal(missing[0].props.selected,true);
  assert.equal(find(t,'region',/^Repository not found$/).length,1,'missing panel is a labelled region');
  await assertStatus(/Repository not found/);
  console.log('PASS: Workbench external-change chips, menu, missing tab and labelled region are exposed');

  const commitTrigger=nodes=>{
    const trigger=find(nodes,'button',/^Commit…$/);
    assert.equal(trigger.length,1);
    assert.equal(trigger[0].props.hasPopup,'dialog');
    assert.equal(trigger[0].props.keyshortcuts,'Control+Enter');
    assert.equal(find(nodes,'dialog',/^Commit$/).length,0);
    assert.equal(find(nodes,'textbox',/^Subject$/).length,0);
  };
  const commitAmend=nodes=>{
    assert.equal(find(nodes,'textbox',/^Subject$/).length,1);
    assert.equal(find(nodes,'textbox',/^Body$/).length,1);
    assert.equal(find(nodes,'checkbox',/^Amend previous commit$/)[0]?.props.checked,'true');
    assert.equal(find(nodes,'combobox',/^Changes to include$/).length,1);
  };
  const publishedAmend=nodes=>{
    commitAmend(nodes);
    assert.equal(find(nodes,'StaticText',/already on origin\/.+force push/).length,1);
  };
  const skipConfirmation=nodes=>{
    const skip=find(nodes,'button',/^Skip hooks$/);
    assert.equal(skip.length,1);
    assert.match(skip[0].description,/pre-commit and commit-msg.*prepare-commit-msg and post-commit still run/);
    assert.equal(find(nodes,'button',/^Cancel$/).length,2,'both the skip confirmation and the commit modal can be cancelled');
  };
  const hookFailure=async nodes=>{
    assert.equal(find(nodes,'log',/^Hook output$/).length,1);
    for(const name of [/^Retry$/,/^Commit without hooks…$/])assert.equal(find(nodes,'button',name).length,1);
    await assertStatus([/pre-commit failed/, /Nothing was committed/]);
  };
  const composerChecks={
    'composer collapsed':commitTrigger,
    'composer expanded with amend':commitAmend,
    'composer published amend':publishedAmend,
    'composer skip confirmation':skipConfirmation,
    'composer hook failure':hookFailure,
    'composer slow hook':async nodes=>{
      assert.equal(find(nodes,'button',/^Stop$/).length,1);
      await assertStatus(/Hook is taking longer than usual/);
    },
    'commit trigger':commitTrigger,
    'commit modal open':nodes=>{
      assert.equal(find(nodes,'textbox',/^Subject$/).length,1);
      assert.equal(find(nodes,'textbox',/^Body$/).length,1);
      assert.equal(find(nodes,'button',/^Commit$/)[0]?.props.disabled,true);
      for(const name of [/^Amend previous commit$/,/^Skip pre-commit and commit-msg hooks$/])assert.equal(find(nodes,'checkbox',name).length,1);
      for(const name of [/^Advanced$/,/^Command$/])assert.equal(find(nodes,'DisclosureTriangle',name)[0]?.props.expanded,false);
      assert.equal(find(nodes,'checkbox',/^Allow empty commit$/).length,0);
    },
    'commit modal amend':commitAmend,
    'commit modal published amend':publishedAmend,
    'commit modal skip confirmation':skipConfirmation,
    'commit modal hook failure':hookFailure,
    'commit modal advanced open':nodes=>{
      assert.equal(find(nodes,'DisclosureTriangle',/^Advanced$/)[0]?.props.expanded,true);
      assert.equal(find(nodes,'checkbox',/^Allow empty commit$/).length,1);
    },
    'commit modal command open':nodes=>{
      assert.equal(find(nodes,'DisclosureTriangle',/^Command$/)[0]?.props.expanded,true);
      assert.equal(find(nodes,'StaticText',/^git commit -F -$/).length,1);
    },
  };
  for(const [label,selector,action] of commitComposerStates(demoEvent)){
    await open(boardURL('01-workbench.html'),'?theme=evolgit');await action(ev,call);
    const nodes=await ax();
    if(selector!=='#commit-open'){
      const dialog=find(nodes,'dialog',/^Commit$/);
      assert.equal(dialog.length,1,`${label}: exposes a named dialog`);
      assert.equal(dialog[0].props.modal,true);
      assert.equal(find(nodes,'button',/^Commit…$/).length,0,'workbench is inert while the modal is open');
    }
    await composerChecks[label](nodes);
  }
  console.log('PASS: commit trigger, native modal, disclosures, amend, skip confirmation and hook outcomes are exposed in the accessibility tree');

  const stashChecks={
    'stash composer':nodes=>{
      assert.equal(find(nodes,'region',/^Stash changes$/).length,1);
      const opener=find(nodes,'button',/^Stash changes…$/)[0];
      assert.equal(opener?.props.expanded,true);
      assert.equal(opener.props.keyshortcuts,'Control+Shift+S');
      assert.equal(find(nodes,'textbox',/^Message \(optional\)$/)[0]?.props.focused,true);
    },
    'stash detail':nodes=>{
      assert.equal(find(nodes,'region',/^Stash actions$/).length,1);
      assert.equal(find(nodes,'checkbox',/^Restore staged state \(--index\)$/).length,1);
      assert.match(find(nodes,'button',/^Pop into feature\/course-progress$/)[0]?.description,/Local changes overlap/);
    },
    'stash drop confirmation':nodes=>{
      const confirm=find(nodes,'button',/^Drop stash$/)[0];
      assert.match(confirm?.description,/Drop stash@\{0\} · Polish progress badges\?/);
      assert.match(confirm.description,/This stash cannot be restored from EvolGit after you leave this screen/);
      assert.equal(find(nodes,'button',/^Cancel$/)[0]?.props.focused,true);
    },
    'stash conflict banner':async nodes=>{
      const region=find(nodes,'region',/^Stash actions$/)[0];
      const byId=new Map(nodes.map(node=>[node.id,node]));
      const inStashActions=node=>{
        for(let parent=byId.get(node.parent);parent;parent=byId.get(parent.parent))if(parent===region)return true;
        return false;
      };
      assert.equal(find(nodes,'link',/^Resolve conflicts$/).filter(inStashActions).length,1);
      await assertStatus(/Stash applied with conflicts · stash kept/);
    },
    'stash branch form':nodes=>{
      const field=find(nodes,'textbox',/^Branch name$/)[0];
      assert.equal(field?.props.focused,true);
      assert.equal(field.description,'Enter a branch name');
      assert.equal(find(nodes,'button',/^Create branch$/)[0]?.props.disabled,true);
    },
  };
  for(const [label,,action] of stashStates(demoEvent)){
    await open(boardURL('01-workbench.html'),'?theme=evolgit');await action(ev,call);
    await stashChecks[label](await ax());
  }
  console.log('PASS: stash composer, detail, drop confirmation, conflict and branch form are exposed in the accessibility tree');

  const one=(nodes,role,name)=>{
    const matches=find(nodes,role,name);
    assert.equal(matches.length,1,`${role} ${name} is exposed once`);
    return matches[0];
  };
  const serverViewRoles=(nodes,label,selected)=>{
    const viewLists=find(nodes,'tablist',/^Repository view$/i);
    assert.equal(viewLists.length,1,`${label}: named repository view tablist`);
    const viewTabs=viewLists[0].children.map(id=>nodes.find(node=>node.id===id));
    assert.deepEqual(viewTabs.map(node=>[node.role,node.name,node.props.keyshortcuts]),[
      ['tab','Workspace','Control+1'],['tab','Pull requests 3','Control+2'],['tab','Issues 8','Control+3'],['tab','Branches 5','Control+4'],
    ],label);
    assert.deepEqual(viewTabs.map(node=>node.props.selected),viewTabs.map((_,i)=>i===selected),label);
    const panels=find(nodes,'tabpanel',new RegExp(`^${viewTabs[selected].name}$`));
    assert.equal(panels.length,1,`${label}: active tabpanel`);
    assert.deepEqual(find(nodes,'image',/\S/),[],`${label}: no named avatar images`);
    return panels[0];
  };
  for(const [label,selector,action] of serverPictureStates){
    await open(boardURL('01-workbench.html'),'?theme=evolgit');await action(ev,call);
    const nodes=await ax();
    const panel=serverViewRoles(nodes,label,selector==='#revisions'?0:1+Number(label==='server view issues'));
    if(label==='server view loading'){
      const withinPanel=node=>node.parent===panel.id||(node.parent&&nodes.some(parent=>parent.id===node.parent&&withinPanel(parent)));
      assert.equal(find(nodes,'StaticText',/^Loading pull requests…$/).filter(withinPanel).length,1,`${label}: loading status in the active panel`);
      assert.equal(await ev(()=>document.querySelector('#server-results').getAttribute('aria-busy')),'true');
    }
    console.log(`PASS: ${label} exposes the repository view roles and no named avatar images`);
  }
  const serverButtons={
    'Permissions open':[['#server-pr-merge','Merge…'],['#server-pr-approve','Approve',uncheckedPermission]],
    'PR merge panel':[['#server-action-confirm','Create a merge commit']],
    'PR review panel':[['#server-action-confirm','Submit change request','Enter a comment to submit.',true]],
    'PR close panel':[['#server-action-confirm','Close pull request']],
    'PR denied reasons':[['#server-pr-merge','Merge…',/Required checks are failing/,true],['#server-pr-approve','Approve',uncheckedPermission]],
    'Issue comment panel':[['#server-issue-comment','Comment…',uncheckedPermission],['#server-action-confirm','Add comment','Write a comment',true]],
    'Issue close panel':[['#server-issue-close','Close issue…',uncheckedPermission],['#server-action-confirm','Close issue']],
    'Issue denied reasons':[['#server-issue-comment','Comment…',readOnly,true],
      ['#server-issue-close','Close issue…',`${readOnly}. Providers may let authors close their own issues. That exception does not apply to the read-only role in this demo.`,true]],
    'Branches list':[],
    'Branch delete panel':[['#branch-confirm','Delete branch','Acknowledge the commits that are not in main',true]],
    'Branch bulk review':[['#branch-confirm','Delete selected branches']],
    'Branch Restore strip':[['#branch-restore','Restore',uncheckedPermission]],
  };
  const branchStates=new Set(['Branches list','Branch delete panel','Branch bulk review','Branch Restore strip']);
  for(const [label,,action] of serverActionStates)for(const theme of settingsOverlayThemes){
    await open(boardURL('01-workbench.html'),`?theme=${theme}`);await action(ev,call);
    const nodes=await ax();
    const issue=label.startsWith('Issue ');
    if(label==='Permissions open'){
      one(nodes,'dialog',/^Permissions$/);
      one(nodes,'table',/^Pull requests permissions$/);
      one(nodes,'rowheader',/^Approve$/);
      await revealAndClick(ev,call,'#close-permissions');
    }
    const [detailDepth]=issue?[2]:branchStates.has(label)?[3]:[1];
    serverViewRoles(label==='Permissions open'?await ax():nodes,`${label} ${theme}`,detailDepth);
    if(issue)one(nodes,'group',/^Issue actions$/);
    if(label==='Issue close panel')one(nodes,'combobox',/^Reason$/);
    for(const [selector,name,reason,disabled] of serverButtons[label])
      await assertServerAction(ev,call,selector,{name,reason,disabled});
    if(label==='Branches list'){
      await revealAndClick(ev,call,'#branch-item-0');
      await assertServerAction(ev,call,'#branch-detail-0-delete',{name:'Delete…',disabled:true,reason:'The default branch cannot be deleted'});
      await revealAndClick(ev,call,'#branch-item-5');
      await assertServerAction(ev,call,'#branch-detail-5-delete',{name:'Delete…',reason:uncheckedPermission});
      await revealAndClick(ev,call,'#branch-item-2');
      one(await ax(),'link',/^PR #38$/);
    }
    if(['PR merge panel','PR close panel','Issue close panel','Branch delete panel','Branch bulk review'].includes(label))
      assert.equal(one(nodes,'DisclosureTriangle',/^Request details$/).props.expanded,false,label);
    if(['PR merge panel','PR review panel','PR close panel','Issue comment panel','Issue close panel','Branch delete panel','Branch bulk review'].includes(label))
      assert.equal(one(nodes,'button',/^Cancel$/).props.focused,true,label);
    if(label==='Branch Restore strip')one(nodes,'region',/^Restore deleted branches$/);
    console.log(`PASS: ${label} ${theme} exposes named server actions and permission descriptions`);
  }
  for(const [label,,action] of workingTreeStates){
    await open(boardURL('01-workbench.html'),'?theme=evolgit');await action(ev,call);
    const nodes=await ax();
    one(nodes,'toolbar',/^Working tree actions$/);
    one(nodes,'group',/^Diff layout$/);
    assert.equal(one(nodes,'button',/^Unified$/).props.pressed,'true');
    assert.equal(one(nodes,'button',/^Split$/).props.pressed,'false');
    if(label==='working tree default'||label==='working tree expanded all'||label==='working tree collapsed all'){
      const expanded=[0,1,2].map(index=>label==='working tree expanded all'||(label==='working tree default'&&index===0));
      for(const [index,name] of [/^course-progress\.ts\b/,/^course-progress\.test\.ts\b/,/^progress-checklist\.md\b/].entries()){
        assert.equal(one(nodes,'button',name).props.expanded,expanded[index],label);
      }
      assert.equal(find(nodes,'region',/^Unified diff for /).length,expanded.filter(Boolean).length,label);
    } else if(label==='new file deletion opt-in'){
      one(nodes,'group',/^Delete progress-checklist\.md\?$/);
      assert.equal(one(nodes,'button',/^Cancel$/).props.focused,true);
      assert.equal(one(nodes,'checkbox',/^Delete this new file$/).props.checked,'false');
      const deletion=one(nodes,'button',/^Delete file progress-checklist\.md$/);
      assert.equal(deletion.props.disabled,true);
      assert.match(deletion.description,/notes\/progress-checklist\.md/);
    } else if(label==='slice 5 unavailable actions'){
      const stash=one(nodes,'button',/^Stash changes…$/);
      assert.equal(stash.props.disabled,true);
      assert.equal(stash.description,'Stash changes will be available in a later slice.');
      for(const name of [/^Discard all…$/,/^Discard changes to course-progress\.ts…$/,/^Discard hunk 1 of course-progress\.ts$/]){
        const discard=one(nodes,'button',name);
        assert.equal(discard.props.disabled,true);
        assert.equal(discard.description,'Discard is unavailable until Undo is verified on Windows and WSL.');
      }
      assert.equal(find(nodes,'button',/^Undo$/).length,0);
    } else if(label==='discard undo strip'){
      assert.equal(one(nodes,'button',/^Undo$/).description,'available for 30 s in this offline demo');
      await assertStatus(/^Discarded changes to course-progress\.ts$/);
    } else {
      const all=label==='discard all confirmation (checkbox checked)';
      const question=all?/^Discard all changes\?$/:/^Discard all changes to course-progress\.ts\?$/;
      one(nodes,'group',question);
      assert.equal(find(nodes,'dialog',question).length,0,'discard confirmation is inline');
      const cancel=one(nodes,'button',/^Cancel$/);
      const description=one(nodes,'button',all?/^Discard all$/:/^Discard$/).description;
      if(all){
        assert.match(description,/Staged and unstaged changes in these files will be lost\. Git cannot restore them\./);
        assert.match(description,/Tracked files restored to HEAD.*src\/features\/progress\/course-progress\.ts\s*\+3\s*−1.*src\/features\/progress\/course-progress\.test\.ts\s*\+4\s*−0.*New files that would be deleted.*notes\/progress-checklist\.md/);
        const checkbox=one(nodes,'checkbox',/^Also delete 1 new file \(untracked or staged as new\)$/);
        assert.equal(checkbox.props.checked,'true');
        assert.equal(checkbox.props.focused,true);
      } else {
        assert.match(description,/Git cannot restore them/);
        assert.equal(cancel.props.focused,true);
      }
    }
  }
  console.log('PASS: Working tree toolbar, accordion states, discard confirmations and Undo are exposed in the accessibility tree');

  const prPrimary=(nodes,name,description,disabled=false)=>{
    const control=one(nodes,'button',name);
    if(description instanceof RegExp)assert.match(control.description,description);
    else assert.equal(control.description,description);
    assert.equal(Boolean(control.props.disabled),disabled);
    assert.equal(control.props.keyshortcuts,'Control+Enter');
  };
  const prStates=pullRequestStates(demoEvent);
  const [, ,refuseVisualEdit]=prStates.find(([label])=>label===prEditorStateLabels.refused);
  for(const theme of settingsOverlayThemes){
    await open(boardURL('01-workbench.html'),`?theme=${theme}`);await refuseVisualEdit(ev,call);
    const nodes=await ax();
    assert.equal(one(nodes,'textbox',/^Description \(visual editor\)$/).props.focused,true);
    one(nodes,'button',/^Switch to Markdown$/);
    await assertStatus(new RegExp(`^${prRefusedMessage.replaceAll('.','\\.')}$`));
  }
  for(const [label,,action] of prStates){
    if(label===prEditorStateLabels.refused)continue;
    await open(boardURL('01-workbench.html'),'?theme=evolgit');await action(ev,call);
    const tree=await ax(label==='PR Visual description rendered');
    const nodes=tree.filter(node=>!node.ignored);
    switch(label){
      case 'PR form with template':
        one(nodes,'region',/^Create pull request$/);
        assert.equal(one(nodes,'textbox',/^Title$/).props.focused,true);
        one(nodes,'textbox',/^Description \(visual editor\)$/);
        one(nodes,'combobox',/^Template$/);
        assert.equal(one(nodes,'DisclosureTriangle',/^Request details$/).props.expanded,false);
        assert.deepEqual(find(nodes,'StaticText',/^git push -u origin feature\/course-progress\b/),[]);
        prPrimary(nodes,/^Push and create pull request$/,'Checked when you try');
        assert.equal(one(nodes,'link',/^Open on the web$/).description,'');
        await press(call,'a','KeyA',65,2);await press(call,'Backspace','Backspace',8);
        prPrimary(await ax(),/^Push and create pull request$/,'Enter a title',true);
        break;
      case 'PR Visual description rendered': {
        const editor=one(nodes,'textbox',/^Description \(visual editor\)$/);
        assert.equal(editor.props.multiline,true);
        assert.match(editor.description,/Control\+B bold.*Control\+Alt\+M switches editors.*Tab leaves the editor/);
        assert.deepEqual(find(nodes,'textbox',/^Description$/),[]);
        one(nodes,'toolbar',/^Formatting$/);
        assert.equal(one(nodes,'button',/^Visual$/).props.pressed,'true');
        assert.equal(one(nodes,'button',/^Markdown$/).props.pressed,'false');
        assert.equal(one(nodes,'button',/^Visual$/).props.keyshortcuts,'Control+Alt+M');
        const formLevel=one(nodes,'heading',/^Create pull request$/).props.level;
        assert.ok(Number.isInteger(formLevel),'the form heading exposes a level');
        const byId=new Map(tree.map(node=>[node.id,node]));
        const descendants=node=>node.children.flatMap(id=>{
          const child=byId.get(id);
          return [child,...descendants(child)];
        });
        const headings=descendants(editor).filter(node=>!node.ignored&&node.role==='heading');
        assert.deepEqual(headings.map(heading=>heading.name),['Summary','What changed','How to test']);
        let level=formLevel;
        for(const heading of headings){
          const next=heading.props.level;
          assert.ok(Number.isInteger(next)&&next>formLevel&&next<=level+1,
            `${heading.name}: level ${next} must be below the form heading (${formLevel}) without skipping a level after ${level}`);
          level=next;
        }
        one(nodes,'StaticText',/^Template note: Describe the user-visible change/);
        break;
      }
      case prEditorStateLabels.markdown:
        assert.equal(one(nodes,'textbox',/^Description$/).props.focused,true);
        assert.equal(one(nodes,'button',/^Markdown$/).props.pressed,'true');
        assert.equal(one(nodes,'button',/^Visual$/).props.pressed,'false');
        assert.deepEqual(find(nodes,'textbox',/^Description \(visual editor\)$/),[]);
        assert.deepEqual(find(nodes,'toolbar',/^Formatting$/),[]);
        break;
      case prEditorStateLabels.link:
        one(nodes,'group',/^Edit link$/);
        assert.equal(one(nodes,'button',/^Link$/).props.expanded,true);
        assert.equal(one(nodes,'textbox',/^URL$/).props.focused,true);
        one(nodes,'button',/^Apply$/);
        assert.equal(one(nodes,'button',/^Remove$/).props.disabled,true);
        break;
      case 'PR request details open':
        assert.equal(one(nodes,'DisclosureTriangle',/^Request details$/).props.expanded,true);
        one(nodes,'StaticText',/^git push -u origin feature\/course-progress\b/);
        break;
      case 'PR permission denied':
      case 'PR push rejected': {
        const permission=label==='PR permission denied';
        const message=permission?/The token cannot create pull requests \(403\)/:/Push rejected: the remote has newer commits/;
        await assertStatus(message);
        assert.equal(await ev(selector=>{
          const note=document.querySelector('#pr-failure');
          return Boolean(note.closest(selector)||note.querySelector(selector));
        },liveRegions),false,'in-form failure note must not repeat the live announcement');
        assert.deepEqual(find(nodes,'alert',/.*/),[]);
        prPrimary(nodes,permission?/^Create pull request$/:/^Push and create pull request$/,
          permission?/^The token cannot create pull requests \(403\)\.\s*Check the connection in Settings › Accounts The branch was pushed\. No pull request was created\.$/:'Checked when you try',permission);
        assert.equal(one(nodes,'link',/^Open on the web$/).description,'');
        if(permission){
          const name='Check the connection in Settings › Accounts';
          assert.equal(find(nodes,'link',/^Check the connection in Settings › Accounts$/).length,2,'one recovery link per denied control');
          for(const selector of ['#pr-failure-settings a','#pr-stage-reason a']){
            const link=await controlAX(call,selector);
            assert.deepEqual([link.role,link.name,link.description??''],['link',name,''],selector);
          }
        } else assert.equal(one(nodes,'button',/^Retry$/).description,'Push rejected: the remote has newer commits. Fetch and integrate first.');
        break;
      }
      case 'PR existing card':
        one(nodes,'region',/^#41 Add CSV report export$/);
        one(nodes,'link',/^Open on Gitea$/);
        break;
      case 'PR Gitea enabled form':
        prPrimary(nodes,/^Push and create pull request$/,'Checked when you try');
        assert.deepEqual(find(nodes,'StaticText',/read-only for pull requests/i),[]);
        assert.deepEqual(find(nodes,'link',/^Check the connection in Settings › Accounts$/),[]);
        assert.equal(one(nodes,'link',/^Open on the web$/).description,'');
        one(nodes,'button',/^Copy description$/);
        break;
      case 'PR partial failure card':
        one(nodes,'region',/^Created #57 · feature\/course-progress → main$/);
        one(nodes,'button',/^Retry reviewers$/);
        one(nodes,'link',/^Open on GitHub$/);
        await assertStatus(/Created #57 · Reviewers could not be added/);
        break;
      case 'PR template unreadable':
        assert.ok(find(nodes,'StaticText',/^Could not read the template\. Using the copy from the last fetch \(2 h ago\)$/).length);
        one(nodes,'button',/^Read again$/);
        break;
    }
  }
  console.log('PASS: PR editors, recovery, cards and provider links are exposed in the accessibility tree');

  await open(boardURL('03-conflicts.html'),'?theme=evolgit');
  await assertMenu(conflictsDemo);
  for(const [event,message] of [
    ['File changed on disk while resolving',/changed on disk while you were resolving/],
    ['Merge completed outside EvolGit',/merge was completed outside EvolGit/],
    ['Merge aborted outside EvolGit',/merge was aborted outside EvolGit/],
  ]){
    await demoEvent(ev,event,conflictsDemo);
    await assertStatus(message);
  }
  console.log('PASS: merge demo menu and external-change banners exposed as polite statuses, not alerts');

  // ---- 04 inbox
  await open(boardURL('04-notifications.html'),'?theme=evolgit');
  await ev(()=>{const el=[...document.querySelectorAll('#inbox [data-state]')].find(e=>e.getClientRects().length&&e.closest('[data-id=report]'));(el.closest('button,[role=option],li,tr')||el).click();});await wait(ev,200);
  t=await ax();link=find(t,'link',/Open run on GitHub/);report('04 passed run link',link);assert.equal(link.length,1);

  console.log('PASS: the accessibility tree exposes names, roles, states, descriptions and live regions as designed');
});
