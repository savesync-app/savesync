<script lang="ts">
  import type { Component, Snippet } from 'svelte';

  interface Props {
    icon: Component<{ size?: number }>;
    title: string;
    text?: string;
    children?: Snippet;
  }
  let { icon: Icon, title, text, children }: Props = $props();
</script>

<div class="empty fade-up">
  <div class="icon"><Icon size={26} /></div>
  <h2>{title}</h2>
  {#if text}<p class="muted">{text}</p>{/if}
  {#if children}<div class="actions">{@render children()}</div>{/if}
</div>

<style>
  .empty {
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    gap: 10px;
    padding: 56px 24px;
    border: 1px dashed var(--border-strong);
    border-radius: var(--radius-lg);
    background: color-mix(in srgb, var(--surface) 60%, transparent);
  }
  .icon {
    width: 56px;
    height: 56px;
    border-radius: 16px;
    display: grid;
    place-items: center;
    color: var(--accent);
    background: var(--accent-soft);
    margin-bottom: 6px;
  }
  p {
    max-width: 460px;
  }
  .actions {
    display: flex;
    gap: 10px;
    margin-top: 10px;
    flex-wrap: wrap;
    justify-content: center;
  }
</style>
