import {readFileSync, writeFileSync} from 'node:fs';
import {resolve} from 'node:path';
import {fileURLToPath} from 'node:url';

const root = new URL('../../../', import.meta.url);
if (process.cwd() !== resolve(fileURLToPath(root))) {
  throw Error('Run node tests/design/tools/sync-settings-embed.mjs from the repository root.');
}
const boards = new URL('design/evolgit-desktop/', root);
const source = readFileSync(new URL('02-settings.html', boards), 'utf8');
// Escape raw-text HTML delimiters (including </script>) and line separators.
const payload = JSON.stringify(source).replace(/[<\u2028\u2029]/g,
  char => `\\u${char.charCodeAt(0).toString(16).padStart(4, '0')}`);
const start = '<script type="application/json" id="settings-embed">';
const end = '</script>';
let changed = 0;
for (const name of ['01-workbench.html', '03-conflicts.html', '04-notifications.html']) {
  const path = new URL(name, boards);
  const html = readFileSync(path, 'utf8');
  const marker = html.indexOf(start);
  const close = html.indexOf(end, marker + start.length);
  if (marker === -1 || close === -1 || marker !== html.lastIndexOf(start)) {
    throw Error(`${name}: expected exactly one settings-embed data block`);
  }
  const updated = html.slice(0, marker + start.length) + payload + html.slice(close);
  if (updated === html) continue;
  writeFileSync(path, updated);
  console.log(`Updated design/evolgit-desktop/${name}`);
  changed++;
}
if (!changed) console.log('Settings embeds are up to date.');
