<script lang="ts">
  import { api } from '../api';
  import { placeholderGradient, system } from '../format';
  import type { Game } from '../types';

  interface Props {
    game: Pick<Game, 'id' | 'title' | 'system' | 'cover'>;
    rounded?: string;
  }
  let { game, rounded = 'var(--radius)' }: Props = $props();

  let failed = $state(false);
  /** fill: portrait art; icon: square eShop icons; box: landscape box art (SNES, N64, …). */
  let mode = $state<'fill' | 'icon' | 'box'>('fill');
  const url = $derived(failed ? null : api.coverUrl(game));
  const sys = $derived(system(game.system));

  function onload(e: Event) {
    const img = e.currentTarget as HTMLImageElement;
    const r = img.naturalWidth / Math.max(1, img.naturalHeight);
    mode = r <= 0.8 ? 'fill' : r < 1.15 ? 'icon' : 'box';
  }
</script>

<div class="cover" style="border-radius:{rounded}; background:{placeholderGradient(game.title)}">
  {#if url}
    {#if mode !== 'fill'}
      <img class="backdrop" src={url} alt="" aria-hidden="true" />
    {/if}
    <img class="art {mode}" src={url} alt="" loading="lazy" {onload} onerror={() => (failed = true)} />
  {:else}
    <!-- No art anywhere: a designed poster with the title. -->
    <div class="poster">
      <span class="sys"><i style="background:{sys.color}"></i>{sys.short}</span>
      <span class="title">{game.title}</span>
    </div>
  {/if}
</div>

<style>
  .cover {
    position: relative;
    aspect-ratio: 2 / 3;
    width: 100%;
    overflow: hidden;
    isolation: isolate;
    container-type: inline-size;
  }
  .art {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .art.icon {
    object-fit: contain;
    padding: 14%;
    border-radius: 18%;
    filter: drop-shadow(0 10px 18px rgba(0, 0, 0, 0.45));
  }
  .art.box {
    object-fit: contain;
    padding: 0 7%;
    border-radius: 4px;
    filter: drop-shadow(0 14px 22px rgba(0, 0, 0, 0.55));
  }
  .backdrop {
    position: absolute;
    inset: -20%;
    width: 140%;
    height: 140%;
    object-fit: cover;
    filter: blur(26px) saturate(1.35) brightness(0.62);
  }
  .poster {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    padding: 9cqw 9cqw 10cqw;
    color: #fff;
  }
  /* soft light from the top and a fine diagonal texture */
  .poster::before {
    content: '';
    position: absolute;
    inset: 0;
    z-index: -1;
    background:
      radial-gradient(120% 70% at 20% 0%, rgba(255, 255, 255, 0.18), transparent 60%),
      repeating-linear-gradient(135deg, rgba(255, 255, 255, 0.035) 0 2px, transparent 2px 9px),
      linear-gradient(180deg, transparent 45%, rgba(0, 0, 0, 0.45) 100%);
  }
  .sys {
    align-self: flex-start;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: max(10px, 6.5cqw);
    font-weight: 700;
    letter-spacing: 0.1em;
    text-transform: uppercase;
    padding: 3px 9px;
    border-radius: 99px;
    background: rgba(0, 0, 0, 0.28);
    backdrop-filter: blur(6px);
  }
  .sys i {
    width: 7px;
    height: 7px;
    border-radius: 50%;
  }
  .title {
    font-size: clamp(14px, 13cqw, 34px);
    font-weight: 780;
    line-height: 1.05;
    letter-spacing: -0.025em;
    text-wrap: balance;
    display: -webkit-box;
    -webkit-line-clamp: 5;
    line-clamp: 5;
    -webkit-box-orient: vertical;
    overflow: hidden;
    text-shadow: 0 2px 18px rgba(0, 0, 0, 0.35);
  }
</style>
