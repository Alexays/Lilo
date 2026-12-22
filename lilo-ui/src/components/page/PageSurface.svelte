<script lang="ts">
  import ExtensionSurface from "../extensions/ExtensionSurface.svelte";
  import Peek from "./Peek.svelte";
  import SplitDivider from "./SplitDivider.svelte";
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
    <stitch-surface name={i ? `pane${i}` : "page"} role={tab?.url ? "document" : undefined}
      aria-label={tab?.url ? tab.customTitle || tabDisplayTitle(tab.title) : undefined}
      class:split={!!pane}
      class:device={!pane && device.active}
      style:--device-width="{device.width}px"
      style:--device-height="{device.height}px"
      style:left={pane && `${pane.x * 100}%`}
      style:top={pane && `${pane.y * 100}%`}
      style:width={pane && `${pane.width * 100}%`}
      style:height={pane && `${pane.height * 100}%`}
    ></stitch-surface>
  {/each}
  {#each getDividers() as cut, i (cut.before + ":" + cut.after)}
    <SplitDivider {cut} number={i + 1} />
  {/each}
  {#if panes.length}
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
  .split {
    position: absolute;
    box-sizing: border-box;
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
  .split:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
</style>
