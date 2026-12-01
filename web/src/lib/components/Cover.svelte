<script lang="ts">
  import { api } from '../api';
  import { placeholderGradient, system } from '../format';
  import type { Game } from '../types';

  interface Props {
    game: Pick<Game, 'id' | 'title' | 'system' | 'cover'>;
    rounded?: string;
  }
  let { game, rounded = 'var(--radius)' }: Props = $props();

  // The server keeps every cover in 2:3, so it always fills the card, as in the desktop app.
  let failed = $state(false);
  const url = $derived(failed ? null : api.coverUrl(game));
  const sys = $derived(system(game.system));
</script>

<div class="cover" style="border-radius:{rounded}; background:{placeholderGradient(game.title)}">
  {#if url}
    <img class="art" src={url} alt="" loading="lazy" onerror={() => (failed = true)} />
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
