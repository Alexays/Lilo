<script lang="ts">
  import ExtensionSurface from "../extensions/ExtensionSurface.svelte";
  import Peek from "./Peek.svelte";
  import { getSplitPanes } from "../../stores/splitPanes.svelte";

  let { sidebarHidden }: { sidebarHidden: boolean } = $props();
</script>

{#if getSplitPanes().length === 0}
  <div class="page-surface" class:sidebar-hidden={sidebarHidden}><stitch-surface name="page"></stitch-surface></div>
{/if}
<ExtensionSurface />
<Peek />

<style>
  .page-surface {
    position: fixed;
    inset: var(--chrome-content-top) var(--chrome-content-right) var(--chrome-content-bottom) var(--chrome-content-left-visible);
    border-radius: var(--radius-md);
    overflow: hidden;
    pointer-events: auto;
  }

  .sidebar-hidden {
    left: var(--chrome-content-left-hidden);
  }
</style>
