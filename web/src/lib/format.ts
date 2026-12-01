import type { SnapshotKind, SyncMode } from './types';

// The UI is English; en-GB keeps 24h times and day-month order.
const LOCALE = 'en-GB';
const rtf = new Intl.RelativeTimeFormat(LOCALE, { numeric: 'auto' });
const dtf = new Intl.DateTimeFormat(LOCALE, { dateStyle: 'medium', timeStyle: 'short' });
const df = new Intl.DateTimeFormat(LOCALE, { weekday: 'long', day: 'numeric', month: 'long' });

export function timeAgo(ms: number | null | undefined, now = Date.now()): string {
  if (!ms) return 'never';
  const s = Math.round((ms - now) / 1000);
  const abs = Math.abs(s);
  if (abs < 45) return 'just now';
  if (abs < 3600) return rtf.format(Math.round(s / 60), 'minute');
  if (abs < 86400) return rtf.format(Math.round(s / 3600), 'hour');
  if (abs < 86400 * 30) return rtf.format(Math.round(s / 86400), 'day');
  if (abs < 86400 * 365) return rtf.format(Math.round(s / (86400 * 30)), 'month');
  return rtf.format(Math.round(s / (86400 * 365)), 'year');
}

export const dateTime = (ms: number) => dtf.format(new Date(ms));
export const dayLabel = (ms: number) => {
  const d = new Date(ms);
  const today = new Date();
  const yesterday = new Date(Date.now() - 86400000);
  if (d.toDateString() === today.toDateString()) return 'Today';
  if (d.toDateString() === yesterday.toDateString()) return 'Yesterday';
  return df.format(d);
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
  return `${v < 10 ? v.toFixed(1) : Math.round(v)} ${units[i]}`;
}

export const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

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
  md: { label: 'Mega Drive', short: 'MD', color: '#38bdf8' },
  dc: { label: 'Dreamcast', short: 'DC', color: '#fb923c' },
  saturn: { label: 'Saturn', short: 'Saturn', color: '#cbd5e1' },
  retro: { label: 'Retro', short: 'Retro', color: '#fbbf24' },
};

export const system = (s: string) => SYSTEMS[s] ?? { label: s.toUpperCase(), short: s.toUpperCase(), color: '#94a3b8' };

export const kindLabel: Record<SnapshotKind, string> = {
  auto: 'Auto',
  manual: 'Manual',
  restore: 'Restored',
  conflict: 'Conflict copy',
  import: 'Imported',
};

export const modeLabel: Record<SyncMode, string> = { sync: 'Sync', backup: 'Backup only', off: 'Off' };
export const modeHelp: Record<SyncMode, string> = {
  sync: 'Uploads new saves and downloads newer ones from your other devices.',
  backup: 'Only uploads (versioned backup). Good for games Steam Cloud already syncs.',
  off: 'Ignored on this device.',
};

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

export function initials(title: string): string {
  const words = title
    .replace(/[^\p{L}\p{N} ]/gu, ' ')
    .split(/\s+/)
    .filter((w) => w && !['the', 'of', 'and', 'a', 'der', 'die', 'das'].includes(w.toLowerCase()));
  return (words.slice(0, 2).map((w) => w[0]).join('') || '?').toUpperCase();
}

export function errorMessage(e: unknown): string {
  if (e instanceof Error) return e.message;
  return String(e);
}
