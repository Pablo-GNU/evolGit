import assert from 'node:assert/strict';
import {assertConfirmHints,atCooldownBoundary} from './activation-assertions.mjs';
import {clearLiveRegions,installLiveRegions} from '../lib/live-regions.mjs';
import {inChrome} from '../lib/browser.mjs';
import {boardURL,focus,mouseClick,selectOption,typeText} from '../lib/helpers.mjs';
import {visible,visibleText} from '../lib/demo-events.mjs';

const guide='#connection-guide', self='#account-instances > li:nth-child(2)';
const url='https://git-new.example.test:9443/ci/git';

await inChrome(async ({open,size,ev,key,call,errors})=>{
  const load=()=>open(boardURL('02-settings.html'),'#accounts');
  const click=async selector=>{
    await ev(selector=>document.querySelector(selector).scrollIntoView({block:'nearest'}),selector);
    await mouseClick(ev,call,selector);
  };
  const select=(name,value)=>selectOption(ev,call,`#connection-${name}`,value);
  const type=(name,value)=>typeText(ev,call,`#connection-${name}`,value);
  const text=selector=>visibleText(ev,selector);
  const shown=selector=>visible(ev,selector);
  const disabled=selector=>ev(selector=>document.querySelector(selector).disabled,selector);
  const checked=()=>ev(()=>document.querySelector('#connection-ca-trust').checked);
  const fingerprint=()=>text('#connection-ca-fingerprint');
  const serverResult=()=>text('#connection-server-result');
  const noBypass=async selector=>{
    assert.doesNotMatch(await text(selector),/(ignore|disable|skip|bypass)[^.]{0,40}(certificate|TLS|validation|verification)|accept any certificate|trust all/i,
      'certificate verification is never disabled globally');
  };
  const newSelf=async()=>{
    await click('#add-connection');await key('ArrowUp');await key('Enter');
    assert.equal(await text('#connection-server-title'),'Your server');
    await type('server-url',url);
  };
  const probeUntrusted=async()=>{
    await select('server-demo','certificate');await click('#connection-check-server');
    assert.equal(await serverResult(),'⚠ Certificate not trusted by this computer');
    assert.equal(await disabled('#connection-next'),true);
  };

  await size(1440,900);await load();await installLiveRegions(ev);
  assert.doesNotMatch(await text('#account-instances > li:first-child'),/certificate authority|internal CA/i);
  assert.match(await text(self),/Trusted: Internal CA/);
  await noBypass('#accounts');
  await click('#add-connection');await key('Enter');
  assert.equal(await shown('#connection-ca'),false,'GitHub has no CA override');
  await key('Escape');
  await click('#add-connection');await key('ArrowDown');await key('Enter');
  assert.equal(await shown('#connection-hosted-url'),true);
  assert.equal(await shown('#connection-ca'),false,'hosted Gitea has no CA override');
  await key('Escape');

  await newSelf();await probeUntrusted();
  assert.match(await text('label:has(#connection-ca-trust)'),/Trust this server’s certificate authority \(git-new\.example\.test:9443\)/);
  assert.match(await text('#connection-ca-help'),/this instance only.*certificate checks stay on everywhere else/i);
  await noBypass(guide);
  assert.equal(await checked(),false);
  assert.equal(await shown('#connection-ca-choose'),false);
  await click('label:has(#connection-ca-trust) .refresh-track');
  assert.equal(await checked(),true);
  assert.match(await text('#connection-ca-warning'),/No certificate chosen: connections to this server will fail/);
  assert.match(await ev(()=>document.querySelector('#connection-ca-trust').getAttribute('aria-describedby')),/\bconnection-ca-warning\b/);
  await click('#connection-ca-choose');
  assert.match(await text('#connection-ca-details'),/internal-ca\.pem.*Issuer: Internal CA.*Expires 2028-11-18.*SHA-256 fingerprint:/s);
  const initialFingerprint=await fingerprint();
  assert.match(initialFingerprint,/^(?:[0-9A-F]{2}:){31}[0-9A-F]{2}$/,'colon-separated SHA-256 fingerprint');
  assert.equal(await shown('#connection-ca-trusted'),false,'a selected file is not trusted before confirmation');
  assert.equal(await disabled('#connection-next'),true);
  assert.equal(await text('#connection-ca-apply'),'Trust it for this server only');
  await click('#connection-ca-apply');
  assert.equal(await text('#connection-ca-trusted'),'Trusted for this server only.');
  assert.equal(await disabled('#connection-next'),true,'recheck the server after selecting its CA');
  await click('#connection-check-server');
  assert.match(await serverResult(),/Gitea .* detected/);
  assert.equal(await disabled('#connection-next'),false);
  assert.equal(await text('#connection-ca-choose'),'Replace CA file…');
  let replacement;
  await atCooldownBoundary(ev,async()=>{
    await click('#connection-ca-choose');await select('ca-sample','1');
    assert.match(await text('#connection-ca-details'),/internal-ca-2029\.pem.*Internal CA \(2029\).*2031-11-18/s);
    replacement=await fingerprint();
    assert.match(replacement,/^(?:[0-9A-F]{2}:){31}[0-9A-F]{2}$/);assert.notEqual(replacement,initialFingerprint);
    await clearLiveRegions(ev);await click('#connection-ca-apply');
    assert.equal(await shown('#connection-ca-apply'),true,'early replacement leaves the CA chooser open');
    assert.equal(await disabled('#connection-next'),false,'early replacement does not invalidate the previous check');
    await assertConfirmHints(ev,1,'early CA replacement');
    await focus(ev,'#connection-ca-apply');await key('Enter');
  });
  assert.equal(await fingerprint(),replacement);
  await focus(ev,'#connection-ca-remove');await key('Enter');
  assert.equal(await ev(()=>document.activeElement.id),'connection-ca-choose');
  assert.equal(await shown('#connection-ca-details'),false);
  assert.equal(await shown('#connection-ca-warning'),true);
  assert.equal(await disabled('#connection-next'),true);
  assert.match(await text('#connection-guide-status'),/Certificate removed for git-new\.example\.test:9443/);
  await click('label:has(#connection-ca-trust) .refresh-track');
  assert.equal(await shown('#connection-ca-options'),false);
  await probeUntrusted();
  await click('label:has(#connection-ca-trust) .refresh-track');
  assert.equal(await shown('#connection-ca-warning'),true,'turning trust back on does not restore the removed CA');
  await key('Escape');
  console.log('PASS: cert failures gate the guide; CA details, explicit per-server trust, replace and keyboard remove work');

  await click(`${self} [data-connection-edit]`);
  assert.equal(await checked(),true);
  assert.equal(await fingerprint(),initialFingerprint,'another instance’s CA changes did not affect this connection');
  assert.match(await text('#connection-server-change'),/Changing the server signs this connection out/);
  await click('#connection-next');
  assert.match(await text('#connection-token-current'),/^Token ending …a3f9 · expires Jan 14, 2027$/);
  await type('token','fixture-old-server-input');await click('#connection-back');
  await type('server-url',url);
  assert.equal(await checked(),false);
  assert.equal(await shown('#connection-ca-details'),false);
  await probeUntrusted();
  assert.match(await text('#connection-ca-host'),/git-new\.example\.test:9443/);
  assert.equal(await checked(),false,'the original host’s CA was not reused');
  await select('server-demo','detected');await click('#connection-check-server');await click('#connection-next');
  assert.equal(await shown('#connection-token-current'),false,'no previous token summary for a different server');
  assert.equal(await ev(()=>document.querySelector('#connection-token').value),'','a typed token was discarded when the URL changed');
  await click('#connection-next');
  assert.equal(await text('#connection-method-error'),'Enter a sample access token.');
  assert.equal(await ev(()=>document.activeElement.id),'connection-token');
  await type('token','fixture-new-server-input');await click('#connection-next');
  const saved=await text(self);
  await atCooldownBoundary(ev,async()=>{
    await click('#connection-next');assert.equal(await text('#connection-next'),'Finish');
    await clearLiveRegions(ev);await click('#connection-next');
    assert.equal(await shown(guide),true,'early Finish leaves the standalone guide open');
    assert.equal(await text(self),saved,'early Finish keeps the original endpoint and credential');
    await assertConfirmHints(ev,1,'early standalone Finish');
    await focus(ev,'#connection-next');await key('Enter');
    assert.equal(await shown(guide),false,'fresh Enter finishes the endpoint change');
  });
  assert.match(await text(self),/git-new\.example\.test:9443\/ci\/git.*Token ending …b701/s);
  assert.doesNotMatch(await text(self),/Internal CA|…a3f9|fixture-(?:old|new)-server-input/);
  console.log('PASS: changing the server drops its CA and credentials; only the new token and endpoint are used');

  await size(740,680);await open(boardURL('02-settings.html'),'?theme=evolgit#accounts');
  await click(`${self} [data-connection-edit]`);
  const geometry=await ev(()=>{
    const modal=document.querySelector('#connection-guide'),body=modal.querySelector('.connection-guide-body');
    const {left,right,top,bottom}=modal.getBoundingClientRect();
    const fingerprint=document.querySelector('#connection-ca-fingerprint').getBoundingClientRect();
    return {fits:left>=0&&right<=innerWidth&&top>=0&&bottom<=innerHeight,
      noPageOverflow:document.documentElement.scrollWidth<=innerWidth,
      noBodyOverflow:body.scrollWidth<=body.clientWidth,
      fingerprintFits:fingerprint.width>0&&fingerprint.right<=body.getBoundingClientRect().right};
  });
  assert.deepEqual(geometry,{fits:true,noPageOverflow:true,noBodyOverflow:true,fingerprintFits:true});
  assert.deepEqual(errors,[]);
  console.log('PASS: self-hosted edit dialog and its fingerprint fit at 740 × 680');
});
