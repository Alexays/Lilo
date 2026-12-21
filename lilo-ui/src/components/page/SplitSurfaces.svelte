<script lang="ts">
  import { tabActions } from "../../lib/bridge/actions";
  import { getSplitPanes } from "../../stores/splitPanes.svelte";
  import { getActiveTabId, getTabsById, tabDisplayTitle } from "../../stores/tabs.svelte";
</script>

{#each getSplitPanes() as pane, i (i)}
  {@const tab = getTabsById().get(pane.tabId)}
  <stitch-surface
    name={i ? `pane${i}` : "page"}
    role="document"
    tabindex="0"
    aria-label={tab && (tab.customTitle || tabDisplayTitle(tab.title))}
    onfocus={() => { if (pane.tabId !== getActiveTabId()) tabActions.switchTo(pane.tabId); }}
    style:left={`${pane.x * 100}%`}
    style:top={`${pane.y * 100}%`}
    style:width={`${pane.width * 100}%`}
    style:height={`${pane.height * 100}%`}
  ></stitch-surface>
{/each}

<style>
  stitch-surface {
    position: absolute;
    box-sizing: border-box;
    border: 1px solid var(--sidebar-bg);
  }
  stitch-surface:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
</style>
