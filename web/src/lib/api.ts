// The web console's API client: fetch() against the same origin with the admin session cookie.
import type {
  Activity,
  AuthMethods,
  Device,
  Game,
  OidcBody,
  OidcView,
  PairingCode,
  Retention,
  ServerInfo,
  Settings,
  Snapshot,
  SnapshotDetail,
  Stats,
  SteamStatus,
} from './types';

export class ApiError extends Error {
  constructor(
    public status: number,
    message: string,
  ) {
    super(message);
  }
}

async function request<T>(method: string, path: string, body?: unknown): Promise<T> {
  const res = await fetch(`./api${path}`, {
    method,
    credentials: 'same-origin',
    headers: body !== undefined ? { 'content-type': 'application/json' } : {},
    body: body !== undefined ? JSON.stringify(body) : undefined,
  });
  if (!res.ok) {
    let message = res.statusText;
    try {
      message = (await res.json()).error ?? message;
    } catch {
      /* not json */
    }
    throw new ApiError(res.status, message);
  }
  const text = await res.text();
  return (text ? JSON.parse(text) : undefined) as T;
}

export const api = {
  info: () => request<ServerInfo>('GET', '/info'),
  me: () => request<{ role: 'admin' | 'device'; name?: string; device_id?: string }>('GET', '/me'),
  setup: (password: string, server_name: string) => request('POST', '/setup', { password, server_name }),
  login: (password: string) => request('POST', '/login', { password }),
  logout: () => request('POST', '/logout'),
  changePassword: (current: string, next: string) => request('POST', '/password', { current, new: next }),

  games: () => request<Game[]>('GET', '/games'),
  game: (id: string) => request<Game>('GET', `/games/${id}`),
  updateGame: (
    id: string,
    upd: { title?: string; retention?: Retention | null; cover_url?: string; add_keys?: string[] },
  ) => request<Game>('PATCH', `/games/${id}`, upd),
  deleteGame: (id: string) => request('DELETE', `/games/${id}`),
  mergeGame: (into: string, from: string) => request<Game>('POST', `/games/${into}/merge`, { from }),
  refreshCover: (id: string) => request<Game>('POST', `/games/${id}/cover/refresh`, {}),
  async uploadCover(id: string, file: File): Promise<Game> {
    const res = await fetch(`./api/games/${id}/cover`, { method: 'PUT', credentials: 'same-origin', body: file });
    if (!res.ok) throw new ApiError(res.status, (await res.json().catch(() => ({}))).error ?? res.statusText);
    return res.json();
  },
  coverUrl: (g: Pick<Game, 'id' | 'cover'>) => (g.cover ? `./api/games/${g.id}/cover?v=${g.cover}` : null),

  snapshots: (id: string) => request<Snapshot[]>('GET', `/games/${id}/snapshots`),
  snapshot: (id: string, sid: string) => request<SnapshotDetail>('GET', `/games/${id}/snapshots/${sid}`),
  updateSnapshot: (id: string, sid: string, upd: { pinned?: boolean; label?: string | null }) =>
    request<Snapshot>('PATCH', `/games/${id}/snapshots/${sid}`, upd),
  deleteSnapshot: (id: string, sid: string) => request('DELETE', `/games/${id}/snapshots/${sid}`),
  restore: (id: string, sid: string) => request<Snapshot>('POST', `/games/${id}/snapshots/${sid}/restore`, {}),
  /** Starts a browser download of the checkpoint as ZIP. */
  download(id: string, sid: string) {
    const a = document.createElement('a');
    a.href = `./api/games/${id}/snapshots/${sid}/download`;
    a.rel = 'noopener';
    document.body.append(a);
    a.click();
    a.remove();
  },

  devices: () => request<Device[]>('GET', '/devices'),
  renameDevice: (id: string, name: string) => request('PATCH', `/devices/${id}`, { name }),
  deleteDevice: (id: string) => request('DELETE', `/devices/${id}`),
  pairingCode: () => request<PairingCode>('POST', '/pairing-codes', {}),

  activity: (limit = 100, game?: string) =>
    request<Activity[]>('GET', `/activity?limit=${limit}${game ? `&game=${encodeURIComponent(game)}` : ''}`),
  settings: () => request<Settings>('GET', '/settings'),
  saveSettings: (s: Settings) => request<Settings>('PUT', '/settings', s),
  stats: () => request<Stats>('GET', '/stats'),
  pruneNow: () => request<{ removed_blobs: number }>('POST', '/maintenance/prune', {}),

  steam: () => request<SteamStatus>('GET', '/steam'),
  steamConnect: () => request<SteamStatus>('POST', '/steam/connect', {}),
  steamCancel: () => request<SteamStatus>('DELETE', '/steam/connect'),
  steamCheck: () => request<SteamStatus>('POST', '/steam/check', {}),
  steamDisconnect: () => request<SteamStatus>('DELETE', '/steam'),

  authMethods: () => request<AuthMethods>('GET', '/auth/methods'),
  /** The address that starts a sign-in with the provider, back to `returnTo` afterwards. */
  oidcStartUrl: (returnTo = '/') => `./api/auth/oidc/start?return_to=${encodeURIComponent(returnTo)}`,
  oidc: () => request<OidcView>('GET', '/oidc'),
  saveOidc: (b: OidcBody) => request<OidcView>('PUT', '/oidc', b),
  removeOidc: () => request<OidcView>('DELETE', '/oidc'),
};
