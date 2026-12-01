<script lang="ts">
  import { MonitorSmartphone } from '@lucide/svelte';
  import { system, timeAgo } from '../format';
  import { tn } from '../i18n.svelte';
  import type { Game } from '../types';
  import Cover from './Cover.svelte';

  let { game }: { game: Game } = $props();

  const devices = $derived(new Set(game.sources.map((s) => s.device_id)).size);
  const sys = $derived(system(game.system));
</script>

<a class="game" href="#/game/{game.id}" title={game.title}>
  <div class="art">
    <Cover {game} />
    <div class="shade"></div>
    {#if devices > 1}
      <span class="devices" title={tn(devices, '{n} device', '{n} devices')}><MonitorSmartphone size={12} />{devices}</span>
    {/if}
  </div>
  <div class="info">
    <div class="title">{game.title}</div>
    <div class="meta">
      <i style="background:{sys.color}"></i>
      <span>{sys.short}</span>
      <span class="sep">·</span>
      <span>{timeAgo(game.updated_at)}</span>
    </div>
  </div>
</a>

<style>
  .game {
    display: flex;
    flex-direction: column;
    gap: 10px;
    color: inherit;
    text-decoration: none;
    min-width: 0;
  }
  .art {
    position: relative;
    border-radius: var(--radius);
    box-shadow: 0 12px 28px -16px rgba(0, 0, 0, 0.8);
    transition:
      transform 0.2s cubic-bezier(0.2, 0.8, 0.2, 1),
      box-shadow 0.2s;
    outline: 1px solid var(--border);
    outline-offset: -1px;
    border-radius: var(--radius);
  }
  .game:hover .art,
  .game:focus-visible .art {
    transform: translateY(-4px) scale(1.015);
    box-shadow:
      0 22px 40px -18px rgba(0, 0, 0, 0.85),
      0 0 0 2px var(--accent);
  }
  .game:focus-visible {
    outline: none;
  }
  .shade {
    position: absolute;
    inset: 0;
    border-radius: var(--radius);
    background: linear-gradient(180deg, rgba(0, 0, 0, 0.25) 0%, transparent 28%);
    pointer-events: none;
  }
  .devices {
    position: absolute;
    top: 7px;
    right: 7px;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 11px;
    font-weight: 650;
    color: #fff;
    padding: 2px 7px;
    border-radius: 99px;
    background: rgba(10, 12, 18, 0.55);
    backdrop-filter: blur(8px);
  }
  .info {
    padding: 0 2px;
    min-width: 0;
  }
  .title {
    font-weight: 600;
    line-height: 1.3;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }
  .meta {
    display: flex;
    align-items: center;
    gap: 6px;
    margin-top: 3px;
    color: var(--text-3);
    font-size: 12px;
  }
  .meta i {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    flex: none;
  }
  .sep {
    opacity: 0.6;
  }
</style>
