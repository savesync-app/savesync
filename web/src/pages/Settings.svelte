<script lang="ts">
  import { Database, FolderTree, HardDrive, KeyRound, Scissors } from '@lucide/svelte';
  import { api } from '../lib/api';
  import Button from '../lib/components/Button.svelte';
  import SignIn from '../lib/components/SignIn.svelte';
  import SteamCloud from '../lib/components/SteamCloud.svelte';
  import Toggle from '../lib/components/Toggle.svelte';
  import { bytes } from '../lib/format';
  import { browserLanguage, i18n, LANGUAGES, setLanguage, t, tn } from '../lib/i18n.svelte';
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
    const s = await app.run(() => api.saveSettings(settings!), t('Settings saved'));
    saving = false;
    if (s) settings = s;
  }

  async function prune() {
    const r = await app.run(() => api.pruneNow());
    if (r) {
      app.toast(tn(r.removed_blobs, 'Cleaned up; {n} unused file removed', 'Cleaned up; {n} unused files removed'), 'ok');
      stats = await api.stats();
    }
  }

  let pwCurrent = $state('');
  let pwNew = $state('');
  async function changePassword() {
    if (await app.run(() => api.changePassword(pwCurrent, pwNew).then(() => true), t('Password changed'))) {
      pwCurrent = pwNew = '';
    }
  }
</script>

<div class="page narrow">
  <div class="page-head">
    <div>
      <h1>{t('Settings')}</h1>
      <p class="sub">{t('How your server keeps your saves.')}</p>
    </div>
  </div>

  {#if settings}
    <section class="card card-pad stack">
      <h2>{t('Checkpoints')}</h2>
      <p class="muted small">
        {t('Every time a save changes, SaveSync keeps a checkpoint. These rules decide which old ones are cleaned up. The current checkpoint and pinned ones are never removed. Games can override this.')}
      </p>
      <div class="nums">
        <label class="field">
          {t('Keep last')}
          <input class="input" type="number" min="1" bind:value={settings.retention.keep_last} disabled={!app.isAdmin} />
          <span class="hint">{t('saves')}</span>
        </label>
        <label class="field">
          {t('Plus daily')}
          <input class="input" type="number" min="0" bind:value={settings.retention.keep_daily} disabled={!app.isAdmin} />
          <span class="hint">{t('days')}</span>
        </label>
        <label class="field">
          {t('Plus weekly')}
          <input class="input" type="number" min="0" bind:value={settings.retention.keep_weekly} disabled={!app.isAdmin} />
          <span class="hint">{t('weeks')}</span>
        </label>
      </div>
      {#if app.isAdmin}
        <Toggle
          label={t('Browsable copy of current saves')}
          description={t('Keeps the latest save of every game as plain files in the data folder under library/.')}
          checked={settings.mirror}
          onchange={(v) => settings && (settings.mirror = v)}
        />
        <label class="field">{t('Server name')} <input class="input" bind:value={settings.server_name} /></label>
        <div class="row"><Button variant="primary" loading={saving} onclick={saveServer}>{t('Save')}</Button></div>
      {:else}
        <p class="faint small">{t('Change these in the web console.')}</p>
      {/if}
    </section>
  {/if}

  <section class="card card-pad stack">
    <h2>{t('Language')}</h2>
    <p class="muted small">{t('Automatic follows the language of this browser.')}</p>
    <label class="field lang">
      <select class="input" value={i18n.setting ?? ''} onchange={(e) => setLanguage(e.currentTarget.value || null)}>
        <option value="">{t('Automatic ({language})', { language: LANGUAGES.find((l) => l.code === browserLanguage())?.name ?? 'English' })}</option>
        {#each LANGUAGES as l (l.code)}<option value={l.code}>{l.name}</option>{/each}
      </select>
    </label>
  </section>
  {#if app.isAdmin}<SteamCloud />{/if}

  {#if stats}
    <section class="card card-pad stack">
      <h2>{t('Storage')}</h2>
      <div class="stats">
        <div><Database size={18} /><strong>{bytes(stats.stored_bytes)}</strong><span>{t('on disk (compressed, deduplicated)')}</span></div>
        <div><HardDrive size={18} /><strong>{bytes(stats.current_bytes)}</strong><span>{t('current saves')}</span></div>
        <div><FolderTree size={18} /><strong>{stats.snapshots}</strong><span>{tn(stats.games, 'checkpoints of {n} game', 'checkpoints of {n} games')}</span></div>
        <div>
          <KeyRound size={18} /><strong>{stats.ludusavi_games ? stats.ludusavi_games.toLocaleString() : '…'}</strong><span
            >{t('PC games with known save locations')}</span
          >
        </div>
      </div>
      {#if app.isAdmin}
        <div class="row wrap">
          <span class="faint small grow">{t('Data folder:')} <code>{stats.data_dir}</code></span>
          <Button size="sm" icon={Scissors} onclick={prune}>{t('Clean up now')}</Button>
        </div>
      {/if}
    </section>
  {/if}

  {#if app.isAdmin}
    <SignIn />
    <section class="card card-pad stack">
      <h2>{t('Admin password')}</h2>
      <div class="nums two">
        <label class="field">{t('Current')} <input class="input" type="password" bind:value={pwCurrent} autocomplete="current-password" /></label>
        <label class="field">{t('New')} <input class="input" type="password" bind:value={pwNew} autocomplete="new-password" /></label>
      </div>
      <div class="row"><Button disabled={!pwCurrent || pwNew.length < 6} onclick={changePassword}>{t('Change password')}</Button></div>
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
  .lang {
    max-width: 320px;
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
