<script lang="ts">
  import type { Snippet } from 'svelte';

  interface Props {
    tone?: 'neutral' | 'accent' | 'ok' | 'warn' | 'danger' | 'info';
    dot?: string;
    title?: string;
    children: Snippet;
  }
  let { tone = 'neutral', dot, title, children }: Props = $props();
</script>

<span class="badge {tone}" {title}>
  {#if dot}<i style="background:{dot}"></i>{/if}
  {@render children()}
</span>

<style>
  .badge {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 22px;
    padding: 0 8px;
    border-radius: 999px;
    font-size: 11.5px;
    font-weight: 600;
    letter-spacing: 0.01em;
    white-space: nowrap;
    background: var(--surface-3);
    color: var(--text-2);
    border: 1px solid var(--border);
  }
  i {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    display: inline-block;
  }
  .accent {
    background: var(--accent-soft);
    color: var(--accent);
    border-color: transparent;
  }
  .ok {
    background: var(--ok-soft);
    color: var(--ok);
    border-color: transparent;
  }
  .warn {
    background: var(--warn-soft);
    color: var(--warn);
    border-color: transparent;
  }
  .danger {
    background: var(--danger-soft);
    color: var(--danger);
    border-color: transparent;
  }
  .info {
    background: var(--info-soft);
    color: var(--info);
    border-color: transparent;
  }
</style>
