<script lang="ts">
  import { Activity, LibraryBig, LogOut, MonitorSmartphone, Settings } from '@lucide/svelte';
  import { api } from '../api';
  import { t } from '../i18n.svelte';
  import { app, router } from '../state.svelte';
  import Logo from './Logo.svelte';

  const nav = $derived([
    { href: '/', label: t('Library'), icon: LibraryBig },
    { href: '/activity', label: t('Activity'), icon: Activity },
    { href: '/devices', label: t('Devices'), icon: MonitorSmartphone },
    { href: '/settings', label: t('Settings'), icon: Settings },
  ]);

  function active(href: string) {
    return href === '/' ? router.path === '/' || router.path.startsWith('/game/') : router.path.startsWith(href);
  }

  async function logout() {
    await api.logout().catch(() => {});
    location.reload();
  }
</script>

<aside>
  <a class="brand" href="#/">
    <Logo size={30} />
    <div class="name">
      <strong>SaveSync</strong>
      {#if app.info && app.info.name !== 'SaveSync'}<span>{app.info.name}</span>{/if}
    </div>
  </a>

  <nav>
    {#each nav as item (item.href)}
      <a href="#{item.href}" class:active={active(item.href)}>
        <item.icon size={18} />
        <span>{item.label}</span>
      </a>
    {/each}
  </nav>

  <div class="foot">
    <button class="logout" onclick={logout}><LogOut size={16} /> {t('Sign out')}</button>
    {#if app.info}<div class="version">v{app.info.version}</div>{/if}
  </div>
</aside>

<style>
  aside {
    position: sticky;
    top: 0;
    height: 100vh;
    width: var(--sidebar-w);
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 20px 14px 16px;
    background: var(--sidebar);
    border-right: 1px solid var(--border);
    backdrop-filter: blur(20px);
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 11px;
    padding: 4px 10px 18px;
    color: var(--text);
    text-decoration: none;
  }
  .name {
    display: flex;
    flex-direction: column;
    line-height: 1.15;
    min-width: 0;
  }
  .name strong {
    font-size: 16px;
    letter-spacing: -0.02em;
  }
  .name span {
    font-size: 12px;
    color: var(--text-3);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  nav {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  nav a {
    display: flex;
    align-items: center;
    gap: 11px;
    height: 38px;
    padding: 0 12px;
    border-radius: 10px;
    color: var(--text-2);
    font-weight: 540;
    text-decoration: none;
    transition:
      background 0.15s,
      color 0.15s;
  }
  nav a:hover {
    background: var(--hover);
    color: var(--text);
  }
  nav a.active {
    background: var(--accent-soft);
    color: var(--text);
  }
  nav a.active :global(svg) {
    color: var(--accent);
  }
  .foot {
    margin-top: auto;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .logout {
    height: 32px;
    border-radius: 8px;
    border: 1px solid var(--border-strong);
    background: var(--surface-2);
    color: var(--text);
    font: inherit;
    font-weight: 560;
    font-size: 12.5px;
    cursor: pointer;
  }
  .logout:hover {
    background: var(--surface-3);
  }
  .logout {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    background: transparent;
    border-color: var(--border);
    color: var(--text-2);
  }
  .version {
    font-size: 11px;
    color: var(--text-3);
    padding: 0 10px;
  }

  @media (max-width: 720px) {
    aside {
      position: fixed;
      top: auto;
      bottom: 0;
      left: 0;
      right: 0;
      z-index: 40;
      height: auto;
      width: 100%;
      flex-direction: row;
      padding: 6px 8px calc(6px + env(safe-area-inset-bottom));
      border-right: 0;
      border-top: 1px solid var(--border);
    }
    .brand,
    .foot {
      display: none;
    }
    nav {
      flex-direction: row;
      width: 100%;
      justify-content: space-around;
    }
    nav a {
      flex-direction: column;
      height: auto;
      gap: 2px;
      padding: 6px 8px;
      font-size: 10.5px;
    }
  }
</style>
