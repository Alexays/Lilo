<script lang="ts">
  import ExtensionSurface from "../extensions/ExtensionSurface.svelte";
  import Peek from "./Peek.svelte";
  import { t } from "../../lib/i18n/state.svelte";
  import { getTabDriver } from "../../stores/agents.svelte";
  import { getResponsiveMode } from "../../stores/responsiveMode.svelte";
  import { getDividers, getSplitPanes } from "../../stores/splitPanes.svelte";
  import { getActiveTab, getTabsById, tabDisplayTitle } from "../../stores/tabs.svelte";

  let { sidebarHidden }: { sidebarHidden: boolean } = $props();
  const panes = $derived(getSplitPanes());
  const single = [null];
  const device = $derived(getResponsiveMode());
</script>

<div class="chrome-content-overlay-root" style="overflow: hidden; pointer-events: auto"
  style:left={sidebarHidden ? "var(--chrome-content-left-hidden)" : undefined}>
  {#each panes.length ? panes : single as pane, i (i)}
    {@const tab = pane ? getTabsById().get(pane.tabId) : getActiveTab()}
    {@const driver = getTabDriver(tab?.id)}
    <div class="pane"
      class:split={!!pane}
      class:device={!pane && device.active}
      class:driven={!!driver}
      style:--device-width="{device.width}px"
      style:--device-height="{device.height}px"
      style:left={pane && `${pane.x * 100}%`}
      style:top={pane && `${pane.y * 100}%`}
      style:width={pane && `${pane.width * 100}%`}
      style:height={pane && `${pane.height * 100}%`}
    >
      <!-- Beside the page, never over it: the host copies a page anything covers, at each of its frames. -->
      {#if driver}<div class="driver">{t("tabItem.controlledBy", { name: driver })}</div>{/if}
      <stitch-surface name={i ? `pane${i}` : "page"} role={tab?.url ? "document" : undefined}
        aria-label={tab?.url ? tab.customTitle || tabDisplayTitle(tab.title) : undefined}
      ></stitch-surface>
    </div>
  {/each}
  {#if panes.length}
    {#await import("./SplitDivider.svelte") then divider}
      {#each getDividers() as cut, i (cut.before + ":" + cut.after)}
        <divider.default {cut} number={i + 1} />
      {/each}
    {/await}
    {#await import("./SplitPaneHandle.svelte") then handle}
      {#each panes as pane (pane.tabId)}
        <handle.default {pane} title={tabDisplayTitle(getTabsById().get(pane.tabId)?.title ?? "")} />
      {/each}
    {/await}
  {/if}
</div>
<ExtensionSurface />
<Peek />

<style>
  .pane {
    display: flex;
    flex-direction: column;
    height: 100%;
  }
  .pane > stitch-surface {
    flex: 1;
    min-height: 0;
  }
  .split {
    position: absolute;
    border: 1px solid var(--sidebar-bg);
  }
  /* The band above the page holds DeviceToolbar. */
  .device {
    position: absolute;
    inset: 52px 12px 12px;
    width: min(var(--device-width), 100% - 24px);
    height: min(var(--device-height), 100% - 64px);
    margin: 0 auto;
  }
  .driven {
    --driver-height: 22px;
    border: 2px solid var(--agents);
  }
  /* The page keeps the device's size inside the edge. */
  .device.driven {
    width: min(var(--device-width) + 4px, 100% - 24px);
    height: min(var(--device-height) + var(--driver-height) + 4px, 100% - 64px);
  }
  .driver {
    flex: none;
    height: var(--driver-height);
    padding: 0 10px;
    overflow: hidden;
    background: var(--agents);
    color: var(--on-color);
    font-size: var(--font-size-xs);
    font-weight: 600;
    line-height: calc(var(--driver-height) - 2px);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .split > stitch-surface:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -1px;
  }
</style>
