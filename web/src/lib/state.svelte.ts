import { api } from './api';
import { errorMessage } from './format';
import type { Game, ServerInfo } from './types';

// ---- router (hash based, works from a file:// or tauri:// origin) ----

class Router {
  path = $state(currentPath());

  constructor() {
    if (typeof window !== 'undefined') {
      window.addEventListener('hashchange', () => {
        this.path = currentPath();
        document.querySelector('main')?.scrollTo({ top: 0 });
      });
    }
  }

  go(path: string) {
    location.hash = path;
  }

  /** `/game/:id` → { id } */
  match(pattern: string): Record<string, string> | null {
    const a = pattern.split('/');
    const b = this.path.split('?')[0].split('/');
    if (a.length !== b.length) return null;
    const params: Record<string, string> = {};
    for (let i = 0; i < a.length; i++) {
      if (a[i].startsWith(':')) params[a[i].slice(1)] = decodeURIComponent(b[i]);
      else if (a[i] !== b[i]) return null;
    }
    return params;
  }
}

function currentPath() {
  return typeof location === 'undefined' ? '/' : location.hash.replace(/^#/, '') || '/';
}

export const router = new Router();

// ---- toasts & dialogs ----

export interface Toast {
  id: number;
  kind: 'info' | 'ok' | 'warn' | 'error';
  message: string;
  action?: { label: string; run: () => void };
}

export interface ConfirmOptions {
  title: string;
  message: string;
  confirm?: string;
  danger?: boolean;
}

class AppState {
  /** null while loading, then which screen to show. */
  screen = $state<'loading' | 'setup' | 'login' | 'app' | 'unreachable'>('loading');
  role = $state<'admin' | 'device' | null>(null);
  info = $state<ServerInfo | null>(null);
  games = $state<Game[]>([]);
  gamesLoaded = $state(false);
  toasts = $state<Toast[]>([]);
  confirmState = $state<(ConfirmOptions & { resolve: (v: boolean) => void }) | null>(null);
  private toastId = 0;

  get isAdmin() {
    return this.role === 'admin';
  }

  async boot() {
    try {
      this.info = await api.info();
      document.title = this.info.name === 'SaveSync' ? 'SaveSync' : `${this.info.name} · SaveSync`;
      if (this.info.needs_setup) {
        this.screen = 'setup';
        return;
      }
      const me = await api.me().catch(() => null);
      if (!me) {
        this.screen = 'login';
        return;
      }
      this.role = me.role;
      this.screen = 'app';
      void this.loadGames();
    } catch (e) {
      console.error(e);
      this.screen = 'unreachable';
    }
  }

  async loadGames() {
    try {
      this.games = await api.games();
      this.gamesLoaded = true;
    } catch (e) {
      this.toast(errorMessage(e), 'error');
      this.gamesLoaded = true;
    }
  }

  upsertGame(g: Game) {
    const i = this.games.findIndex((x) => x.id === g.id);
    if (i >= 0) this.games[i] = g;
    else this.games = [g, ...this.games];
  }

  toast(message: string, kind: Toast['kind'] = 'info', action?: Toast['action']) {
    const id = ++this.toastId;
    this.toasts = [...this.toasts, { id, kind, message, action }];
    setTimeout(() => this.dismiss(id), kind === 'error' ? 7000 : 4200);
  }

  dismiss(id: number) {
    this.toasts = this.toasts.filter((t) => t.id !== id);
  }

  confirm(opts: ConfirmOptions): Promise<boolean> {
    return new Promise((resolve) => {
      this.confirmState = { ...opts, resolve };
    });
  }

  /** Runs an action and reports errors as a toast. */
  async run<T>(fn: () => Promise<T>, success?: string): Promise<T | undefined> {
    try {
      const r = await fn();
      if (success) this.toast(success, 'ok');
      return r;
    } catch (e) {
      this.toast(errorMessage(e), 'error');
      return undefined;
    }
  }
}

export const app = new AppState();
