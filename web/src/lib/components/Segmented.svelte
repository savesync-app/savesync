<script lang="ts" generics="T extends string">
  interface Props {
    value: T;
    options: { value: T; label: string; title?: string }[];
    size?: 'sm' | 'md';
    onchange: (v: T) => void;
  }
  let { value, options, size = 'md', onchange }: Props = $props();
</script>

<div class="seg {size}" role="radiogroup">
  {#each options as o (o.value)}
    <button
      type="button"
      role="radio"
      aria-checked={o.value === value}
      class:active={o.value === value}
      title={o.title}
      onclick={() => o.value !== value && onchange(o.value)}>{o.label}</button
    >
  {/each}
</div>

<style>
  .seg {
    display: inline-flex;
    padding: 3px;
    gap: 2px;
    border-radius: 10px;
    background: var(--surface-2);
    border: 1px solid var(--border);
  }
  button {
    border: 0;
    background: transparent;
    color: var(--text-2);
    font: inherit;
    font-weight: 560;
    font-size: 12.5px;
    height: 28px;
    padding: 0 12px;
    border-radius: 7px;
    cursor: pointer;
    white-space: nowrap;
  }
  .sm button {
    height: 24px;
    padding: 0 9px;
    font-size: 12px;
  }
  button:hover {
    color: var(--text);
  }
  button.active {
    background: var(--surface);
    color: var(--text);
    box-shadow:
      0 1px 2px rgba(0, 0, 0, 0.25),
      0 0 0 1px var(--border-strong);
  }
</style>
