<script lang="ts">
  import { Database, FolderTree, HardDrive, KeyRound, Scissors } from '@lucide/svelte';
  import { api } from '../lib/api';
  import Button from '../lib/components/Button.svelte';
  import Toggle from '../lib/components/Toggle.svelte';
  import { bytes, plural } from '../lib/format';
  import { app } from '../lib/state.svelte';
  import type { Settings, Stats } from '../lib/types';

  let settings = $state<Settings | null>(null);
  let stats = $state<Stats | null>(null);
  let saving = $state(false);

  $effect(() => {
    api.settings().then((s) => (settings = s)).catch(() => {});
    api.stats().then((s) => (stats = s)).catch(() => {});
  });

  async function saveServer() {
    if (!settings) return;
    saving = true;
    const s = await app.run(() => api.saveSettings(settings!), 'Settings saved');
    saving = false;
    if (s) settings = s;
  }

  async function prune() {
    const r = await app.run(() => api.pruneNow());
    if (r) {
      app.toast(`Cleaned up; ${plural(r.removed_blobs, 'unused file')} removed`, 'ok');
      stats = await api.stats();
    }
  }

  let pwCurrent = $state('');
  let pwNew = $state('');
  async function changePassword() {
    if (await app.run(() => api.changePassword(pwCurrent, pwNew).then(() => true), 'Password changed')) {
      pwCurrent = pwNew = '';
    }
  }
</script>

<div class="page narrow">
  <div class="page-head">
    <div>
      <h1>Settings</h1>
      <p class="sub">How your server keeps your saves.</p>
    </div>
  </div>

  {#if settings}
    <section class="card card-pad stack">
      <h2>Checkpoints</h2>
      <p class="muted small">
        Every time a save changes, SaveSync keeps a checkpoint. These rules decide which old ones are cleaned up. The current
        checkpoint and pinned ones are never removed. Games can override this.
      </p>
      <div class="nums">
        <label class="field">
          Keep last
          <input class="input" type="number" min="1" bind:value={settings.retention.keep_last} disabled={!app.isAdmin} />
          <span class="hint">saves</span>
        </label>
        <label class="field">
          Plus daily
          <input class="input" type="number" min="0" bind:value={settings.retention.keep_daily} disabled={!app.isAdmin} />
          <span class="hint">days</span>
        </label>
        <label class="field">
          Plus weekly
          <input class="input" type="number" min="0" bind:value={settings.retention.keep_weekly} disabled={!app.isAdmin} />
          <span class="hint">weeks</span>
        </label>
      </div>
      {#if app.isAdmin}
        <Toggle
          label="Browsable copy of current saves"
          description="Keeps the latest save of every game as plain files in the data folder under library/."
          checked={settings.mirror}
          onchange={(v) => settings && (settings.mirror = v)}
        />
        <label class="field">Server name <input class="input" bind:value={settings.server_name} /></label>
        <div class="row"><Button variant="primary" loading={saving} onclick={saveServer}>Save</Button></div>
      {:else}
        <p class="faint small">Change these in the web console.</p>
      {/if}
    </section>
  {/if}

  {#if stats}
    <section class="card card-pad stack">
      <h2>Storage</h2>
      <div class="stats">
        <div><Database size={18} /><strong>{bytes(stats.stored_bytes)}</strong><span>on disk (compressed, deduplicated)</span></div>
        <div><HardDrive size={18} /><strong>{bytes(stats.current_bytes)}</strong><span>current saves</span></div>
        <div><FolderTree size={18} /><strong>{stats.snapshots}</strong><span>checkpoints of {plural(stats.games, 'game')}</span></div>
        <div>
          <KeyRound size={18} /><strong>{stats.ludusavi_games ? stats.ludusavi_games.toLocaleString() : '…'}</strong><span
            >PC games with known save locations</span
          >
        </div>
      </div>
      {#if app.isAdmin}
        <div class="row wrap">
          <span class="faint small grow">Data folder: <code>{stats.data_dir}</code></span>
          <Button size="sm" icon={Scissors} onclick={prune}>Clean up now</Button>
        </div>
      {/if}
    </section>
  {/if}

  {#if app.isAdmin}
    <section class="card card-pad stack">
      <h2>Admin password</h2>
      <div class="nums two">
        <label class="field">Current <input class="input" type="password" bind:value={pwCurrent} autocomplete="current-password" /></label>
        <label class="field">New <input class="input" type="password" bind:value={pwNew} autocomplete="new-password" /></label>
      </div>
      <div class="row"><Button disabled={!pwCurrent || pwNew.length < 6} onclick={changePassword}>Change password</Button></div>
    </section>
  {/if}
</div>

<style>
  .narrow {
    max-width: 820px;
  }
  .stack {
    display: flex;
    flex-direction: column;
    gap: 18px;
  }
  .nums {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 14px;
  }
  .nums.two {
    grid-template-columns: repeat(2, 1fr);
  }
  @media (max-width: 560px) {
    .nums {
      grid-template-columns: 1fr;
    }
  }
  .stats {
    display: grid;
    grid-template-columns: repeat(2, 1fr);
    gap: 12px;
  }
  .stats div {
    display: grid;
    grid-template-columns: auto 1fr;
    column-gap: 12px;
    align-items: center;
    padding: 14px;
    border-radius: var(--radius);
    background: var(--surface-2);
    border: 1px solid var(--border);
  }
  .stats :global(svg) {
    grid-row: span 2;
    color: var(--accent);
  }
  .stats strong {
    font-size: 18px;
  }
  .stats span {
    color: var(--text-3);
    font-size: 12px;
  }
  @media (max-width: 560px) {
    .stats {
      grid-template-columns: 1fr;
    }
  }
</style>
