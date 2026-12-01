// Mirrors crates/savesync-core/src/model.rs and sync.rs.

export type SyncMode = 'sync' | 'backup' | 'off';
export type SnapshotKind = 'auto' | 'manual' | 'restore' | 'conflict' | 'import';

export interface Retention {
  keep_last: number;
  keep_daily: number;
  keep_weekly: number;
}

export interface SourceInfo {
  device_id: string;
  device_name: string;
  platform: string;
  local_id: string;
  kind: string;
  label: string;
  root: string;
  mode: SyncMode;
  last_seen: number;
}

export interface Game {
  id: string;
  title: string;
  system: string;
  keys: string[];
  steam_appid: number | null;
  head: string | null;
  head_size: number;
  head_files: number;
  created_at: number;
  updated_at: number;
  snapshot_count: number;
  cover: number | null;
  retention: Retention | null;
  sources: SourceInfo[];
  last_device: string | null;
}

export interface FileEntry {
  path: string;
  size: number;
  hash: string;
  mtime: number;
}

export interface Snapshot {
  id: string;
  game_id: string;
  parent: string | null;
  created_at: number;
  device_id: string | null;
  device_name: string | null;
  source_kind: string | null;
  source_label: string | null;
  kind: SnapshotKind;
  label: string | null;
  pinned: boolean;
  file_count: number;
  total_size: number;
  digest: string;
  is_head: boolean;
}

export interface SnapshotDetail extends Snapshot {
  files: FileEntry[];
}

export interface Device {
  id: string;
  name: string;
  platform: string;
  created_at: number;
  last_seen: number;
  version: string | null;
}

export interface Activity {
  id: number;
  at: number;
  kind: string;
  game_id: string | null;
  game_title: string | null;
  device_name: string | null;
  message: string;
}

export interface Settings {
  server_name: string;
  retention: Retention;
  mirror: boolean;
}

export interface Stats {
  games: number;
  snapshots: number;
  devices: number;
  blobs: number;
  stored_bytes: number;
  current_bytes: number;
  data_dir: string;
  ludusavi_games: number;
}

export interface SteamStatus {
  state: 'off' | 'waiting' | 'connected' | 'expired';
  account: string | null;
  qr_svg: string | null;
  checking: boolean;
  last_check: number | null;
  games: number;
  error: string | null;
}

export interface ServerInfo {
  app?: string;
  name: string;
  version: string;
  api: number;
  needs_setup: boolean;
}

export interface PairingCode {
  code: string;
  expires_at: number;
}

/** How the web console can be signed in to (public). */
export interface AuthMethods {
  password: boolean;
  oidc: { name: string } | null;
}

/** Settings → Sign-in: an OpenID Connect provider such as Pocket ID. */
export interface OidcView {
  name: string;
  issuer: string;
  client_id: string;
  secret_set: boolean;
  allowed: string[];
  password_login: boolean;
  /** Set in docker-compose.yml, so the console only shows it. */
  from_env: boolean;
  /** What to enter at the provider as the callback URL. */
  callback_url: string;
  /** Someone signed in with it since the server started. */
  worked: boolean;
}

export interface OidcBody {
  name: string;
  issuer: string;
  client_id: string;
  client_secret: string;
  clear_secret?: boolean;
  allowed: string[];
  password_login: boolean;
}
