import assert from 'node:assert/strict';
import {assertConfirmHints} from './activation-assertions.mjs';
import {inChrome} from '../lib/browser.mjs';
import {activateBranchPR,boardURL,focus,mouseClick,mouseDemoEvent,press,prFormatControl,prFormatOrder,prMarkdownEditor,
  prRefusedMessage,prRefusedStatus,prVisualEditor,readDescriptionMarkdown,renderedControlIssues,revealAndClick,
  selectAcrossProtectedBlock,selectOption,setDescriptionMarkdown,
  switchDescriptionMode,typeText,wait,waitFor,waitForPRTemplate} from '../lib/helpers.mjs';
import {assertPoliteAnnouncements,clearLiveRegions,installLiveRegions,readLiveRegions} from '../lib/live-regions.mjs';

const file=boardURL('01-workbench.html');
const viewports=[[1440,900],[1024,640]];
const url='https://example.test/guide';
const feature='## Summary\n\n<!-- Describe the user-visible change -->\n\n## What changed\n\n## How to test\n\n- [ ] Tests added\n- [ ] Docs updated\n';
const bugfix='## Bug\n\n## Root cause\n\n## Fix\n\n## How to verify\n';
const gitea='## Description\n\n## Checklist\n';
const rawBlocks=[
  '| Name | Count |\n| --- | ---: |\n| Item | 1 |',
  '<section>Literal HTML</section>',
  '![diagram](diagram.png)',
  'Footnote[^one]',
  '[^one]: Footnote text',
  '[reference][docs]',
  `[docs]: ${url}`,
];
const beforeEdit='* outer\n  + nested\n\n+ other list  \n\n- [ ] Task\n- [x] Done\n\n'+
  '````md\n```\ninner fence\n```\n````\n\n';
const afterEdit='\n\n'+rawBlocks.join('\n\n')+'\n\nEmoji 🧪 — العربية שלום  \n\n- item\n  <!-- inside list -->\n';
const samples=[
  ['mixed blocks',beforeEdit+'Middle\n======'+afterEdit],
  ['CRLF input','Line one  \r\nLine two\r\n\r\n## Next\r\n'],
  ['100,000-character word','w'.repeat(100_000)],
  ['unclosed fence','Before\n\n```md\nopen  \n<!-- literal -->\n'],
];

await inChrome(async ({open,size,ev,call,events,errors})=>{
  const failures=[],requests=[],consoleErrors=[];
  events.on('Network.requestWillBeSent',({request:{url}})=>{if(!/^(?:file|data|about):/.test(url))requests.push(url);});
  events.on('Network.webSocketCreated',({url})=>requests.push(url));
  events.on('Runtime.consoleAPICalled',({type,args})=>{if(type==='error')consoleErrors.push(args.map(arg=>arg.value??arg.description));});
  events.on('Log.entryAdded',({entry})=>{if(entry.level==='error')consoleErrors.push(entry.text);});
  await call('Network.enable');await call('Log.enable');await call('Accessibility.enable');
  const click=selector=>revealAndClick(ev,call,selector);
  const markdown=()=>readDescriptionMarkdown(ev);
  const switchMode=which=>switchDescriptionMode(ev,call,which);
  const setBody=(text,which)=>setDescriptionMarkdown(ev,call,text,which);
  const modeKey=()=>press(call,'m','KeyM',77,3);
  const key=(name,code,number,modifiers)=>press(call,name,code,number,modifiers);
  const visible=selector=>ev(selector=>Boolean(document.querySelector(selector)?.checkVisibility()),selector);
  const active=selector=>ev(selector=>document.activeElement.matches(selector),selector);
  const enter=async selector=>{await focus(ev,selector);assert.ok(await active(selector));await key('Enter','Enter',13);};
  const format=name=>click(prFormatControl(name));
  const readPressed=name=>ev(selector=>document.querySelector(selector).getAttribute('aria-pressed'),prFormatControl(name));
  const editorHidden=()=>ev(()=>[...document.querySelectorAll('[hidden]')].filter(el=>el.getClientRects().length).map(el=>el.id||el.localName));
  const githubForm=async()=>{await click('#pr-open');await waitForPRTemplate(ev);};
  const giteaForm=async()=>{
    await click('#repo-tab-1');await activateBranchPR(ev,call,'chore/request-tracing');await waitForPRTemplate(ev);
  };
  const choose=(value)=>selectOption(ev,call,'#pr-template',value);
  const expectBody=async (body,label)=>{
    const actual=await markdown();
    // Avoid printing a 100 KB fixture when just its length/first bad byte is needed.
    if(actual!==body){
      let first=0;while(first<Math.min(actual.length,body.length)&&actual[first]===body[first])first++;
      assert.fail(`${label}: Markdown differs at offset ${first} (length ${actual.length}, expected ${body.length}): ${JSON.stringify(actual.slice(first,first+70))} vs ${JSON.stringify(body.slice(first,first+70))}`);
    }
  };
  const scenario=async(label,test,width=1440,height=900)=>{
    await size(width,height);await open(file,'?theme=evolgit');await installLiveRegions(ev);
    try {await test();assert.deepEqual(await editorHidden(),[],`${label}: rendered [hidden]`);console.log(`PASS: ${label}`);}
    catch(error){failures.push(label);console.error(`FAIL: ${label}\n${error.stack}`);}
  };
  const mode=async(expected,hasFocus=false)=>{
    const visual=expected==='visual';
    assert.deepEqual(await ev(()=>['#pr-preview-mode','#pr-write','#pr-preview','#pr-body','#pr-formatting'].map(selector=>{
      const el=document.querySelector(selector);return [el.getAttribute('aria-pressed'),el.hidden,el.checkVisibility()];
    })),[[String(visual),false,true],[String(!visual),false,true],[null,!visual,visual],[null,visual,!visual],[null,!visual,visual]]);
    assert.ok(await visible(visual?prVisualEditor:prMarkdownEditor));
    if(hasFocus)assert.ok(await active(visual?prVisualEditor:prMarkdownEditor),`${expected} has focus after switching`);
  };
  const selectText=(selector,word,caret=false)=>ev((selector,word,caret)=>{
    const root=document.querySelector('#pr-preview'), element=root.querySelector(selector);
    if(!element)throw Error(`No Visual block for ${selector}`);
    root.focus();element.scrollIntoView({block:'nearest'});
    const walker=document.createTreeWalker(element,NodeFilter.SHOW_TEXT);
    let text;
    while((text=walker.nextNode())){
      const index=text.data.indexOf(word);if(index<0)continue;
      const selection=getSelection(),range=document.createRange();
      range.setStart(text,index+(caret?Math.min(1,word.length):0));
      range.setEnd(text,index+(caret?Math.min(1,word.length):word.length));
      selection.removeAllRanges();selection.addRange(range);return;
    }
    throw Error(`Missing selection ${JSON.stringify(word)} in ${selector}`);
  },selector,word,caret);
  const typeZ=async()=>{
    const event={key:'Z',code:'KeyZ',windowsVirtualKeyCode:90,modifiers:8};
    await call('Input.dispatchKeyEvent',{...event,type:'keyDown',text:'Z'});
    await call('Input.dispatchKeyEvent',{...event,type:'keyUp'});
  };
  const once=async message=>assertPoliteAnnouncements(await readLiveRegions(ev),[message],message);
  const status=async message=>{
    assert.ok(await visible(prRefusedStatus));
    assert.equal(await ev(selector=>document.querySelector(`${selector} > span`).innerText,prRefusedStatus),message);
    assert.ok(await active(prVisualEditor),'refused edit does not steal focus');
    await once(message);
  };
  const checkLink=async(expected)=>{
    const anchors=await ev(()=>[...document.querySelectorAll('#pr-preview a')].map(a=>[a.textContent,a.getAttribute('href')]));
    assert.deepEqual(anchors,expected);
  };

  await scenario('Visual default, accessible mode switch, keyboard focus and one announcement per switch',async()=>{
    await githubForm();await mode('visual');
    const switches=async()=>{
      const {nodes}=await call('Accessibility.getFullAXTree');
      return nodes.filter(node=>!node.ignored&&node.role?.value==='button'&&['Visual','Markdown'].includes(node.name?.value))
        .map(node=>[node.name.value,node.properties.find(prop=>prop.name==='pressed')?.value.value]);
    };
    assert.deepEqual(await switches(),[['Visual','true'],['Markdown','false']]);
    for(const [which,activate] of [['markdown',()=>click('#pr-write')],['visual',modeKey],['markdown',modeKey],['visual',()=>click('#pr-preview-mode')]]){
      await clearLiveRegions(ev);await activate();await mode(which,true);
      assert.deepEqual(await switches(),[['Visual',String(which==='visual')],['Markdown',String(which==='markdown')]]);
      assertPoliteAnnouncements(await readLiveRegions(ev),[which==='visual'?'Visual editor':'Markdown editor'],which);
      await expectBody(feature,which);
    }
  });

  for(const [width,height] of viewports){
    const viewport=`${width}×${height}`;
    const roundTrip=async (expected,label)=>{
      await mode('visual');await expectBody(expected,`${label} initial`);
      for(const which of ['markdown','visual','markdown']){
        await switchMode(which);await mode(which,true);await expectBody(expected,`${label} ${which}`);
      }
      await switchMode('visual');
    };
    await scenario(`three template round trips at ${viewport}`,async()=>{
      await githubForm();await roundTrip(feature,'feature template');
      await choose('bugfix');await roundTrip(bugfix,'bugfix template');
      await giteaForm();await roundTrip(gitea,'Gitea template');
    },width,height);
    for(const [label,sample] of samples)await scenario(`${label} round trip at ${viewport}`,async()=>{
      await githubForm();await setBody(sample);
      await roundTrip(sample,label);
    },width,height);
    await scenario(`one Visual edit reserializes only the edited block at ${viewport}`,async()=>{
      await githubForm();await setBody(samples[0][1]);
      await selectText('h1','Middle');await format('bold');
      const expected=beforeEdit+'# **Middle**'+afterEdit;
      await expectBody(expected,'canonical edited heading and untouched neighbours');
      await roundTrip(expected,'edited source');
    },width,height);
    await scenario(`toolbar rows at ${viewport}`,async()=>{
      await githubForm();
      const {rows,controls,toolbar,description,submitVisible}=await ev(editor=>{
        const bounds=el=>el.getBoundingClientRect().toJSON();
        const controls=[...document.querySelectorAll('#pr-formatting button,#pr-formatting select')]
          .map(el=>[el.getAttribute('aria-label'),bounds(el)]);
        const submit=document.querySelector('#pr-submit'), button=bounds(submit);
        return {
          rows:new Set(controls.map(([,rect])=>Math.round(rect.top))).size,
          controls,toolbar:bounds(document.querySelector('#pr-formatting')),description:bounds(document.querySelector(editor)),
          submitVisible:submit.checkVisibility()&&button.left>=0&&button.top>=0&&button.right<=innerWidth&&button.bottom<=innerHeight,
        };
      },prVisualEditor);
      if(width===1440)assert.equal(rows,1,'toolbar occupies one row');
      else {
        assert.ok(rows===1||rows===2,`toolbar fits in one or two rows, got ${rows}`);
        assert.ok(toolbar.left>=description.left&&toolbar.right<=description.right,'toolbar stays inside the description column');
        for(const [index,[name,rect]] of controls.entries()){
          assert.ok(rect.width>=24&&rect.height>=24,`${name} measures ${rect.width}×${rect.height}px; expected at least 24×24px`);
          assert.ok(rect.left>=description.left&&rect.right<=description.right,`${name} stays inside the description column`);
          for(const [other,box] of controls.slice(index+1)){
            assert.ok(rect.right<=box.left||box.right<=rect.left||rect.bottom<=box.top||box.bottom<=rect.top,`${name} overlaps ${other}`);
          }
        }
        assert.ok(description.height>=115,`description height is ${description.height}px; expected at least 115px`);
        assert.ok(submitVisible,'Create pull request remains visible in the viewport');
      }
    },width,height);
    await scenario(`description layout and Tab order at ${viewport}`,async()=>{
      await githubForm();
      for(const which of ['visual','markdown']){
        await switchMode(which);await mode(which);
        const selector=which==='visual'?prVisualEditor:prMarkdownEditor;
        const [h,scroll,client]=await ev(selector=>{
          const el=document.querySelector(selector);return [el.getBoundingClientRect().height,el.scrollWidth,el.clientWidth];
        },selector);
        assert.ok(h>=(width===1440?400:115),`${which}: description height is ${h}px`);
        assert.equal(scroll,client,`${which}: editor fits horizontally`);
        assert.deepEqual(await renderedControlIssues(ev,'#pr-form',{minSize:24,clipping:true}),[],which);
        await focus(ev,which==='visual'?'#pr-preview-mode':'#pr-write');
        const order=[...(which==='visual'?prFormatOrder:[]),selector,'#pr-commits-summary','#pr-more summary','#pr-request-label','#pr-submit','#pr-web'];
        for(const target of order){
          await key('Tab','Tab',9);
          assert.ok(await active(target),`Tab should focus ${target}; got ${await ev(()=>document.activeElement.outerHTML.slice(0,160))}`);
        }
      }
    },width,height);
  }

  for(const [name,source,shortcut] of [
    ['bold','**x**',['b','KeyB',66,2]],['italic','*x*',['i','KeyI',73,2]],
    ['strikeThrough','~~x~~',['X','KeyX',88,10]],['code','`x`',['e','KeyE',69,2]],
    ['insertOrderedList','1. x',['&','Digit7',55,10]],['insertUnorderedList','- x',['*','Digit8',56,10]],
    ['task','- [ ] x',['(','Digit9',57,10]],['quote','> x',['q','KeyQ',81,3]],['fence','```\nx\n```',['e','KeyE',69,3]],
  ])await scenario(`${name} toolbar button and shortcut serialize Markdown`,async()=>{
    await githubForm();
    for(const invoke of [()=>format(name),()=>key(...shortcut)]){
      await setBody('x');await selectText('p','x');await invoke();await expectBody(source,name);
      assert.equal(await readPressed(name),'true',`${name}: button pressed at the formatted selection`);
    }
  });

  await scenario('Heading, caret-dependent Bold, Bold off and Visual undo/redo',async()=>{
    await githubForm();await setBody('x');await selectText('p','x');
    await selectOption(ev,call,'#pr-heading-format','h2');await expectBody('## x','heading select');
    await selectText('h2','x');assert.equal(await readPressed('bold'),'false','heading styling is not an inline Bold mark');
    await format('bold');await expectBody('## **x**','Bold on in heading');assert.equal(await readPressed('bold'),'true');
    await selectText('h2 :is(b,strong)','x');await format('bold');await expectBody('## x','Bold off in heading');
    assert.equal(await readPressed('bold'),'false');
    await key('z','KeyZ',90,2);await expectBody('## **x**','undo');
    await key('y','KeyY',89,2);await expectBody('## x','redo');
    await setBody('**bold** and plain');
    for(const [selector,word,expected] of [['strong','bold','true'],['p','plain','false']]){
      await selectText(selector,word,true);
      await waitFor(ev,(selector,expected)=>document.querySelector(selector).getAttribute('aria-pressed')===expected,
        `Bold ${expected} at caret`,prFormatControl('bold'),expected);
    }
  });

  await scenario('Link toolbar and Ctrl+K apply and remove links',async()=>{
    await githubForm();
    for(const invoke of [()=>format('link'),()=>key('k','KeyK',75,2)]){
      await setBody('x');await selectText('p','x');await invoke();
      assert.ok(await visible('#pr-link-tools'));assert.ok(await active('#pr-link-url'));
      await typeText(ev,call,'#pr-link-url',url);await enter('#pr-apply-link');
      await expectBody(`[x](${url})`,'link applied');
      await selectText('a','x',true);
      await waitFor(ev,selector=>document.querySelector(selector).getAttribute('aria-pressed')==='true',
        'Link pressed with the caret in the link',prFormatControl('link'));
      await format('link');await click('#pr-remove-link');
      await expectBody('x','link removed');await checkLink([]);assert.equal(await visible('#pr-link-tools'),false);
    }
  });

  await scenario('Task checkbox toggles Markdown from its centre and the outer hit area',async()=>{
    await githubForm();await setBody('- [ ] First\n- [x] Second');
    const checkbox='#pr-preview li:first-child input[type=checkbox]';
    assert.ok(await visible(checkbox), 'real checkbox is visible');
    await mouseClick(ev,call,checkbox);await expectBody('- [x] First\n- [x] Second','centre click');
    const point=await ev(selector=>{
      const checkbox=document.querySelector(selector),{x,y,width,height}=checkbox.getBoundingClientRect();
      const inset=parseFloat(getComputedStyle(checkbox,'::before').left);
      const point={x:x+1,y:y+height/2};
      return {point,width,height,inset,hit:document.elementFromPoint(point.x,point.y)===checkbox};
    },checkbox);
    assert.deepEqual([point.width,point.height,point.width-2*point.inset,point.hit],[24,24,18,true]);
    for(const type of ['mousePressed','mouseReleased'])await call('Input.dispatchMouseEvent',{...point.point,type,button:'left',clickCount:1});
    await expectBody('- [ ] First\n- [x] Second','outer hit-area click');
  });

  for(const [approach,name,code] of [['click','Backspace',8],['click','Delete',46],['ArrowRight','Backspace',8],['ArrowLeft','Delete',46]])
    await scenario(`template note reached by ${approach}: ${name} removes it as a unit and Undo restores it`,async()=>{
      await githubForm();await expectBody(feature,'original comment');
      const chip='#pr-preview .pr-note[contenteditable="false"]';
      assert.match(await ev(selector=>document.querySelector(selector).innerText,chip),/Template note: Describe the user-visible change/);
      if(approach==='click')await click(chip);
      else if(approach==='ArrowRight'){
        await selectText('h2:first-child','Summary',true);
        await key('End','End',35);await key('ArrowRight','ArrowRight',39);
      } else {
        await selectText('h2:nth-of-type(2)','What changed',true);
        await key('Home','Home',36);await key('ArrowLeft','ArrowLeft',37);
      }
      assert.ok(await active(chip));await clearLiveRegions(ev);await key(name,name,code);
      assert.equal(await visible(chip),false);
      await expectBody(feature.replace('<!-- Describe the user-visible change -->\n\n',''),'only the note block was removed');
      await once('Template note removed');
      await key('z','KeyZ',90,2);await expectBody(feature,'undo restored exact source');
      assert.ok(await visible(chip));
    });

  const note='<!-- keep this note -->', raw=rawBlocks[0];
  for(const [label,block] of [['template note',note],['Markdown-only block',raw]])
    await scenario(`cross-selection edits are refused across a ${label}`,async()=>{
      const source=`One\n\n${block}\n\nTwo`;
      await githubForm();await setBody(source);
      await selectText('p:first-child','One');await key('c','KeyC',67,2);
      const attempts=[['Ctrl+B',()=>key('b','KeyB',66,2)],['Backspace',()=>key('Backspace','Backspace',8)],
        ['typing',typeZ],['cut',()=>key('x','KeyX',88,2)],['paste',()=>key('v','KeyV',86,2)]];
      for(const [attempt,edit] of attempts){
        await selectAcrossProtectedBlock(ev);await clearLiveRegions(ev);await edit();
        await expectBody(source,attempt);await status(prRefusedMessage);
      }
      // Prove the same browser paste really writes on an editable selection.
      await selectText('p:last-child','Two');await key('v','KeyV',86,2);
      await expectBody(source.replace(/Two$/,'One'),'successful paste');
      assert.equal(await visible(prRefusedStatus),false,'successful edit clears the status');
      await selectAcrossProtectedBlock(ev);await clearLiveRegions(ev);await key('b','KeyB',66,2);
      await status(prRefusedMessage);
      const switchButton=`${prRefusedStatus} > button`;
      for(let i=0;i<3&&!await active(switchButton);i++)await key('Tab','Tab',9);
      assert.ok(await active(switchButton),'Switch to Markdown is reachable by Tab inside the status');
      await clearLiveRegions(ev);await key('Enter','Enter',13);await mode('markdown',true);
      assert.equal(await visible(prRefusedStatus),false,'mode switch clears the status');
      await once('Markdown editor');
    });

  await scenario('select-all removes or replaces only editable blocks',async()=>{
    await githubForm();
    const source=`One\n\n${note}\n\n${raw}\n\nTwo`, protectedSource=`${note}\n\n${raw}`;
    for(const [edit,expected] of [[()=>key('Backspace','Backspace',8),protectedSource],[typeZ,`Z\n\n${protectedSource}`]]){
      await setBody(source);await key('a','KeyA',65,2);await clearLiveRegions(ev);await edit();
      await expectBody(expected,'protected blocks remain byte-exact and in order');
      await status('Template notes and Markdown-only blocks were kept.');
    }
  });

  await scenario('select-all respects the final newline convention of plain Markdown',async()=>{
    await githubForm();
    for(const ending of ['','\n','\r\n']){
      const body=['One','',`Two${ending}`].join(ending||'\n');
      await setBody(body);await key('a','KeyA',65,2);await key('Backspace','Backspace',8);
      await expectBody('','select-all deletion leaves truly empty Markdown');
      await setBody(body);await key('a','KeyA',65,2);await typeZ();
      await expectBody(`Z${ending}`,'select-all replacement preserves the final newline convention');
    }
  });

  await scenario('Unsupported constructs render as labelled verbatim, non-editable blocks',async()=>{
    await githubForm();const source=rawBlocks.join('\n\n')+'\n';await setBody(source);
    const blocks=await ev(()=>[...document.querySelectorAll('#pr-preview .pr-raw')].map(el=>[
      el.checkVisibility(),el.querySelector('pre').isContentEditable,el.firstElementChild.textContent,el.querySelector('pre').textContent,
    ]));
    assert.deepEqual(blocks,rawBlocks.map(block=>[true,false,'Markdown · Edit in Markdown mode',block+'\n']));
    await click('#pr-preview .pr-raw:first-child pre');
    await call('Input.insertText',{text:'y'});
    await expectBody(source,'typing in a raw block did not change it');
    await switchMode('markdown');await expectBody(source,'raw source remains available');
  });

  await scenario('Clipboard HTML and HTML/file drops stay inert; plain text is accepted',async()=>{
    await githubForm();await setBody('x');await selectText('p','x');
    const result=await ev(()=>{
      const editor=document.querySelector('#pr-preview'), html=[
        '<img src=x onerror=window.__pwned=1>',
        '<script>window.__pwned=1</script>',
        '<a href="javascript:void(0)">clipboard link</a>',
      ];
      return html.map(markup=>{
        const data=new DataTransfer();data.setData('text/html',markup);
        return !editor.dispatchEvent(new ClipboardEvent('paste',{bubbles:true,cancelable:true,clipboardData:data}));
      });
    });
    const assertPlainDOM=async()=>assert.deepEqual(await ev(()=>[
      typeof window.__pwned,[...document.querySelectorAll('#pr-preview *')].map(el=>el.localName),
    ]),['undefined',['p']],'nothing ran and no extra element came from the clipboard or drop');
    assert.deepEqual(result,[true,true,true],'HTML-only paste cancels default and inserts nothing');
    await expectBody('x','HTML-only paste');await assertPlainDOM();
    const dropped=await ev(()=>{
      const editor=document.querySelector('#pr-preview'),html=new DataTransfer(),files=new DataTransfer();
      html.setData('text/html','<img src=x>');html.setData('text/plain','dropped text');
      files.items.add(new File(['fixture'],'sample.txt',{type:'text/plain'}));
      return [html,files].flatMap(dataTransfer=>['dragover','drop'].map(type=>
        !editor.dispatchEvent(new DragEvent(type,{bubbles:true,cancelable:true,dataTransfer}))));
    });
    assert.deepEqual(dropped,[true,true,true,true]);await expectBody('x','rejected drops');await assertPlainDOM();
    await ev(()=>{
      const data=new DataTransfer();data.setData('text/plain','plain text');data.setData('text/html','<b>rich HTML</b>');
      document.querySelector('#pr-preview').dispatchEvent(new ClipboardEvent('paste',{bubbles:true,cancelable:true,clipboardData:data}));
    });
    await expectBody('plain text','text/plain wins');
    await assertPlainDOM();
  });

  await scenario('Unsafe URL schemes are neutralized by Apply and by Visual rendering',async()=>{
    await githubForm();
    for(const unsafe of ['javascript:ignored','data:text/plain,ignored']){
      await setBody('x');await selectText('p','x');await format('link');
      await typeText(ev,call,'#pr-link-url',unsafe);await click('#pr-apply-link');
      assert.ok(await visible('#pr-link-error'));assert.ok(await active('#pr-link-url[aria-invalid=true]'));
      assert.equal(await ev(()=>document.querySelectorAll('#pr-preview a[href]').length),0);
      await expectBody('x','rejected Apply');await key('Escape','Escape',27);
      const source=`[x](${unsafe})`;
      await setBody(source);await expectBody(source,'unsafe raw source stays literal');
      assert.equal(await ev(()=>document.querySelectorAll('#pr-preview a[href]').length),0);
      assert.equal(await ev(()=>typeof window.__pwned),'undefined');
    }
  });

  for(const [width,height] of viewports)await scenario(`hostile word and link label fit and stay responsive at ${width}×${height}`,async()=>{
    await githubForm();const word='a'.repeat(100_000), label='l'.repeat(1000), source=`${word}\n\n[${label}](${url})`;
    const started=performance.now();await setBody(source);await selectText('p:last-child a',label,true);
    await call('Input.insertText',{text:'x'});
    const elapsed=performance.now()-started;
    assert.ok(elapsed<4000,`render and edit took ${Math.round(elapsed)}ms`);
    await expectBody(`${word}\n\n[lx${label.slice(1)}](${url})`,'large edit');
    for(const which of ['visual','markdown']){
      await switchMode(which);
      const sizes=await ev(selector=>{
        const el=document.querySelector(selector);const root=document.querySelector('#pr-scroll');
        return [el.scrollWidth,el.clientWidth,root.scrollWidth,root.clientWidth,document.documentElement.scrollWidth,innerWidth];
      },which==='visual'?prVisualEditor:prMarkdownEditor);
      assert.deepEqual([sizes[0],sizes[2],sizes[4]],[sizes[1],sizes[3],sizes[5]],`${which}: editor, pane and page do not overflow`);
    }
  },width,height);

  for(const which of ['visual','markdown'])await scenario(`template guard, reset, commits and GitHub request use Markdown in ${which}`,async()=>{
    await githubForm();const typed='**Change** & emoji 🧪';await setBody(typed,which);
    await choose('bugfix');assert.ok(await visible('#pr-template-replace'));
    await expectBody(typed,'before Keep');await click('#pr-keep');await expectBody(typed,'after Keep');
    assert.equal(await ev(()=>document.querySelector('#pr-template').value),'feature');
    await choose('bugfix');assert.ok(await visible('#pr-template-replace'));
    const replace=async label=>{
      await clearLiveRegions(ev);await click('#pr-replace');await click('#pr-replace');
      await expectBody(typed,`early ${label} preserves the draft`);
      assert.ok(await visible('#pr-template-replace'));
      await assertConfirmHints(ev,2,`early ${label}`);
      await wait(ev,650);await click('#pr-replace');await expectBody(bugfix,`after ${label}`);
    };
    await replace('Replace');await mode(which);
    await setBody(typed,which);await click('#pr-reset-template');assert.ok(await visible('#pr-template-replace'));
    await replace('Reset');
    await setBody(typed,which);await click('#pr-commits-summary');
    const commits=await ev(()=>[...document.querySelectorAll('#pr-commits-list li')].map(li=>li.innerText.replace(/\s+·\s+/,' ')));
    assert.ok(commits.length>0);await click('#pr-add-commits');
    const body=`${typed}\n\n## Commits\n\n${commits.map(commit=>`- ${commit}`).join('\n')}\n`;
    await expectBody(body,'Add commit list to description');
    await click('#pr-request-label');
    assert.equal(await ev(()=>Number(/"body_length":(\d+)/.exec(document.querySelector('#pr-request').innerText)?.[1])),body.length);
    assert.equal(await ev(()=>new URL(document.querySelector('#pr-web').href).searchParams.get('body')),body);
    await mode(which);
  });

  // Each scenario opens a fresh board so the cached 403 cannot block the existing-card submit.
  for(const outcome of ['permission denied','already exists'])await scenario(`per-repository modes and drafts survive Back and ${outcome}`,async()=>{
    await githubForm();const web='**Web draft**',api='*API draft*';await setBody(web,'markdown');
    await click('#pr-back');await giteaForm();await mode('visual');await setBody(api);
    await click('#pr-request-label');
    const [post,payload]=await ev(()=>document.querySelector('#pr-request').innerText.split('\n').slice(-2));
    assert.equal(post,'POST /api/v1/repos/evolcampus/evolcampus-api/pulls');
    assert.equal(JSON.parse(payload).body_length,api.length);
    await click('#pr-back');
    await click('#repo-tab-0');await key('p','KeyP',80,3);
    await mode('markdown');await expectBody(web,'restored GitHub tab');
    // Check Back before the 403, which also prevents reopening the closed editor.
    await click('#pr-back');await key('p','KeyP',80,3);
    await mode('markdown');await expectBody(web,'reopened GitHub draft after Back');
    await mouseDemoEvent(ev,call,`Pull request: ${outcome}`);await enter('#pr-submit');
    if(outcome==='permission denied'){
      assert.match(await ev(()=>document.querySelector('#pr-failure-message').innerText),/403/);
      assert.ok(await visible('#pr-submit[aria-disabled=true]'),'cached 403 disables submit');
      await mode('markdown');await expectBody(web,'403 keeps Markdown draft');
    } else {
      assert.ok(await visible('#pr-card'));
      await click('#pr-back'); // Back from the existing card returns to the draft, not Workspace.
      await mode('markdown');await expectBody(web,'Back restores Markdown draft');
    }
    await click('#repo-tab-1');await activateBranchPR(ev,call,'chore/request-tracing');
    await mode('visual');await expectBody(api,'restored Gitea tab');
    if(outcome==='permission denied'){
      await click('#repo-tab-0');
      await mode('markdown');await expectBody(web,'restored GitHub draft after 403 and tab switch');
    }
  });

  assert.deepEqual(errors,[],'no uncaught exceptions');
  assert.deepEqual(consoleErrors,[],'no console errors');
  assert.deepEqual(requests,[],'no network requests');
  assert.deepEqual(failures,[],'failing PR editor scenarios (see individual assertions above)');
});
