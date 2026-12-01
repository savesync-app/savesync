<script lang="ts">
  import {
    Activity as ActivityIcon,
    CloudDownload,
    CloudUpload,
    GitMerge,
    Link,
    Scissors,
    Sparkles,
    RotateCcw,
    Trash2,
    TriangleAlert,
    Info,
  } from '@lucide/svelte';
  import { api } from '../lib/api';
  import Empty from '../lib/components/Empty.svelte';
  import { dayLabel, timeAgo } from '../lib/format';
  import { msg, t } from '../lib/i18n.svelte';
  import { app } from '../lib/state.svelte';
  import type { Activity } from '../lib/types';

  let items = $state<Activity[] | null>(null);

  $effect(() => {
    api.activity(200).then((a) => (items = a)).catch((e) => app.toast(String(e), 'error'));
  });

  const icons: Record<string, typeof Info> = {
    upload: CloudUpload,
    download: CloudDownload,
    conflict: TriangleAlert,
    restore: RotateCcw,
    prune: Scissors,
    pair: Link,
    merge: GitMerge,
    new: Sparkles,
    delete: Trash2,
  };

  // One group per day, also when entries come out of order (a clock that was off).
  const groups = $derived.by(() => {
    const byDay = new Map<string, Activity[]>();
    for (const a of items ?? []) {
      const day = dayLabel(a.at);
      byDay.set(day, [...(byDay.get(day) ?? []), a]);
    }
    return [...byDay].map(([day, items]) => ({ day, items }));
  });
</script>

<div class="page">
  <div class="page-head">
    <div>
      <h1>{t('Activity')}</h1>
      <p class="sub">{t('Every upload, download, conflict and restore across your devices.')}</p>
    </div>
  </div>

  {#if items && items.length === 0}
    <Empty icon={ActivityIcon} title={t('Nothing happened yet')} text={t('As soon as a device syncs, you will see it here.')} />
  {/if}

  {#each groups as g (g.day)}
    <section>
      <h3 class="day">{g.day}</h3>
      <div class="card list">
        {#each g.items as a (a.id)}
          {@const Icon = icons[a.kind] ?? Info}
          <div class="item">
            <div class="icon {a.kind}"><Icon size={16} /></div>
            <div class="grow">
              <div>
                {#if a.game_title && a.game_id}<a href="#/game/{a.game_id}"><strong>{a.game_title}</strong></a>&nbsp;·{/if}
                {msg(a.message)}
              </div>
            </div>
            <span class="faint small when" title={new Date(a.at).toLocaleString()}>{timeAgo(a.at)}</span>
          </div>
        {/each}
      </div>
    </section>
  {/each}
</div>

<style>
  .day {
    color: var(--text-3);
    text-transform: uppercase;
    letter-spacing: 0.08em;
    font-size: 11.5px;
    margin: 0 0 10px 4px;
  }
  .list {
    padding: 6px;
  }
  .item {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 10px 12px;
    border-radius: 10px;
  }
  .item:hover {
    background: var(--hover);
  }
  .item a {
    color: var(--text);
  }
  .icon {
    width: 32px;
    height: 32px;
    flex: none;
    border-radius: 9px;
    display: grid;
    place-items: center;
    background: var(--surface-3);
    color: var(--text-2);
  }
  .icon.upload,
  .icon.new {
    background: var(--accent-soft);
    color: var(--accent);
  }
  .icon.download {
    background: var(--ok-soft);
    color: var(--ok);
  }
  .icon.conflict {
    background: var(--warn-soft);
    color: var(--warn);
  }
  .icon.restore,
  .icon.merge {
    background: var(--info-soft);
    color: var(--info);
  }
  .icon.delete {
    background: var(--danger-soft);
    color: var(--danger);
  }
  .when {
    white-space: nowrap;
  }
</style>
