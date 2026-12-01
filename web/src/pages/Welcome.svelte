<script lang="ts">
  // First run (choose password) and sign in.
  import { ArrowRight, Check } from '@lucide/svelte';
  import { api } from '../lib/api';
  import { msg, t } from '../lib/i18n.svelte';
  import Button from '../lib/components/Button.svelte';
  import Logo from '../lib/components/Logo.svelte';
  import { errorMessage } from '../lib/format';

  let { mode }: { mode: 'setup' | 'login' | 'unreachable' } = $props();

  let password = $state('');
  let password2 = $state('');
  let serverName = $state('');
  let error = $state<string | null>(null);
  let busy = $state(false);

  async function submit(e: SubmitEvent) {
    e.preventDefault();
    error = null;
    busy = true;
    try {
      if (mode === 'setup') {
        if (password.length < 6) throw new Error(t('Use at least 6 characters.'));
        if (password !== password2) throw new Error(t('The passwords do not match.'));
        await api.setup(password, serverName.trim());
        location.reload();
      } else if (mode === 'login') {
        await api.login(password);
        location.reload();
      }
    } catch (err) {
      error = errorMessage(err);
    } finally {
      busy = false;
    }
  }

  const titles = $derived({
    setup: [t('Welcome to SaveSync'), t('Choose a password for the web console. Devices pair with a short code later.')],
    login: [t('Sign in'), t('Sign in to the web console of this SaveSync server.')],
    unreachable: [t('Server not reachable'), t('The SaveSync server did not answer. Is the container running?')],
  });
</script>

<div class="welcome">
  <div class="glow"></div>
  <form class="panel fade-up" onsubmit={submit}>
    <div class="brand"><Logo size={46} /></div>
    <h1>{titles[mode][0]}</h1>
    <p class="muted">{titles[mode][1]}</p>

    {#if mode === 'setup'}
      <label class="field">{t('Server name')} <input class="input" placeholder="SaveSync" bind:value={serverName} /></label>
      <label class="field">{t('Password')} <input class="input" type="password" autocomplete="new-password" bind:value={password} required /></label>
      <label class="field">{t('Repeat password')} <input class="input" type="password" autocomplete="new-password" bind:value={password2} required /></label>
    {:else if mode === 'login'}
      <!-- svelte-ignore a11y_autofocus -->
      <label class="field">Password <input class="input" type="password" autocomplete="current-password" bind:value={password} required autofocus /></label>
    {/if}

    {#if error}<p class="error">{error}</p>{/if}

    {#if mode === 'unreachable'}
      <Button variant="primary" size="lg" full onclick={() => location.reload()}>{t('Try again')}</Button>
    {:else}
      <Button variant="primary" size="lg" type="submit" full loading={busy} icon={mode === 'setup' ? Check : ArrowRight}>
        {mode === 'setup' ? t('Create & continue') : t('Sign in')}
      </Button>
    {/if}

  </form>
</div>

<style>
  .welcome {
    min-height: 100vh;
    display: grid;
    place-items: center;
    padding: 24px 16px;
    position: relative;
    overflow: hidden;
  }
  .glow {
    position: absolute;
    width: 720px;
    height: 720px;
    border-radius: 50%;
    background: var(--accent-gradient);
    filter: blur(140px);
    opacity: 0.18;
    top: -260px;
    left: 50%;
    transform: translateX(-50%);
    pointer-events: none;
  }
  .panel {
    position: relative;
    width: 100%;
    max-width: 420px;
    display: flex;
    flex-direction: column;
    gap: 16px;
    padding: 32px;
    border-radius: 22px;
    background: color-mix(in srgb, var(--surface) 92%, transparent);
    border: 1px solid var(--border-strong);
    box-shadow: var(--shadow-lg);
    backdrop-filter: blur(20px);
  }
  .brand {
    margin-bottom: 4px;
  }
  h1 {
    font-size: 24px;
  }
  .panel > p {
    margin-top: -8px;
  }
  .error {
    color: var(--danger);
    background: var(--danger-soft);
    padding: 10px 12px;
    border-radius: 10px;
    font-weight: 520;
  }
</style>
