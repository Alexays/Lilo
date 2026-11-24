<script lang="ts">
  import { getSplitPanes, stitchPage } from "../../stores/splitPanes.svelte";

  let { sidebarHidden }: { sidebarHidden: boolean } = $props();
</script>

<!-- The host embeds the active Stitch tab's page in the element by its name. A split's panes and a tab shown in its own
     view are native, under the interface: the element would take their points. The wrapper rounds it: a
     stitch-surface's own radius does not clip what it shows. -->
{#if getSplitPanes().length === 0 && !stitchPage.native}
  <div class="page-surface" class:sidebar-hidden={sidebarHidden}><stitch-surface name="page"></stitch-surface></div>
{/if}

<style>
  .page-surface {
    position: fixed;
    left: var(--chrome-content-left-visible);
    right: var(--chrome-content-right);
    top: var(--chrome-content-top);
    bottom: var(--chrome-content-bottom);
    border-radius: var(--radius-md);
    overflow: hidden;
    pointer-events: auto;
  }

  stitch-surface {
    display: block;
    height: 100%;
  }

  .sidebar-hidden {
    left: var(--chrome-content-left-hidden);
  }
</style>
