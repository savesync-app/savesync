<script lang="ts">
  import { api } from '../api';
  import { initials, placeholderGradient, system } from '../format';
  import type { Game } from '../types';

  interface Props {
    game: Pick<Game, 'id' | 'title' | 'system' | 'cover'>;
    rounded?: string;
  }
  let { game, rounded = 'var(--radius)' }: Props = $props();

  let failed = $state(false);
  let square = $state(false);
  const url = $derived(failed ? null : api.coverUrl(game));

  function onload(e: Event) {
    const img = e.currentTarget as HTMLImageElement;
    // Switch icons are square: show them centered on a blurred backdrop.
    square = img.naturalWidth / Math.max(1, img.naturalHeight) > 0.8;
  }
</script>

<div class="cover" style="border-radius:{rounded}; background:{placeholderGradient(game.title)}">
  {#if url}
    {#if square}
      <img class="backdrop" src={url} alt="" aria-hidden="true" />
    {/if}
    <img class="art" class:contain={square} src={url} alt="" loading="lazy" {onload} onerror={() => (failed = true)} />
  {:else}
    <div class="placeholder">
      <span class="initials">{initials(game.title)}</span>
      <span class="sys">{system(game.system).short}</span>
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
  }
  .art {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .art.contain {
    object-fit: contain;
    padding: 14%;
    filter: drop-shadow(0 10px 18px rgba(0, 0, 0, 0.45));
  }
  .art.contain {
    border-radius: 18%;
  }
  .backdrop {
    position: absolute;
    inset: -20%;
    width: 140%;
    height: 140%;
    object-fit: cover;
    filter: blur(28px) saturate(1.3) brightness(0.7);
  }
  .placeholder {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 10px;
    color: rgba(255, 255, 255, 0.92);
  }
  .placeholder::after {
    content: '';
    position: absolute;
    inset: 0;
    background: radial-gradient(120% 80% at 50% 0%, rgba(255, 255, 255, 0.14), transparent 60%);
  }
  .initials {
    font-size: clamp(24px, 4.5vw, 44px);
    font-weight: 750;
    letter-spacing: -0.03em;
  }
  .sys {
    font-size: 10.5px;
    font-weight: 700;
    letter-spacing: 0.12em;
    text-transform: uppercase;
    padding: 3px 8px;
    border-radius: 99px;
    background: rgba(0, 0, 0, 0.25);
  }
</style>
