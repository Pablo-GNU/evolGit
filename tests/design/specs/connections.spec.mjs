import assert from 'node:assert/strict';
import {assertConfirmHints,atCooldownBoundary} from './activation-assertions.mjs';
import {inChrome} from '../lib/browser.mjs';
import {boardURL,controlLayoutIssues,focus,mouseClick,press,selectOption,typeText,wait,waitFor} from '../lib/helpers.mjs';
import {visible,visibleText} from '../lib/demo-events.mjs';
import {assertPoliteAnnouncements,clearLiveRegions,installLiveRegions,liveRegions,readLiveRegions} from '../lib/live-regions.mjs';

const guide='#connection-guide', list='#account-instances', cards=`${list} > li`;
const github=`${cards}:nth-child(1)`, self=`${cards}:nth-child(2)`;
const control=name=>`#connection-${name}`;
const provider=name=>`[name=connection-provider][value=${name}]`;
const sample='fixture-only-not-a-real-credential';
const endpoint='https://git-new.example.test:9443/ci/git';
const detected='✓ Detected', unknown='? Unknown until used';
const table=[
  ['Capability','GitHub','Gitea'],
  ['Pull requests & Issues (read)','Pull requests read, Issues read, Contents read, Metadata read','read:repository, read:issue'],
  ['CI status','Actions read (Metadata read)','read:repository'],
  ['Create pull requests','Pull requests read and write, Contents read (to read the template)','write:repository (also allows changing and deleting repository content)'],
  ['Profile picture and identity','No extra permission','read:user'],
];

const failures=[];
await inChrome(async ({open,size,ev,key,call,events,errors})=>{
  const themeKey='evolgit-desktop.appearance';
  let leakedToConsole=false;
  events.on('Runtime.consoleAPICalled',message=>{leakedToConsole||=JSON.stringify(message.args).includes(sample);});
  // Record transient writes as well as storage contents, starting before board initialization.
  await call('Page.addScriptToEvaluateOnNewDocument',{source:`(${marker=>{
    const write=Storage.prototype.setItem;
    window.fixtureStorageWrites=[];
    Storage.prototype.setItem=function(key,value){
      window.fixtureStorageWrites.push([String(key),String(value).includes(marker),this===localStorage]);
      return write.call(this,key,value);
    };
  }})(${JSON.stringify(sample)})`});
  const click=async selector=>{
    await ev(selector=>document.querySelector(selector).scrollIntoView({block:'nearest'}),selector);
    await mouseClick(ev,call,selector);
  };
  const text=selector=>visibleText(ev,selector);
  const shown=selector=>visible(ev,selector);
  const disabled=name=>ev(selector=>document.querySelector(selector).disabled,control(name));
  const value=name=>ev(selector=>document.querySelector(selector).value,control(name));
  const active=selector=>ev(selector=>document.activeElement.matches(selector),selector);
  const select=(name,option)=>selectOption(ev,call,control(name),option);
  const type=(name,value)=>typeText(ev,call,control(name),value);
  const next=()=>click(control('next')), back=()=>click(control('back'));
  const space=()=>press(call,' ','Space',32);
  const checkNoSecret=async label=>{
    const {leaks,writes,keys,session}=await ev((marker,liveRegions)=>{
      const entries=storage=>Object.entries(storage);
      const local=entries(localStorage), session=entries(sessionStorage);
      const channels={outerHTML:document.documentElement.outerHTML,innerText:document.documentElement.innerText,
        textContent:document.body.textContent,URL:location.href,title:document.title,
        attributes:[...document.querySelectorAll('*')].flatMap(el=>[...el.attributes].map(attr=>attr.value)).join('\n'),
        liveRegions:[...[...document.querySelectorAll(liveRegions)].map(el=>el.textContent),
          ...window.liveRegionLog.read().map(entry=>entry.text)].join('\n'),
        localStorage:JSON.stringify(local),sessionStorage:JSON.stringify(session)};
      return {leaks:Object.keys(channels).filter(channel=>channels[channel].includes(marker)),
        writes:window.fixtureStorageWrites,keys:local.map(([key])=>key).sort(),session:session.map(([key])=>key)};
    },sample,liveRegions);
    assert.deepEqual(leaks,[],`${label}: sample credential leaked to a page surface`);
    assert.equal(leakedToConsole,false,`${label}: sample credential leaked to console`);
    assert.deepEqual(keys,[themeKey],`${label}: only the theme is in localStorage`);
    assert.deepEqual(session,[],`${label}: sessionStorage is empty`);
    assert.ok(writes.length>0,`${label}: recorded the theme write`);
    assert.ok(writes.every(([name,hasSecret,isLocal])=>name===themeKey&&!hasSecret&&isLocal),`${label}: storage wrote only theme data`);
  };
  const secretEmpty=async label=>{
    assert.equal(await value('token'),'',`${label}: token field is empty`);
    assert.ok(await ev(()=>[...document.querySelectorAll('#connection-guide input[type=password]')].every(input=>input.value==='')),
      `${label}: every password field is empty`);
    await checkNoSecret(label);
  };
  const fillSecret=async label=>{
    await passwordField();await type('token',sample);
    assert.ok(await ev((selector,marker)=>document.querySelector(selector).value===marker,control('token'),sample),`${label}: fixture credential was typed`);
    await checkNoSecret(label);
  };
  const currentStep=()=>text(`${guide} [aria-current=step]`);
  const via=async name=>{
    await click('#add-connection');
    if(name!=='github')await key(name==='gitea'?'ArrowDown':'ArrowUp');
    assert.ok(await active(`${provider(name)}:checked`));
    await key('Enter');
    assert.equal(await currentStep(),'2. Connect');
  };
  const modalClosed=async opener=>waitFor(ev,opener=>!document.querySelector('#connection-guide').open&&document.activeElement.matches(opener),
    `guide to close and restore focus to ${opener}`,opener);
  const methodOptions=()=>ev(()=>[...document.querySelectorAll('#connection-method option')].map(option=>option.text));
  const noGiteaDevice=async()=>{
    assert.deepEqual(await methodOptions(),['Access token','Sign in with your browser (OAuth2)']);
    for(const selector of ['#connection-authorize','#connection-device','#connection-copy-code'])assert.equal(await shown(selector),false,selector);
  };
  const safeLink=async (selector,href)=>{
    assert.ok(await shown(selector),`${selector} must be rendered`);
    const link=await ev(selector=>{
      const a=document.querySelector(selector);
      return {href:a.getAttribute('href'),target:a.target,rel:[...a.relList].sort()};
    },selector);
    assert.deepEqual(link,{href,target:'_blank',rel:['noopener','noreferrer']});
  };
  const passwordField=async()=>{
    assert.ok(await shown('#connection-token'));
    assert.deepEqual(await ev(()=>{
      const input=document.querySelector('#connection-token');return [input.type,input.getAttribute('autocomplete')];
    }),['password','off']);
  };

  // Compare real tab stops to the order in which the controls are laid out.
  const tabbables=(root,index)=>ev((root,index)=>{
    const controls=[...document.querySelector(root).querySelectorAll('button,input,select,a[href]')].filter(el=>
      !el.disabled&&(el.type!=='radio'||el.checked)&&el.checkVisibility());
    if(typeof index==='number')controls[index]?.focus();
    const order=controls.map((el,index)=>{
      const target=el.type==='checkbox'&&el.labels?.length?el.labels[0]:el;
      const {top,bottom,left}=target.getBoundingClientRect();
      return {name:el.id||el.getAttribute('aria-label')||el.innerText,top,bottom,left,index};
    }).sort((a,b)=>a.top<b.bottom&&b.top<a.bottom?a.left-b.left:a.top-b.top);
    return {order,active:controls.indexOf(document.activeElement)};
  },root,index);
  const checkTabOrder=async (root,label)=>{
    const {order,active:previous}=await tabbables(root);
    assert.ok(order.length,`${label}: no tab stops`);
    const observed=[(await tabbables(root,order[0].index)).active];
    for(let i=1;i<order.length;i++){await key('Tab');observed.push((await tabbables(root)).active);}
    if(JSON.stringify(observed)!==JSON.stringify(order.map(({index})=>index)))failures.push(`${label}: Tab visual order ${JSON.stringify(order.map(({name,index})=>[name,index]))}, observed positions ${observed}`);
    if(root===guide){
      await key('Tab');if((await tabbables(root)).active!==order[0].index)failures.push(`${label}: Tab did not wrap to the first visual control`);
      await key('Tab',8);if((await tabbables(root)).active!==order.at(-1).index)failures.push(`${label}: Shift+Tab did not wrap to the last visual control`);
    }
    await tabbables(root,previous);
  };
  const geometry=async (name,root=guide,modal='#connection-guide')=>{
    if(root===guide)await ev(()=>{document.querySelector('.connection-guide-body').scrollTop=0;});
    else await ev(root=>document.querySelector(root).scrollIntoView({block:'center',container:'nearest'}),root);
    const {viewport,issues}=await ev((root,modal)=>{
      const page=document.scrollingElement,dialog=document.querySelector(modal),area=document.querySelector(root);
      const {top,bottom,left,right}=dialog.getBoundingClientRect();
      const issues=[];
      if(!dialog.matches(':modal')||left<0||top<0||right>innerWidth||bottom>innerHeight)issues.push(`dialog bounds ${[left,top,right,bottom]}`);
      if(page.scrollHeight>innerHeight||page.scrollWidth>innerWidth||scrollX||scrollY)issues.push(`page scroll ${page.scrollWidth}×${page.scrollHeight} @ ${scrollX},${scrollY}`);
      const scrollports=[dialog,area,area.closest('.settings-content'),dialog.querySelector('.connection-guide-body')].filter(Boolean);
      for(const el of new Set(scrollports)){
        if(el.scrollWidth>el.clientWidth)issues.push(`horizontal overflow at ${el.id||el.className} (${el.scrollWidth} > ${el.clientWidth})`);
      }
      for(const el of document.querySelectorAll('[hidden]')){
        if(el.getClientRects().length&&getComputedStyle(el).display!=='none')issues.push(`rendered [hidden]: ${el.id||el.localName}`);
      }
      for(const el of area.querySelectorAll('button,input,select,a[href]')){
        if(!el.checkVisibility())continue;
        // Visually hidden checkboxes have a full clickable label as their target.
        const target=el.type==='checkbox'&&el.labels?.length?el.labels[0]:el;
        const {width,height}=target.getBoundingClientRect();
        if(width<24||height<24)issues.push(`${el.id||el.innerText}: target ${width}×${height} < 24×24`);
      }
      return {viewport:`${innerWidth}×${innerHeight}`,issues};
    },root,modal);
    const label=`${viewport} ${name}`;
    failures.push(...[...issues,...await controlLayoutIssues(ev,root,['.connection-guide-body'])].map(issue=>`${label}: ${issue}`));
    await checkTabOrder(root,label);
  };
  const settingsShell=async label=>{
    const shell=await ev(()=>{
      const dialog=document.querySelector('#settings');
      const rail=dialog.querySelector('.category-rail').getBoundingClientRect();
      return {scrollTop:dialog.scrollTop,scrollLeft:dialog.scrollLeft,railTop:rail.top,dialogTop:dialog.getBoundingClientRect().top};
    });
    if(shell.scrollTop||shell.scrollLeft||shell.railTop<shell.dialogTop)failures.push(`${label}: Settings shell scrolled, clipping its rail: ${JSON.stringify(shell)}`);
  };

  for(const [width,height] of [[1440,900],[1024,640]]){
    await size(width,height);
    // Vary the query so the second viewport starts with fresh fixture cards, not a hash-only navigation.
    await open(boardURL('02-settings.html'),`?theme=evolgit&viewport=${width}#accounts`);
    await installLiveRegions(ev);
    assert.ok(await shown('.category-rail [aria-controls=accounts][aria-current=true]'),'#accounts selects Accounts');
    assert.ok(await shown('#accounts-title'),'#accounts shows the Accounts section');
    const count=()=>ev(selector=>document.querySelectorAll(selector).length,cards);
    const installed=await count();assert.equal(installed,2);
    for(const [card,name,host,login,method] of [[github,'GitHub','github.com','project-user','Browser sign-in'],[self,'Self-hosted Gitea','git.example.test:8443/dev/git','example-user','Access token']]){
      for(const [field,expected] of Object.entries({name,host,login,method,status:'✓ Connected'}))assert.equal(await text(`${card} [data-connection-${field}]`),expected);
      assert.deepEqual(await ev(card=>[...document.querySelectorAll(`${card} .connection-chips li`)].map(li=>[li.innerText.trim(),li.querySelector('[aria-hidden=true]')?.innerText]),card),
        [[`Pull requests & Issues · read · ${detected}`,'✓'],[`CI status · ${unknown}`,'?'],[`Profile picture · ${detected}`,'✓']]);
      for(const [action,label] of [['edit','Edit connection'],['test','Test connection'],['remove','Remove…']]){
        const selector=`${card} [data-connection-${action}]`;
        assert.equal(await text(selector),label);
        assert.equal(await ev(selector=>document.querySelector(selector).disabled,selector),false);
      }
    }
    assert.equal(await text(`${self} [data-connection-token]`),'Token ending …a3f9 · expires Jan 14, 2027');
    assert.equal(await text(`${self} [data-connection-ca]`),'Trusted: Internal CA');
    assert.equal(await text('#accounts caption'),'What each capability needs');
    assert.deepEqual(await ev(()=>[...document.querySelectorAll('#accounts tr')].map(row=>[...row.cells].map(cell=>cell.innerText.trim()))),table);
    assert.doesNotMatch(await text('#accounts'),/Allow EvolGit to create pull requests|\bRead-only\b/i);
    assert.equal(await shown('#accounts [role=switch]'),false);
    assert.equal(await shown('#connection-empty'),false);
    await geometry('Accounts cards',list,'#settings');

    await click('#add-connection');
    assert.ok(await shown(`${guide}:modal`));
    assert.equal(await text('#connection-guide-title'),'Add connection');
    assert.deepEqual(await ev(()=>[...document.querySelectorAll('.connection-stepper li')].map(li=>li.innerText)),['1. Provider','2. Connect','3. Check','4. Done']);
    assert.equal(await currentStep(),'1. Provider');
    assert.equal(await text('.connection-providers legend'),'Choose a provider');
    assert.deepEqual(await ev(()=>[...document.querySelectorAll('[name=connection-provider]')].map(el=>el.getAttribute('aria-label'))),['GitHub','Gitea','Gitea self-hosted']);
    assert.ok(await active(`${provider('github')}:checked`));
    await geometry('Provider');await focus(ev,provider('github'));
    for(const [arrow,name] of [['ArrowDown','gitea'],['ArrowDown','self'],['ArrowUp','gitea'],['ArrowUp','github']]){
      await key(arrow);assert.ok(await active(`${provider(name)}:checked`),`${arrow} selects ${name}`);
    }
    await key('Enter');assert.equal(await currentStep(),'2. Connect');
    assert.deepEqual(await methodOptions(),['Sign in with your browser (device code) · Recommended','Personal access token']);
    assert.match(await text('#connection-device'),/github\.com\/login\/device/);
    assert.equal(await text('#connection-device-code'),'ABCD-1234');
    assert.equal(await text('#connection-copy-code'),'Copy');assert.equal(await disabled('copy-code'),false);
    assert.match(await text('#connection-expiry'),/^Expires in \d{1,2}:\d{2}$/);
    assert.equal(await text('#connection-auth-status'),'Waiting for you to authorize…');
    await geometry('GitHub device code');
    await next();assert.equal(await text('#connection-method-error'),'Complete browser sign-in before testing.');
    await select('auth-demo','expired');
    assert.equal(await text('#connection-auth-status'),'Code expired — get a new code');assert.equal(await shown('#connection-device-code'),false);
    await click('#connection-authorize');assert.equal(await text('#connection-auth-status'),'Waiting for you to authorize…');
    await select('auth-demo','denied');assert.equal(await text('#connection-auth-status'),'Access denied');
    await next();assert.equal(await currentStep(),'2. Connect');
    await select('auth-demo','authorized');assert.equal(await text('#connection-auth-status'),'Authorized');
    await next();assert.equal(await text('#connection-check-identity'),'Connected as project-user');await back();

    await select('method','token');await passwordField();
    const ghScopes=await text('#connection-github-scopes');
    for(const check of [/Fine-grained token checklist/,/Choose the repositories/,/Metadata read \(automatic\), Contents read, Issues read, Pull requests read/,/Pull requests read and write only if you want to create/,/Actions read for CI status/])assert.match(ghScopes,check);
    await safeLink('#connection-github-scopes a','https://github.com/settings/personal-access-tokens/new');
    await geometry('GitHub token');
    await fillSecret('GitHub token');await next();await secretEmpty('GitHub token after Next');
    await back();await secretEmpty('GitHub token after Back from Check');
    await key('Escape');await modalClosed('#add-connection');

    await via('gitea');await noGiteaDevice();
    assert.ok(await shown('#connection-hosted-url[readonly]'));assert.equal(await value('hosted-url'),'https://gitea.com');
    assert.equal(await shown('#connection-server-url'),false);
    const teaScopes=await text('#connection-gitea-scopes');
    for(const check of [/Access token checklist/,/read:repository/,/read:issue/,/read:user/,/read:notification/,/write:repository only if you want to create/,/write:repository also allows changing and deleting repository content/])assert.match(teaScopes,check);
    await safeLink('#connection-gitea-token-link a','https://gitea.com/user/settings/applications');
    await geometry('Gitea hosted token');await select('method','browser');await noGiteaDevice();
    assert.match(await text('#connection-oauth'),/create an OAuth2 application.*Uncheck confidential client.*http:\/\/127\.0\.0\.1.*Client ID.*uses PKCE/);
    await click('#connection-open-gitea');assert.ok(await active('#connection-client-id'));
    assert.equal(await text('#connection-method-error'),'Enter your Gitea OAuth2 Client ID.');
    await type('client-id','example-public-client');await click('#connection-open-gitea');
    assert.equal(await text('#connection-auth-status'),'Waiting for you to authorize…');
    await select('auth-demo','redirect');assert.equal(await text('#connection-auth-status'),'Redirect mismatch — verify the redirect URI.');
    await select('auth-demo','authorized');await next();assert.equal(await text('#connection-check-identity'),'Connected as example-user');
    await back();assert.equal(await value('client-id'),'example-public-client');await key('Escape');

    await via('self');assert.equal(await text('#connection-server-title'),'Your server');
    assert.equal(await disabled('next'),true);
    for(const [input,message] of [['git.example.test','Enter a complete HTTPS URL.'],['http://git.example.test:8443/dev/git','Tokens are never sent over plain HTTP. Use an HTTPS URL.'],[`${endpoint}?query=1`,'Use a base URL without credentials, a query, or a fragment.']]){
      await type('server-url',input);await key('Enter');
      assert.equal(await text('#connection-server-result'),message);
      assert.ok(await active('#connection-server-url[aria-invalid=true]'));assert.equal(await disabled('next'),true);
    }
    await type('server-url',endpoint);await click('#connection-check-server');
    assert.match(await text('#connection-server-result'),/Gitea .* detected/);
    assert.equal(await text('#connection-server-probe'),`GET ${endpoint}/api/v1/version`);
    await geometry('Self-hosted server check');
    for(const [outcome,message] of [['other','⚠ Not a Gitea server'],['unreachable','⚠ Unreachable'],['certificate','⚠ Certificate not trusted by this computer']]){
      await select('server-demo',outcome);await click('#connection-check-server');
      assert.equal(await text('#connection-server-result'),message);assert.equal(await disabled('next'),true);
    }
    await click('label:has(#connection-ca-trust) .refresh-track');await click('#connection-ca-choose');
    assert.equal(await text('#connection-ca-apply'),'Trust it for this server only');
    await geometry('Self-hosted CA review');await click('#connection-ca-apply');await click('#connection-check-server');
    assert.equal(await disabled('next'),false);assert.equal(await text('#connection-ca-trusted'),'Trusted for this server only.');
    await next();await noGiteaDevice();assert.equal(await text('#connection-method-server'),endpoint.slice('https://'.length));
    assert.equal(await shown('#connection-gitea-token-link'),false);assert.equal(await text('#connection-self-token-note'),'On your server: Settings › Applications.');
    await select('method','browser');await noGiteaDevice();assert.ok(await shown('#connection-client-id'));
    await select('method','token');await fillSecret('self-hosted token');await next();
    await secretEmpty('self-hosted token after Next');
    assert.equal(await currentStep(),'3. Check');assert.equal(await text('#connection-check-identity'),'Connected as example-user');
    assert.deepEqual(await ev(()=>[...document.querySelectorAll('#connection-check-capabilities div')].map(row=>[row.querySelector('dt').innerText,row.querySelector('dd').innerText])),
      [['Repositories (read)',detected],['Pull requests & Issues (read)',detected],['CI status',unknown],['Profile picture',detected]]);
    assert.match(await text('#connection-check-success'),/Create pull requests: the server decides when you try$/);
    await geometry('Check success');
    for(const [outcome,problem,advice,action] of [
      ['invalid','Invalid token (401)','Replace the token and test the connection again.','Edit token'],
      ['permission','Insufficient permission (403): Pull requests & Issues (read)','Review the required read scopes and test the connection again.','Edit token'],
      ['unreachable','Unreachable','Check the address and network, then retry.','Back to connection'],
      ['certificate','Certificate not trusted by this computer','Check the server certificate before retrying.','Back to connection'],
      ['old','Server too old','Update Gitea on the server, then retry.','Back to connection'],
    ]){
      await select('check-demo',outcome);
      assert.equal(await text('#connection-check-problem'),problem);assert.equal(await text('#connection-check-advice'),advice);
      assert.equal(await text('#connection-fix'),action);assert.equal(await disabled('fix'),false);
      assert.equal(await text('#connection-retry'),'Retry');assert.equal(await disabled('retry'),false);
      assert.equal(await disabled('next'),true);assert.equal(await shown('#connection-check-success'),false);
      if(outcome==='invalid'){
        await click('#connection-fix');assert.ok(await active('#connection-token'));await secretEmpty('Edit token after 401');
        await wait(ev,650); // Wait out the 600 ms test cooldown before checking empty-token validation.
        await next();assert.equal(await currentStep(),'2. Connect');
        assert.equal(await text('#connection-method-error'),'Enter a sample access token.');
        await fillSecret('token re-entered after 401');await next();await secretEmpty('re-entered token after Next');
        assert.equal(await currentStep(),'3. Check');
      }
      if(outcome==='unreachable'){
        await geometry('Check failure');await click('#connection-retry');assert.equal(await text('#connection-check-problem'),problem);
      }
    }
    await select('check-demo','success');await next();
    assert.equal(await currentStep(),'4. Done');
    assert.equal(await text('label[for=connection-display-name]'),'Display name (optional)');
    assert.equal(await text('label:has(#connection-use-default)'),'Use as default account for new repositories');
    assert.equal(await ev(()=>document.querySelector('#connection-use-default').checked),false);
    await type('display-name','Team Forge');await focus(ev,'#connection-use-default');await space();
    await back();await next();assert.equal(await value('display-name'),'Team Forge');
    assert.ok(await ev(()=>document.querySelector('#connection-use-default').checked));
    await geometry('Done');assert.equal(await text('#connection-next'),'Finish');
    await clearLiveRegions(ev);await click('#connection-next');await modalClosed('#add-connection');
    assertPoliteAnnouncements(await readLiveRegions(ev),['Connection added: Team Forge'],'Finish');
    assert.equal(await count(),installed+1);assert.match(await text(`${cards}:last-child`),/Team Forge.*git-new\.example\.test:9443\/ci\/git.*✓ Connected.*Trusted: Internal CA/s);
    assert.equal(await ev(()=>document.querySelector('#default-account').selectedOptions[0].text),'Team Forge · git-new.example.test:9443/ci/git');
    await secretEmpty('Finish clears token');

    const test=`${github} [data-connection-test]`, edit=`${github} [data-connection-edit]`;
    await click(test);assert.equal(await text('#connection-guide-title'),'Test connection');
    assert.equal(await text('#connection-check-identity'),'Connected as project-user');
    assert.equal(await shown('#connection-next'),false);await key('Escape');await modalClosed(test);
    await click(edit);assert.equal(await text('#connection-guide-title'),'Edit connection');
    assert.equal(await text('#connection-authorize'),'Reconnect');assert.equal(await text('#connection-sign-out'),'Sign out');
    await clearLiveRegions(ev);await click('#connection-sign-out');
    assert.equal(await shown('#connection-sign-out'),true,'early pointer Sign out keeps the connection');
    await assertConfirmHints(ev,1,'early Sign out');
    await geometry('Edit browser sign-in');
    await focus(ev,'#connection-sign-out');await key('Enter');
    assert.equal(await shown('#connection-sign-out'),false);
    assert.ok(await active('#connection-authorize'));await key('Enter');
    assert.equal(await text('#connection-auth-status'),'Waiting for you to authorize…');
    await key('Escape');await modalClosed(edit);assert.match(await text(`${github} [data-connection-status]`),/Needs reconnect/);
    assert.deepEqual(await ev(selector=>[...document.querySelectorAll(`${selector} .connection-chips li`)].map(li=>li.innerText.split(' · ').at(-1)),github),[unknown,unknown,unknown]);
    await click(test);assert.equal(await text('#connection-check-problem'),'Needs reconnect');
    assert.equal(await text('#connection-fix'),'Reconnect');await key('Escape');

    const testSelf=`${self} [data-connection-test]`;
    await click(testSelf);assert.equal(await text('#connection-check-identity'),'Connected as example-user');
    await atCooldownBoundary(ev,async advance=>{
      await select('check-demo','permission');
      assert.equal(await text('#connection-fix'),'Edit token');
      assert.equal(await text(`${self} .connection-chips li:first-child`),'Pull requests & Issues · read · ! Not granted');
      await select('check-demo','success');await key('Escape');await modalClosed(testSelf);
      await click(`${self} [data-connection-edit]`);
      assert.equal(await value('server-url'),'https://git.example.test:8443/dev/git');
      assert.equal(await text('#connection-server-change'),'Changing the server signs this connection out.');
      await next();await passwordField();assert.equal(await text('#connection-token-label'),'Replace token');
      assert.equal(await text('#connection-token-current'),'Token ending …a3f9 · expires Jan 14, 2027');
      assert.equal(await value('token'),'');assert.equal(await text('#connection-next'),'Test connection');
      await clearLiveRegions(ev);await advance(599);
      await next();
      assert.equal(await currentStep(),'2. Connect','early Test connection leaves the guide on Connect');
      assert.equal(await text('#connection-check-identity'),'','early Test connection does not identify the account');
      assertPoliteAnnouncements(await readLiveRegions(ev),[],'early Test connection');
    });
    const retryAfter=await ev(()=>performance.now()+650);
    await geometry('Edit self-hosted token');
    await waitFor(ev,retryAfter=>performance.now()>=retryAfter,'self-hosted test cooldown to expire',retryAfter);
    await next();
    assert.equal(await text('#connection-check-identity'),'Connected as example-user');await key('Escape');

    // Refill before each exit so each clearing assertion can catch that exit independently.
    const selfEdit=`${self} [data-connection-edit]`;
    for(const [name,opener,label] of [
      ['github','#add-connection','GitHub token'],['gitea','#add-connection','hosted Gitea token'],
      ['self','#add-connection','self-hosted Gitea token'],['self',selfEdit,'self-hosted Replace token'],
    ]){
      const edit=opener===selfEdit;
      const connect=async()=>{
        if(name==='self'){
          if(!edit){await type('server-url',endpoint);await click('#connection-check-server');}
          await next();
        }
        if(name==='github')await select('method','token');
        assert.equal(await currentStep(),'2. Connect');await passwordField();
        if(edit)assert.equal(await text('#connection-token-label'),'Replace token');
      };
      const start=async()=>{
        if(edit)await click(opener);
        else await via(name);
        await connect();
        await secretEmpty(`${label} on open`);
      };
      await start();
      await fillSecret(label);await select('method','browser');await secretEmpty(`${label} after switching to browser`);
      await select('method','token');await passwordField();await secretEmpty(`${label} after switching back to token`);
      await fillSecret(label);await back();await secretEmpty(`${label} after Back from Connect`);
      if(name==='self')assert.equal(await value('server-url'),edit?'https://git.example.test:8443/dev/git':endpoint,'server URL survives Back');
      if(edit){
        assert.equal(await shown(control('back')),false,'Replace token cannot switch provider');
      } else {
        if(name==='self')await back(); // The self-hosted server step sits between Provider and Connect.
        await key(name==='self'?'ArrowUp':'ArrowDown');await key('Enter');
        await secretEmpty(`${label} after provider switch`);
        await back();
        await key(name==='self'?'ArrowDown':'ArrowUp');await key('Enter');
      }
      await connect();
      await passwordField();await secretEmpty(`${label} on return to Connect`);
      await fillSecret(label);await next();assert.equal(await currentStep(),'3. Check');await secretEmpty(`${label} after Next`);
      await back();await passwordField();await secretEmpty(`${label} after Back from Check`);
      for(const close of [()=>key('Escape'),()=>click(control('cancel'))]){
        await fillSecret(label);await close();await modalClosed(opener);
        await secretEmpty(`${label} after closing`);await start();
      }
      await key('Escape');await modalClosed(opener);
    }

    const remove=`${github} [data-connection-remove]`, cancel=`${github} [data-connection-keep]`;
    await click(remove);
    assert.ok(await active(cancel));assert.equal(await text(cancel),'Cancel');
    assert.equal(await text(`${github} [data-connection-confirm]`),'Remove GitHub? Repositories linked to it show No account. Nothing on the server is changed.');
    await geometry('Remove confirmation',github,'#settings');
    await key('Escape');assert.ok(await active(remove));assert.equal(await shown(cancel),false);assert.equal(await count(),installed+1);
    const accept=`${github} [data-connection-accept]`;
    await atCooldownBoundary(ev,async advance=>{
      for(let remaining=installed+1;remaining>0;remaining--){
        await click(remove);assert.ok(await active(cancel));
        if(remaining===installed+1){
          await clearLiveRegions(ev);await advance(599);
          await click(accept);
          assert.equal(await count(),remaining,'early pointer Remove connection keeps all cards');
          await assertConfirmHints(ev,1,'early Remove connection');
        }
        await focus(ev,accept);await key('Enter');assert.equal(await count(),remaining-1);
      }
    });
    assert.equal(await text('#connection-empty'),'No connections yet');assert.ok(await active('#add-connection'));
    assert.equal(await ev(()=>document.querySelector('#default-account').selectedOptions[0].text),'No default');
    console.log(`PASS ${width}×${height}: cards, provider flows, check/finish, edit, credential hygiene and empty state`);

    await click('.category-rail [aria-controls=appearance]');
    const profile='#show-profile-pictures', clear='#clear-picture-cache';
    assert.equal(await text('#profile-pictures-title'),'Profile pictures');
    assert.equal(await text('label:has(#show-profile-pictures) .group-title'),'Show profile pictures next to user names');
    assert.match(await text('#profile-pictures-help'),/only from the provider you connected.*cached on this computer.*never asks Gravatar.*initials are shown/);
    assert.ok(await ev(()=>document.querySelector('#show-profile-pictures[role=switch]').checked));
    assert.equal(await text('#profile-pictures .refresh-on'),'On');
    const cacheState=async filled=>{
      assert.equal(await text('#picture-cache-summary'),filled?'Picture cache: 14 pictures · 212 KB':'Picture cache: empty');
      assert.equal(await ev(selector=>document.querySelector(selector).disabled,clear),!filled);
      assert.equal(await shown('#picture-cache-empty'),!filled);
      if(!filled)assert.equal(await text('#picture-cache-empty'),'Nothing to clear');
    };
    await cacheState(true);
    await geometry('Profile pictures','#profile-pictures','#settings');
    await click(clear);assert.equal(await text('#picture-cache-question'),'Clear cached pictures? They are downloaded again when needed.');
    assert.ok(await active('#cancel-picture-cache'));await geometry('Clear picture cache confirmation','#profile-pictures','#settings');
    await clearLiveRegions(ev);await key('Escape');assert.ok(await active(clear));assert.equal(await shown('#picture-cache-confirm'),false);
    await cacheState(true);assertPoliteAnnouncements(await readLiveRegions(ev),[],'Canceled cache clear');
    await click(clear);await clearLiveRegions(ev);await focus(ev,'#confirm-picture-cache');await key('Enter');
    assert.ok(await active(profile));
    assert.equal(await shown('#picture-cache-confirm'),false);await cacheState(false);
    await click(clear);assert.equal(await shown('#picture-cache-confirm'),false);await cacheState(false);
    assertPoliteAnnouncements(await readLiveRegions(ev),['Picture cache cleared.'],'Clear cache once; an empty cache cannot be cleared again');
    await focus(ev,profile);await clearLiveRegions(ev);await space();
    assert.equal(await ev(()=>document.querySelector('#show-profile-pictures').checked),false);
    assert.equal(await text('#profile-pictures .refresh-off'),'Off');await cacheState(false);
    await space();assert.equal(await text('#profile-pictures .refresh-on'),'On');await cacheState(true);
    assertPoliteAnnouncements(await readLiveRegions(ev),['Show profile pictures next to user names: Off.','Show profile pictures next to user names: On.'],'Profile pictures Off → On');
    await checkNoSecret('after picture cache interactions');
    for(const query of ['picture','avatar','profile']){
      await click('.category-rail [aria-controls=keyboard]');await typeText(ev,call,'#shortcut-search',query);
      assert.equal(await text('#profile-pictures-search-result'),'Appearance · Profile pictures',query);
      await key('Tab');assert.ok(await active('#clear-shortcuts'));await key('Tab');assert.ok(await active('#profile-pictures-search-result'));
      await key('Enter');assert.ok(await active(profile));assert.ok(await shown('#profile-pictures'));
      await settingsShell(`${width}×${height} Profile pictures search (${query})`);
    }
    console.log(`PASS ${width}×${height}: Profile pictures, keyboard search and cache confirmation`);
  }
  assert.deepEqual(errors,[]);
});
assert.deepEqual(failures,[],`Settings geometry/focus regressions:\n${failures.join('\n')}`);
console.log('PASS: no dialog overflow, clipped, overlapping, undersized or hidden controls; visual Tab order at both sizes');
