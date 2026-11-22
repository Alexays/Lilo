<script lang="ts">
  import { getSplitPanes } from "../../stores/splitPanes.svelte";

  let { sidebarHidden }: { sidebarHidden: boolean } = $props();
</script>

<!-- The host embeds the active Stitch tab's page in the element by its name; a split shows its panes natively. The
     wrapper rounds it: a stitch-surface's own radius does not clip what it shows. -->
{#if getSplitPanes().length === 0}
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
