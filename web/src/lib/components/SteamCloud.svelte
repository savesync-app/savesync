<script lang="ts">
  // Settings → Steam Cloud: link a Steam account with the Steam app's QR scanner, so the server
  // brings in saves that are newer in Steam Cloud (GeForce Now, a PC without SaveSync, …).
  import { Cloud, QrCode, RefreshCw, Unlink } from '@lucide/svelte';
  import { api } from '../api';
  import { timeAgo } from '../format';
  import { msg, t, tn } from '../i18n.svelte';
  import { app } from '../state.svelte';
  import type { SteamStatus } from '../types';
  import Badge from './Badge.svelte';
  import Button from './Button.svelte';

  let steam = $state<SteamStatus | null>(null);
  let starting = $state(false);

  function load() {
    api.steam().then(show).catch(() => {});
  }

  function show(s: SteamStatus) {
    if (steam?.state === 'waiting' && s.state === 'connected') app.toast(t('Connected to Steam as {account}', { account: s.account ?? '' }), 'ok');
    steam = s;
  }

  $effect(load);

  // Watch while the QR code waits for the phone or a check runs.
  const busy = $derived(steam?.state === 'waiting' || !!steam?.checking);
  $effect(() => {
    if (!busy) return;
    const t = setInterval(load, 2000);
    return () => clearInterval(t);
  });

  async function connect() {
    starting = true;
    const s = await app.run(() => api.steamConnect());
    starting = false;
    if (s) show(s);
  }
  async function cancel() {
    const s = await app.run(() => api.steamCancel());
    if (s) show(s);
  }
  async function check() {
    const s = await app.run(() => api.steamCheck());
    if (s) show(s);
  }
  async function disconnect() {
    const s = await app.run(() => api.steamDisconnect(), t('Steam disconnected'));
    if (s) show(s);
  }

  const qr = $derived(steam?.qr_svg ? `data:image/svg+xml;charset=utf-8,${encodeURIComponent(steam.qr_svg)}` : null);
</script>

{#if steam}
  <section class="card card-pad stack">
    <div class="row">
      <h2 class="grow">{t('Steam Cloud')}</h2>
      {#if steam.state === 'connected'}<Badge tone="ok">{t('Connected')}</Badge>{/if}
      {#if steam.state === 'expired'}<Badge tone="warn">{t('Signed out')}</Badge>{/if}
    </div>
    <p class="muted small">
      {t('Played on GeForce Now or on a PC without SaveSync? Connect Steam and SaveSync checks Steam Cloud every 10 minutes. When a save there is newer, it becomes a new checkpoint and your devices get it.')}
    </p>

    {#if steam.state === 'waiting' && qr}
      <div class="qr-row">
        <img class="qr" src={qr} alt={t('QR code to sign in with the Steam app')} width="168" height="168" />
        <div class="steps">
          <strong>{t('Scan it with the Steam app')}</strong>
          <ol class="muted small">
            <li>{t('Open the Steam app on your phone.')}</li>
            <li>{@html t('Tap the shield at the bottom, then <b>Scan a QR code</b>.')}</li>
            <li>{t('Approve the sign-in.')}</li>
          </ol>
          <p class="faint small">
            {t('SaveSync never sees your password. The sign-in stays on this server, and SaveSync only uses it to read Steam Cloud.')}
          </p>
          <div class="row"><Button size="sm" onclick={cancel}>{t('Cancel')}</Button></div>
        </div>
      </div>
    {:else if steam.state === 'connected' || steam.state === 'expired'}
      <div class="account">
        <div class="avatar"><Cloud size={18} /></div>
        <div class="grow who">
          <strong>{steam.account}</strong>
          <span class="muted small">
            {#if steam.state === 'expired'}
              {t('Steam signed SaveSync out. Connect again to keep checking.')}
            {:else}
              {tn(steam.games, '{n} game on this server in Steam Cloud', '{n} games on this server in Steam Cloud')} · {steam.checking
                ? t('checking now')
                : t('checked {when}', { when: timeAgo(steam.last_check) })}
            {/if}
          </span>
        </div>
        <div class="row actions">
          {#if steam.state === 'expired'}
            <Button size="sm" variant="primary" icon={QrCode} loading={starting} onclick={connect}>{t('Connect again')}</Button>
          {:else}
            <Button size="sm" icon={RefreshCw} loading={steam.checking} onclick={check}>{t('Check now')}</Button>
          {/if}
          <Button size="sm" variant="ghost" icon={Unlink} onclick={disconnect}>{t('Disconnect')}</Button>
        </div>
      </div>
    {:else}
      <div class="row">
        <Button variant="primary" icon={QrCode} loading={starting} onclick={connect}>{t('Connect Steam')}</Button>
      </div>
    {/if}

    {#if steam.error}<p class="error small">{msg(steam.error)}</p>{/if}
  </section>
{/if}

<style>
  .stack {
    display: flex;
    flex-direction: column;
    gap: 18px;
  }
  .qr-row {
    display: flex;
    gap: 22px;
    align-items: center;
  }
  .qr {
    flex: none;
    padding: 6px;
    border-radius: var(--radius);
    background: #fff;
  }
  .steps {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .steps ol {
    margin: 0;
    padding-left: 18px;
    line-height: 1.7;
  }
  .account {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 14px;
    border-radius: var(--radius);
    background: var(--surface-2);
    border: 1px solid var(--border);
  }
  .avatar {
    display: grid;
    place-items: center;
    flex: none;
    width: 38px;
    height: 38px;
    border-radius: 50%;
    color: var(--accent);
    background: var(--accent-soft);
  }
  .who {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .actions {
    flex: none;
  }
  .error {
    margin: 0;
    color: var(--danger);
  }
  @media (max-width: 560px) {
    .qr-row {
      flex-direction: column;
      align-items: flex-start;
    }
    .account {
      flex-wrap: wrap;
    }
    .actions {
      width: 100%;
    }
  }
</style>
