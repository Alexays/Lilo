<script lang="ts">
  import StatusBanner from "../banners/StatusBanner.svelte";
  import { formatByteSize } from "../../lib/format";
  import { getFormatLocale, getLocale, t } from "../../lib/i18n/state.svelte";
  import { tooltip } from "../../lib/tooltip";
  import { hostOf } from "../../lib/url";
  import { processManagerActions } from "../../lib/bridge/actions";
  import type { BridgeProcessInfo, BridgeProcessKind, BridgeProcessTabInfo } from "../../lib/bridge/protocol";
  import { closePageShell, getProcessManagerSection, isProcessManagerVisible } from "../../stores/panels.svelte";
  import {
    getProcessOverview,
    getProcessQuery,
    getProcessSidebarTab,
    getProcessSnapshot,
    getProcessStatus,
    getSleepingTabs,
    loadProcessSnapshot,
    setProcessQuery,
    setProcessStatus,
  } from "../../stores/processManager.svelte";
  import { isVerticalLayout } from "../../stores/tabLayout.svelte";
  import { tabDisplayTitle } from "../../stores/tabs.svelte";
  import SiteFavicon from "../ui/SiteFavicon.svelte";
  import UiButton from "../ui/UiButton.svelte";
  import UiConfirmModal from "../ui/UiConfirmModal.svelte";
  import UiMoreMenu from "../ui/UiMoreMenu.svelte";
  import UiShellFrame from "../ui/UiShellFrame.svelte";
  import ProcessManagerNav from "./ProcessManagerNav.svelte";
  import { filterTabUsages } from "./processManagerModel";

  const REFRESH_MS = 2000;

  const KIND_LABEL_KEYS: Record<BridgeProcessKind, string> = {
    webContent: "processManager.kindWebContent",
    provisionalWebContent: "processManager.kindProvisional",
    network: "processManager.kindNetwork",
    gpu: "processManager.kindGPU",
    model: "processManager.kindModel",
  };

  const SECTION_TITLE_KEYS = {
    tabs: "processManager.groupTabs",
    sleeping: "processManager.groupSleeping",
    system: "processManager.groupSystem",
  } as const;

  type PendingAction =
    | { kind: "terminate"; process: BridgeProcessInfo }
    | { kind: "closeTab"; tab: BridgeProcessTabInfo };

  const open = $derived(isProcessManagerVisible());
  const section = $derived(getProcessManagerSection());
  const snapshot = $derived(getProcessSnapshot());
  const overview = $derived(getProcessOverview());
  const query = $derived(getProcessQuery().trim().toLowerCase());
  const tabs = $derived(filterTabUsages(overview.tabs, query));
  const sleeping = $derived(
    getSleepingTabs().filter(({ tab }) => !query || tab.title.toLowerCase().includes(query) || tab.url.toLowerCase().includes(query)),
  );
  let sortBy = $state<"memory" | "cpu">("memory");
  // The overview lists tabs by memory, an unresponsive one first; CPU is sorted here.
  const sortedTabs = $derived(sortBy === "memory" ? tabs : tabs.toSorted((a, b) => cpuOf(b.process) - cpuOf(a.process)));
  const locale = $derived(getLocale());
  // Whole percents from 10%, one decimal below.
  const cpuFormats = $derived([0, 1].map((digits) =>
    new Intl.NumberFormat(getFormatLocale(), { style: "percent", minimumFractionDigits: digits, maximumFractionDigits: digits })));

  let pendingAction = $state<PendingAction | null>(null);

  // Polls only while the screen shows and the window is visible.
  $effect(() => {
    if (!open) return;
    loadProcessSnapshot();
    const timer = window.setInterval(() => {
      if (!document.hidden) processManagerActions.load();
    }, REFRESH_MS);
    return () => {
      window.clearInterval(timer);
      setProcessQuery("");
    };
  });

  const note = $derived(
    snapshot
      ? new Intl.ListFormat(getFormatLocale(), { type: "unit" }).format([
          formatByteSize(overview.totalBytes, locale),
          t("processManager.tabsCount", { count: overview.tabs.length }),
          t("processManager.cpu", { value: formatCPU(overview.cpuPercent) }),
        ])
      : "",
  );

  // The chrome web view has no dialog delegate, so window.confirm() always returns false:
  // destructive actions go through the in-page sheet instead.
  function confirmPendingAction(): void {
    const pending = pendingAction;
    pendingAction = null;
    if (!pending) return;
    if (pending.kind === "terminate") {
      processManagerActions.terminateProcess({ processId: pending.process.id, confirmed: true });
    } else {
      processManagerActions.closeTab(pending.tab.id, pending.tab.spaceId);
    }
  }

  function pendingActionTitle(pending: PendingAction): string {
    return pending.kind === "terminate"
      ? t("processManager.confirmTerminate", { kind: t(KIND_LABEL_KEYS[pending.process.kind]), pid: pending.process.pid })
      : t("processManager.confirmCloseTab", { tab: pending.tab.title || pending.tab.url || pending.tab.id });
  }

  function handleWindowKeydown(event: KeyboardEvent): void {
    if (event.key !== "Escape" || event.defaultPrevented || !open || pendingAction) return;
    if (event.target instanceof HTMLInputElement && event.target.value) return;
    event.preventDefault();
    closePageShell();
  }

  function formatCPU(value: number | null | undefined): string {
    if (value == null || Number.isNaN(value)) return "--";
    return cpuFormats[value >= 10 ? 0 : 1].format(value / 100);
  }

  function cpuOf(process: BridgeProcessInfo): number {
    return process.metrics?.cpuPercent ?? 0;
  }

  function tabMenu(usage: (typeof tabs)[number]) {
    return [
      { label: t("processManager.reload"), onclick: () => processManagerActions.reloadTab(usage.tab.id, usage.tab.spaceId) },
      { label: t("common.close"), onclick: () => (pendingAction = { kind: "closeTab", tab: usage.tab }) },
      { label: t("processManager.terminate"), onclick: () => (pendingAction = { kind: "terminate", process: usage.process }), danger: true },
    ];
  }

  function reclaimCopy(): string {
    const count = overview.reclaimableTabCount;
    if (overview.reclaimableBytes <= 0) {
      return t("processManager.reclaimNoSize", { count });
    }
    const size = formatByteSize(overview.reclaimableBytes, locale);
    return t("processManager.reclaim", { count, size });
  }
</script>

<svelte:window onkeydown={handleWindowKeydown} />

{#snippet processNav(compact: boolean)}<ProcessManagerNav {compact} />{/snippet}

{#snippet sortHeader(key: "memory" | "cpu", label: string)}
  <button class="th sortable" class:sorted={sortBy === key} type="button" aria-pressed={sortBy === key} onclick={() => (sortBy = key)}>
    {label}
    {#if sortBy === key}
      <svg width="9" height="9" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m2.5 3.75 2.5 2.5 2.5-2.5" /></svg>
    {/if}
  </button>
{/snippet}

<UiShellFrame
  active={open}
  ariaLabel={t("processManager.title")}
  title={t(SECTION_TITLE_KEYS[section])}
  {note}
  nav={isVerticalLayout() ? undefined : processNav}
>
  <StatusBanner bind:status={getProcessStatus, setProcessStatus} />

  {#if snapshot && section === "tabs"}
    {#if overview.totalBytes > 0}
      {@const tabBytes = overview.totalBytes - overview.systemBytes}
      <section class="overview" aria-label={t("processManager.memoryAriaLabel")}>
        <div class="memory-bar" aria-hidden="true">
          {#if tabBytes > 0}<span class="segment tabs" style:flex-grow={tabBytes}></span>{/if}
          {#if overview.systemBytes > 0}<span class="segment system" style:flex-grow={overview.systemBytes}></span>{/if}
        </div>
        <ul class="memory-legend">
          <li><span class="swatch tabs"></span>{t("processManager.groupTabs")} {formatByteSize(tabBytes, locale)}</li>
          <li><span class="swatch system"></span>{t("processManager.groupSystem")} {formatByteSize(overview.systemBytes, locale)}</li>
        </ul>
      </section>
    {/if}

    {#if overview.reclaimableTabCount > 0}
      <div class="reclaim">
        <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" aria-hidden="true"><path d="M13 9.5A5.5 5.5 0 0 1 6.5 3a5.5 5.5 0 1 0 6.5 6.5z" /></svg>
        <span class="reclaim-copy">{reclaimCopy()}</span>
        <UiButton onclick={() => processManagerActions.sleepHiddenTabs()}>{t("processManager.sleep")}</UiButton>
      </div>
    {/if}

    <div class="table" role="table" aria-label={t("processManager.groupTabs")}>
      <div class="table-head" role="row">
        <span class="th name-col" role="columnheader">{t("processManager.columnTab")}</span>
        <span role="columnheader" aria-sort={sortBy === "memory" ? "descending" : "none"}>{@render sortHeader("memory", t("processManager.columnMemory"))}</span>
        <span role="columnheader" aria-sort={sortBy === "cpu" ? "descending" : "none"}>{@render sortHeader("cpu", t("processManager.columnCPU"))}</span>
      </div>
      {#if sortedTabs.length === 0}
        <p class="empty-text">{t("processManager.empty")}</p>
      {/if}
      {#each sortedTabs as usage (usage.tab.id)}
        {@const sidebarTab = getProcessSidebarTab(usage.tab.id)}
        {@const title = tabDisplayTitle(usage.tab.title) || t("processManager.untitledTab")}
        <div class="table-row" class:unresponsive={usage.unresponsive} role="row">
          <span class="name-col cell" role="cell">
            <button
              class="row-hit"
              type="button"
              aria-label={t("processManager.focus")}
              onclick={() => processManagerActions.focusTab(usage.tab.id, usage.tab.spaceId)}
            ></button>
            <SiteFavicon src={sidebarTab?.faviconDataURL} {title} url={usage.tab.url} size={16} />
            <span class="name">{title}</span>
            {#if usage.unresponsive}
              <span class="pill attention"><span class="dot" aria-hidden="true"></span>{t("processManager.unresponsive")}</span>
            {:else if usage.tab.isAudioPlaying}
              <span class="pill">{t("processManager.audioPlaying")}</span>
            {:else if usage.tab.lifecycle === "frozen"}
              <span class="pill">{t("processManager.frozen")}</span>
            {/if}
            {#if usage.shared}
              <span class="detail">{t("processManager.sharedWith", { count: usage.process.tabs.length - 1 })}</span>
            {/if}
            {#if usage.unresponsive}
              <span class="inline-actions">
                <UiButton onclick={() => processManagerActions.reloadTab(usage.tab.id, usage.tab.spaceId)}>{t("processManager.reload")}</UiButton>
                <UiButton variant="danger" onclick={() => (pendingAction = { kind: "terminate", process: usage.process })}>{t("processManager.terminate")}</UiButton>
              </span>
            {:else}
              <span class="hover-actions">
                <UiButton variant="ghost" onclick={() => processManagerActions.focusTab(usage.tab.id, usage.tab.spaceId)}>{t("processManager.focus")}</UiButton>
                <UiMoreMenu label={t("downloadsPanel.moreActions")} items={tabMenu(usage)} />
              </span>
            {/if}
          </span>
          <span class="num" role="cell" use:tooltip={usage.shared ? t("processManager.sharedEstimate") : ""}>
            {usage.shared ? "≈ " : ""}{formatByteSize(usage.bytes, locale)}
          </span>
          <span class="num cpu" role="cell">{formatCPU(usage.process.metrics?.cpuPercent)}</span>
        </div>
      {/each}
    </div>
  {:else if snapshot && section === "sleeping"}
    {#if sleeping.length === 0}
      <p class="empty-text">{t("processManager.emptySleeping")}</p>
    {/if}
    {#each sleeping as { tab, spaceId } (tab.id)}
      {@const title = tabDisplayTitle(tab.title) || t("processManager.untitledTab")}
      <div class="table-row">
        <span class="name-col cell">
          <button
            class="row-hit"
            type="button"
            aria-label={t("processManager.wake")}
            use:tooltip={t("processManager.wake")}
            onclick={() => processManagerActions.focusTab(tab.id, spaceId)}
          ></button>
          <SiteFavicon src={tab.faviconDataURL} {title} url={tab.url} size={16} asleep />
          <span class="name asleep">{title}</span>
          {#if hostOf(tab.url)}<span class="detail">{hostOf(tab.url)}</span>{/if}
        </span>
      </div>
    {/each}
  {:else if snapshot && section === "system"}
    <div class="table" role="table" aria-label={t("processManager.groupSystem")}>
      <div class="table-head" role="row">
        <span class="th name-col" role="columnheader">{t("processManager.columnProcess")}</span>
        <span class="th" role="columnheader">{t("processManager.columnMemory")}</span>
        <span class="th" role="columnheader">{t("processManager.columnCPU")}</span>
      </div>
      {#each overview.system as process (process.id)}
        <div class="table-row" role="row">
          <span class="name-col cell" role="cell">
            <span class="name">{t(KIND_LABEL_KEYS[process.kind])}</span>
            <span class="detail">{t("processManager.pid", { pid: process.pid })}</span>
            <span class="hover-actions">
              <UiMoreMenu
                label={t("downloadsPanel.moreActions")}
                items={[{ label: t("processManager.terminate"), onclick: () => (pendingAction = { kind: "terminate", process }), danger: true }]}
              />
            </span>
          </span>
          <span class="num" role="cell">{formatByteSize(process.metrics?.residentSizeBytes ?? 0, locale)}</span>
          <span class="num cpu" role="cell">{formatCPU(process.metrics?.cpuPercent)}</span>
        </div>
      {/each}
    </div>
  {/if}

  <UiConfirmModal
    visible={pendingAction !== null}
    title={pendingAction ? pendingActionTitle(pendingAction) : ""}
    confirmLabel={pendingAction?.kind === "terminate" ? t("processManager.terminate") : t("common.close")}
    confirmAction={confirmPendingAction}
    cancelAction={() => (pendingAction = null)}
  />
</UiShellFrame>

<style>
  .overview {
    display: grid;
    gap: var(--space-8);
  }

  .memory-bar {
    display: flex;
    gap: 2px;
    height: 8px;
    border-radius: var(--radius-xs);
    background: var(--bg-pressed);
    overflow: hidden;
  }

  .segment {
    flex-basis: 0;
    min-width: 3px;
    transition: flex-grow var(--motion-duration-overlay) var(--motion-ease-standard);
  }

  .tabs { background: var(--accent-ring); }
  .system { background: var(--text-muted); }

  .memory-legend {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-4) var(--space-16);
    margin: 0;
    padding: 0;
    list-style: none;
    color: var(--text-muted);
    font-size: var(--font-size-sm);
    font-variant-numeric: tabular-nums;
  }

  .memory-legend li {
    display: flex;
    align-items: center;
    gap: var(--space-6);
  }

  .swatch {
    width: 8px;
    height: 8px;
    border-radius: var(--radius-2xs);
    flex-shrink: 0;
  }

  .reclaim {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-10);
    margin: 16px 0 8px;
    padding: 10px 12px;
    border-radius: var(--radius-md);
    background: var(--bg-hover);
    box-shadow: inset 0 0 0 1px var(--separator);
  }

  .reclaim svg {
    flex: none;
    color: var(--text-muted);
  }

  .reclaim-copy {
    flex: 1 1 160px;
    min-width: 0;
    font-size: var(--font-size-md);
  }

  .table {
    margin-top: var(--space-16);
  }

  .table-head,
  .table-row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 72px 52px;
    align-items: center;
    padding: 0 10px;
  }

  .table-head {
    height: 28px;
    border-bottom: 1px solid var(--separator);
  }

  .th {
    padding: 0;
    border: 0;
    background: none;
    color: var(--text-muted);
    font: inherit;
    font-size: var(--font-size-xs);
    font-weight: var(--font-weight-medium);
  }

  .table-head > :not(.name-col),
  .num {
    text-align: right;
  }

  .sortable {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    border-radius: var(--radius-xs);
    cursor: pointer;
  }

  .sortable:hover,
  .sortable.sorted {
    color: var(--text-primary);
  }

  .sortable:focus-visible {
    outline: var(--focus-outline);
    outline-offset: 1px;
  }

  .table-row {
    position: relative;
    height: 36px;
    border-radius: var(--radius-md);
    transition: background var(--motion-duration-fast) var(--motion-ease-standard);
  }

  .table-row:hover {
    background: var(--bg-hover);
  }

  .table-row.unresponsive {
    background: color-mix(in srgb, var(--attention) 7%, transparent);
  }

  .table-row:has(.row-hit:focus-visible) {
    outline: var(--focus-outline);
    outline-offset: -2px;
  }

  .cell {
    display: flex;
    align-items: center;
    gap: var(--space-8);
    min-width: 0;
  }

  /* The whole row is one button under the others. */
  .row-hit {
    position: absolute;
    inset: 0;
    padding: 0;
    border: 0;
    border-radius: inherit;
    background: none;
    outline: none;
    cursor: default;
  }

  .cell > :not(.row-hit) {
    position: relative;
  }

  .name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--font-size-md);
    font-weight: var(--font-weight-medium);
    pointer-events: none;
  }

  .name.asleep {
    color: var(--text-secondary);
  }

  .detail {
    flex: 0 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-muted);
    font-size: var(--font-size-sm);
    pointer-events: none;
  }

  .pill {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    height: 20px;
    padding: 0 8px;
    border-radius: var(--radius-chip);
    background: var(--bg-hover);
    color: var(--text-secondary);
    font-size: var(--font-size-xs);
    font-weight: var(--font-weight-medium);
    white-space: nowrap;
    pointer-events: none;
  }

  .pill.attention {
    background: color-mix(in srgb, var(--attention) 14%, transparent);
    color: var(--attention-text);
  }

  .dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--attention);
  }

  .hover-actions,
  .inline-actions {
    flex: none;
    display: flex;
    align-items: center;
    gap: 2px;
    margin-left: auto;
    padding-right: var(--space-8);
  }

  .inline-actions {
    gap: var(--space-6);
  }

  .hover-actions {
    opacity: 0;
    transition: opacity var(--motion-duration-fast) var(--motion-ease-standard);
  }

  .table-row:hover .hover-actions,
  .table-row:focus-within .hover-actions {
    opacity: 1;
  }

  .num {
    color: var(--text-secondary);
    font-size: var(--font-size-md);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }

  .cpu {
    color: var(--text-muted);
  }

  .unresponsive .cpu {
    color: var(--attention-text);
  }

  .empty-text {
    margin: 0;
    padding: var(--space-24) 10px;
    color: var(--text-muted);
    font-size: var(--font-size-md);
  }

  @media (prefers-reduced-motion: reduce) {
    .segment {
      transition: none;
    }
  }
</style>
