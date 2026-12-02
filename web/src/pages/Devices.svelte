<script lang="ts">
  import { Check, Copy, Gamepad2, Laptop, Monitor, Pencil, Plus, Terminal, Trash2, X } from '@lucide/svelte';
  import { api } from '../lib/api';
  import Badge from '../lib/components/Badge.svelte';
  import Button from '../lib/components/Button.svelte';
  import Modal from '../lib/components/Modal.svelte';
  import Segmented from '../lib/components/Segmented.svelte';
  import { platformLabel, timeAgo } from '../lib/format';
  import { t } from '../lib/i18n.svelte';
  import { app, router } from '../lib/state.svelte';
  import type { Device, PairingCode } from '../lib/types';

  let devices = $state<Device[]>([]);

  async function load() {
    devices = (await app.run(() => api.devices())) ?? [];
  }
  $effect(() => {
    void load();
    if (router.path.includes('add=1') && app.isAdmin) void openAdd();
  });

  // ---- add device ----
  let addOpen = $state(false);
  let code = $state<PairingCode | null>(null);
  let tab = $state<'desktop' | 'deck' | 'cli'>('desktop');
  let now = $state(Date.now());
  $effect(() => {
    if (!addOpen) return;
    const t = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(t);
  });
  const remaining = $derived(code ? Math.max(0, Math.round((code.expires_at - now) / 1000)) : 0);
  // The address as the browser sees it, with the path when SaveSync runs under one behind a proxy.
  const serverUrl = typeof location !== 'undefined' ? new URL('.', location.href).href.replace(/\/$/, '') : '';

  async function openAdd() {
    addOpen = true;
    code = (await app.run(() => api.pairingCode())) ?? null;
  }
  function closeAdd() {
    addOpen = false;
    code = null;
    if (router.path.includes('add=1')) router.go('/devices');
    void load();
  }
  function copy(text: string) {
    navigator.clipboard?.writeText(text).then(() => app.toast(t('Copied'), 'ok'));
  }

  // ---- rename, right in the card ----
  let editing = $state<string | null>(null);
  let draft = $state('');

  function startRename(d: Device) {
    editing = d.id;
    draft = d.name;
  }
  // Enter, the tick or a click elsewhere saves. Escape or the cross keeps the old name.
  async function saveRename(d: Device) {
    if (editing !== d.id) return;
    editing = null;
    const name = draft.trim();
    if (!name || name === d.name) return;
    const old = d.name;
    d.name = name;
    if (!(await app.run(() => api.renameDevice(d.id, name).then(() => true)))) d.name = old;
  }
  function focusSelect(el: HTMLInputElement) {
    el.focus();
    el.select();
  }
  async function remove(d: Device) {
    const ok = await app.confirm({
      title: t('Remove {name}?', { name: d.name }),
      message: t('The device stops syncing until it is paired again. Its saves stay on the server.'),
      confirm: t('Remove'),
      danger: true,
    });
    if (ok && (await app.run(() => api.deleteDevice(d.id).then(() => true), t('Device removed')))) void load();
  }

  function icon(p: string) {
    return p === 'steamdeck' ? Gamepad2 : p === 'macos' ? Laptop : Monitor;
  }
</script>

<div class="page">
  <div class="page-head">
    <div>
      <h1>{t('Devices')}</h1>
      <p class="sub">{t('PCs, handhelds and servers that sync their saves here.')}</p>
    </div>
    {#if app.isAdmin}
      <Button variant="primary" icon={Plus} onclick={openAdd}>{t('Add device')}</Button>
    {/if}
  </div>

  <div class="grid">
    {#each devices as d (d.id)}
      {@const Icon = icon(d.platform)}
      {@const online = Date.now() - d.last_seen < 20 * 60 * 1000}
      <div class="card card-pad device">
        <div class="row">
          <div class="dev-icon"><Icon size={20} /></div>
          <div class="grow">
            {#if editing === d.id}
              <input
                class="input name-input"
                bind:value={draft}
                maxlength="64"
                aria-label={t('Device name')}
                {@attach focusSelect}
                onblur={() => saveRename(d)}
                onkeydown={(e) => {
                  if (e.key === 'Enter') void saveRename(d);
                  else if (e.key === 'Escape') editing = null;
                }}
              />
            {:else}
              <strong class="ellipsis">{d.name}</strong>
              <div class="faint small">{platformLabel(d.platform)}{#if d.version}&nbsp;· v{d.version}{/if}</div>
            {/if}
          </div>
          <Badge tone={online ? 'ok' : 'neutral'} dot={online ? 'var(--ok)' : 'var(--text-3)'}>{online ? t('Online') : timeAgo(d.last_seen)}</Badge>
        </div>
        <div class="row foot">
          <span class="faint small grow">{t('Added {when}', { when: timeAgo(d.created_at) })}</span>
          {#if editing === d.id}
            <!-- The field keeps the focus, so a click here is not a click elsewhere. -->
            <!-- svelte-ignore a11y_no_static_element_interactions -->
            <div class="row edit-tools" onmousedown={(e) => e.preventDefault()}>
              <Button size="sm" variant="ghost" iconOnly icon={X} title={t('Cancel')} onclick={() => (editing = null)} />
              <Button size="sm" variant="primary" iconOnly icon={Check} title={t('Save')} onclick={() => saveRename(d)} />
            </div>
          {:else if app.isAdmin}
            <Button size="sm" variant="ghost" iconOnly icon={Pencil} title={t('Rename')} onclick={() => startRename(d)} />
            <Button size="sm" variant="ghost" iconOnly icon={Trash2} title={t('Remove')} onclick={() => remove(d)} />
          {/if}
        </div>
      </div>
    {/each}
  </div>
</div>

<Modal open={addOpen} title={t('Add a device')} subtitle={t('Pair a PC, Steam Deck or server in under a minute.')} width={560} onclose={closeAdd}>
  <div class="pair">
    <div class="code-box">
      <span class="faint small">{t('Pairing code')}</span>
      <div class="row code-row">
        <div class="code">{code?.code.slice(0, 3) ?? '···'}<span>-</span>{code?.code.slice(3) ?? '···'}</div>
        {#if code && remaining > 0}
          <Button size="sm" variant="ghost" iconOnly icon={Copy} title={t('Copy')} onclick={() => copy(code?.code ?? '')} />
        {/if}
      </div>
      <span class="faint small">
        {#if remaining > 0}{t('valid for {time}', { time: `${Math.floor(remaining / 60)}:${String(remaining % 60).padStart(2, '0')}` })}{:else if code}{t('expired')}{/if}
      </span>
      {#if code && remaining === 0}<Button size="sm" onclick={openAdd}>{t('New code')}</Button>{/if}
    </div>
    <div class="server">
      <span class="faint small">{t('Server address')}</span>
      <div class="row">
        <code class="grow ellipsis">{serverUrl}</code>
        <Button size="sm" variant="ghost" iconOnly icon={Copy} title={t('Copy')} onclick={() => copy(serverUrl)} />
      </div>
    </div>

    <Segmented
      value={tab}
      onchange={(v) => (tab = v)}
      options={[
        { value: 'desktop', label: 'Windows / Linux / macOS' },
        { value: 'deck', label: 'Steam Deck' },
        { value: 'cli', label: t('Command line') },
      ]}
    />
    {#if tab === 'desktop'}
      <ol class="steps">
        <li>{@html t('Install and open the <strong>SaveSync</strong> desktop app.')}</li>
        <li>{t("Enter the server address and the code above. That's it.")}</li>
        <li>{t('The app finds your saves, keeps syncing in the background and lives in the tray.')}</li>
      </ol>
    {:else if tab === 'deck'}
      <ol class="steps">
        <li>{@html t('Install <strong>Decky Loader</strong>, then the <strong>SaveSync</strong> plugin.')}</li>
        <li>{@html t('Open the plugin from the Quick Access menu <span class="kbd">···</span> and enter the address and code.')}</li>
        <li>{t('Saves sync when a game starts and when it closes, plus every few minutes.')}</li>
      </ol>
    {:else}
      <p class="muted small">{t('For servers, NAS boxes or scripted setups:')}</p>
      <div class="cmd row">
        <Terminal size={15} />
        <code class="grow">savesync pair {serverUrl} {code?.code ?? '······'}</code>
        <Button size="sm" variant="ghost" iconOnly icon={Copy} title={t('Copy')} onclick={() => copy(`savesync pair ${serverUrl} ${code?.code ?? ''}`)} />
      </div>
      <p class="faint small">{@html t('Then <code>savesync install-service</code> keeps it running in the background.')}</p>
    {/if}
  </div>
  {#snippet footer()}
    <Button variant="primary" onclick={closeAdd}>{t('Done')}</Button>
  {/snippet}
</Modal>

<style>
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(300px, 1fr));
    gap: 16px;
  }
  .device {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .dev-icon {
    width: 42px;
    height: 42px;
    border-radius: 12px;
    display: grid;
    place-items: center;
    background: var(--accent-soft);
    color: var(--accent);
    flex: none;
  }
  .foot {
    gap: 2px;
  }
  /* In place of the name and the line under it, so the card does not move. */
  .name-input {
    display: block;
    font-weight: 600;
  }
  .edit-tools {
    gap: 6px;
  }
  .pair {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  .code-box {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    padding: 20px;
    border-radius: var(--radius-lg);
    background: var(--surface-2);
    border: 1px solid var(--border);
  }
  .code {
    font-family: var(--mono);
    font-size: 40px;
    font-weight: 700;
    letter-spacing: 0.16em;
    background: var(--accent-gradient);
    -webkit-background-clip: text;
    background-clip: text;
    color: transparent;
  }
  .code span {
    opacity: 0.4;
    margin: 0 2px;
  }
  .code-row {
    gap: 8px;
  }
  .server {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .server code {
    padding: 8px 10px;
    border-radius: 8px;
    background: var(--surface-2);
    border: 1px solid var(--border);
  }
  .steps {
    margin: 0;
    padding-left: 20px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    color: var(--text-2);
  }
  .cmd {
    padding: 8px 8px 8px 12px;
    border-radius: 10px;
    background: var(--surface-2);
    border: 1px solid var(--border);
  }
</style>
