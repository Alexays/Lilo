<!-- The recent tabs switcher: a row of tiles centered on the page area. The keyboard stays with native (the page
     keeps focus), so the selection is announced through a live region. -->
<script lang="ts">
  import { faviconOf } from "../../stores/sidebar.svelte";
  import SiteFavicon from "../ui/SiteFavicon.svelte";
  import type { BridgeRecentTab } from "../../lib/bridge/protocol";
  import { t } from "../../lib/i18n/state.svelte";
  import { terminalTitle } from "../../lib/terminalTitle";
  import { isSidebarVisible } from "../../stores/ui.svelte";
  import { tabDisplayTitle } from "../../stores/tabs.svelte";
  import {
    closeTabSwitcher,
    formatAgo,
    getSwitcherOpenedAt,
    getSwitcherSelection,
    getSwitcherTabs,
    isTabSwitcherVisible,
    selectSwitcherTab,
  } from "../../stores/tabSwitcher.svelte";

  const tabs = $derived(getSwitcherTabs());
  const selected = $derived(getSwitcherSelection());
  const visible = $derived(isTabSwitcherVisible());
  let list: HTMLDivElement | undefined = $state();
  // Where the pointer was last seen over the panel: only a moving pointer selects, so a panel opening under a resting
  // one keeps the keyboard's selection.
  let lastPointer = "";

  function title(tab: BridgeRecentTab): string {
    return tab.kind === "terminal" ? terminalTitle(tab) || tab.title : tabDisplayTitle(tab.title);
  }

  function detail(tab: BridgeRecentTab, index: number): string {
    let when = "";
    if (index === 0) {
      when = t("tabSwitcher.current");
    } else if (tab.kind === "terminal") {
      when = t("tabSwitcher.terminal");
    } else if (tab.leftAt > 0) {
      when = formatAgo(getSwitcherOpenedAt() - tab.leftAt);
    }
    return when ? `${tab.spaceName} · ${when}` : tab.spaceName;
  }

  const announcement = $derived(
    visible && tabs[selected] ? t("tabSwitcher.selected", { title: title(tabs[selected]), detail: detail(tabs[selected], selected) }) : "",
  );

  $effect(() => {
    if (!visible) {
      lastPointer = "";
      return;
    }
    list?.querySelector(`[data-index="${selected}"]`)?.scrollIntoView({ block: "nearest", inline: "nearest" });
  });
</script>

{#if visible}
  <div class="tab-switcher-area" class:sidebar-hidden={!isSidebarVisible()}>
    <div class="tab-switcher float-surface">
      <div class="tab-switcher-head" aria-hidden="true">
        <span class="tab-switcher-title">{t("tabSwitcher.title")}</span>
        <span class="tab-switcher-hint">{t("tabSwitcher.hint")}</span>
      </div>
      <div
        class="tab-switcher-list"
        role="listbox"
        aria-label={t("tabSwitcher.title")}
        aria-activedescendant={`tab-switcher-row-${selected}`}
        tabindex="-1"
        bind:this={list}
      >
        {#each tabs as tab, index (tab.id)}
          <button
            type="button"
            role="option"
            id={`tab-switcher-row-${index}`}
            class="tab-switcher-card"
            class:selected={index === selected}
            aria-selected={index === selected}
            aria-label={t("tabSwitcher.selected", { title: title(tab), detail: detail(tab, index) })}
            tabindex="-1"
            data-index={index}
            data-tab-id={tab.id}
            onpointermove={(event) => {
              const at = `${event.clientX},${event.clientY}`;
              if (lastPointer && at !== lastPointer) selectSwitcherTab(index);
              lastPointer = at;
            }}
            onclick={() => closeTabSwitcher(index)}
          >
            <span class="tab-switcher-well" aria-hidden="true">
              {#if tab.kind === "terminal"}
                <span class="terminal-tile">
                  <svg width="18" height="18" viewBox="0 0 16 16" fill="none">
                    <path d="m3.5 4.5 3.5 3.5-3.5 3.5" />
                    <path d="M8.5 11.5h4" />
                  </svg>
                </span>
              {:else}
                <SiteFavicon src={faviconOf(tab)} title={tab.title} url={tab.url} size={32} radius={8} />
              {/if}
            </span>
            <span class="tab-switcher-name" aria-hidden="true">
              {#if tab.kind !== "terminal"}<SiteFavicon src={faviconOf(tab)} title={tab.title} url={tab.url} size={16} radius={4} />{/if}
              <span class="tab-switcher-label">{title(tab)}</span>
            </span>
            <span class="tab-switcher-detail" aria-hidden="true">{detail(tab, index)}</span>
          </button>
        {/each}
      </div>
    </div>
  </div>
{/if}
<div class="tab-switcher-live" role="status" aria-live="polite">{announcement}</div>

<style>
  .tab-switcher-area {
    position: fixed;
    inset: var(--chrome-content-top) var(--chrome-content-right) var(--chrome-content-bottom) var(--chrome-content-left-visible);
    display: grid;
    place-items: center;
    padding: 24px;
    background: var(--backdrop-dim);
    pointer-events: none;
    z-index: var(--z-popover);
    animation: tab-switcher-fade var(--motion-duration-fast) var(--motion-ease-standard) both;
  }

  .tab-switcher-area.sidebar-hidden {
    left: var(--chrome-content-left-hidden);
  }

  .tab-switcher {
    display: flex;
    flex-direction: column;
    min-width: 0;
    max-width: min(1034px, 100%);
    padding: 14px;
    border-radius: var(--radius-xl);
    box-shadow: var(--elev-3);
    pointer-events: auto;
    overflow: hidden;
    animation: pop-in var(--motion-duration-overlay) var(--motion-ease-spring) both;
  }

  .tab-switcher-head {
    display: flex;
    align-items: baseline;
    gap: 12px;
    padding: 0 4px 12px;
  }

  .tab-switcher-title {
    flex: 1;
    color: var(--text-primary);
    font-size: var(--font-size-md);
    font-weight: var(--font-weight-semibold);
  }

  .tab-switcher-hint {
    color: var(--text-muted);
    font-size: var(--font-size-sm);
  }

  .tab-switcher-list {
    display: flex;
    gap: 10px;
    overflow-x: auto;
    scrollbar-width: none;
  }

  .tab-switcher-card {
    display: flex;
    flex: none;
    flex-direction: column;
    width: 192px;
    padding: 8px;
    border: 0;
    border-radius: var(--radius-box);
    background: transparent;
    color: var(--text-primary);
    font-family: inherit;
    text-align: left;
    cursor: pointer;
    transition: background var(--motion-duration-fast) var(--motion-ease-standard), box-shadow var(--motion-duration-fast) var(--motion-ease-standard);
  }

  .tab-switcher-card.selected {
    background: var(--accent-tint-14);
    box-shadow: inset 0 0 0 1.5px var(--accent-ring);
  }

  /* No page thumbnail reaches the chrome: the site's icon stands in, on the card's well. */
  .tab-switcher-well {
    display: grid;
    place-items: center;
    width: 176px;
    height: 108px;
    border-radius: var(--radius-md);
    background: var(--bg-tertiary);
    box-shadow: inset 0 0 0 1px var(--separator);
  }

  .tab-switcher-name {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    margin-top: 8px;
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-medium);
  }

  .tab-switcher-label,
  .tab-switcher-detail {
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  .tab-switcher-detail {
    margin-top: 2px;
    padding-left: 22px;
    color: var(--text-muted);
    font-size: var(--font-size-xs);
    font-variant-numeric: tabular-nums;
  }

  /* TabItem's terminal tile, at the well's size. */
  .terminal-tile {
    width: 32px;
    height: 32px;
    border-radius: var(--radius-sm);
    display: grid;
    place-items: center;
    background: var(--terminal-tile-bg);
    box-shadow: inset 0 0 0 1px var(--terminal-tile-border);
  }

  .terminal-tile path {
    stroke: var(--terminal-tile-accent);
    stroke-width: 1.8;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  .tab-switcher-live {
    position: fixed;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }

  @media (prefers-reduced-motion: reduce) {
    .tab-switcher {
      animation: tab-switcher-fade var(--motion-duration-reduced) ease both !important;
    }
  }

  @keyframes tab-switcher-fade {
    from {
      opacity: 0;
    }
  }
</style>
