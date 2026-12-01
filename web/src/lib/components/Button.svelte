<script lang="ts">
  import type { Component, Snippet } from 'svelte';
  import { LoaderCircle } from '@lucide/svelte';

  interface Props {
    variant?: 'primary' | 'secondary' | 'ghost' | 'danger';
    size?: 'sm' | 'md' | 'lg';
    icon?: Component<{ size?: number; class?: string }>;
    iconOnly?: boolean;
    loading?: boolean;
    disabled?: boolean;
    href?: string;
    type?: 'button' | 'submit';
    title?: string;
    full?: boolean;
    onclick?: (e: MouseEvent) => void;
    children?: Snippet;
  }

  let {
    variant = 'secondary',
    size = 'md',
    icon: Icon,
    iconOnly = false,
    loading = false,
    disabled = false,
    href,
    type = 'button',
    title,
    full = false,
    onclick,
    children,
  }: Props = $props();

  const iconSize = $derived(size === 'sm' ? 14 : size === 'lg' ? 18 : 16);
</script>

{#snippet content()}
  {#if loading}
    <LoaderCircle size={iconSize} class="spin" />
  {:else if Icon}
    <Icon size={iconSize} />
  {/if}
  {#if children && !iconOnly}<span>{@render children()}</span>{/if}
{/snippet}

{#if href}
  <a class="btn {variant} {size}" class:icon-only={iconOnly} class:full {href} {title} aria-label={iconOnly ? title : undefined}>
    {@render content()}
  </a>
{:else}
  <button
    class="btn {variant} {size}"
    class:icon-only={iconOnly}
    class:full
    {type}
    {title}
    aria-label={iconOnly ? title : undefined}
    disabled={disabled || loading}
    {onclick}
  >
    {@render content()}
  </button>
{/if}

<style>
  .btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    height: 36px;
    padding: 0 14px;
    border-radius: var(--radius-sm);
    border: 1px solid transparent;
    font: inherit;
    font-weight: 560;
    font-size: 13.5px;
    cursor: pointer;
    white-space: nowrap;
    text-decoration: none;
    color: var(--text);
    transition:
      background 0.15s,
      border-color 0.15s,
      transform 0.08s,
      box-shadow 0.15s,
      opacity 0.15s;
    user-select: none;
  }
  .btn:active:not(:disabled) {
    transform: translateY(1px);
  }
  .btn:disabled {
    opacity: 0.55;
    cursor: default;
  }
  .btn:hover {
    text-decoration: none;
  }
  .sm {
    height: 30px;
    padding: 0 10px;
    font-size: 12.5px;
    gap: 6px;
  }
  .lg {
    height: 44px;
    padding: 0 20px;
    font-size: 15px;
    border-radius: var(--radius);
  }
  .full {
    width: 100%;
  }
  .icon-only {
    padding: 0;
    width: 36px;
  }
  .icon-only.sm {
    width: 30px;
  }
  .icon-only.lg {
    width: 44px;
  }

  .primary {
    background: var(--accent);
    color: var(--on-accent);
    box-shadow:
      0 1px 0 rgba(255, 255, 255, 0.18) inset,
      0 8px 20px -10px var(--accent);
  }
  .primary:hover:not(:disabled) {
    background: var(--accent-hover);
  }
  .secondary {
    background: var(--surface-2);
    border-color: var(--border-strong);
  }
  .secondary:hover:not(:disabled) {
    background: var(--surface-3);
  }
  .ghost {
    background: transparent;
    color: var(--text-2);
  }
  .ghost:hover:not(:disabled) {
    background: var(--hover);
    color: var(--text);
  }
  .danger {
    background: var(--danger-soft);
    color: var(--danger);
    border-color: color-mix(in srgb, var(--danger) 30%, transparent);
  }
  .danger:hover:not(:disabled) {
    background: color-mix(in srgb, var(--danger) 22%, transparent);
  }
</style>
