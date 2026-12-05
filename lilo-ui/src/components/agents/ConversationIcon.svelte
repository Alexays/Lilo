<!-- A conversation's mascot: it hops while the agent works, and a waiting or failed state is a badge on its
     corner, never in its place; the amber one arrives with one soft pop. -->
<script lang="ts">
  import { backOut } from "svelte/easing";
  import { fade, scale } from "svelte/transition";
  import MascotGlyph from "./MascotGlyph.svelte";
  import { prefersReducedMotion } from "../../lib/motion/reducedMotion";
  import { MOTION } from "../../lib/motion/timings";

  let {
    waiting,
    busy,
    failed,
    unread,
  }: { agentId?: string; waiting: boolean; busy: boolean; failed: boolean; unread: boolean } = $props();
</script>

<span class="icon">
  <MascotGlyph mood={waiting ? "waiting" : busy ? "working" : "idle"} />
  {#if waiting}
    <span
      class="badge attention"
      aria-hidden="true"
      in:scale={{ start: 0.3, duration: prefersReducedMotion() ? 0 : 360, easing: backOut }}
      out:fade={{ duration: prefersReducedMotion() ? 0 : MOTION.itemExitMs }}
    ></span>
  {:else if failed}
    <span class="badge failed" aria-hidden="true" transition:fade={{ duration: prefersReducedMotion() ? 0 : MOTION.itemExitMs }}></span>
  {:else if unread && !busy}
    <span class="badge unread" aria-hidden="true" transition:fade={{ duration: prefersReducedMotion() ? 0 : MOTION.itemExitMs }}></span>
  {/if}
</span>

<style>
  .icon {
    position: relative;
    flex: none;
    display: grid;
    width: 16px;
    height: 16px;
  }

  /* Ringed in the sidebar colour so it reads on any icon. */
  .badge {
    position: absolute;
    right: -3px;
    bottom: -3px;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    box-shadow: 0 0 0 2px var(--sidebar-bg);
  }

  .badge.attention {
    background: var(--attention);
  }

  .badge.failed {
    background: var(--danger);
  }

  .badge.unread {
    width: 6px;
    height: 6px;
    background: var(--text-secondary);
  }
</style>
