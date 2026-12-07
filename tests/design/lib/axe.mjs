import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {readFileSync} from 'node:fs';

const axeSource=readFileSync(new URL('../vendor/axe-core/axe.min.js',import.meta.url));
assert.equal(createHash('sha256').update(axeSource).digest('hex'),
  '29348999450cdf2849a8e70b7912fc2da85a849da39c0d0d5394f51d4a9ed95c','vendored axe-core SHA-256 mismatch');
export const AXE=axeSource.toString('utf8');

export const axeScan=async (overlay,editor=false,serverAction=false)=>{
  const tags=['wcag2a','wcag2aa','wcag21a','wcag21aa','wcag22aa','best-practice'];
  if(overlay||editor||serverAction){
    const rules=window.axe.getRules(tags).map(rule=>rule.ruleId);
    const required=['color-contrast','target-size',...(overlay?['frame-title','aria-dialog-name']:[]),...(editor?['aria-input-field-name']:[]),...(serverAction?['aria-allowed-attr']:[])];
    for(const rule of required)if(!rules.includes(rule))throw Error(`Required audit rule not included: ${rule}`);
  }
  // Audit the host and srcdoc separately so origin isolation cannot hide results.
  const r=await window.axe.run(document,{iframes:!overlay,runOnly:{type:'tag',values:tags},resultTypes:['violations','incomplete']});
  const pick=v=>v.map(x=>({id:x.id,impact:x.impact,help:x.help,nodes:x.nodes.length,targets:x.nodes.slice(0,3).map(n=>`${n.target.join(' ')} :: ${(n.failureSummary||'').split('\n').slice(0,2).join(' ').slice(0,200)}`)}));
  return {violations:pick(r.violations),incomplete:pick(r.incomplete)};
};
