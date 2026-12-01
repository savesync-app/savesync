// Fails when a text the console shows has no translation in one of the languages.
// The texts: the first string of every t('…') and tn(n, '…', …) call, and messages.json.
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';

const locales = new URL('../../crates/savesync-core/locales/', import.meta.url).pathname;
const src = new URL('../src/', import.meta.url).pathname;
const langs = ['de', 'es', 'fr', 'it', 'pt-BR'];

function files(dir) {
  return readdirSync(dir).flatMap((n) => {
    const p = join(dir, n);
    return statSync(p).isDirectory() ? files(p) : /\.(ts|svelte)$/.test(n) && !n.startsWith('i18n') ? [p] : [];
  });
}

const str = String.raw`'((?:[^'\\]|\\.)*)'|"((?:[^"\\]|\\.)*)"`;
const call = new RegExp(String.raw`(?<![\w.])(?:t\(\s*|tn\([^,()]*(?:\([^()]*\))?[^,()]*,\s*)(?:${str})`, 'g');
const keys = new Set(JSON.parse(readFileSync(join(locales, 'messages.json'), 'utf8')));
for (const f of files(src)) {
  for (const m of readFileSync(f, 'utf8').matchAll(call)) {
    keys.add((m[1] ?? m[2]).replace(/\\(['"\\])/g, '$1'));
  }
}

const missing = [];
for (const lang of langs) {
  const catalog = JSON.parse(readFileSync(join(locales, `${lang}.json`), 'utf8'));
  for (const k of keys) if (/[A-Za-z]/.test(k) && !(k in catalog)) missing.push(`${lang}: ${JSON.stringify(k)}`);
}
if (missing.length) {
  console.error(`Not translated (add them to crates/savesync-core/locales):\n${missing.join('\n')}`);
  process.exit(1);
}
console.log(`i18n: ${keys.size} texts in ${langs.length + 1} languages`);
