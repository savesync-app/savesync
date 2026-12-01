// Translations: the same language files as the desktop app (crates/savesync-core/locales), so a
// text reads the same everywhere. The English text is the key; `{name}` are placeholders; a text
// with a number has its forms in an object ({ one, other }).
import de from '../../../crates/savesync-core/locales/de.json';
import es from '../../../crates/savesync-core/locales/es.json';
import fr from '../../../crates/savesync-core/locales/fr.json';
import it from '../../../crates/savesync-core/locales/it.json';
import messages from '../../../crates/savesync-core/locales/messages.json';
import ptBR from '../../../crates/savesync-core/locales/pt-BR.json';

type Entry = string | { one?: string; other: string };

export const LANGUAGES = [
  { code: 'en', name: 'English' },
  { code: 'de', name: 'Deutsch' },
  { code: 'es', name: 'Español' },
  { code: 'fr', name: 'Français' },
  { code: 'it', name: 'Italiano' },
  { code: 'pt-BR', name: 'Português (Brasil)' },
] as const;

const catalogs: Record<string, Record<string, Entry>> = { de, es, fr, it, 'pt-BR': ptBR };
const STORE = 'savesync.language';

/** A browser locale such as `de-AT` or `pt-PT` → a language we have. */
function fromLocale(locale: string): string | null {
  const base = locale.toLowerCase().split(/[-_]/)[0];
  if (base === 'pt') return 'pt-BR';
  return LANGUAGES.some((l) => l.code === base) ? base : null;
}

/** The browser's language, best first; else English. */
export function browserLanguage(): string {
  const list = typeof navigator !== 'undefined' ? (navigator.languages ?? [navigator.language]) : [];
  for (const l of list) {
    const code = l && fromLocale(l);
    if (code) return code;
  }
  return 'en';
}

function stored(): string | null {
  try {
    const v = localStorage.getItem(STORE);
    return v && LANGUAGES.some((l) => l.code === v) ? v : null;
  } catch {
    return null;
  }
}

/** `setting`: picked in Settings (null: the browser's); `lang`: the one in use. */
export const i18n = $state({ setting: stored(), lang: stored() ?? browserLanguage() });

if (typeof document !== 'undefined') document.documentElement.lang = i18n.lang;

/** null: follow the browser. Remembered in this browser. */
export function setLanguage(code: string | null) {
  i18n.setting = code;
  i18n.lang = code ?? browserLanguage();
  try {
    if (code) localStorage.setItem(STORE, code);
    else localStorage.removeItem(STORE);
  } catch {
    /* private mode: just for this visit */
  }
  document.documentElement.lang = i18n.lang;
}

function fill(text: string, args?: Record<string, string | number>): string {
  if (!args) return text;
  return text.replace(/\{(\w+)\}/g, (m, k) => (k in args ? String(args[k]) : m));
}

/** A text in the current language. */
export function t(key: string, args?: Record<string, string | number>): string {
  const e = catalogs[i18n.lang]?.[key];
  const text = typeof e === 'string' ? e : (e?.other ?? key);
  return fill(text, args);
}

function pluralOne(n: number): boolean {
  return i18n.lang === 'fr' || i18n.lang === 'pt-BR' ? n <= 1 : n === 1;
}

/** A text with a number: `tn(3, '{n} game', '{n} games')`. */
export function tn(n: number, one: string, other: string, args?: Record<string, string | number>): string {
  const e = catalogs[i18n.lang]?.[one];
  const isOne = pluralOne(n);
  let text: string;
  if (e && typeof e === 'object') text = (isOne ? e.one : undefined) ?? e.other;
  else if (typeof e === 'string') text = e;
  else text = n === 1 ? one : other;
  return fill(text, { n, ...args });
}

/** Splits `text` along a template's placeholders; null when it was not made from it. */
function match(template: string, text: string): Record<string, string> | null {
  const names: string[] = [];
  const pattern = template.replace(/[.*+?^${}()|[\]\\]/g, '\\$&').replace(/\\\{(\w+)\\\}/g, (_, n) => {
    names.push(n);
    return '(.+?)';
  });
  const m = new RegExp(`^${pattern}$`, 's').exec(text);
  if (!m) return null;
  return Object.fromEntries(names.map((n, i) => [n, m[i + 1]]));
}

/** A text the server or the sync engine wrote in English (activity, labels, messages). */
export function msg(text: string | null | undefined): string {
  if (!text) return '';
  if (i18n.lang === 'en') return text;
  for (const template of messages as string[]) {
    const args = match(template, text);
    if (args) {
      if ('label' in args) args.label = msg(args.label);
      return t(template, args);
    }
  }
  return t(text);
}
