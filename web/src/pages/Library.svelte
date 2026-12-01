<script lang="ts">
  import { MonitorSmartphone, Search } from '@lucide/svelte';
  import Button from '../lib/components/Button.svelte';
  import Empty from '../lib/components/Empty.svelte';
  import GameCard from '../lib/components/GameCard.svelte';
  import Segmented from '../lib/components/Segmented.svelte';
  import { bytes, system } from '../lib/format';
  import { t, tn } from '../lib/i18n.svelte';
  import { app } from '../lib/state.svelte';

  let query = $state('');
  let sys = $state('all');
  let sort = $state<'recent' | 'name' | 'size'>('recent');

  const systems = $derived([...new Set(app.games.map((g) => g.system))].sort());
  const games = $derived.by(() => {
    const q = query.trim().toLowerCase();
    const list = app.games.filter(
      (g) => (sys === 'all' || g.system === sys) && (!q || g.title.toLowerCase().includes(q) || g.keys.some((k) => k.includes(q))),
    );
    if (sort === 'name') return [...list].sort((a, b) => a.title.localeCompare(b.title));
    if (sort === 'size') return [...list].sort((a, b) => b.head_size - a.head_size);
    return [...list].sort((a, b) => b.updated_at - a.updated_at);
  });
  const total = $derived(app.games.reduce((n, g) => n + g.head_size, 0));
  const deviceCount = $derived(new Set(app.games.flatMap((g) => g.sources.map((s) => s.device_id))).size);
</script>

<div class="page">
  <div class="page-head">
    <div>
      <h1>{t('Library')}</h1>
      <p class="sub">
        {tn(app.games.length, '{n} game', '{n} games')} · {t('{size} of saves', { size: bytes(total) })}{#if deviceCount}&nbsp;· {tn(deviceCount, '{n} device', '{n} devices')}{/if}
      </p>
    </div>
    <div class="row wrap tools">
      <label class="search">
        <Search size={16} />
        <input class="input" placeholder={t('Search games')} bind:value={query} />
      </label>
      <Segmented
        value={sort}
        onchange={(v) => (sort = v)}
        options={[
          { value: 'recent', label: t('Recent') },
          { value: 'name', label: t('A–Z') },
          { value: 'size', label: t('Size') },
        ]}
      />
    </div>
  </div>

  {#if systems.length > 1}
    <div class="chips">
      <button class:active={sys === 'all'} onclick={() => (sys = 'all')}>{t('All')} <span>{app.games.length}</span></button>
      {#each systems as s (s)}
        <button class:active={sys === s} onclick={() => (sys = s)}>
          <i style="background:{system(s).color}"></i>{system(s).label}
          <span>{app.games.filter((g) => g.system === s).length}</span>
        </button>
      {/each}
    </div>
  {/if}

  {#if !app.gamesLoaded}
    <div class="grid">
      {#each Array(12) as _, i (i)}<div class="skeleton"></div>{/each}
    </div>
  {:else if app.games.length === 0}
      <Empty
        icon={MonitorSmartphone}
        title={t('Connect your first device')}
        text={t('Install the SaveSync app on your PC or the plugin on your Steam Deck. It finds your saves on its own and they show up here.')}
      >
        <Button variant="primary" href="#/devices?add=1" icon={MonitorSmartphone}>{t('Add a device')}</Button>
      </Empty>
  {:else if games.length === 0}
    <p class="muted">{t('No game matches “{query}”.', { query })}</p>
  {:else}
    <div class="grid">
      {#each games as game (game.id)}
        <GameCard {game} />
      {/each}
    </div>
  {/if}
</div>

<style>
  .tools {
    gap: 10px;
  }
  .search {
    position: relative;
    width: 240px;
  }
  .search :global(svg) {
    position: absolute;
    left: 11px;
    top: 11px;
    color: var(--text-3);
  }
  .search .input {
    padding-left: 34px;
  }
  @media (max-width: 720px) {
    .search {
      width: 100%;
    }
  }
  .chips {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
    margin-top: -8px;
  }
  .chips button {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    height: 32px;
    padding: 0 12px;
    border-radius: 99px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: var(--text-2);
    font: inherit;
    font-weight: 550;
    font-size: 12.5px;
    cursor: pointer;
  }
  .chips button:hover {
    color: var(--text);
    border-color: var(--border-strong);
  }
  .chips button.active {
    background: var(--accent-soft);
    border-color: transparent;
    color: var(--text);
  }
  .chips i {
    width: 8px;
    height: 8px;
    border-radius: 50%;
  }
  .chips span {
    color: var(--text-3);
    font-size: 11.5px;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(164px, 1fr));
    gap: 28px 22px;
  }
  @media (max-width: 720px) {
    .grid {
      grid-template-columns: repeat(auto-fill, minmax(128px, 1fr));
      gap: 20px 14px;
    }
  }
  .skeleton {
    aspect-ratio: 2 / 3;
    border-radius: var(--radius);
    background: linear-gradient(100deg, var(--surface) 30%, var(--surface-2) 50%, var(--surface) 70%);
    background-size: 300% 100%;
    animation: shimmer 1.4s ease infinite;
  }
  @keyframes shimmer {
    from {
      background-position: 100% 0;
    }
    to {
      background-position: 0 0;
    }
  }
</style>
