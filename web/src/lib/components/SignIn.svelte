<script lang="ts">
  // Settings → Sign-in: sign in to the console with Pocket ID (or any OpenID Connect provider).
  import { Copy, KeyRound, LogIn, Trash2 } from '@lucide/svelte';
  import { api } from '../api';
  import { t } from '../i18n.svelte';
  import { app } from '../state.svelte';
  import type { OidcView } from '../types';
  import Badge from './Badge.svelte';
  import Button from './Button.svelte';
  import Toggle from './Toggle.svelte';

  let view = $state<OidcView | null>(null);
  let name = $state('');
  let issuer = $state('');
  let clientId = $state('');
  let secret = $state('');
  let allowed = $state('');
  let passwordLogin = $state(true);
  let saving = $state(false);

  function show(v: OidcView) {
    view = v;
    name = v.name;
    issuer = v.issuer;
    clientId = v.client_id;
    secret = '';
    allowed = v.allowed.join(', ');
    passwordLogin = v.password_login;
  }

  $effect(() => {
    api.oidc().then(show).catch(() => {});
  });

  const configured = $derived(!!view?.issuer && !!view?.client_id);
  const label = $derived(name.trim() || 'Pocket ID');

  async function save() {
    saving = true;
    const v = await app.run(
      () =>
        api.saveOidc({
          name,
          issuer,
          client_id: clientId,
          client_secret: secret,
          allowed: allowed.split(',').map((a) => a.trim()).filter(Boolean),
          password_login: passwordLogin,
        }),
      t('Sign-in saved'),
    );
    saving = false;
    if (v) show(v);
  }

  async function remove() {
    const v = await app.run(() => api.removeOidc(), t('Sign-in removed'));
    if (v) show(v);
  }

  const escape = (s: string) => s.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

  function copy(text: string) {
    navigator.clipboard?.writeText(text).then(() => app.toast(t('Copied'), 'ok'));
  }
</script>

{#if view}
  <section class="card card-pad stack">
    <div class="row">
      <h2 class="grow">{t('Sign-in')}</h2>
      {#if configured}<Badge tone="ok">{view.name}</Badge>{/if}
    </div>
    <p class="muted small">
      {t('Sign in to this console with Pocket ID or another OpenID Connect provider. Devices still pair with a code.')}
    </p>

    {#if view.from_env}
      <p class="faint small">
        {@html t('Set in <code>docker-compose.yml</code> (<code>SAVESYNC_OIDC_*</code>): {name} at <code>{issuer}</code>.', { name: escape(view.name), issuer: escape(view.issuer) })}
      </p>
    {:else}
      <ol class="steps muted small">
        <li>
          {@html t('In Pocket ID, open <b>OIDC Clients</b> and add one named SaveSync, with this callback URL:')}
          <span class="url">
            <code class="grow ellipsis">{view.callback_url}</code>
            <Button size="sm" variant="ghost" iconOnly icon={Copy} title={t('Copy')} onclick={() => copy(view!.callback_url)} />
          </span>
        </li>
        <li>{t('Enter the address of your Pocket ID and the client ID and secret it shows.')}</li>
      </ol>

      <div class="grid">
        <label class="field">
          {t('Button name')}
          <input class="input" placeholder="Pocket ID" bind:value={name} />
          <span class="hint">{t('The button says “Sign in with {provider}”.', { provider: label })}</span>
        </label>
        <label class="field">
          {t('Address')}
          <input class="input" placeholder="https://id.example.com" bind:value={issuer} />
        </label>
        <label class="field">
          {t('Client ID')}
          <input class="input" bind:value={clientId} autocomplete="off" />
        </label>
        <label class="field">
          {t('Client secret')}
          <input
            class="input"
            type="password"
            autocomplete="new-password"
            placeholder={view.secret_set ? t('Saved. Type to replace it.') : t('Empty for a public client')}
            bind:value={secret}
          />
        </label>
      </div>
      <label class="field">
        {t('Who may sign in')}
        <input class="input" placeholder={t('Everyone your provider lets in')} bind:value={allowed} />
        <span class="hint">{t('Emails, user names or groups, separated by commas. Or set allowed groups in Pocket ID.')}</span>
      </label>
      {#if configured}
        <Toggle
          label={t('Password sign-in')}
          description={view.worked || !passwordLogin
            ? t('Turn it off to sign in only with {provider}. SAVESYNC_PASSWORD_LOGIN=true turns it back on.', { provider: view.name })
            : t('Sign in once with {provider} (Try it) before you can turn it off.', { provider: view.name })}
          checked={passwordLogin}
          disabled={!view.worked && passwordLogin}
          onchange={(v) => (passwordLogin = v)}
        />
      {/if}
      <div class="row wrap">
        <Button variant="primary" icon={KeyRound} loading={saving} disabled={!issuer.trim() || !clientId.trim()} onclick={save}>{t('Save')}</Button>
        {#if configured}
          <Button icon={LogIn} href={api.oidcStartUrl('/settings')}>{t('Try it')}</Button>
          <span class="grow"></span>
          <Button variant="ghost" icon={Trash2} onclick={remove}>{t('Remove')}</Button>
        {/if}
      </div>
    {/if}
  </section>
{/if}

<style>
  .stack {
    display: flex;
    flex-direction: column;
    gap: 18px;
  }
  .steps {
    margin: 0;
    padding-left: 18px;
    line-height: 1.7;
  }
  .url {
    display: flex;
    align-items: center;
    gap: 6px;
    margin-top: 6px;
    padding: 4px 4px 4px 12px;
    border-radius: var(--radius);
    background: var(--surface-2);
    border: 1px solid var(--border);
    min-width: 0;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(2, 1fr);
    gap: 14px;
  }
  @media (max-width: 560px) {
    .grid {
      grid-template-columns: 1fr;
    }
  }
</style>
