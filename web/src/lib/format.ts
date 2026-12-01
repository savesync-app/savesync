import { i18n, msg, t, tn } from './i18n.svelte';
import type { SnapshotKind, SyncMode } from './types';

// Dates in the language of the console (English: en-GB, with 24h times and day-month order).
const locale = () => (i18n.lang === 'en' ? 'en-GB' : i18n.lang);

/** "3 hours ago", same words as the desktop app. */
export function timeAgo(ms: number | null | undefined, now = Date.now()): string {
  if (!ms) return t('never');
  const s = Math.round((now - ms) / 1000);
  const abs = Math.abs(s);
  if (abs < 45) return t('just now');
  const [n, unit] =
    abs < 3600
      ? [Math.round(abs / 60), 0]
      : abs < 86400
        ? [Math.round(abs / 3600), 1]
        : abs < 86400 * 30
          ? [Math.round(abs / 86400), 2]
          : abs < 86400 * 365
            ? [Math.floor(abs / (86400 * 30)), 3]
            : [Math.floor(abs / (86400 * 365)), 4];
  const v = Math.max(1, n);
  if (s >= 0) {
    if (unit === 0) return tn(v, '{n} minute ago', '{n} minutes ago');
    if (unit === 1) return tn(v, '{n} hour ago', '{n} hours ago');
    if (unit === 2) return tn(v, '{n} day ago', '{n} days ago');
    if (unit === 3) return tn(v, '{n} month ago', '{n} months ago');
    return tn(v, '{n} year ago', '{n} years ago');
  }
  if (unit === 0) return tn(v, 'in {n} minute', 'in {n} minutes');
  if (unit === 1) return tn(v, 'in {n} hour', 'in {n} hours');
  if (unit === 2) return tn(v, 'in {n} day', 'in {n} days');
  if (unit === 3) return tn(v, 'in {n} month', 'in {n} months');
  return tn(v, 'in {n} year', 'in {n} years');
}

export const dateTime = (ms: number) =>
  new Intl.DateTimeFormat(locale(), { dateStyle: 'medium', timeStyle: 'short' }).format(new Date(ms));
export const dayLabel = (ms: number) => {
  const d = new Date(ms);
  const today = new Date();
  const yesterday = new Date(Date.now() - 86400000);
  if (d.toDateString() === today.toDateString()) return t('Today');
  if (d.toDateString() === yesterday.toDateString()) return t('Yesterday');
  return new Intl.DateTimeFormat(locale(), { weekday: 'long', day: 'numeric', month: 'long' }).format(d);
};

export function bytes(n: number): string {
  if (n < 1024) return `${n} B`;
  const units = ['KB', 'MB', 'GB', 'TB'];
  let v = n / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  const digits = v < 10 ? 1 : 0;
  return `${new Intl.NumberFormat(locale(), { minimumFractionDigits: digits, maximumFractionDigits: digits }).format(v)} ${units[i]}`;
}

const SYSTEMS: Record<string, { label: string; short: string; color: string }> = {
  pc: { label: 'PC', short: 'PC', color: '#60a5fa' },
  switch: { label: 'Nintendo Switch', short: 'Switch', color: '#ff4d5e' },
  switch2: { label: 'Nintendo Switch 2', short: 'Switch 2', color: '#ff4d5e' },
  n64: { label: 'Nintendo 64', short: 'N64', color: '#34d399' },
  snes: { label: 'SNES', short: 'SNES', color: '#a78bfa' },
  nes: { label: 'NES', short: 'NES', color: '#f87171' },
  gba: { label: 'Game Boy Advance', short: 'GBA', color: '#818cf8' },
  gb: { label: 'Game Boy', short: 'GB', color: '#a3e635' },
  nds: { label: 'Nintendo DS', short: 'DS', color: '#94a3b8' },
  '3ds': { label: 'Nintendo 3DS', short: '3DS', color: '#f472b6' },
  gc: { label: 'GameCube', short: 'GC', color: '#8b5cf6' },
  wii: { label: 'Wii', short: 'Wii', color: '#67e8f9' },
  x360: { label: 'Xbox 360', short: 'X360', color: '#84cc16' },
  psx: { label: 'PlayStation', short: 'PS1', color: '#9ca3af' },
  ps2: { label: 'PlayStation 2', short: 'PS2', color: '#3b82f6' },
  ps3: { label: 'PlayStation 3', short: 'PS3', color: '#6366f1' },
  psp: { label: 'PSP', short: 'PSP', color: '#a1a1aa' },
  vita: { label: 'PS Vita', short: 'Vita', color: '#22d3ee' },
  ps4: { label: 'PlayStation 4', short: 'PS4', color: '#2563eb' },
  md: { label: 'Mega Drive', short: 'MD', color: '#38bdf8' },
  dc: { label: 'Dreamcast', short: 'DC', color: '#fb923c' },
  saturn: { label: 'Saturn', short: 'Saturn', color: '#cbd5e1' },
  retro: { label: 'Retro', short: 'Retro', color: '#fbbf24' },
};

export const system = (s: string) => SYSTEMS[s] ?? { label: s.toUpperCase(), short: s.toUpperCase(), color: '#94a3b8' };

export function kindLabel(k: SnapshotKind): string {
  return { auto: t('Auto'), manual: t('Manual'), restore: t('Restored'), conflict: t('Conflict copy'), import: t('Imported') }[k];
}

export function modeLabel(m: SyncMode): string {
  return { sync: t('Sync'), backup: t('Backup only'), off: t('Off') }[m];
}

export function modeHelp(m: SyncMode): string {
  return {
    sync: t('Uploads new saves and downloads newer ones from your other devices.'),
    backup: t('Only uploads (versioned backup). Good for games Steam Cloud already syncs.'),
    off: t('Ignored on this device.'),
  }[m];
}

export function platformLabel(p: string) {
  return { windows: 'Windows', linux: 'Linux', steamdeck: 'Steam Deck', macos: 'macOS' }[p] ?? p;
}

/** Stable pleasant gradient for games without a cover. */
export function placeholderGradient(seed: string): string {
  let h = 0;
  for (const c of seed) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  const a = h % 360;
  const b = (a + 40 + (h % 60)) % 360;
  return `linear-gradient(160deg, hsl(${a} 55% 32%) 0%, hsl(${b} 60% 18%) 100%)`;
}

/** An error to show: the server's English message in the console's language. */
export function errorMessage(e: unknown): string {
  return msg(e instanceof Error ? e.message : String(e));
}
