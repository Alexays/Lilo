<script lang="ts">
  import ExtensionSurface from "../extensions/ExtensionSurface.svelte";
  import Peek from "./Peek.svelte";
  import { getSplitPanes } from "../../stores/splitPanes.svelte";
  import { getActiveTab, tabDisplayTitle } from "../../stores/tabs.svelte";

  const tab = $derived(getActiveTab());
  let { sidebarHidden }: { sidebarHidden: boolean } = $props();
</script>

{#if getSplitPanes().length === 0}
  <div class="chrome-content-overlay-root" style="overflow: hidden; pointer-events: auto"
    style:left={sidebarHidden ? "var(--chrome-content-left-hidden)" : undefined}>
    <stitch-surface name="page" role={tab?.url ? "document" : undefined}
      aria-label={tab?.url ? tab.customTitle || tabDisplayTitle(tab.title) : undefined}></stitch-surface>
  </div>
{/if}
<ExtensionSurface />
<Peek />
