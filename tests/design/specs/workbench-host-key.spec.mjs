import assert from 'node:assert/strict';
import {inChrome} from '../lib/browser.mjs';
import {boardURL,click,enter,waitFor} from '../lib/helpers.mjs';
import {assertPoliteAnnouncements,clearLiveRegions,installLiveRegions,readLiveRegions} from '../lib/live-regions.mjs';

await inChrome(async ({open,size,ev,key,errors})=>{
  const text=selector=>ev(selector=>document.querySelector(selector).innerText,selector);
  const writeTitleVisible=()=>ev(()=>[...document.querySelectorAll('#clone-host-key-dialog h3')]
    .some(heading=>heading.textContent==='If you accept'&&heading.getClientRects().length>0));
  const modal=id=>ev(id=>document.getElementById(id).matches(':modal'),id);
  const focused=()=>ev(()=>document.activeElement.id);
  const url='ssh://git.example.test:2222/owner/host-key-fixture.git';
  const facts=()=>ev(()=>[...document.querySelectorAll('#clone-host-key-facts div')]
    .map(row=>[row.querySelector('dt').textContent,row.querySelector('dd').textContent]));
  // Reads only the polite region under test; the Clone dialog publishes its own statuses.
  const announcements=async id=>{
    const entries=(await readLiveRegions(ev)).filter(entry=>entry.id===id);
    assertPoliteAnnouncements(entries,entries.map(({text})=>text),`polite region ${id}`);
    return entries.map(({text})=>text);
  };
  const hostKeyFacts=async()=>Object.fromEntries(await facts());
  // The failure arms the 600 ms cooldown; a retry before it expires is ignored.
  const afterCooldown=async()=>{
    const deadline=await ev(()=>performance.now()+700);
    await waitFor(ev,deadline=>performance.now()>=deadline,'the clone retry cooldown to expire',deadline);
  };
  const run=async (outcome,source=url)=>{
    if(!await ev(()=>document.querySelector('#clone-repository-dialog').open))await click(ev,'#clone-repository');
    await enter(ev,'#clone-url',source);
    await enter(ev,'#clone-outcome',outcome,'change');
    await click(ev,'#clone-submit');
    await waitFor(ev,()=>document.querySelector('#clone-host-key-dialog').open,'the host key confirmation');
  };

  await size(1440,900);await open(boardURL('01-workbench.html'),'?theme=macchiato');
  assert.deepEqual(await ev(()=>[...document.querySelectorAll('#clone-outcome option')].map(option=>[option.value,option.textContent])),[
    ['success','Success'],['auth','Authentication failed'],['network','Network unreachable'],['missing','Repository not found'],
    ['hostkey','SSH host key not known'],['hostkey-changed','SSH host key changed'],
  ],'the offline demo states reach both host-key screens');
  await installLiveRegions(ev);

  await clearLiveRegions(ev);
  await run('hostkey');
  assert.equal(await modal('clone-host-key-dialog'),true,'the host key confirmation is modal');
  assert.equal(await modal('clone-repository-dialog'),true,'the Clone dialog stays open underneath');
  assert.equal(await text('#clone-host-key-title'),'Confirm host key');
  assert.equal(await writeTitleVisible(),true,'an unknown key still explains acceptance under its own heading');
  const unknown=await hostKeyFacts();
  assert.deepEqual(Object.keys(unknown),['Host','Port','Key algorithm','SHA-256 fingerprint','Environment']);
  assert.deepEqual([unknown.Host,unknown.Port],[`git.example.test`,'2222']);
  assert.match(unknown['Key algorithm'],/^ED25519$/);
  assert.match(unknown['SHA-256 fingerprint'],/^SHA256:[A-Za-z0-9+/]{43}$/);
  assert.equal(unknown.Environment,'Windows');
  assert.match(await text('#clone-host-key-copy'),/Windows does not know this host key/);
  assert.match(await text('#clone-host-key-write'),/adds this key to the known_hosts file of Windows/);
  assert.match(await text('#clone-host-key-write'),/Nothing is trusted before you accept/);
  assert.match(await text('#clone-host-key-status'),/Accept only if the fingerprint matches/);
  assert.equal(await focused(),'clone-host-key-reject','Reject is focused by default');
  assert.deepEqual(await ev(()=>[...document.querySelectorAll('#clone-host-key-dialog button')]
    .filter(button=>button.getClientRects().length).map(button=>[button.id,button.disabled])),
  [['clone-host-key-reject',false],['clone-host-key-accept',false]]);
  assert.deepEqual(await announcements('clone-host-key-announcement'),
    ['Confirm the host key for git.example.test:2222 · Reject keeps the key untrusted.'],'the confirmation is announced politely');
  assert.match(await text('#clone-result'),/The host key for git\.example\.test:2222 is not known/);
  assert.equal(await ev(()=>document.querySelector('#clone-submit').textContent),'Try again');
  console.log('PASS: an unknown host key opens the confirmation with host, port, algorithm, SHA-256 fingerprint, environment, write note and Reject focused');

  await clearLiveRegions(ev);
  await key('Escape');
  assert.equal(await modal('clone-host-key-dialog'),false,'Escape rejects');
  assert.equal(await modal('clone-repository-dialog'),true);
  assert.equal(await focused(),'clone-submit','focus returns to the Clone dialog');
  assert.equal(await text('#clone-result'),'The host key for git.example.test:2222 is not known by Windows.',
    'rejecting keeps the unknown-key error');
  assert.deepEqual(await announcements('clone-milestone'),['Host key rejected · The clone was not retried.'],'Escape rejects politely');
  console.log('PASS: Escape rejects, announces politely, restores focus and leaves the failed clone retryable');

  await afterCooldown();
  await clearLiveRegions(ev);
  await run('hostkey');
  await clearLiveRegions(ev);
  await click(ev,'#clone-host-key-accept');
  assert.equal(await modal('clone-host-key-dialog'),false);
  assert.equal(await focused(),'clone-submit');
  assert.deepEqual(await announcements('clone-milestone'),['Host key accepted · The clone can be retried.'],'accepting is explicit');
  console.log('PASS: Accept is an explicit action that announces the acceptance and returns focus');

  await afterCooldown();
  await clearLiveRegions(ev);
  await run('hostkey-changed');
  assert.equal(await modal('clone-host-key-dialog'),true);
  assert.equal(await text('#clone-host-key-title'),'Host key changed');
  const changed=await hostKeyFacts();
  assert.deepEqual([changed.Host,changed.Port,changed.Environment],[`git.example.test`,'2222','Windows']);
  assert.match(changed['Key algorithm'],/^RSA$/);
  assert.notEqual(changed['SHA-256 fingerprint'],unknown['SHA-256 fingerprint']);
  assert.match(changed['SHA-256 fingerprint'],/^SHA256:[A-Za-z0-9+/]{43}$/);
  assert.match(await text('#clone-host-key-copy'),/differs from the one Windows already stores/);
  assert.match(await text('#clone-host-key-write'),/stored known_hosts entry for git\.example\.test:2222 stays untouched/);
  assert.match(await text('#clone-host-key-status'),/Nothing is written for a changed key/);
  assert.deepEqual(await ev(()=>[...document.querySelectorAll('#clone-host-key-dialog button')]
    .filter(button=>button.getClientRects().length).map(button=>button.id)),['clone-host-key-reject'],
  'the changed-key state offers no acceptance');
  assert.equal(await focused(),'clone-host-key-reject');
  const acceptanceHeadingVisible=await writeTitleVisible();
  await click(ev,'#clone-host-key-reject');
  assert.equal(await modal('clone-host-key-dialog'),false);
  assert.equal(await modal('clone-repository-dialog'),true);
  assert.deepEqual({acceptanceHeadingVisible,result:await text('#clone-result')},{
    acceptanceHeadingVisible:false,result:'The host key for git.example.test:2222 has changed since Windows last trusted it.',
  });
  await key('Escape');
  assert.equal(await modal('clone-repository-dialog'),false);
  console.log('PASS: a changed host key cannot be accepted, has no acceptance control and stays rejectable');

  await run('hostkey-changed','ssh://[2001:db8::1]/owner/host-key-fixture.git');
  await click(ev,'#clone-host-key-reject');
  assert.equal(await text('#clone-result'),'The host key for [2001:db8::1]:22 has changed since Windows last trusted it.',
    'the changed-key result keeps the IPv6 address intact and includes the default SSH port');
  assert.deepEqual(errors,[]);
});
