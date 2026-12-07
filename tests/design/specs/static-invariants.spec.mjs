import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {readFileSync} from 'node:fs';
import {boardDir,boardFiles,repoRoot} from '../lib/helpers.mjs';

const files=boardFiles();
const {artboards}=JSON.parse(readFileSync(new URL('design.json',boardDir),'utf8'));
assert.deepEqual(artboards.map(board=>board.file).sort(),files,'design.json must list exactly the HTML boards, once each');
for(const {file,width,height} of artboards){
  assert.ok(Number.isInteger(width)&&width>0,`${file}: missing/invalid width`);
  assert.ok(Number.isInteger(height)&&height>0,`${file}: missing/invalid height`);
}
console.log('PASS: design.json lists each board with its dimensions');

// The standalone boards contain ordinary HTML plus raw-text script/style blocks.
// Keep quoted attribute values intact, and do not interpret script source as markup.
const tags=/<!--[\s\S]*?-->|<(script|style)\b((?:[^>"']|"[^"]*"|'[^']*')*)>([\s\S]*?)<\/\1\s*>|<([\w:-]+)\b((?:[^>"']|"[^"]*"|'[^']*')*)>/gi;
const attributes=source=>Object.fromEntries([...source.matchAll(/([^\s=/>]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+)))?/g)]
  .map(([,name,dq,sq,bare])=>[name.toLowerCase(),dq??sq??bare??'']));
const remote=/^(?:[a-z][a-z\d+.-]*:)?\/\//i;
const cssURLs=/url\(\s*["']?\s*((?:[a-z][a-z\d+.-]*:)?\/\/[^\s'"\)]+)/i;
const offlineAPIs=/\b(?:localStorage|sessionStorage|indexedDB|fetch|XMLHttpRequest|WebSocket|eval)\b|\bnew\s+Function\b/;
const themeNames=['evolgit','latte','frappe','macchiato','mocha'];
const providerLinks=new Set([
  'https://github.com/settings/personal-access-tokens/new',
  'https://gitea.com/user/settings/applications',
  'https://github.com/login/device',
]);
const settingsFile='02-settings.html';
const settingsSource=readFileSync(new URL(settingsFile,boardDir));
let shared, checkedScripts=0;
for(const file of files){
  const html=readFileSync(new URL(file,boardDir),'utf8');
  assert.doesNotMatch(html,/\bClose tab\b/,`${file}: removed Close tab text`);
  assert.doesNotMatch(html,/\bCustom hunk\b/,`${file}: removed Custom hunk text`);
  const scripts=[],styles=[],icons=[],embeds=[];
  for(const [raw,rawName,rawAttrs,body,name,attrs] of html.matchAll(tags)){
    const tag=(rawName??name)?.toLowerCase();
    const a=attributes(rawAttrs??attrs??'');
    const rel=(a.rel??'').toLowerCase().split(/\s+/);
    if(tag==='script'){
      assert.ok(!Object.hasOwn(a,'src'),`${file}: external script`);
      const type=a.type?.trim().toLowerCase();
      if(type==='application/json'){
        assert.equal(a.id,'settings-embed',`${file}: unexpected JSON data block`);
        assert.doesNotMatch(body,/[<\u2028\u2029]/,`${file}: unsafe characters in embedded Settings JSON`);
        const source=JSON.parse(body);
        assert.equal(typeof source,'string',`${file}: embedded Settings must be a JSON string`);
        embeds.push(Buffer.from(source,'utf8'));
      } else scripts.push({raw,body,type});
    }
    if(tag==='style')styles.push(body);
    if(a.style)styles.push(a.style);
    if(tag==='link'){
      assert.ok(!rel.includes('stylesheet'),`${file}: linked stylesheet`);
      if(rel.includes('icon'))icons.push(raw);
      assert.ok(!remote.test(a.href?.trim()??''),`${file}: remote resource link ${a.href}`);
    }
    if(['img','image','source','input','video','use'].includes(tag)){
      for(const src of [a.src,a.href,a['xlink:href'],a.poster]){
        assert.ok(!remote.test(src?.trim()??''),`${file}: remote image ${src}`);
      }
      assert.doesNotMatch(a.srcset??'',/(?:^|,)\s*(?:[a-z][a-z\d+.-]*:)?\/\//i,`${file}: remote image in srcset`);
    }
    if(tag==='iframe'){
      assert.fail(`${file}: unexpected static iframe; board frames are created at runtime`);
    }
    if(tag==='a'&&a.href&&/^(?:https?:|\/\/)/i.test(a.href.trim())){
      const url=new URL(a.href,'https://example.test/');
      const repo=url.hostname==='github.com'&&/^\/Pablo-GNU\/evolGit\/?$/.test(url.pathname);
      const provider=file==='02-settings.html'&&providerLinks.has(a.href.trim());
      assert.ok(repo||provider||url.hostname.endsWith('.example')||url.hostname==='example.test',`${file}: unexpected external link ${url.href}`);
      assert.equal(a.target,'_blank',`${file}: ${url.href} must open in a new tab`);
      assert.ok(rel.includes('noopener'),`${file}: ${url.href} must have rel=noopener`);
      if(provider)assert.ok(rel.includes('noreferrer'),`${file}: ${url.href} must have rel=noreferrer`);
    }
  }
  assert.equal(embeds.length,file===settingsFile?0:1,`${file}: wrong number of embedded Settings blocks`);
  if(embeds.length)assert.ok(embeds[0].equals(settingsSource),
    `${file}: embedded Settings differs byte for byte; run node tests/design/tools/sync-settings-embed.mjs from the repository root`);
  for(const css of styles){
    assert.doesNotMatch(css,cssURLs,`${file}: remote image, font or stylesheet URL`);
    assert.doesNotMatch(css,/@import\s+["']\s*(?:[a-z][a-z\d+.-]*:)?\/\//i,`${file}: remote CSS import`);
  }
  const tokens=styles.flatMap(css=>css.match(/^.*:root\[data-theme="[^"]+"\].*--bg:.*$/gm)??[]);
  assert.deepEqual(tokens.map(line=>line.match(/data-theme="([^"]+)"/)[1]),themeNames,`${file}: theme token lines`);
  const theme=scripts.filter(({body})=>/\bwindow\.evolgitTheme\s*=/.test(body));
  assert.equal(theme.length,1,`${file}: a single theme runtime`);
  assert.equal(icons.length,1,`${file}: a single favicon`);
  const actual={tokens,theme:theme[0].raw,icon:icons[0]};
  shared??=actual;
  assert.deepEqual(actual,shared,`${file}: shared tokens, theme runtime and favicon must be byte-identical`);

  for(const [index,script] of scripts.entries()){
    const label=`${file} inline script ${index+1}`;
    const kind=script.type==='module'?'module':'commonjs';
    const parsed=spawnSync(process.execPath,['--check',`--input-type=${kind}`],{cwd:repoRoot,input:script.body,encoding:'utf8'});
    if(parsed.error)throw parsed.error;
    assert.equal(parsed.status,0,`${label} (${kind}):\n${parsed.stderr}`);
    checkedScripts++;
    // Only the theme may access localStorage and only inside its guarded blocks.
    const source=script===theme[0]
      ? script.body.replace(/\btry\s*\{[^{}]*(?:'\{\}')?[^\n]*?\}\s*catch\s*\{\s*\}/g,block=>block.replace(/\blocalStorage\b/g,''))
      : script.body;
    assert.doesNotMatch(source,offlineAPIs,`${label}: disallowed browser API`);
  }
  const sources=scripts.map(({body})=>body).join('\n');
  // Only standalone Settings can assign a URL to a frame; overlays load inert JSON.
  const allowedFrame=file===settingsFile
    ? [`background.src = boardURL('01-workbench.html');`,
       'const url = new URL(file, document.baseURI);',
       "url.searchParams.set('theme', theme);"]
    : ["frame.srcdoc = JSON.parse(document.querySelector('#settings-embed').textContent);"];
  for(const code of allowedFrame)assert.ok(sources.includes(code),`${file}: missing fixed frame source step ${code}`);
  const frameVar=file===settingsFile?'background':'frame';
  const frameAssignments=[...sources.matchAll(/\b(?:frame|background)\s*\.\s*src(?:doc)?\s*=\s*[^;]+;/g)].map(([assignment])=>assignment);
  assert.deepEqual(frameAssignments,[allowedFrame[0]],`${file}: unexpected iframe src assignment`);
  assert.equal([...sources.matchAll(/createElement\(\s*['"]iframe['"]\s*\)/g)].length,1,`${file}: unexpected iframe creation`);
  assert.doesNotMatch(sources,/<iframe\b/i,`${file}: unexpected iframe markup in script`);
  assert.doesNotMatch(sources,new RegExp(`\\b${frameVar}\\s*\\.\\s*setAttribute\\(\\s*['"]src(?:doc)?['"]`),`${file}: unexpected iframe source attribute`);
  for(const forbidden of ['Theme references','Copy repository URL','Share this look','Copy as prompt']){
    assert.ok(!html.includes(forbidden),`${file}: unexpected text “${forbidden}”`);
  }
}
console.log(`PASS: node --check on ${checkedScripts} inline JS scripts; JSON embeds match standalone Settings bytes`);
console.log('PASS: identical shared theme/favicon bytes, offline assets and APIs, safe external links and no retired copy');

const mit=`MIT License

Copyright (c) 2026 Pablo-GNU

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.`;
const license=readFileSync(new URL('../../../LICENSE',import.meta.url),'utf8');
assert.equal(license.trimEnd().replace(/\r\n/g,'\n'),mit,'root LICENSE must be standard MIT with the chosen copyright');
console.log('PASS: standard MIT license, Copyright (c) 2026 Pablo-GNU');
