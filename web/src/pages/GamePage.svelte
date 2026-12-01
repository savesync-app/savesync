<script lang="ts">
  import {
    ArrowLeft,
    ChevronDown,
    Download,
    FileText,
    GitMerge,
    ImageUp,
    Laptop,
    Gamepad2,
    Monitor,
    Pencil,
    Pin,
    PinOff,
    RefreshCw,
    RotateCcw,
    ShieldCheck,
    Trash2,
  } from '@lucide/svelte';
  import { api } from '../lib/api';
  import Badge from '../lib/components/Badge.svelte';
  import Button from '../lib/components/Button.svelte';
  import Cover from '../lib/components/Cover.svelte';
  import Modal from '../lib/components/Modal.svelte';
  import Segmented from '../lib/components/Segmented.svelte';
  import { bytes, dateTime, errorMessage, kindLabel, modeLabel, platformLabel, system, timeAgo } from '../lib/format';
  import { msg, t, tn } from '../lib/i18n.svelte';
  import { app, router } from '../lib/state.svelte';
  import type { Game, Retention, Snapshot, SnapshotDetail, SourceInfo } from '../lib/types';

  let { id }: { id: string } = $props();

  let game = $state<Game | null>(null);
  let snaps = $state<Snapshot[]>([]);
  let settings = $state<Retention | null>(null);
  let notFound = $state(false);
  let expanded = $state<string | null>(null);
  let details = $state<Record<string, SnapshotDetail>>({});
  let busy = $state<string | null>(null);

  async function load() {
    try {
      const [g, s] = await Promise.all([api.game(id), api.snapshots(id)]);
      game = g;
      snaps = s;
      app.upsertGame(g);
      notFound = false;
    } catch {
      notFound = true;
    }
  }

  $effect(() => {
    void id;
    game = null;
    expanded = null;
    void load();
    api.settings().then((s) => (settings = s.retention)).catch(() => {});
  });

  const sys = $derived(game ? system(game.system) : null);
  const coverUrl = $derived(game ? api.coverUrl(game) : null);
  const retention = $derived(game?.retention ?? settings);
  const byDevice = $derived.by(() => {
    const m = new Map<string, SourceInfo[]>();
    for (const s of game?.sources ?? []) m.set(s.device_id, [...(m.get(s.device_id) ?? []), s]);
    return [...m.values()];
  });

  async function toggle(s: Snapshot) {
    expanded = expanded === s.id ? null : s.id;
    if (expanded && !details[s.id]) {
      const d = await app.run(() => api.snapshot(id, s.id));
      if (d) details[s.id] = d;
    }
  }

  async function restore(s: Snapshot) {
    const ok = await app.confirm({
      title: t('Restore this checkpoint?'),
      message: t("The save from {when} becomes the current one and your devices download it on their next sync. Nothing is lost: today's save stays in the history.", { when: dateTime(s.created_at) }),
      confirm: t('Restore'),
    });
    if (!ok) return;
    busy = s.id;
    const r = await app.run(() => api.restore(id, s.id), t('Checkpoint restored'));
    busy = null;
    if (r) await load();
  }

  async function pin(s: Snapshot) {
    const r = await app.run(() => api.updateSnapshot(id, s.id, { pinned: !s.pinned }));
    if (r) snaps = snaps.map((x) => (x.id === s.id ? r : x));
  }

  async function remove(s: Snapshot) {
    const ok = await app.confirm({
      title: t('Delete checkpoint?'),
      message: t('The checkpoint from {when} is deleted for good.', { when: dateTime(s.created_at) }),
      confirm: t('Delete'),
      danger: true,
    });
    if (!ok) return;
    if (await app.run(() => api.deleteSnapshot(id, s.id).then(() => true), t('Checkpoint deleted'))) void load();
  }

  function download(s: Snapshot) {
    api.download(id, s.id);
  }

  async function saveLabel(s: Snapshot, label: string) {
    const r = await app.run(() => api.updateSnapshot(id, s.id, { label: label.trim() || null }));
    if (r) snaps = snaps.map((x) => (x.id === s.id ? r : x));
  }

  // ---- edit / merge / retention ----
  let editOpen = $state(false);
  let editTitle = $state('');
  let editCover = $state('');
  let saving = $state(false);
  let fileInput = $state<HTMLInputElement>();

  function openEdit() {
    if (!game) return;
    editTitle = game.title;
    editCover = '';
    editOpen = true;
  }
  async function saveEdit() {
    saving = true;
    const g = await app.run(() => api.updateGame(id, { title: editTitle, cover_url: editCover || undefined }), t('Saved'));
    saving = false;
    if (g) {
      game = g;
      app.upsertGame(g);
      editOpen = false;
    }
  }
  async function uploadCover(e: Event) {
    const file = (e.currentTarget as HTMLInputElement).files?.[0];
    if (!file) return;
    const g = await app.run(() => api.uploadCover(id, file), t('Cover updated'));
    if (g) {
      game = g;
      app.upsertGame(g);
    }
  }
  async function refreshCover() {
    const g = await app.run(() => api.refreshCover(id));
    if (g) {
      game = g;
      app.upsertGame(g);
      app.toast(g.cover ? t('Cover updated') : t('No cover found online, upload one instead'), g.cover ? 'ok' : 'warn');
    }
  }

  let mergeOpen = $state(false);
  let mergeQuery = $state('');
  const mergeCandidates = $derived(
    app.games
      .filter((g) => g.id !== id && g.title.toLowerCase().includes(mergeQuery.trim().toLowerCase()))
      .sort((a, b) => (a.system === game?.system ? -1 : 0) - (b.system === game?.system ? -1 : 0)),
  );
  async function merge(other: Game) {
    const ok = await app.confirm({
      title: t('Merge “{game}” into this game?', { game: other.title }),
      message: t(
        'Both become one game: their save locations sync together and the checkpoints of both are kept. Use this when an emulator, a recomp or another launcher shows the same game twice.',
      ),
      confirm: t('Merge'),
    });
    if (!ok) return;
    const g = await app.run(() => api.mergeGame(id, other.id), t('Games merged'));
    if (g) {
      mergeOpen = false;
      app.games = app.games.filter((x) => x.id !== other.id);
      await load();
    }
  }

  let retentionOpen = $state(false);
  let rCustom = $state(false);
  let rValues = $state<Retention>({ keep_last: 3, keep_daily: 7, keep_weekly: 4 });
  function openRetention() {
    rCustom = !!game?.retention;
    rValues = { ...(game?.retention ?? settings ?? rValues) };
    retentionOpen = true;
  }
  async function saveRetention() {
    const g = await app.run(() => api.updateGame(id, { retention: rCustom ? rValues : null }), t('Saved'));
    if (g) {
      game = g;
      retentionOpen = false;
    }
  }

  async function deleteGame() {
    if (!game) return;
    const ok = await app.confirm({
      title: t('Delete {game}?', { game: game.title }),
      message: t('All checkpoints of this game are deleted from the server. Saves on your devices are not touched; if a device still has the game, it is uploaded again on its next sync.'),
      confirm: t('Delete game'),
      danger: true,
    });
    if (!ok) return;
    if (await app.run(() => api.deleteGame(id).then(() => true), t('Game deleted'))) {
      app.games = app.games.filter((g) => g.id !== id);
      router.go('/');
    }
  }

  function platformIcon(p: string) {
    return p === 'steamdeck' ? Gamepad2 : p === 'macos' ? Laptop : Monitor;
  }
</script>

{#if notFound}
  <div class="page">
    <a class="back" href="#/"><ArrowLeft size={16} /> {t('Library')}</a>
    <p class="muted">{t('This game does not exist (anymore).')}</p>
  </div>
{:else if game && sys}
  <section class="hero">
    {#if coverUrl}<div class="bg" style="background-image:url('{coverUrl}')"></div>{/if}
    <div class="bg-fade"></div>
    <div class="hero-inner">
      <div class="cover-col"><Cover {game} rounded="var(--radius-lg)" /></div>
      <div class="hero-text">
        <a class="back" href="#/"><ArrowLeft size={16} /> {t('Library')}</a>
        <div class="row wrap">
          <Badge dot={sys.color}>{sys.label}</Badge>
          {#if game.steam_appid}<Badge>Steam {game.steam_appid}</Badge>{/if}
        </div>
        <h1>{game.title}</h1>
        <div class="stats">
          <div><span>{t('Current save')}</span><strong>{bytes(game.head_size)}</strong><em>{tn(game.head_files, '{n} file', '{n} files')}</em></div>
          <div><span>{t('Checkpoints')}</span><strong>{game.snapshot_count}</strong><em>{t('kept on the server')}</em></div>
          <div>
            <span>{t('Last change')}</span><strong>{timeAgo(game.updated_at)}</strong><em>{game.last_device ?? '–'}</em>
          </div>
          <div><span>{t('Devices')}</span><strong>{byDevice.length}</strong><em>{tn(game.sources.length, '{n} location', '{n} locations')}</em></div>
        </div>
        <div class="row wrap actions">
          {#if game.head}
            <Button variant="primary" icon={Download} onclick={() => game?.head && download(snaps.find((s) => s.is_head)!)}
              >{t('Download save')}</Button
            >
          {/if}
          <Button icon={Pencil} onclick={openEdit}>{t('Edit')}</Button>
          <Button icon={GitMerge} onclick={() => ((mergeQuery = ''), (mergeOpen = true))}>{t('Merge')}</Button>
          {#if app.isAdmin}
            <Button variant="ghost" icon={Trash2} iconOnly title={t('Delete game')} onclick={deleteGame} />
          {/if}
        </div>
      </div>
    </div>
  </section>

  <div class="page body">
    <div class="columns">
      <section class="card">
        <div class="section-title card-pad head">
          <h2>{t('Checkpoints')}</h2>
          {#if retention}
            <button class="link" onclick={openRetention}>
              <ShieldCheck size={15} />
              {retention.keep_daily || retention.keep_weekly
                ? t('Keeps last {last}, {daily} daily, {weekly} weekly', { last: retention.keep_last, daily: retention.keep_daily, weekly: retention.keep_weekly })
                : t('Keeps last {last}', { last: retention.keep_last })}
            </button>
          {/if}
        </div>
        {#if snaps.length === 0}
          <p class="muted card-pad">{t('No checkpoints yet.')}</p>
        {/if}
        <ol class="timeline">
          {#each snaps as s (s.id)}
            <li class:head={s.is_head} class:open={expanded === s.id}>
              <span class="dot"></span>
              <div class="entry">
                <button class="main" onclick={() => toggle(s)} aria-expanded={expanded === s.id}>
                  <div class="row wrap line1">
                    <strong>{timeAgo(s.created_at)}</strong>
                    <span class="faint small">{dateTime(s.created_at)}</span>
                    {#if s.is_head}<Badge tone="accent">{t('Current')}</Badge>{/if}
                    {#if s.pinned}<Badge tone="info">{t('Pinned')}</Badge>{/if}
                    {#if s.kind !== 'auto'}<Badge tone={s.kind === 'conflict' ? 'warn' : 'neutral'}>{kindLabel(s.kind)}</Badge>{/if}
                  </div>
                  <div class="muted small line2">
                    {s.device_name ?? t('Unknown device')}{#if s.source_label}&nbsp;· {s.source_label}{/if} · {bytes(s.total_size)} ·
                    {tn(s.file_count, '{n} file', '{n} files')}
                  </div>
                  {#if s.label}<div class="label small">{msg(s.label)}</div>{/if}
                </button>
                <div class="tools">
                  <Button variant="ghost" size="sm" iconOnly icon={s.pinned ? PinOff : Pin} title={s.pinned ? t('Unpin') : t('Pin (keep forever)')} onclick={() => pin(s)} />
                  <Button variant="ghost" size="sm" iconOnly icon={Download} title={t('Download as ZIP')} loading={busy === s.id} onclick={() => download(s)} />
                  {#if !s.is_head}
                    <Button variant="ghost" size="sm" iconOnly icon={RotateCcw} title={t('Restore')} onclick={() => restore(s)} />
                    <Button variant="ghost" size="sm" iconOnly icon={Trash2} title={t('Delete')} onclick={() => remove(s)} />
                  {/if}
                  <span class="chev" class:rot={expanded === s.id}><ChevronDown size={16} /></span>
                </div>
              </div>
              {#if expanded === s.id}
                <div class="detail fade-up">
                  <label class="field">
                    {t('Note')}
                    <input
                      class="input"
                      placeholder={t('e.g. before the final boss')}
                      value={s.label ?? ''}
                      onchange={(e) => saveLabel(s, e.currentTarget.value)}
                    />
                  </label>
                  {#if details[s.id]}
                    <ul class="files">
                      {#each details[s.id].files as f (f.path)}
                        <li>
                          <FileText size={14} />
                          <code class="grow ellipsis" title={f.path}>{f.path}</code>
                          <span class="faint small">{bytes(f.size)}</span>
                        </li>
                      {/each}
                    </ul>
                  {:else}
                    <p class="faint small">{t('Loading files…')}</p>
                  {/if}
                </div>
              {/if}
            </li>
          {/each}
        </ol>
      </section>

      <aside class="side">
        <section class="card card-pad">
          <div class="section-title"><h2>{t("Where it's saved")}</h2></div>
          {#if byDevice.length === 0}
            <p class="muted small">{t('No device has reported this game yet.')}</p>
          {/if}
          <div class="devices">
            {#each byDevice as sources (sources[0].device_id)}
              {@const Icon = platformIcon(sources[0].platform)}
              <div class="device">
                <div class="row">
                  <div class="dev-icon"><Icon size={16} /></div>
                  <div class="grow">
                    <strong>{sources[0].device_name}</strong>
                    <div class="faint small">{platformLabel(sources[0].platform)} · {t('seen {when}', { when: timeAgo(sources[0].last_seen) })}</div>
                  </div>
                </div>
                {#each sources as src (src.local_id)}
                  <div class="src">
                    <div class="row">
                      <span class="src-label">{src.label}</span>
                      <span class="grow"></span>
                      <Badge tone={src.mode === 'sync' ? 'ok' : src.mode === 'backup' ? 'info' : 'neutral'}>{modeLabel(src.mode)}</Badge>
                    </div>
                    <code class="path" title={src.root}>{src.root}</code>
                  </div>
                {/each}
              </div>
            {/each}
          </div>
        </section>
        <section class="card card-pad hint">
          <h3>{t('One game, one save')}</h3>
          <p class="muted small">
            {@html t('All places that hold this game (emulators, recomps, Steam, Hydra, other devices) share one save and one history. If the same game shows up twice in your library, use <strong>Merge</strong>.')}
          </p>
        </section>
      </aside>
    </div>
  </div>

  <Modal open={editOpen} title={t('Edit game')} onclose={() => (editOpen = false)}>
    <div class="form">
      <label class="field">{t('Title')} <input class="input" bind:value={editTitle} /></label>
      <label class="field">
        {t('Cover image URL')}
        <input class="input" placeholder="https://…" bind:value={editCover} />
        <span class="hint">{t('A 600×900 grid image works best, e.g. from SteamGridDB.')}</span>
      </label>
      <div class="row wrap">
        <input bind:this={fileInput} type="file" accept="image/*" hidden onchange={uploadCover} />
        <Button size="sm" icon={ImageUp} onclick={() => fileInput?.click()}>{t('Upload image')}</Button>
        <Button size="sm" variant="ghost" icon={RefreshCw} onclick={refreshCover}>{t('Find cover online')}</Button>
      </div>
      <div>
        <div class="faint small">{t('Matching keys')}</div>
        <div class="row wrap keys">{#each game.keys as k (k)}<code>{k}</code>{/each}</div>
      </div>
    </div>
    {#snippet footer()}
      <Button variant="ghost" onclick={() => (editOpen = false)}>{t('Cancel')}</Button>
      <Button variant="primary" loading={saving} onclick={saveEdit}>{t('Save')}</Button>
    {/snippet}
  </Modal>

  <Modal
    open={mergeOpen}
    title={t('Merge with another game')}
    subtitle={t('Pick the duplicate. It is merged into “{game}”.', { game: game.title })}
    width={560}
    onclose={() => (mergeOpen = false)}
  >
    <input class="input" placeholder={t('Search')} bind:value={mergeQuery} />
    <div class="merge-list">
      {#each mergeCandidates as g (g.id)}
        <button class="merge-item" onclick={() => merge(g)}>
          <div class="mini"><Cover game={g} rounded="7px" /></div>
          <div class="grow">
            <strong>{g.title}</strong>
            <div class="faint small">
              {system(g.system).label} · {g.sources.map((s) => s.label).filter((v, i, a) => a.indexOf(v) === i).join(', ') || t('no sources')}
            </div>
          </div>
          <GitMerge size={16} />
        </button>
      {:else}
        <p class="muted small">{t('No other games.')}</p>
      {/each}
    </div>
  </Modal>

  <Modal open={retentionOpen} title={t('Checkpoints to keep')} onclose={() => (retentionOpen = false)}>
    <div class="form">
      <Segmented
        value={rCustom ? 'custom' : 'default'}
        onchange={(v) => (rCustom = v === 'custom')}
        options={[
          { value: 'default', label: t('Server default') },
          { value: 'custom', label: t('Custom for this game') },
        ]}
      />
      <div class="nums" class:disabled={!rCustom}>
        <label class="field">{t('Last saves')} <input class="input" type="number" min="1" bind:value={rValues.keep_last} disabled={!rCustom} /></label>
        <label class="field">{t('Daily')} <input class="input" type="number" min="0" bind:value={rValues.keep_daily} disabled={!rCustom} /></label>
        <label class="field">{t('Weekly')} <input class="input" type="number" min="0" bind:value={rValues.keep_weekly} disabled={!rCustom} /></label>
      </div>
      <p class="faint small">
        {t('The current checkpoint, pinned ones and recent conflict copies are always kept. “Daily” keeps the newest checkpoint of each of the last N days, “Weekly” of each of the last N weeks.')}
      </p>
    </div>
    {#snippet footer()}
      <Button variant="ghost" onclick={() => (retentionOpen = false)}>{t('Cancel')}</Button>
      <Button variant="primary" onclick={saveRetention}>{t('Save')}</Button>
    {/snippet}
  </Modal>
{:else}
  <div class="page"><p class="faint">{t('Loading…')}</p></div>
{/if}

<style>
  .hero {
    position: relative;
    overflow: hidden;
    border-bottom: 1px solid var(--border);
  }
  .bg {
    position: absolute;
    inset: -60px;
    background-size: cover;
    background-position: center 30%;
    filter: blur(48px) saturate(1.4);
    opacity: 0.55;
  }
  .bg-fade {
    position: absolute;
    inset: 0;
    background: linear-gradient(180deg, color-mix(in srgb, var(--bg) 30%, transparent) 0%, var(--bg) 100%);
  }
  .hero-inner {
    position: relative;
    max-width: 1400px;
    margin: 0 auto;
    padding: 28px 40px 32px;
    display: flex;
    gap: 32px;
    align-items: flex-end;
  }
  .cover-col {
    width: 190px;
    flex: none;
    box-shadow: var(--shadow-lg);
    border-radius: var(--radius-lg);
  }
  .hero-text {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
    flex: 1;
  }
  .hero-text h1 {
    font-size: clamp(26px, 3.4vw, 40px);
    line-height: 1.1;
  }
  .back {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--text-2);
    font-weight: 550;
    margin-bottom: 4px;
    width: fit-content;
  }
  .back:hover {
    color: var(--text);
    text-decoration: none;
  }
  .stats {
    display: flex;
    gap: 28px;
    flex-wrap: wrap;
    margin: 4px 0 6px;
  }
  .stats div {
    display: flex;
    flex-direction: column;
  }
  .stats span {
    font-size: 11.5px;
    text-transform: uppercase;
    letter-spacing: 0.08em;
    color: var(--text-3);
    font-weight: 650;
  }
  .stats strong {
    font-size: 20px;
    letter-spacing: -0.02em;
  }
  .stats em {
    font-style: normal;
    color: var(--text-2);
    font-size: 12.5px;
  }
  .actions {
    gap: 8px;
  }
  @media (max-width: 720px) {
    .hero-inner {
      flex-direction: column;
      align-items: flex-start;
      padding: 20px 16px 24px;
      gap: 18px;
    }
    .cover-col {
      width: 128px;
    }
  }

  .body {
    padding-top: 28px;
  }
  .columns {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 360px;
    gap: 24px;
    align-items: start;
  }
  @media (max-width: 1100px) {
    .columns {
      grid-template-columns: 1fr;
    }
  }
  .head {
    margin: 0;
    border-bottom: 1px solid var(--border);
  }
  .link {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    border: 0;
    background: transparent;
    color: var(--text-2);
    font: inherit;
    font-size: 12.5px;
    cursor: pointer;
    padding: 4px 8px;
    border-radius: 7px;
  }
  .link:hover {
    background: var(--hover);
    color: var(--text);
  }

  .timeline {
    list-style: none;
    margin: 0;
    padding: 8px 0;
  }
  .timeline li {
    position: relative;
    padding: 0 16px 0 44px;
  }
  .timeline li::before {
    content: '';
    position: absolute;
    left: 25px;
    top: 0;
    bottom: 0;
    width: 2px;
    background: var(--border);
  }
  .timeline li:first-child::before {
    top: 22px;
  }
  .timeline li:last-child::before {
    bottom: calc(100% - 22px);
  }
  .dot {
    position: absolute;
    left: 20px;
    top: 17px;
    width: 12px;
    height: 12px;
    border-radius: 50%;
    background: var(--surface-3);
    border: 2px solid var(--surface);
    box-shadow: 0 0 0 1px var(--border-strong);
  }
  li.head .dot {
    background: var(--accent);
    box-shadow:
      0 0 0 1px var(--accent),
      0 0 0 5px var(--accent-soft);
  }
  .entry {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    border-radius: var(--radius);
    padding: 2px 0;
  }
  .main {
    flex: 1;
    min-width: 0;
    text-align: left;
    border: 0;
    background: transparent;
    color: inherit;
    font: inherit;
    padding: 9px 10px;
    border-radius: 10px;
    cursor: pointer;
  }
  .entry:hover .main,
  li.open .main {
    background: var(--hover);
  }
  .line1 {
    gap: 8px;
  }
  .line2 {
    margin-top: 2px;
  }
  .label {
    margin-top: 4px;
    color: var(--text);
    font-style: italic;
  }
  .tools {
    display: flex;
    align-items: center;
    gap: 2px;
    padding-top: 8px;
    opacity: 0.55;
    transition: opacity 0.15s;
  }
  .entry:hover .tools,
  li.open .tools {
    opacity: 1;
  }
  .chev {
    display: grid;
    place-items: center;
    width: 24px;
    color: var(--text-3);
    transition: transform 0.15s;
  }
  .chev.rot {
    transform: rotate(180deg);
  }
  .detail {
    margin: 4px 0 14px 10px;
    padding: 14px;
    border-radius: var(--radius);
    background: var(--surface-2);
    border: 1px solid var(--border);
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .files {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-height: 280px;
    overflow: auto;
  }
  .files li {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--text-2);
    min-width: 0;
  }
  @media (max-width: 720px) {
    .entry {
      flex-direction: column;
    }
    .tools {
      opacity: 1;
      padding: 0 0 8px 6px;
    }
  }

  .side {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  .devices {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  .device {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .dev-icon {
    width: 32px;
    height: 32px;
    border-radius: 9px;
    display: grid;
    place-items: center;
    background: var(--surface-3);
    color: var(--text-2);
    flex: none;
  }
  .src {
    margin-left: 42px;
    padding: 10px 12px;
    border-radius: 10px;
    background: var(--surface-2);
    border: 1px solid var(--border);
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }
  .src-label {
    font-weight: 600;
    font-size: 13px;
  }
  .path {
    color: var(--text-3);
    font-size: 11.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    direction: rtl;
    text-align: left;
  }
  .hint h3 {
    margin-bottom: 6px;
  }
  .form {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  .keys {
    gap: 6px;
    margin-top: 6px;
  }
  .keys code {
    padding: 2px 8px;
    border-radius: 6px;
    background: var(--surface-2);
    border: 1px solid var(--border);
    color: var(--text-2);
  }
  .nums {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 12px;
  }
  .nums.disabled {
    opacity: 0.55;
  }
  .merge-list {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin-top: 12px;
    max-height: 420px;
    overflow: auto;
  }
  .merge-item {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 8px 10px;
    border-radius: 10px;
    border: 0;
    background: transparent;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  .merge-item:hover {
    background: var(--hover);
  }
  .mini {
    width: 36px;
    flex: none;
  }
</style>
