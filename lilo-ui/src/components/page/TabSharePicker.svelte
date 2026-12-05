<script lang="ts">
  import { onDestroy } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
  import { t } from "../../lib/i18n/state.svelte";
  import { getActiveSpaceId, getSpaces, type SpaceState } from "../../stores/spaces.svelte";
  import { isAgentsSpace } from "../../stores/agents.svelte";
  import {
    getFoldersById,
    getRootItems,
    getVisibleFolderChildren,
    type TabState,
  } from "../../stores/folders.svelte";
  import type { RootItem } from "../../stores/sidebarView";
  import { getActiveTab, getOpenTabs, getTabsById, tabDisplayTitle } from "../../stores/tabs.svelte";
  import {
    getTabShareRequest,
    getTabShareThumbnail,
    requestTabShareThumbnail,
    resolveTabShare,
  } from "../../stores/tabShare.svelte";
  import SiteFavicon from "../ui/SiteFavicon.svelte";
  import UiButton from "../ui/UiButton.svelte";
  import UiModal from "../ui/UiModal.svelte";
  import { tooltip } from "../../lib/tooltip";

  /** Tabs sharing a folder; `path` runs from the root folder down, empty for loose tabs. */
  interface TabGroup {
    id: string;
    path: string[];
    tabs: TabState[];
    /** Collapsed in the sidebar: the picker shows its heading alone until opened here. */
    collapsed: boolean;
    /** The folders above it, root first. */
    ancestors: string[];
    /** Those of `ancestors` collapsed in the sidebar, each hiding it until opened. */
    collapsedAncestors: string[];
    /** Its tabs and its subfolders' tabs. */
    total: number;
  }

  interface Section {
    id: string;
    label: string;
    space: SpaceState | null;
    groups: TabGroup[];
    collapsible: boolean;
    /** Each card names its Space and folder: suggestions and results leave the tree. */
    showsPlacement: boolean;
  }

  const request = $derived(getTabShareRequest());
  // The page asking is the one on screen: getDisplayMedia needs its click.
  const asker = $derived(getActiveTab());
  let query = $state("");
  let selectedId = $state<string | null>(null);
  // Other Spaces and collapsed folders open on demand, without touching the sidebar: the current
  // Space is where the tab to share usually is.
  const expanded = new SvelteSet<string>();
  const activeSpaceId = $derived(getActiveSpaceId());

  // Current space's tabs first, then the other spaces in sidebar order, each grouped by folder in
  // sidebar order with its loose tabs first; only the tabs native can resolve to a live engine, so a
  // pick never fails silently.
  const spaceTabs = $derived.by(() => {
    if (!request) return [];
    const spaces = getSpaces();
    return [
      ...spaces.filter((space) => space.id === activeSpaceId),
      ...spaces.filter((space) => space.id !== activeSpaceId),
    ].map((space) => {
      const tabsById = getTabsById(space.id);
      const foldersById = getFoldersById(space.id);
      const loose: TabGroup = { id: `${space.id}:loose`, path: [], tabs: [], collapsed: false, ancestors: [], collapsedAncestors: [], total: 0 };
      const groups = [loose];
      // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local to one derive run, never read reactively
      const placed = new Set<string>();
      const walk = (items: RootItem[], group: TabGroup) => {
        for (const item of items) {
          if (item.kind === "tab") {
            const tab = tabsById.get(item.id);
            if (tab && request.shareableTabIds.has(tab.id) && !placed.has(tab.id)) {
              placed.add(tab.id);
              group.tabs.push(tab);
            }
            continue;
          }
          const folder = foldersById.get(item.id);
          if (!folder) continue;
          // A split view is tabs side by side, not a folder the user named: its tabs stay with its parent.
          const child = folder.isSplit
            ? group
            : {
                id: folder.id,
                path: [...group.path, folder.name],
                tabs: [],
                collapsed: folder.isCollapsed,
                ancestors: group.path.length ? [...group.ancestors, group.id] : [],
                collapsedAncestors: group.collapsed ? [...group.collapsedAncestors, group.id] : group.collapsedAncestors,
                total: 0,
              };
          if (child !== group) groups.push(child);
          walk(getVisibleFolderChildren(folder.id, space.id, undefined, tabsById), child);
        }
      };
      walk([...getRootItems(space.id, true), ...getRootItems(space.id)], loose);
      // Open tabs outside the pinned and unpinned trees (an open bookmark) still get offered.
      for (const tab of getOpenTabs(space.id)) {
        if (request.shareableTabIds.has(tab.id) && !placed.has(tab.id)) loose.tabs.push(tab);
      }
      return { space, groups };
    });
  });

  const placements = $derived(
    new Map(
      spaceTabs.flatMap(({ space, groups }) =>
        groups.flatMap((group) => group.tabs.map((tab) => [tab.id, { tab, space, path: group.path }] as const)),
      ),
    ),
  );

  // Where a card that left the tree lives: its folder, with its Space when not the current one.
  function placementLabel(tabId: string): string {
    const placement = placements.get(tabId);
    if (!placement) return "";
    const folder = placement.path.at(-1);
    return [placement.space.id === activeSpaceId ? null : placement.space.name, folder].filter(Boolean).join(" · ");
  }

  const sections = $derived.by((): Section[] => {
    if (!request) return [];
    const flat = (id: string, label: string, tabs: TabState[]): Section => ({
      id,
      label,
      space: null,
      groups: [{ id, path: [], tabs, collapsed: false, ancestors: [], collapsedAncestors: [], total: tabs.length }],
      collapsible: false,
      showsPlacement: true,
    });
    const needle = query.trim().toLowerCase();
    if (needle) {
      const tabs = spaceTabs
        .flatMap((entry) => entry.groups)
        .flatMap((group) =>
          group.tabs.filter((tab) =>
            `${tabDisplayTitle(tab.title)} ${tab.url} ${group.path.join(" ")}`.toLowerCase().includes(needle),
          ),
        );
      return tabs.length ? [flat("results", "", tabs)] : [];
    }
    const suggested = request.suggestedTabIds.flatMap((id) => placements.get(id)?.tab ?? []);
    const suggestedIds = new Set(suggested.map((tab) => tab.id));
    return [
      ...(suggested.length ? [flat("suggested", t("tabShare.suggested"), suggested)] : []),
      ...spaceTabs
        .map(({ space, groups }) => ({
          id: space.id,
          label: space.name,
          space,
          groups: withTotals(
            groups.map((group) => ({ ...group, tabs: group.tabs.filter((tab) => !suggestedIds.has(tab.id)) })),
          ),
          collapsible: space.id !== activeSpaceId,
          showsPlacement: false,
        }))
        .filter((section) => section.groups.length > 0),
    ];
  });

  // A folder counts its subfolders' tabs, and one left with none at all is dropped.
  function withTotals(groups: TabGroup[]): TabGroup[] {
    const byId = new Map(groups.map((group) => [group.id, { ...group, total: 0 }]));
    for (const group of groups) {
      for (const id of [group.id, ...group.ancestors]) byId.get(id)!.total += group.tabs.length;
    }
    return [...byId.values()].filter((group) => group.total > 0);
  }

  function groupShown(group: TabGroup): boolean {
    return group.collapsedAncestors.every((id) => expanded.has(id));
  }

  function groupOpen(group: TabGroup): boolean {
    return groupShown(group) && (!group.collapsed || expanded.has(group.id));
  }

  // What arrows, Enter and the Share button reach: collapsed Spaces and folders hide their cards.
  const visibleTabs = $derived(
    sections.flatMap((section) =>
      section.collapsible && !expanded.has(section.id)
        ? []
        : section.groups.flatMap((group) => (groupOpen(group) ? group.tabs : [])),
    ),
  );

  // The first card is picked by default, so Enter right away shares the likeliest tab.
  $effect(() => {
    if (!visibleTabs.some((tab) => tab.id === selectedId)) selectedId = visibleTabs[0]?.id ?? null;
  });

  $effect(() => {
    if (request) return;
    query = "";
    selectedId = null;
    expanded.clear();
  });

  // Present only when the page asked for sound.
  const audio = $derived(request?.audio ?? null);
  let systemAudioChoice = $state<boolean | null>(null);
  $effect(() => {
    if (!request) systemAudioChoice = null;
  });
  const systemAudioBlocked = $derived(audio?.system === "denied" || audio?.system === "unsupported");
  const systemAudioOn = $derived(!!audio && !systemAudioBlocked && (systemAudioChoice ?? audio.systemOn));
  const systemAudioNote = $derived(
    !audio || !request?.allowsSystem
      ? ""
      : systemAudioBlocked
        ? t(`tabShare.systemAudio.${audio.system}`)
        : systemAudioOn && audio.system === "undetermined"
          ? t("tabShare.systemAudio.undetermined")
          : "",
  );

  let listEl = $state<HTMLDivElement>();

  // Snapshots only for cards scrolled into view: a long tab list costs nothing past its first rows.
  const visibility = $derived.by(() => {
    if (!listEl) return null;
    return new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          const id = (entry.target as HTMLElement).dataset.shareTabId;
          if (entry.isIntersecting && id) requestTabShareThumbnail(id);
        }
      },
      // The modal's body is what scrolls.
      { root: listEl.parentElement, rootMargin: "80px" },
    );
  });
  $effect(() => {
    const observer = visibility;
    return () => observer?.disconnect();
  });

  function observe(node: HTMLElement) {
    visibility?.observe(node);
    return () => visibility?.unobserve(node);
  }

  function toggleSection(id: string) {
    if (!expanded.delete(id)) expanded.add(id);
  }

  // The nearest card in the arrow's direction, by on-screen position: rows differ in length
  // between sections, so an index step would land on the wrong card.
  function moveSelection(key: string) {
    if (!listEl) return;
    const cards = [...listEl.querySelectorAll<HTMLElement>("[data-share-tab-id]")];
    const current = cards.find((card) => card.dataset.shareTabId === selectedId);
    if (!current) return;
    const from = current.getBoundingClientRect();
    const [dx, dy] = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[key] ?? [0, 0];
    let best: HTMLElement | null = null;
    let bestScore = Infinity;
    for (const card of cards) {
      if (card === current) continue;
      const to = card.getBoundingClientRect();
      const along = (to.left - from.left) * dx + (to.top - from.top) * dy;
      if (along <= 1) continue;
      const across = dx ? Math.abs(to.top - from.top) : Math.abs(to.left - from.left);
      const score = along + across * 4;
      if (score < bestScore) {
        bestScore = score;
        best = card;
      }
    }
    if (!best) return;
    selectedId = best.dataset.shareTabId ?? selectedId;
    best.scrollIntoView({ block: "nearest" });
  }

  function share(tabId: string | null) {
    if (tabId) resolveTabShare("tab", tabId);
  }

  // Capture phase, ahead of the modal: arrows and Return pick a card even from the search field.
  function handleKeydown(e: KeyboardEvent) {
    if (e.key === "Enter" && !(e.target instanceof HTMLButtonElement)) {
      e.preventDefault();
      share(selectedId);
      return;
    }
    // Left and right stay with the search field's caret while it holds text.
    const inField = e.target instanceof HTMLInputElement && query !== "";
    if (e.key === "ArrowUp" || e.key === "ArrowDown" || ((e.key === "ArrowLeft" || e.key === "ArrowRight") && !inField)) {
      e.preventDefault();
      moveSelection(e.key);
    }
  }

  // Window teardown must not leave the page's getDisplayMedia promise hanging.
  onDestroy(() => resolveTabShare("cancel"));
</script>

<svelte:window onkeydowncapture={request ? handleKeydown : undefined} />

{#snippet sectionLabel(section: Section)}
  {#if section.space && isAgentsSpace(section.space.id)}
    {#await import("../sidebar/AgentMascot.svelte") then { default: AgentMascot }}<AgentMascot />{/await}
  {:else if section.space?.icon}
    <span class="space-icon" aria-hidden="true">{section.space.icon}</span>
  {/if}
  <span>{section.label}</span>
{/snippet}

{#snippet folderLabel(group: TabGroup)}
  <svg width="12" height="12" viewBox="0 0 14 14" fill="none" aria-hidden="true">
    <path d="M1.75 4.25c0-.83.67-1.5 1.5-1.5h2.3l1.2 1.3h4c.83 0 1.5.67 1.5 1.5v4.7c0 .83-.67 1.5-1.5 1.5h-7.5c-.83 0-1.5-.67-1.5-1.5z" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round" />
  </svg>
  {#if group.path.length > 1}
    <span class="parents">{group.path.slice(0, -1).join(" / ")} /</span>
  {/if}
  <span class="name">{group.path.at(-1)}</span>
  <span class="count">{group.total}</span>
{/snippet}

{#snippet chevron(open: boolean)}
  <svg class="chevron" class:open width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
    <path d="M3.5 2l3 3-3 3" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" />
  </svg>
{/snippet}

{#snippet card(tab: TabState, placement: string)}
  {@const thumbnail = getTabShareThumbnail(tab.id)}
  <button
    class="tab-share-card"
    class:selected={tab.id === selectedId}
    aria-pressed={tab.id === selectedId}
    data-share-tab-id={tab.id}
    {@attach observe}
    onclick={() => (selectedId = tab.id)}
    ondblclick={() => share(tab.id)}
  >
    <span class="tab-share-thumb">
      {#if thumbnail}
        <img src={thumbnail} alt="" draggable="false" />
      {:else}
        <SiteFavicon src={tab.faviconDataURL} title={tab.title} url={tab.url} size={24} radius={6} />
      {/if}
      {#if tab.isAudioPlaying}
        <span class="tab-share-audio">
          <svg width="10" height="10" viewBox="0 0 12 12" fill="none" aria-hidden="true">
            <path d="M2 4.5H3.5L6.5 2V10L3.5 7.5H2V4.5Z" fill="currentColor" />
            <path d="M8 4.5C8.83 5 8.83 7 8 7.5" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" />
          </svg>
          {t("tabShare.playing")}
        </span>
      {/if}
    </span>
    <span class="caption">
      <SiteFavicon src={tab.faviconDataURL} title={tab.title} url={tab.url} size={16} radius={4} />
      <span class="tab-share-card-title">{tabDisplayTitle(tab.title)}</span>
      {#if placement}<span class="tab-share-placement">{placement}</span>{/if}
    </span>
  </button>
{/snippet}

{#if request}
  <UiModal zone="tab-share-picker" width={780} scrolls oncancel={() => resolveTabShare("cancel")} ondefault={() => share(selectedId)}>
    {#snippet header(titleId)}
      <div class="head">
        {#if asker}<SiteFavicon src={asker.faviconDataURL} title={asker.title} url={asker.url} size={20} radius={4} />{/if}
        <h2 class="tab-share-title" id={titleId}>{t("tabShare.title", { origin: request.origin })}</h2>
        <button class="close" type="button" aria-label={t("common.cancel")} use:tooltip={t("common.cancel")} onclick={() => resolveTabShare("cancel")}>
          <svg width="16" height="16" viewBox="0 0 16 16" fill="none" aria-hidden="true"><path d="M4.5 4.5l7 7M11.5 4.5l-7 7" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" /></svg>
        </button>
      </div>
      <div class="bar">
        <label class="tab-share-search">
          <svg width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
            <circle cx="7" cy="7" r="4.75" stroke="currentColor" stroke-width="1.5" />
            <path d="M10.5 10.5 14 14" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" />
          </svg>
          <input type="search" placeholder={t("tabShare.search")} aria-label={t("tabShare.search")} bind:value={query} data-autofocus />
        </label>
        {#if request.allowsSystem}
          <span class="system">
            {#if audio}
              <label class="sound" class:disabled={systemAudioBlocked}>
                <input
                  type="checkbox"
                  checked={systemAudioOn}
                  disabled={systemAudioBlocked}
                  aria-describedby={systemAudioNote ? "tab-share-system-note" : undefined}
                  onchange={(event) => (systemAudioChoice = event.currentTarget.checked)}
                />
                {t("tabShare.shareAudio")}
              </label>
            {/if}
            <UiButton onclick={() => resolveTabShare("system", undefined, systemAudioOn)}>{t("tabShare.shareSystem")}</UiButton>
          </span>
        {/if}
      </div>
      {#if systemAudioNote}
        <p class="note" id="tab-share-system-note">{systemAudioNote}</p>
      {/if}
    {/snippet}

    <div class="list" bind:this={listEl}>
      {#each sections as section (section.id)}
        {@const open = !section.collapsible || expanded.has(section.id)}
        <section class="tab-share-section">
          {#if section.collapsible}
            <button class="tab-share-group toggle" aria-expanded={open} onclick={() => toggleSection(section.id)}>
              {@render chevron(open)}
              {@render sectionLabel(section)}
              <span class="count">{section.groups.reduce((sum, group) => sum + group.tabs.length, 0)}</span>
            </button>
          {:else if section.label}
            <h3 class="tab-share-group">
              {#if section.space}<span class="tab-share-current-space">{t("tabShare.currentSpace")},</span>{/if}
              {@render sectionLabel(section)}
            </h3>
          {/if}
          {#if open}
            {#each section.groups.filter(groupShown) as group (group.id)}
              {@const groupIsOpen = groupOpen(group)}
              {#if group.collapsed}
                <h4 class="tab-share-folder">
                  <button class="toggle" aria-expanded={groupIsOpen} onclick={() => toggleSection(group.id)}>
                    {@render chevron(groupIsOpen)}
                    {@render folderLabel(group)}
                  </button>
                </h4>
              {:else if group.path.length && group.tabs.length}
                <!-- An open folder holding only subfolders needs no heading: theirs carry its name. -->
                <h4 class="tab-share-folder">{@render folderLabel(group)}</h4>
              {/if}
              {#if groupIsOpen && group.tabs.length}
                <div class="tab-share-grid">
                  {#each group.tabs as tab (tab.id)}
                    {@render card(tab, section.showsPlacement ? placementLabel(tab.id) : "")}
                  {/each}
                </div>
              {/if}
            {/each}
          {/if}
        </section>
      {:else}
        <p class="empty">{t(query.trim() ? "tabShare.noMatch" : "tabShare.noTabs")}</p>
      {/each}
    </div>

    {#snippet leading()}<span class="hint">{t("tabShare.keyHint")}</span>{/snippet}
    {#snippet actions()}
      <UiButton variant="ghost" onclick={() => resolveTabShare("cancel")}>{t("common.cancel")}</UiButton>
      <UiButton variant="primary" disabled={!selectedId} onclick={() => share(selectedId)}>{t("tabShare.share")}</UiButton>
    {/snippet}
  </UiModal>
{/if}

<style>
  .head {
    display: flex;
    align-items: center;
    gap: var(--space-10);
    margin: -4px -4px 0 0;
  }

  .tab-share-title {
    flex: 1;
    min-width: 0;
    margin: 0;
    font-size: var(--font-size-lg);
    font-weight: var(--font-weight-semibold);
    line-height: 1.3;
    overflow-wrap: anywhere;
  }

  .close {
    display: grid;
    flex: none;
    place-items: center;
    width: 28px;
    height: 28px;
    padding: 0;
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-muted);
    cursor: pointer;
    transition: background-color var(--motion-duration-fast), color var(--motion-duration-fast);
  }

  .close:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .close:active {
    background: var(--bg-pressed);
  }

  .close:focus-visible {
    outline: var(--focus-outline);
    outline-offset: 1px;
  }

  .bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-12);
    margin-top: var(--space-16);
  }

  .tab-share-search {
    display: flex;
    align-items: center;
    gap: var(--space-8);
    width: 220px;
    max-width: 100%;
    height: var(--control-height-lg);
    padding: 0 var(--space-10);
    border-radius: var(--radius-sm);
    background: var(--bg-hover);
    box-shadow: inset 0 0 0 1px var(--separator);
    color: var(--text-muted);
    transition: box-shadow var(--motion-duration-fast);
  }

  .tab-share-search:hover {
    box-shadow: inset 0 0 0 1px var(--border);
  }

  .tab-share-search:focus-within {
    box-shadow: inset 0 0 0 1px var(--accent-ring), 0 0 0 3px var(--accent-tint-14);
  }

  .tab-share-search input {
    flex: 1;
    min-width: 0;
    padding: 0;
    border: none;
    outline: none;
    background: transparent;
    color: var(--text-primary);
    caret-color: var(--accent-ring);
    font-family: inherit;
    font-size: var(--font-size-md);
  }

  .tab-share-search input::placeholder {
    color: var(--text-muted);
  }

  .system {
    display: flex;
    align-items: center;
    gap: var(--space-12);
    margin-left: auto;
  }

  .sound {
    display: inline-flex;
    align-items: center;
    gap: var(--space-6);
    font-size: var(--font-size-sm);
    color: var(--text-secondary);
    cursor: pointer;
  }

  .sound.disabled {
    opacity: var(--disabled-opacity);
    cursor: default;
  }

  .sound input {
    display: grid;
    place-content: center;
    width: 14px;
    height: 14px;
    margin: 0;
    border-radius: var(--radius-xs);
    background: var(--bg-hover);
    box-shadow: inset 0 0 0 1px var(--border);
    appearance: none;
    cursor: inherit;
  }

  .sound input:checked {
    background: var(--accent);
    box-shadow: none;
  }

  .sound input:checked::after {
    content: "";
    width: 10px;
    height: 10px;
    background: var(--on-color);
    mask: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 10 10'%3E%3Cpath d='M2 5.2l2 2L8 3' fill='none' stroke='black' stroke-width='2' stroke-linecap='round' stroke-linejoin='round'/%3E%3C/svg%3E") center / contain no-repeat;
  }

  .sound input:focus-visible {
    outline: var(--focus-outline);
    outline-offset: 1px;
  }

  .note {
    margin: var(--space-8) 0 0;
    font-size: var(--font-size-xs);
    color: var(--text-muted);
  }

  /* A fixed height: searching or folding a Space never resizes the modal. */
  .list {
    display: flex;
    flex-direction: column;
    min-height: 420px;
  }

  .tab-share-section {
    display: flex;
    flex-direction: column;
  }

  .tab-share-group {
    display: flex;
    align-items: center;
    gap: var(--space-6);
    margin: var(--space-16) var(--space-6) var(--space-6);
    padding: 0;
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-medium);
    color: var(--text-muted);
  }

  .tab-share-section:first-child > .tab-share-group {
    margin-top: var(--space-2);
  }

  .tab-share-group.toggle {
    align-self: flex-start;
    border: none;
    border-radius: var(--radius-xs);
    background: transparent;
    font-family: inherit;
    text-align: left;
    cursor: pointer;
    transition: color var(--motion-duration-fast);
  }

  .tab-share-group.toggle:hover {
    color: var(--text-primary);
  }

  .count {
    font-weight: var(--font-weight-regular);
    font-variant-numeric: tabular-nums;
  }

  .space-icon {
    font-size: var(--font-size-sm);
  }

  .chevron {
    flex: none;
    transition: transform var(--motion-duration-normal) var(--motion-ease-spring);
  }

  .chevron.open {
    transform: rotate(90deg);
  }

  .tab-share-folder {
    display: flex;
    align-items: center;
    gap: var(--space-6);
    min-width: 0;
    margin: var(--space-8) var(--space-6) var(--space-6);
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-medium);
    color: var(--text-secondary);
  }

  .tab-share-folder svg {
    flex-shrink: 0;
    color: var(--text-muted);
  }

  .tab-share-folder .toggle {
    display: flex;
    align-items: center;
    gap: var(--space-6);
    min-width: 0;
    padding: 0;
    border: none;
    border-radius: var(--radius-xs);
    background: transparent;
    color: inherit;
    font: inherit;
    cursor: pointer;
  }

  /* A deep path gives way before the folder's own name does. */
  .tab-share-folder .parents {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-muted);
  }

  .tab-share-folder .name {
    flex-shrink: 0;
    max-width: 60%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .tab-share-folder .count {
    flex-shrink: 0;
    color: var(--text-muted);
  }

  .tab-share-grid {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: var(--space-4) var(--space-12);
  }

  .tab-share-card {
    display: flex;
    flex-direction: column;
    gap: var(--space-8);
    min-width: 0;
    padding: var(--space-6);
    border: none;
    border-radius: var(--radius-box);
    background: transparent;
    color: var(--text-primary);
    font-family: inherit;
    text-align: left;
    cursor: pointer;
    transition: background-color var(--motion-duration-fast);
  }

  .tab-share-card:hover {
    background: var(--bg-hover);
  }

  .tab-share-card:focus-visible {
    outline: none;
  }

  .tab-share-thumb {
    position: relative;
    display: flex;
    align-items: center;
    justify-content: center;
    aspect-ratio: 16 / 10;
    overflow: hidden;
    border-radius: var(--radius-md);
    background: var(--bg-tertiary);
    box-shadow: inset 0 0 0 1px var(--separator);
    transition: box-shadow var(--motion-duration-fast);
  }

  .tab-share-card.selected .tab-share-thumb,
  .tab-share-card:focus-visible .tab-share-thumb {
    box-shadow: 0 0 0 2px var(--accent-ring), 0 0 0 5px var(--accent-tint-14);
  }

  .tab-share-thumb img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    object-position: top;
  }

  .tab-share-audio {
    position: absolute;
    right: var(--space-6);
    bottom: var(--space-6);
    display: inline-flex;
    align-items: center;
    gap: var(--space-4);
    height: 18px;
    padding: 0 var(--space-6);
    border-radius: var(--radius-chip);
    background: color-mix(in srgb, black 55%, transparent);
    color: var(--on-color);
    font-size: var(--font-size-2xs);
    font-weight: var(--font-weight-medium);
  }

  .caption {
    display: flex;
    align-items: center;
    gap: var(--space-6);
    min-width: 0;
    padding: 0 var(--space-2);
  }

  .tab-share-card-title {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-medium);
  }

  .tab-share-placement {
    flex: 0 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--font-size-xs);
    color: var(--text-muted);
  }

  .empty {
    margin: 0;
    padding: var(--space-32) var(--space-12);
    font-size: var(--font-size-sm);
    color: var(--text-muted);
    text-align: center;
  }

  .hint {
    flex: 1;
    min-width: 0;
    font-size: var(--font-size-xs);
    color: var(--text-muted);
  }

  @media (prefers-reduced-motion: reduce) {
    .chevron {
      transition: none;
    }
  }
</style>
