import assert from 'node:assert/strict';
import {once} from 'node:events';
import {inChrome} from '../lib/browser.mjs';
import {boardURL,checkAccountsOverlay,focus,mouseClick,mouseDemoEvent,press,renderedControlIssues,revealAndClick,selectOption,
  serverPictureStates,settleScroll,typeText,waitFor,waitForPRTemplate,waitForServerLoad} from '../lib/helpers.mjs';
import {visible,visibleText} from '../lib/demo-events.mjs';
import {assertPoliteAnnouncements,clearLiveRegions,installLiveRegions,readLiveRegions} from '../lib/live-regions.mjs';

const board=boardURL('01-workbench.html');
const tabs=['workspace','pulls','issues','branches'];
const webLabels=['Workspace','Pull requests 3','Issues 8','Branches 5'];
const apiLabels=['Workspace','Pull requests 2','Issues 3','Branches 3'];
const rate='GitHub rate limit reached. Resets in 12 min.';
const permission='This token cannot read pull requests. Check the connection in Settings › Accounts.';
const results='#server-results', detail='#server-detail-pane', search='#server-search';
const opened='New pull request #42: Keep progress badges in sync';

await inChrome(async ({open,size,ev,call,events,errors})=>{
  const failures=[];
  const text=selector=>visibleText(ev,selector);
  const exact=async(selector,expected)=>assert.equal(await text(selector),expected,selector);
  const shown=async selector=>assert.ok(await visible(ev,selector),`${selector} must render`);
  const gone=async selector=>assert.equal(await visible(ev,selector),false,`${selector} must not render`);
  const active=()=>ev(()=>document.activeElement.id);
  const focusIs=async id=>assert.equal(await active(),id,'focused element');
  const click=selector=>mouseClick(ev,call,selector);
  const reveal=selector=>revealAndClick(ev,call,selector);
  const type=(selector,value)=>typeText(ev,call,selector,value);
  const demo=label=>mouseDemoEvent(ev,call,`Server: ${label}`);
  const key=(key,code=key,number,mods=0)=>press(call,key,code,number,mods);
  const escapeKey=()=>key('Escape','Escape',27);
  const enter=()=>key('Enter','Enter',13);
  const shortcut=n=>key(String(n),`Digit${n}`,48+n,2);
  const load=()=>waitForServerLoad(ev);
  const busy=value=>waitFor(ev,(value)=>document.querySelector('#server-results').getAttribute('aria-busy')===String(value),`aria-busy=${value}`,value);
  const waitText=(selector,expected)=>waitFor(ev,(selector,expected)=>{
    const el=document.querySelector(selector);return el?.getClientRects().length&&el.innerText.trim()===expected;
  },expected,selector,expected);
  const enabled=selector=>ev(selector=>document.querySelector(selector).matches(':enabled:not([aria-disabled=true])'),selector);
  const rows=()=>ev(()=>[...document.querySelectorAll('#server-list button')].filter(el=>el.checkVisibility())
    .map(row=>Number(row.querySelector('.server-row-title .mono').innerText.slice(1))));
  const expectRows=async expected=>assert.deepEqual(await rows(),expected,'rendered results in order');
  const selected=async n=>assert.equal(await ev(()=>document.querySelector('#server-list button[aria-current=true]')?.id),`server-item-${n}`);
  const select=n=>reveal(`#server-item-${n}`);
  const segment=async(state,count)=>{
    const s=`#server-states [data-filter="${state}"]`;
    await click(s);assert.equal(await ev(s=>document.querySelector(s).getAttribute('aria-pressed'),s),'true');
    if(count!==undefined)assert.match(await text('#server-heading'),new RegExp(` · ${count}$`));
  };
  const option=(field,value)=>selectOption(ev,call,`#server-${field}`,value);
  const view=async name=>{await click(`#view-${name}`);if(name!=='workspace')await load();};
  const repo=n=>click(`#repo-tab-${n}`);
  const chosen=async (name,labels)=>{
    await shown('#rail-repo');await shown('#worktree-0');
    const state=await ev(()=>{
      const tablist=document.querySelector('#repository-views');
      return {role:tablist.getAttribute('role'),under:tablist.getBoundingClientRect().top>=document.querySelector('#repo-tabs').getBoundingClientRect().bottom-.5,
        tabs:[...tablist.children].map(tab=>{
          const target=tab.getAttribute('aria-controls'), panel=document.getElementById(target);
          return [tab.getAttribute('role'),tab.innerText.replace(/\s+/g,' ').trim(),tab.getAttribute('aria-selected'),target,panel.getAttribute('role'),
            panel.getAttribute('aria-labelledby'),!panel.hidden,tab.tabIndex];
        })};
    });
    assert.deepEqual(state,{role:'tablist',under:true,tabs:tabs.map((tab,i)=>[
      'tab',labels[i],String(tab===name),`view-${tab}-panel`,'tabpanel',`view-${tab}`,tab===name,tab===name?0:-1])});
  };
  const announced=async(label,expected)=>assertPoliteAnnouncements(await readLiveRegions(ev),expected,label);
  const link=async(selector,label,url)=>{
    await exact(selector,label);
    const info=await ev(selector=>{
      const a=document.querySelector(selector);return [a.href,a.target,[...a.relList].sort()];
    },selector);
    assert.deepEqual(info,[url,'_blank',['noopener','noreferrer']]);
  };
  const recent=async name=>{
    await click('#open-repository');
    const index=await ev(name=>[...document.querySelectorAll('#recent-repositories li')].findIndex(li=>li.querySelector('strong').innerText.trim()===name),name);
    assert.ok(index>=0,`Recent includes ${name}`);
    await reveal(`#recent-repositories li:nth-child(${index+1}) button`);
    await exact('#rail-repo',name);
  };
  const scenario=async(label,fn,width=1440,height=900)=>{
    try {
      await size(width,height);await open(board);await installLiveRegions(ev);
      await fn();console.log(`PASS: ${label}`);
    } catch(error){failures.push(label);console.error(`FAIL: ${label}\n${error.stack}`);}
  };

  await scenario('repository view tablist, shortcuts and non-mutating palette actions',async()=>{
    await chosen('workspace',webLabels);
    const index=await text('#stage-target');
    const tree=await text('#file-summary');
    await click('#view-workspace');
    await key('ArrowRight','ArrowRight',39);await focusIs('view-pulls');await chosen('pulls',webLabels);
    await key('ArrowRight','ArrowRight',39);await focusIs('view-issues');await chosen('issues',webLabels);
    await key('ArrowLeft','ArrowLeft',37);await focusIs('view-pulls');await chosen('pulls',webLabels);
    await focus(ev,'#view-workspace');await focusIs('view-workspace');await chosen('pulls',webLabels);
    await enter();await chosen('workspace',webLabels);
    await focus(ev,'#view-issues');await focusIs('view-issues');await chosen('workspace',webLabels);
    await key(' ','Space',32);await load();await chosen('issues',webLabels);
    for(const n of [1,2,3,4]){
      await shortcut(n);await focusIs(`view-${tabs[n-1]}`);await chosen(tabs[n-1],webLabels);
    }
    for(const [name,command] of [['workspace','View: Workspace'],['pulls','View: Pull requests'],['issues','View: Issues'],['branches','View: Branches']]){
      await key('p','KeyP',80,2);
      const query=await ev(()=>`#${document.activeElement.id}`);
      assert.ok(await ev(()=>document.activeElement.closest('#palette')!==null),'palette query focused');
      await type(query,command);
      await exact('#command-list [role=option]:first-child strong',command);
      assert.deepEqual(await ev(query=>[
        document.querySelector('#command-0').getAttribute('aria-selected'),document.querySelector('#command-0').getAttribute('aria-disabled'),
        document.querySelector(query).getAttribute('aria-activedescendant'),
      ],query),['true',null,'command-0'],'first enabled read-only result preselects');
      await enter();await chosen(name,webLabels);await focusIs(`view-${name}`);
    }
    await shortcut(1);await exact('#stage-target',index);await exact('#file-summary',tree);
    await repo(1);await chosen('workspace',apiLabels);
  });

  await scenario('GitHub open PR rows, counts, search and all filter controls',async()=>{
    await view('pulls');await expectRows([38,36,34]);
    assert.doesNotMatch(await text('#server-list'),/#41\b|#57\b/);
    const facts=await ev(()=>[...document.querySelectorAll('.server-row')].map(row=>[
      [...row.querySelectorAll('.server-mark')].map(mark=>[mark.innerText.trim(),!!mark.querySelector('svg use')?.getClientRects().length]),
      row.querySelector('strong').innerText,row.querySelector('.server-bits > .mono').innerText,
      row.querySelector('.profile-name').innerText,row.innerText.replace(/\s+/g,' '),
    ]));
    for(const [i,state,title,branch,checks,author,age,count] of [
      [0,'Open','Fix session timeout redirect','hotfix/session-timeout','Failing','Example Author','3 h ago','5 comments'],
      [1,'Open','Queue sync requests while offline','feature/offline-sync','Passing','Example Reviewer','3 h ago','1 comment'],
      [2,'Draft','Draft: Expose lesson totals in the course API','feature/lesson-totals','Pending','Example Contributor','3 h ago','0 comments'],
    ]){
      const [marks,actualTitle,refs,actualAuthor,whole]=facts[i];
      assert.deepEqual([marks,actualTitle,refs,actualAuthor],[[[state,true],[checks,true]],title,`${branch} → main`,author]);
      assert.ok(whole.includes(age)&&whole.includes(count),whole);
    }
    for(const [state,expected] of [['Merged',[31,27]],['Closed',[29]],['All',[38,36,34,31,29,27]],['Open',[38,36,34]]]){
      await segment(state,expected.length);await expectRows(expected);
    }
    for(const [query,numbers] of [['#36',[36]],['offline',[36]],['no such fixture',[]]]){
      await type(search,query);await expectRows(numbers);
    }
    await exact('#server-empty','No open pull requests · Show all');
    await reveal('#server-reset');await focusIs('server-search');await expectRows([38,36,34,31,29,27]);
    await segment('Open',3);
    for(const [field,value,expected,reset] of [
      ['author','Example Reviewer',[36],'Anyone'],['label','enhancement',[36,34],'Any label'],
      ['review','Review requested from me',[38],'Any'],['sort','Created',[36,34,38],'Updated'],
    ]){
      await option(field,value);await expectRows(expected);await option(field,reset);
    }
    await option('sort','Comments');await expectRows([38,36,34]);
  });

  await scenario('GitHub PR detail, sanitized Markdown, external link and local worktree',async()=>{
    const target=await text('#stage-target');
    await view('pulls');await select(38);
    await exact('#server-item-title','Fix session timeout redirect');await exact('#server-detail header .server-mark','Open');
    const body=await text('#server-detail');
    for(const fragment of [/hotfix\/session-timeout → main/,/Checks Failing Session redirect tests Passing Lint/,
      /Reviewers Example User · Pending Example Reviewer · Changes requested/,/Labels bug auth priority/,/Assignees Example Author/,
      /Linked items Issue #39/,/5 comments/,/The redirect works from a fresh tab/,/I linked the blank-page repro in #39/,
      /I’ll update the reconnect test/]) assert.match(body,fragment);
    const markup=await ev(()=>{
      const body=document.querySelector('.server-body');
      const walker=document.createTreeWalker(body,NodeFilter.SHOW_COMMENT);
      return [[...body.querySelectorAll('h1,h2,h3,h4')].map(el=>el.innerText.trim()),
        [...body.querySelectorAll('input[type=checkbox]')].map(el=>[el.checked,el.disabled]),
        body.querySelector('code').innerText,!!walker.nextNode(),!!body.querySelector('script,iframe,object')];
    });
    assert.deepEqual(markup,[['Fix','Verification'],[[true,true],[false,true]],'session-redirect',false,false]);
    assert.match(body,/Redirect expired sessions to sign-in without showing a blank page\./);
    assert.doesNotMatch(body,/Provider template note|<!--/);
    await link('#server-detail header a','Open on GitHub','https://github.com/evolcampus/evolcampus-web/pull/38');
    await link('#server-detail a[href$="/issues/39"]','Issue #39','https://github.com/evolcampus/evolcampus-web/issues/39');
    await exact('#server-open-worktree','Open worktree');await reveal('#server-open-worktree');
    await chosen('workspace',webLabels);await exact('#stage-target',target);
    assert.match(await ev(()=>document.activeElement.innerText),/hotfix\/session-timeout/);
    assert.equal(await ev(()=>document.activeElement.getAttribute('aria-current')),'true');
  });

  await scenario('issues counts, pagination and one live announcement, filters and detail',async()=>{
    await view('issues');await exact('#server-heading','Issues · 8');
    await segment('Closed',20);assert.equal((await rows()).length,20);
    await segment('All',28);await exact('#server-showing','Showing 20 of 28');assert.equal((await rows()).length,20);
    await clearLiveRegions(ev);await reveal('#server-more');
    await exact('#server-showing','Showing 28 of 28');assert.equal((await rows()).length,28);
    await gone('#server-more');await announced('pagination',['Loaded 8 more.']);
    await segment('Open',8);await option('label','bug');await expectRows([40,39,35,26]);
    await option('author','Example Author');await expectRows([39,26]);
    await type(search,'#39');await expectRows([39]);await select(39);
    await exact('#server-item-title','Session timeout shows blank page');
    const body=await text('#server-detail');
    for(const fragment of [/Milestone v1\.8/,/Labels bug/,/Assignees Example Author/,/Linked items Pull request #38/]) assert.match(body,fragment);
    await link('#server-detail a[href$="/pull/38"]','Pull request #38','https://github.com/evolcampus/evolcampus-web/pull/38');
  });

  await scenario('Gitea PRs, stale snapshot, F5 refresh and provider links',async()=>{
    await repo(1);await view('pulls');await chosen('pulls',apiLabels);await expectRows([41,39]);
    assert.match(await text('#server-list'),/Add CSV report export feature\/report-export → main Passing/);
    await exact('#server-provider','Gitea');await exact('#server-updated','Updated 14 min ago ·');
    await select(39);await clearLiveRegions(ev);
    await key('F5','F5',116);await busy(true);await busy(false);
    await selected(39);await focusIs('server-item-39');await exact('#server-item-title','Trace report request durations');
    await exact('#server-updated','Updated just now ·');await announced('F5 in PRs',['Pull requests refreshed.']);
    await select(41);
    const prefix='https://git.example.test:8443/dev/git/evolcampus/evolcampus-api';
    await link('#server-detail header a','Open on Gitea',`${prefix}/pulls/41`);
    await link('#server-detail a[href$="/issues/40"]','Issue #40',`${prefix}/issues/40`);
    await segment('Merged',1);await expectRows([37]);await select(37);await exact('#server-item-title','Define export row fields');
    await view('issues');await select(40);await clearLiveRegions(ev);
    await key('F5','F5',116);await busy(true);await busy(false);
    await selected(40);await announced('F5 in Issues',['Issues refreshed.']);
    await link('#server-detail header a','Open on Gitea',`${prefix}/issues/40`);
  });

  await scenario('each repository restores its view, filters, selection and scroll independently',async()=>{
    const scroll=()=>ev(()=>document.querySelector('#server-results').scrollTop);
    await view('issues');await segment('All',28);await select(15);await settleScroll(ev,results);
    const webScroll=await scroll();assert.ok(webScroll>0,'web scroll was moved by selecting a later issue');
    await repo(1);await chosen('workspace',apiLabels);await view('pulls');
    assert.equal(await scroll(),0,'API starts at top');await type(search,'#39');await select(39);
    await recent('evolcampus-docs');await chosen('workspace',['Workspace','Pull requests','Issues','Branches']);
    await click('#view-issues');await exact('#server-message','No provider for origin');
    await repo(0);await chosen('issues',webLabels);await exact('#server-heading','Issues · 28');await selected(15);
    assert.equal(await scroll(),webScroll,'web scroll restored');
    await view('pulls');await expectRows([38,36,34]);await view('issues');await selected(15);
    assert.equal(await scroll(),webScroll,'switching views also restores issue scroll');
    await repo(1);await chosen('pulls',apiLabels);await expectRows([39]);await selected(39);
    assert.equal(await ev(()=>document.querySelector('#server-search').value),'#39');assert.equal(await scroll(),0);
    await recent('evolcampus-docs');await chosen('issues',['Workspace','Pull requests','Issues','Branches']);
  });

  await scenario('creating a PR updates the open feed and its badge',async()=>{
    await view('pulls');await expectRows([38,36,34]);await view('workspace');
    await click('#pr-open');await waitForPRTemplate(ev);
    await type('#pr-title','Server view creation fixture');await reveal('#pr-submit');
    await waitFor(ev,()=>document.querySelector('#pr-card-title').checkVisibility()&&document.querySelector('#pr-card-title').innerText.includes('#57'),'created PR #57');
    await chosen('workspace',['Workspace','Pull requests 4','Issues 8','Branches 5']);
    await view('pulls');await expectRows([57,38,36,34]);
    const row=await text('#server-item-57');assert.match(row,/Open #57 Server view creation fixture/);assert.match(row,/Example User/);
  });

  const permissionFor=name=>name==='pulls'?permission:permission.replace('pull requests','issues');
  const permissionBanner=async name=>{
    await exact('#server-message',permissionFor(name));
    const account='#server-message a';
    await exact(account,'Check the connection in Settings › Accounts.');
    const before=await rows();
    await checkAccountsOverlay(ev,call,account,name==='pulls'?'click':'Enter');
    assert.deepEqual(await rows(),before,'Accounts preserves the server list');
    await exact('#server-message',permissionFor(name));
    await exact('#server-refresh','Refresh F5');assert.equal(await enabled('#server-refresh'),true);
  };
  for(const name of ['pulls','issues'])await scenario(`403 before the first ${name} load shows the error, not a snapshot`,async()=>{
    if(name==='issues'){
      await shortcut(3);await busy(true);await expectRows([]);
    }
    // From Workspace this demo event opens PRs and fails the first request before it completes.
    await clearLiveRegions(ev);await demo('no permission');await busy(false);
    await permissionBanner(name);
    await expectRows([]);await gone(detail);await gone('#server-updated');
    for(const selector of ['#server-filters','#server-empty','#server-skeleton','#server-paging'])await gone(selector);
    await announced('first-load 403',[permissionFor(name)]);
  });

  await scenario('offline snapshot with Retry and a slow response preserve the selected PR',async()=>{
    await view('pulls');await select(36);
    await clearLiveRegions(ev);await demo('unreachable');
    await exact('#server-updated','Showing the last loaded list from 14:02 ·');await exact('#server-retry','Retry');
    await expectRows([38,36,34]);await selected(36);await announced('unreachable',['Showing the last loaded list from 14:02.']);
    await click('#server-retry');await busy(true);await busy(false);await selected(36);await gone('#server-retry');
    await clearLiveRegions(ev);await demo('slow response');await busy(true);await shown('#server-skeleton');
    await exact('#server-message','Loading pull requests…');await announced('slow response',['Loading pull requests…']);
    await busy(false);await gone('#server-skeleton');await selected(36);
    await announced('slow response completed',['Loading pull requests…','Pull requests refreshed.']);
  });

  await scenario('incoming PR is inserted without stealing focus or changing selection',async()=>{
    await view('pulls');await select(36);await focusIs('server-item-36');await clearLiveRegions(ev);
    await key('p','KeyP',80,2);
    const event='Demo: Server: new pull request opened by someone';
    await type('#command-query',event);await exact('#command-0 strong',event);
    if(await ev(()=>document.querySelector('#command-0').getAttribute('aria-selected'))!=='true')await key('ArrowDown','ArrowDown',40);
    await enter();
    await waitFor(ev,()=>document.activeElement.id==='server-item-36','focus restored to the same PR');
    await expectRows([42,38,36,34]);await selected(36);
    await chosen('pulls',['Workspace','Pull requests 4','Issues 8','Branches 5']);
    await demo('new pull request opened by someone');await expectRows([42,38,36,34]);
    await announced('incoming PR',[opened]);
  });

  const noHidden=()=>ev(()=>[...document.querySelectorAll('[hidden]')].filter(el=>el.checkVisibility()).map(el=>el.id||el.localName));
  const paneLayout=async(wide,list,showDetail)=>{
    const actual=await ev(()=>['#server-list-pane','#server-detail-pane'].filter(s=>document.querySelector(s).checkVisibility()).map(s=>{
      const el=document.querySelector(s), {left,right}=el.getBoundingClientRect();
      const regions=[el,...el.querySelectorAll('*')].filter(x=>x.checkVisibility()&&['auto','scroll'].includes(getComputedStyle(x).overflowY));
      return {s,left,right,regions:regions.map(x=>x.id)};
    }));
    assert.deepEqual(actual.map(p=>[p.s,p.regions]),[...(list?[['#server-list-pane',['server-results']]]:[]),...(showDetail?[[detail,['server-detail-pane']]]:[])]);
    if(wide&&list&&showDetail)assert.ok(actual[0].right<=actual[1].left,'list left of detail');
  };
  const layout=async(label,{clipping=true}={})=>{
    assert.deepEqual(await noHidden(),[],`${label}: elements with [hidden] must not render`);
    for(const root of ['#repository-views','#server-browser']){
      assert.deepEqual(await renderedControlIssues(ev,root,{minSize:24,clipping}),[],`${label}: ${root} control geometry`);
    }
  };
  const tabOrder=async start=>{
    const candidates='button,a[href],input,select,textarea,summary,[tabindex]';
    const expected=await ev(candidates=>{
      const controls=[...document.querySelectorAll('#server-browser :is('+candidates+')')]
        .filter(el=>el.checkVisibility()&&el.tabIndex>=0&&!el.matches(':disabled'));
      const panes=[...document.querySelectorAll('#server-browser .server-pane')];
      const positions=controls.map(el=>{
        const {left,top}=el.getBoundingClientRect();
        const pane=el.closest('.server-pane');
        let y=top;
        for(let parent=el.parentElement;parent;parent=parent.parentElement){
          y+=parent.scrollTop;
          if(parent===pane)break;
        }
        return {name:el.id||el.innerText.trim(),pane:panes.indexOf(pane),top:y,left};
      });
      const names=order=>order.map(({name})=>name);
      return {dom:names(positions),visual:names([...positions].sort((a,b)=>
        a.pane-b.pane||(Math.abs(a.top-b.top)>2?a.top-b.top:a.left-b.left)))};
    },candidates);
    assert.deepEqual(expected.dom,expected.visual,'DOM order matches visual order');
    const actual=[];
    const focused=()=>ev(()=>{
      const el=document.activeElement;
      if(!el.closest('#server-browser'))return null;
      const name=el.id||el.innerText.trim(), r=el.getBoundingClientRect();
      const clipped=[];
      if(r.left< -1||r.top< -1||r.right>innerWidth+1||r.bottom>innerHeight+1)clipped.push('viewport');
      for(let p=el.parentElement;p;p=p.parentElement){
        const css=getComputedStyle(p), rect=p.getBoundingClientRect(), l=rect.left+p.clientLeft, t=rect.top+p.clientTop;
        if((css.overflowX!=='visible'&&(r.left<l-1||r.right>l+p.clientWidth+1))||
          (css.overflowY!=='visible'&&(r.top<t-1||r.bottom>t+p.clientHeight+1)))clipped.push(p.id||p.localName);
      }
      return {name,clipped};
    });
    const check=stop=>{
      assert.ok(stop,'focus is inside the server panes');
      assert.deepEqual(stop.clipped,[],`${stop.name} must not clip on focus`);
      actual.push(stop.name);
    };
    if(start==='tab'){
      await click(await ev(()=>`#${document.querySelector('#repository-views [aria-selected=true]').id}`));
      // Sidebar persists between the tablist and the server pane in the document.
      for(let i=0;i<100;i++){
        await key('Tab','Tab',9);
        const stop=await focused();
        if(stop){check(stop);break;}
      }
    } else check(await focused());
    for(let i=1;i<expected.dom.length;i++){
      await key('Tab','Tab',9);
      check(await focused());
    }
    await key('Tab','Tab',9);
    assert.equal(await focused(),null,'Tab leaves the pane after its final stop');
    assert.deepEqual(actual,expected.visual,'real Tab follows every visible control in visual order');
  };
  const noHorizontalOverflow=async selectors=>{
    const dimensions=await ev(selectors=>selectors.flatMap(selector=>{
      const elements=[...document.querySelectorAll(selector)].filter(el=>el.checkVisibility());
      if(!elements.length)throw Error(`Missing rendered geometry target: ${selector}`);
      return elements.map((el,i)=>[`${selector}[${i}]`,el.clientWidth,el.scrollWidth]);
    }),selectors);
    for(const [selector,client,scroll] of dimensions){
      assert.ok(client>0,`${selector} must have a width`);
      assert.equal(scroll,client,`${selector}: horizontal overflow (scrollWidth ${scroll}, clientWidth ${client})`);
    }
  };
  const injectLongText=entries=>ev(entries=>{
    for(const [selector,length] of entries){
      const elements=[...document.querySelectorAll(selector)].filter(el=>el.checkVisibility());
      if(!elements.length)throw Error(`Missing rendered text target: ${selector}`);
      const word='W'.repeat(length);
      for(const el of elements){
        if(el.matches('input,textarea'))el.value=word;
        else if(el.firstChild?.nodeType===Node.TEXT_NODE)el.firstChild.data=word;
        else if(el.childElementCount===0)el.textContent=word;
        else throw Error(`Choose a text node without replacing nested controls: ${selector}`);
      }
    }
  },entries);
  for(const [width,height] of [[1440,900],[1024,640]]){
    const wide=width===1440;
    for(const [name,item,count] of [['pulls',36,3],['issues',39,8]])await scenario(`403 keeps ${name} rows and selected detail at ${width}×${height}`,async()=>{
      await view(name);
      const lastRows=await rows();assert.equal(lastRows.length,count);
      await select(item);await selected(item);
      const lastDetail=await text('#server-detail');assert.ok(lastDetail);
      await clearLiveRegions(ev);await demo('no permission');
      await permissionBanner(name);
      await exact('#server-updated','Showing the list loaded at 14:02 ·');
      await exact('#server-detail',lastDetail);await selected(item);
      assert.equal(await ev(()=>document.querySelector('#server-message').closest('.server-pane').id),
        wide?'server-list-pane':'server-detail-pane','error remains in the visible pane');
      await announced('loaded snapshot 403',[`${permissionFor(name)} Showing the list loaded at 14:02.`]);
      if(!wide)await escapeKey();
      await exact('#server-updated','Showing the list loaded at 14:02 ·');
      await expectRows(lastRows);await selected(item);
    },width,height);

    for(const [name,item] of [['pulls',38],['issues',40]])await scenario(`hostile ${name} text fits list and detail at ${width}×${height}`,async()=>{
      await view(name);
      const row=`#server-item-${item}`;
      await injectLongText([[`${row} .server-chip`,1000],[`${row} .server-row-title strong`,1000],
        ...(name==='pulls'?[[`${row} .server-bits > .mono`,1000]]:[])]);
      await noHorizontalOverflow(['#server-list-pane',results,'#server-list']);
      // Long branch names may wrap past one vertical scrollport. Test horizontal fit,
      // overlap and target size here, rather than requiring the full row to fit vertically.
      await layout(`${name} long text in list`,{clipping:false});
      await select(item);
      await injectLongText([['#server-item-title',1000],['.server-detail-group p:has(> .server-chip) .server-chip',1000],
        ...(name==='pulls'?[
          ['#server-detail > .server-detail-group > p.mono',1000],['.server-comments li:first-child .profile-name',1000],
          ['.server-body > p:first-of-type',100000],['.server-comments li > p',100000],
        ]:[])]);
      await noHorizontalOverflow([detail,'#server-detail',...(wide?['#server-list-pane',results,'#server-list']:[])]);
      await layout(`${name} long text in detail`,{clipping:false});
    },width,height);

    await scenario(`hostile history and commit editor text fit at ${width}×${height}`,async()=>{
      const refRow='#revisions > li:nth-child(1 of :has([data-ref-chip]))';
      await injectLongText([[`${refRow} .revision-title`,1000],
        [`${refRow} [data-ref-chip]`,1000],[`${refRow} .revision-credit .profile-name`,1000]]);
      await noHorizontalOverflow(['#revisions','#revisions > li','#revisions .revision']);
      assert.deepEqual(await renderedControlIssues(ev,'.history'),[],'history controls do not overlap');
      await click('#stage-0');await click('#commit-open');
      await injectLongText([['#commit-staged-list .commit-staged-path',1000],['#commit-message',1000],['#commit-body',100000]]);
      await noHorizontalOverflow(['#commit-composer','#commit-staged-list']);
      assert.deepEqual(await renderedControlIssues(ev,'#commit-composer'),[],'commit modal controls do not overlap');
    },width,height);
    for(const [label,,action] of serverPictureStates.filter(([label])=>label.startsWith('server view')))await scenario(`${label} at ${width}×${height}`,async()=>{
      await action(ev,call);
      const item={'server view PRs list+detail':38,'server view issues':40}[label];
      if(item){
        await paneLayout(wide,wide,true);
        // Tab from the state produced by selection, before geometry checks scroll through the pane.
        await tabOrder(wide?'tab':'back');await layout(label);
        if(wide)await gone('#server-back');
        else{
          await escapeKey();await focusIs(`server-item-${item}`);await paneLayout(false,true,false);await layout('returned list');
          await tabOrder('tab');await select(item);await focusIs('server-back');await reveal('#server-back');await focusIs(`server-item-${item}`);
        }
      } else {
        await paneLayout(wide,true,wide);await layout(label);
        await tabOrder('tab');
      }
    },width,height);
    await scenario(`empty, unreachable and missing-account layouts at ${width}×${height}`,async()=>{
      await view('pulls');await type(search,'no such fixture');
      await exact('#server-empty','No open pull requests · Show all');
      await layout('empty results');await tabOrder('tab');
      await type(search,'');await demo('unreachable');await exact('#server-retry','Retry');
      await paneLayout(wide,true,wide);await layout('unreachable');await tabOrder('tab');
      await click('#clone-repository');await type('#clone-url','https://github.com/evolcampus/server-fixture.git');
      await reveal('#clone-submit');await waitText('#rail-repo','server-fixture');
      await click('#view-pulls');await exact('#server-message','Sign in to GitHub to see pull requests');
      await gone('#server-refresh');await expectRows([]);
      await paneLayout(wide,true,false);await layout('no account');await tabOrder('tab');
      await recent('evolcampus-docs');await click('#view-pulls');await exact('#server-message','No provider for origin');
      await gone('#server-refresh');await expectRows([]);
      await paneLayout(wide,true,false);await layout('no provider');
    },width,height);
  }
  await scenario('rate limit retains selection, disables Refresh, and expires on the browser clock',async()=>{
    await view('pulls');await select(36);await clearLiveRegions(ev);
    await demo('rate limited');await exact('#server-message',rate);await exact('#server-refresh','Refresh F5');
    assert.equal(await enabled('#server-refresh'),false);await expectRows([38,36,34]);await selected(36);
    await announced('rate limited',[rate]);
    // The board has no clock hook. Advance Chrome's clock in the final scenario.
    const expired=once(events,'Emulation.virtualTimeBudgetExpired');
    await call('Emulation.setVirtualTimePolicy',{policy:'advance',budget:720001});
    await expired;
    await gone('#server-message');assert.equal(await enabled('#server-refresh'),true);await selected(36);
  });
  assert.deepEqual(errors,[]);
  assert.deepEqual(failures,[],'failing Server view scenarios');
});
