<script lang="ts">
  import { tick, untrack } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
  import { on } from "../../lib/bridge";
  import { historyActions } from "../../lib/bridge/actions";
  import type { BridgeHistoryDayRow } from "../../lib/bridge/protocol";
  import { getFormatLocale, t } from "../../lib/i18n/state.svelte";
  import { hostOf } from "../../lib/url";
  import { tooltip } from "../../lib/tooltip";
  import Icon from "../ui/Icon.svelte";
  import SiteFavicon from "../ui/SiteFavicon.svelte";
  import UiButton from "../ui/UiButton.svelte";
  import UiShellFrame from "../ui/UiShellFrame.svelte";
  import UiConfirmModal from "../ui/UiConfirmModal.svelte";
  import HistoryNav from "./HistoryNav.svelte";
  import { groupHistoryDays, rowKey, timeLabel, type HistoryCluster } from "./historyPageModel";
  import { isHistoryShellOpen } from "../../stores/panels.svelte";
  import { isVerticalLayout } from "../../stores/tabLayout.svelte";
  import { getTabs } from "../../stores/tabs.svelte";
  import {
    clearHistorySelection,
    deleteHistoryRows,
    deleteHistorySite,
    extendHistorySelection,
    getHistoryFavicon,
    getHistoryRows,
    getHistorySelection,
    getShownHistoryFilter,
    hasMoreHistory,
    isHistoryLoaded,
    loadMoreHistory,
    openHistoryRow,
    openHistoryRowInNewTab,
    openSelectedHistory,
    selectAllHistory,
    toggleHistoryRow,
    toggleHistoryRows,
    unwindHistory,
  } from "../../stores/history.svelte";

  const shellOpen = $derived(isHistoryShellOpen());
  const filter = $derived(getShownHistoryFilter());
  const rows = $derived(getHistoryRows());
  const selection = $derived(getHistorySelection());
  const selecting = $derived(selection.size > 0);
  // A search or a site already narrows the list: folding by site would only hide what was asked for.
  const bySite = $derived(!filter.query.trim() && filter.host === undefined);
  const days = $derived(groupHistoryDays(rows, Date.now(), getFormatLocale(), bySite));
  // The persisted favicons miss many sites: an open tab of the same site fills in. Built once per open: tracking
  // the tabs would rebuild it on every tab's title or progress update.
  const tabFavicons = $derived.by(() => {
    void shellOpen;
    return untrack(() => {
      // eslint-disable-next-line svelte/prefer-svelte-reactivity -- rebuilt whole by the $derived, never mutated after
      const byHost = new Map<string, string>();
      for (const tab of getTabs()) {
        const host = hostOf(tab.url);
        if (host && tab.faviconDataURL && !byHost.has(host)) byHost.set(host, tab.faviconDataURL);
      }
      return byHost;
    });
  });
  const expanded = new SvelteSet<string>();
  // One time column for every row: as wide as the locale's longest time, 12:59 PM in a 12 hour clock.
  const timeWidth = $derived(timeLabel(new Date(2000, 0, 1, 12, 59).getTime(), getFormatLocale()).length);

  let siteToDelete = $state<string | null>(null);
  // The list is one Tab stop: the item last focused while it is still shown, else the first.
  let focusedNav = $state<string | null>(null);
  const tabStop = $derived.by(() => {
    let first: string | undefined;
    for (const day of days) {
      for (const cluster of day.clusters) {
        const single = cluster.rows.length === 1;
        const key = single ? cluster.key : `site:${cluster.key}`;
        first ??= key;
        if (key === focusedNav) return key;
        if (!single && expanded.has(cluster.key) && cluster.rows.some((row) => rowKey(row) === focusedNav)) return focusedNav;
      }
    }
    return first;
  });
  let listEl: HTMLDivElement | undefined = $state();
  let sentinelEl: HTMLDivElement | undefined = $state();

  const title = $derived.by(() => {
    if (filter.query.trim()) return t("historyPage.searchResults");
    if (filter.host !== undefined) return filter.host;
    if (filter.openedFrom !== undefined) return filter.openedFrom;
    const periodKeys = {
      all: "historyPage.periodAll",
      today: "historyPage.periodToday",
      yesterday: "historyPage.periodYesterday",
      last7Days: "historyPage.periodLast7Days",
      older: "historyPage.periodOlder",
    } as const;
    return t(periodKeys[filter.period]);
  });

  // Another surface may take the shell's place without closing the page: native stops reporting changes either way.
  let wasOpen = false;
  $effect(() => {
    if (shellOpen) wasOpen = true;
    else if (wasOpen) {
      wasOpen = false;
      historyActions.close();
      expanded.clear();
    }
  });

  // The last rows in view ask for the next batch.
  $effect(() => {
    if (!sentinelEl) return;
    const observer = new IntersectionObserver((entries) => {
      if (entries.some((entry) => entry.isIntersecting)) loadMoreHistory();
    }, { rootMargin: "400px" });
    observer.observe(sentinelEl);
    return () => observer.disconnect();
  });

  $effect(() =>
    on("historyRowMenuAction", (data) => {
      const row = rows.find((candidate) => rowKey(candidate) === data.key);
      if (!row) return;
      switch (data.action) {
        case "open":
          openHistoryRow(row, false);
          break;
        case "openInNewTab":
          openHistoryRowInNewTab(row);
          break;
        case "delete":
          // A selected row stands for the whole selection, as in Finder.
          deleteHistoryRows(selection.has(data.key) ? selection : new Set([data.key]));
          break;
        case "deleteSite":
          siteToDelete = row.host;
          break;
      }
    }),
  );

  function favicon(row: BridgeHistoryDayRow): string | undefined {
    return getHistoryFavicon(row.host) ?? tabFavicons.get(row.host);
  }

  function clusterKeys(cluster: HistoryCluster): string[] {
    return cluster.rows.map(rowKey);
  }

  function rowClick(event: MouseEvent, row: BridgeHistoryDayRow): void {
    const key = rowKey(row);
    if (event.shiftKey) extendHistorySelection(key);
    else if (selecting) toggleHistoryRow(key);
    else openHistoryRow(row, event.metaKey);
  }

  function clusterClick(event: MouseEvent, cluster: HistoryCluster): void {
    if (selecting || event.shiftKey) toggleHistoryRows(clusterKeys(cluster));
    else openHistoryRow(cluster.rows[0], event.metaKey);
  }

  function showMenu(event: MouseEvent, row: BridgeHistoryDayRow): void {
    event.preventDefault();
    historyActions.showRowMenu({ key: rowKey(row), url: row.url, host: row.host, x: event.clientX, y: event.clientY, width: 0, height: 0 });
  }

  /** Arrows walk the visible rows and site headers in order, whatever their nesting. */
  async function moveFocus(from: HTMLElement, step: number): Promise<void> {
    const items = [...(listEl?.querySelectorAll<HTMLElement>("[data-nav]") ?? [])];
    const next = items[Math.max(0, Math.min(items.length - 1, items.indexOf(from) + step))];
    await tick();
    next?.focus();
  }

  const ITEM_KEYS = "Enter Meta+Enter Space Backspace Delete Meta+A";

  function itemKeydown(event: KeyboardEvent, keys: string[], open: (background: boolean) => void): void {
    const target = event.currentTarget as HTMLElement;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      void moveFocus(target, event.key === "ArrowDown" ? 1 : -1);
    } else if (event.key === "Home" || event.key === "End") {
      event.preventDefault();
      void moveFocus(target, event.key === "End" ? Infinity : -Infinity);
    } else if (event.key === "ArrowLeft") {
      // A page inside a site goes back up to the site.
      const site = target.closest(".cluster")?.querySelector<HTMLElement>(".row.site");
      if (site && site !== target) {
        event.preventDefault();
        site.focus();
      }
    } else if (event.key === "Enter") {
      event.preventDefault();
      open(event.metaKey);
    } else if (event.key === " ") {
      event.preventDefault();
      toggleHistoryRows(keys);
    } else if (event.key === "Backspace" || event.key === "Delete") {
      event.preventDefault();
      deleteHistoryRows(selecting ? selection : new Set(keys));
    } else if (event.key === "a" && event.metaKey) {
      event.preventDefault();
      selectAllHistory();
    }
  }

  function clusterKeydown(event: KeyboardEvent, cluster: HistoryCluster): void {
    if (event.key === "ArrowRight") {
      event.preventDefault();
      expanded.add(cluster.key);
    } else if (event.key === "ArrowLeft") {
      event.preventDefault();
      expanded.delete(cluster.key);
    } else {
      itemKeydown(event, clusterKeys(cluster), (background) => openHistoryRow(cluster.rows[0], background));
    }
  }

  function handleWindowKeydown(event: KeyboardEvent): void {
    if (!shellOpen || event.key !== "Escape" || event.defaultPrevented || siteToDelete) return;
    if (event.target instanceof HTMLInputElement && event.target.value) return;
    event.preventDefault();
    if (selecting) clearHistorySelection();
    else unwindHistory();
  }

  function confirmDeleteSite(): void {
    if (siteToDelete) deleteHistorySite(siteToDelete);
    siteToDelete = null;
  }
</script>

<svelte:window onkeydown={handleWindowKeydown} />

{#snippet historyNav(compact: boolean)}<HistoryNav {compact} />{/snippet}

{#snippet leading(row: BridgeHistoryDayRow, keys: string[])}
  {@const checked = keys.every((key) => selection.has(key))}
  <span class="lead" class:checked>
    <span class="lead-icon"><SiteFavicon src={favicon(row)} title={row.title} url={row.url} size={16} /></span>
    <button
      class="check"
      class:on={checked}
      type="button"
      role="checkbox"
      aria-checked={checked}
      aria-label={t("historyPage.selectRow", { title: row.title || row.url })}
      tabindex="-1"
      onclick={(event) => {
        event.stopPropagation();
        if (event.shiftKey && keys.length === 1) extendHistorySelection(keys[0]);
        else toggleHistoryRows(keys);
      }}
    ></button>
  </span>
{/snippet}

{#snippet actions(keys: string[], row: BridgeHistoryDayRow)}
  <span class="actions">
    <button
      class="act"
      type="button"
      tabindex="-1"
      aria-label={t("historyPage.openInNewTab")}
      use:tooltip={t("historyPage.openInNewTab")}
      onclick={(event) => {
        event.stopPropagation();
        openHistoryRow(row, true);
      }}
    >
      <Icon name="plus" size={14} />
    </button>
    <button
      class="act"
      type="button"
      tabindex="-1"
      aria-label={t("historyPage.delete")}
      use:tooltip={t("historyPage.delete")}
      onclick={(event) => {
        event.stopPropagation();
        deleteHistoryRows(new Set(keys));
      }}
    >
      <Icon name="trash" size={14} />
    </button>
  </span>
{/snippet}

{#snippet time(row: BridgeHistoryDayRow)}
  <span class="time" title={row.visits > 1 ? t("historyPage.visits", { count: row.visits }) : undefined}>
    {timeLabel(row.lastVisitAt, getFormatLocale())}
  </span>
{/snippet}

{#snippet pageRow(row: BridgeHistoryDayRow, nested: boolean)}
  {@const key = rowKey(row)}
  <div
    class="row"
    class:nested
    class:checked={selection.has(key)}
    class:selecting
    role="treeitem"
    aria-level={nested ? 2 : 1}
    aria-selected={selection.has(key)}
    aria-keyshortcuts={ITEM_KEYS}
    tabindex={key === tabStop ? 0 : -1}
    data-nav={key}
    onclick={(event) => rowClick(event, row)}
    oncontextmenu={(event) => showMenu(event, row)}
    onkeydown={(event) => itemKeydown(event, [key], (background) => openHistoryRow(row, background))}
  >
    {@render time(row)}
    {#if nested}<span class="lead"></span>{:else}{@render leading(row, [key])}{/if}
    <span class="title">{row.title || row.url}</span>
    {#if !nested}<span class="host">{row.host}</span>{/if}
    {@render actions([key], row)}
  </div>
{/snippet}

<UiShellFrame
  active={shellOpen}
  ariaLabel={t("historyPage.title")}
  {title}
  note={rows.length > 0 ? t("historyPage.cmdClickNote") : undefined}
  nav={isVerticalLayout() ? undefined : historyNav}
>
  <div style:--time-width="{timeWidth}ch">
    {#if isHistoryLoaded() && rows.length === 0 && !hasMoreHistory()}
      <div class="empty">
        {#if filter.query.trim() || filter.period !== "all" || filter.host !== undefined || filter.openedFrom !== undefined}
          <p class="empty-title">{t("historyPage.noResultsTitle")}</p>
          <p class="empty-copy">{t("historyPage.noResultsCopy")}</p>
        {:else}
          <p class="empty-title">{t("historyPage.emptyTitle")}</p>
          <p class="empty-copy">{t("historyPage.emptyCopy")}</p>
        {/if}
      </div>
    {:else}
      <div
        class="days"
        role="tree"
        aria-label={title}
        aria-multiselectable="true"
        tabindex="-1"
        bind:this={listEl}
        onfocusin={(event) => (focusedNav = (event.target as HTMLElement).dataset.nav ?? focusedNav)}
      >
        {#each days as day (day.dayStart)}
          <!-- The header names the day's group, so it is read once, as that name. -->
          <section class="day" role="group" aria-labelledby="history-day-{day.dayStart}">
            <header class="day-header" id="history-day-{day.dayStart}" aria-hidden="true">
              <h3 class="day-title">{day.labelKey ? t(day.labelKey) : day.weekday}</h3>
              <span class="day-hint">
                {new Intl.ListFormat(getFormatLocale(), { type: "unit" }).format([
                  day.date,
                  t("historyPage.dayPages", { count: day.pages }),
                  ...(bySite && day.sites > 1 ? [t("historyPage.daySites", { count: day.sites })] : []),
                ])}
              </span>
            </header>
            <div class="rows">
              {#each day.clusters as cluster (cluster.key)}
                {#if cluster.rows.length === 1}
                  {@render pageRow(cluster.rows[0], false)}
                {:else}
                  {@const keys = clusterKeys(cluster)}
                  {@const open = expanded.has(cluster.key)}
                  {@const checked = keys.every((key) => selection.has(key))}
                  {@const latest = cluster.rows[0]}
                  <div class="cluster" class:open>
                    <div
                      class="row site"
                      class:checked
                      class:selecting
                      role="treeitem"
                      aria-level={1}
                      aria-selected={checked}
                      aria-expanded={open}
                      aria-keyshortcuts={ITEM_KEYS}
                      tabindex={`site:${cluster.key}` === tabStop ? 0 : -1}
                      data-nav="site:{cluster.key}"
                      onclick={(event) => clusterClick(event, cluster)}
                      oncontextmenu={(event) => showMenu(event, latest)}
                      onkeydown={(event) => clusterKeydown(event, cluster)}
                    >
                      {@render time(latest)}
                      {@render leading(latest, keys)}
                      <span class="title">{latest.title || latest.url}</span>
                      <span class="host">{cluster.host}</span>
                      <button
                        class="more"
                        type="button"
                        tabindex="-1"
                        aria-hidden="true"
                        onclick={(event) => {
                          event.stopPropagation();
                          if (open) expanded.delete(cluster.key);
                          else expanded.add(cluster.key);
                        }}
                      >
                        <svg class="chevron" width="9" height="9" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="m3.5 2 3 3-3 3" /></svg>
                        {t("historyPage.morePages", { count: cluster.rows.length - 1 })}
                      </button>
                      {@render actions(keys, latest)}
                    </div>
                    {#if open}
                      <div class="nested-rows" role="group">
                        {#each cluster.rows.slice(1) as row (rowKey(row))}{@render pageRow(row, true)}{/each}
                      </div>
                    {/if}
                  </div>
                {/if}
              {/each}
            </div>
          </section>
        {/each}
        <div class="sentinel" bind:this={sentinelEl}></div>
      </div>
    {/if}

    {#if selecting}
      <div class="selection-bar" role="toolbar" aria-label={t("historyPage.selected", { count: selection.size })}>
        <span class="selection-count">{t("historyPage.selected", { count: selection.size })}</span>
        <UiButton onclick={openSelectedHistory}>{t("historyPage.openInNewTabs")}</UiButton>
        <UiButton variant="danger" onclick={() => deleteHistoryRows(selection)}>{t("historyPage.delete")}</UiButton>
        <button class="act" type="button" aria-label={t("historyPage.clearSelection")} use:tooltip={t("historyPage.clearSelection")} onclick={clearHistorySelection}>
          <Icon name="close" size={14} />
        </button>
      </div>
    {/if}
  </div>

  <UiConfirmModal
    visible={siteToDelete !== null}
    title={t("historyPage.deleteSiteTitle", { host: siteToDelete ?? "" })}
    message={t("historyPage.deleteSiteMessage")}
    confirmLabel={t("historyPage.delete")}
    confirmAction={confirmDeleteSite}
    cancelAction={() => (siteToDelete = null)}
  />
</UiShellFrame>

<style>
  .day {
    /* Days out of view skip layout and paint; the estimate (a header and about fifteen 34px rows) is replaced by
       the real height once a day has rendered, so the scrollbar settles instead of jumping. */
    content-visibility: auto;
    contain-intrinsic-size: auto 560px;
  }

  .day-header {
    display: flex;
    align-items: baseline;
    gap: var(--space-8);
    padding: 16px 10px 4px;
    color: var(--text-muted);
    font-size: var(--font-size-sm);
  }

  .day:first-child .day-header {
    padding-top: 0;
  }

  .day-title {
    margin: 0;
    font-size: inherit;
    font-weight: var(--font-weight-medium);
  }

  .day-hint {
    font-variant-numeric: tabular-nums;
  }

  .row {
    display: flex;
    align-items: center;
    gap: 10px;
    height: 34px;
    padding: 0 10px;
    border-radius: var(--radius-md);
    cursor: default;
    outline: none;
    transition: background var(--motion-duration-fast) var(--motion-ease-standard);
  }

  .row:hover {
    background: var(--bg-hover);
  }

  .row:focus-visible {
    outline: var(--focus-outline);
    outline-offset: -2px;
  }

  .row.checked {
    background: var(--accent-tint-22);
  }

  .time {
    flex: none;
    width: max(40px, var(--time-width));
    color: var(--text-muted);
    font-size: var(--font-size-xs);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }

  .lead {
    position: relative;
    display: grid;
    place-items: center;
    width: 16px;
    height: 16px;
    flex: none;
  }

  .lead-icon {
    display: grid;
  }

  /* The checkbox takes the favicon's place on hover and while selecting, as in Chrome's history. */
  .check {
    position: absolute;
    inset: 1px;
    padding: 0;
    border: 0;
    border-radius: var(--radius-xs);
    background: var(--bg-hover);
    box-shadow: inset 0 0 0 1px var(--border);
    opacity: 0;
  }

  .row:hover .check,
  .row.selecting .check,
  .lead.checked .check {
    opacity: 1;
  }

  .row:hover .lead-icon,
  .row.selecting .lead-icon,
  .lead.checked .lead-icon {
    visibility: hidden;
  }

  .check.on {
    background: var(--accent) url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 16 16'%3E%3Cpath d='M4 8.3 6.8 11 12 5.5' fill='none' stroke='white' stroke-width='2' stroke-linecap='round' stroke-linejoin='round'/%3E%3C/svg%3E") center / 12px no-repeat;
    box-shadow: none;
  }

  .title,
  .host {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .title {
    flex: 0 1 auto;
    font-size: var(--font-size-md);
    font-weight: var(--font-weight-medium);
  }

  .host {
    flex: 0 2 auto;
    color: var(--text-muted);
    font-size: var(--font-size-sm);
  }

  .row.checked .host,
  .row.checked .time {
    color: var(--text-secondary);
  }

  .more {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    height: 20px;
    padding: 0 8px 0 6px;
    border: 0;
    border-radius: var(--radius-md);
    background: var(--bg-hover);
    color: var(--text-secondary);
    font: inherit;
    font-size: var(--font-size-xs);
    font-weight: var(--font-weight-medium);
    font-variant-numeric: tabular-nums;
    cursor: pointer;
  }

  .more:hover {
    background: var(--bg-pressed);
    color: var(--text-primary);
  }

  .chevron {
    transition: transform var(--motion-duration-normal) var(--motion-ease-spring);
  }

  .cluster.open .chevron {
    transform: rotate(90deg);
  }

  .actions {
    flex: none;
    display: flex;
    gap: 2px;
    margin-left: auto;
    opacity: 0;
    transition: opacity var(--motion-duration-fast) var(--motion-ease-standard);
  }

  .row:hover:not(.selecting) .actions {
    opacity: 1;
  }

  .act {
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    padding: 0;
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-muted);
    cursor: pointer;
  }

  .act:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .act:active {
    background: var(--bg-pressed);
  }

  .row.nested {
    height: 30px;
  }

  .row.nested .title {
    color: var(--text-secondary);
    font-weight: var(--font-weight-regular);
  }

  .sentinel {
    height: 1px;
  }

  /* Floats over the page card's bottom edge, whatever the list's length. */
  .selection-bar {
    position: absolute;
    bottom: 20px;
    left: 50%;
    z-index: 2;
    display: flex;
    align-items: center;
    gap: var(--space-6);
    height: 40px;
    padding: 0 6px 0 14px;
    translate: -50% 0;
    animation: selection-rise var(--motion-duration-normal) var(--motion-ease-spring) both;
    border-radius: var(--radius-box);
    /* Opaque rather than blurred: a backdrop blur over the list repaints on every scroll frame. */
    background: var(--bg-elevated);
    box-shadow: var(--elev-3);
    font-size: var(--font-size-md);
    font-weight: var(--font-weight-medium);
    white-space: nowrap;
  }

  @keyframes selection-rise {
    from {
      opacity: 0;
      transform: translateY(8px);
    }
  }

  .selection-count {
    margin-right: var(--space-6);
    font-variant-numeric: tabular-nums;
  }

  .more:focus-visible,
  .act:focus-visible {
    outline: var(--focus-outline);
    outline-offset: 1px;
  }

  .empty {
    display: grid;
    justify-items: center;
    gap: var(--space-4);
    padding: var(--space-32) var(--space-16);
    text-align: center;
  }

  .empty p {
    margin: 0;
  }

  .empty-title {
    font-size: var(--font-size-md);
    font-weight: var(--font-weight-semibold);
  }

  .empty-copy {
    color: var(--text-muted);
    font-size: var(--font-size-sm);
  }

  @media (prefers-reduced-motion: reduce) {
    .chevron {
      transition: none;
    }
  }
</style>
