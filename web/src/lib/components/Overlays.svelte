<script lang="ts">
  import { CircleCheck, CircleAlert, Info, TriangleAlert, X } from '@lucide/svelte';
  import { t } from '../i18n.svelte';
  import { app } from '../state.svelte';
  import Button from './Button.svelte';
  import Modal from './Modal.svelte';

  const icons = { ok: CircleCheck, error: CircleAlert, warn: TriangleAlert, info: Info };

  function answer(v: boolean) {
    app.confirmState?.resolve(v);
    app.confirmState = null;
  }
</script>

<div class="toasts" aria-live="polite">
  {#each app.toasts as toast (toast.id)}
    {@const Icon = icons[toast.kind]}
    <div class="toast {toast.kind} fade-up">
      <Icon size={18} />
      <span class="grow">{toast.message}</span>
      {#if toast.action}
        <button
          class="action"
          onclick={() => {
            toast.action?.run();
            app.dismiss(toast.id);
          }}>{toast.action.label}</button
        >
      {/if}
      <button class="x" aria-label={t('Dismiss')} onclick={() => app.dismiss(toast.id)}><X size={14} /></button>
    </div>
  {/each}
</div>

<Modal open={!!app.confirmState} title={app.confirmState?.title ?? ''} width={420} onclose={() => answer(false)}>
  <p class="muted">{app.confirmState?.message}</p>
  {#snippet footer()}
    <Button variant="ghost" onclick={() => answer(false)}>{t('Cancel')}</Button>
    <Button variant={app.confirmState?.danger ? 'danger' : 'primary'} onclick={() => answer(true)}
      >{app.confirmState?.confirm ?? t('Confirm')}</Button
    >
  {/snippet}
</Modal>

<style>
  .toasts {
    position: fixed;
    right: 20px;
    bottom: 20px;
    z-index: 60;
    display: flex;
    flex-direction: column;
    gap: 8px;
    width: min(380px, calc(100vw - 32px));
  }
  @media (max-width: 720px) {
    .toasts {
      right: 16px;
      bottom: 84px;
    }
  }
  .toast {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 12px 12px 12px 14px;
    border-radius: var(--radius);
    background: var(--surface-2);
    border: 1px solid var(--border-strong);
    box-shadow: var(--shadow-lg);
    font-weight: 500;
  }
  .ok :global(svg:first-child) {
    color: var(--ok);
  }
  .error :global(svg:first-child) {
    color: var(--danger);
  }
  .warn :global(svg:first-child) {
    color: var(--warn);
  }
  .info :global(svg:first-child) {
    color: var(--info);
  }
  .action {
    border: 0;
    background: var(--accent-soft);
    color: var(--accent);
    font: inherit;
    font-weight: 600;
    font-size: 12.5px;
    padding: 4px 10px;
    border-radius: 7px;
    cursor: pointer;
  }
  .x {
    border: 0;
    background: transparent;
    color: var(--text-3);
    cursor: pointer;
    display: grid;
    place-items: center;
    padding: 4px;
    border-radius: 6px;
  }
  .x:hover {
    color: var(--text);
    background: var(--hover);
  }
</style>
