<script lang="ts">
  import Overlays from './lib/components/Overlays.svelte';
  import Sidebar from './lib/components/Sidebar.svelte';
  import { app, router } from './lib/state.svelte';
  import Activity from './pages/Activity.svelte';
  import Devices from './pages/Devices.svelte';
  import GamePage from './pages/GamePage.svelte';
  import Library from './pages/Library.svelte';
  import Settings from './pages/Settings.svelte';
  import Welcome from './pages/Welcome.svelte';
  import Logo from './lib/components/Logo.svelte';

  $effect(() => {
    void app.boot();
  });

  const gameId = $derived(router.match('/game/:id')?.id);
  const page = $derived(router.path.split('?')[0]);
</script>

{#if app.screen === 'loading'}
  <div class="splash"><Logo size={56} /></div>
{:else if app.screen === 'app'}
  <div class="shell">
    <Sidebar />
    <main>
      {#if gameId}
        {#key gameId}<GamePage id={gameId} />{/key}
      {:else if page === '/activity'}
        <Activity />
      {:else if page === '/devices'}
        <Devices />
      {:else if page === '/settings'}
        <Settings />
      {:else}
        <Library />
      {/if}
    </main>
  </div>
{:else}
  <Welcome mode={app.screen} />
{/if}

<Overlays />

<style>
  .shell {
    display: flex;
    min-height: 100vh;
  }
  main {
    flex: 1;
    min-width: 0;
  }
  .splash {
    min-height: 100vh;
    display: grid;
    place-items: center;
    animation: pulse 1.4s ease-in-out infinite;
  }
  @keyframes pulse {
    50% {
      opacity: 0.55;
      transform: scale(0.96);
    }
  }
</style>
