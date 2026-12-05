<!-- The undo toast: what just went and a named way back, gone after its countdown, or a plain
     message with neither action nor countdown. With the full sidebar shown it docks above the
     bottom bar, in flow, so it never covers the page; otherwise it is a capsule at the bottom
     center of the page. Escape stays with the other overlays: it leaves on its action, its
     timeout, or the next toast. -->
<script lang="ts">
  import { fade, slide } from "svelte/transition";
  import { prefersReducedMotion } from "../../lib/motion/reducedMotion";
  import { shortcutKeys } from "../../stores/shortcutKeys.svelte";
  import { t } from "../../lib/i18n/state.svelte";
  import { isSidebarRail, isSidebarVisible } from "../../stores/ui.svelte";
  import { isVerticalLayout } from "../../stores/tabLayout.svelte";
  import { hasActivePanel } from "../../stores/panels.svelte";
  import {
    getUndoToast,
    pauseUndoToast,
    resumeUndoToast,
    undoTabClose,
    undoToastSubject,
  } from "../../stores/undoToast.svelte";

  // Mounted twice, in the sidebar and over the page: only the instance matching the layout shows.
  let { docked = false }: { docked?: boolean } = $props();

  // A side panel covers the sidebar's list, and the docked card with it.
  const sidebarHasRoom = $derived(isSidebarVisible() && isVerticalLayout() && !isSidebarRail() && !hasActivePanel());
  const toast = $derived(docked === sidebarHasRoom ? getUndoToast() : null);
  const message = $derived(toast?.label !== undefined && !toast.undo);
</script>

{#snippet card(seq: number)}
  <!-- Keyed so a replacement comes in again. -->
  {#key seq}
    {#if toast}
      <div
        class="undo-toast"
        class:docked
        class:message
        role="group"
        onmouseenter={pauseUndoToast}
        onmouseleave={resumeUndoToast}
        onfocusin={pauseUndoToast}
        onfocusout={resumeUndoToast}
        out:fade={{ duration: docked ? 0 : prefersReducedMotion() ? 150 : 120 }}
      >
        {#if message}
          <span class="undo-subject">{toast.label}</span>
        {:else}
          {@const keys = toast.archivedIds || toast.undo ? "" : shortcutKeys("tab.reopenClosed")}
          <span class="undo-subject">{undoToastSubject(toast)}</span>
          <button class="undo-action" type="button" onclick={undoTabClose}>
            {t(toast.undo ? "undoToast.undo" : "undoToast.reopen")}
            {#if keys && !docked}<kbd class="keycap sm" aria-hidden="true">{keys}</kbd>{/if}
          </button>
        {/if}
      </div>
    {/if}
  {/key}
{/snippet}

{#if docked}
  {#if toast}
    <!-- Opens its room from the bottom bar: the list above shrinks instead of being covered. -->
    <div class="undo-dock" transition:slide={{ duration: prefersReducedMotion() ? 0 : 200 }}>
      {@render card(toast.seq)}
    </div>
  {/if}
{:else}
  <div class="undo-area" class:sidebar-hidden={!isSidebarVisible()}>
    {#if toast}
      {@render card(toast.seq)}
    {/if}
  </div>
{/if}

<style>
  .undo-area {
    position: fixed;
    left: var(--chrome-content-left-visible);
    right: var(--chrome-content-right);
    bottom: calc(var(--chrome-content-bottom) + 20px);
    /* One cell: a replacement rises in over the one fading out. */
    display: grid;
    justify-items: center;
    padding: 0 24px;
    pointer-events: none;
    z-index: var(--z-popover);
  }

  .undo-area.sidebar-hidden {
    left: var(--chrome-content-left-hidden);
  }

  /* Sits over the bottom bar's empty top padding (and above its z-index 18): stacked on it, the
     two paddings left a hole between the card and the Space tiles. */
  .undo-dock {
    position: relative;
    z-index: 19;
    flex-shrink: 0;
    margin-bottom: -8px;
    padding: 0 var(--sidebar-right-pad, 8px) 0 8px;
  }

  .undo-toast {
    grid-area: 1 / 1;
    display: flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
    height: 36px;
    padding: 0 6px 0 14px;
    border-radius: var(--radius-chip);
    background: var(--float-surface);
    color: var(--float-text);
    box-shadow: var(--elev-2);
    font-size: var(--font-size-md);
    font-weight: var(--font-weight-medium);
    pointer-events: auto;
    animation: undo-rise var(--motion-duration-normal) var(--motion-ease-spring) both;
  }

  /* In the sidebar it is one of its cards, drawn like the media card next to it. */
  .undo-toast.docked {
    gap: 8px;
    max-width: none;
    height: 34px;
    padding: 4px 4px 4px 10px;
    box-sizing: border-box;
    border-radius: var(--radius-sm);
    background: var(--text-primary-tint-10);
    color: var(--text-primary);
    box-shadow: none;
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-regular);
  }

  @keyframes undo-rise {
    from {
      transform: translateY(8px);
      opacity: 0;
    }
  }

  .undo-subject {
    flex: 1;
    min-width: 0;
    max-width: 340px;
    margin-right: 6px;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  /* A message is a sentence or a path to read whole: it wraps rather than being cut. */
  .undo-toast.message {
    height: auto;
    min-height: 36px;
    padding: 8px 14px;
  }

  .undo-toast.message .undo-subject {
    max-width: 420px;
    margin-right: 0;
  }

  .docked .undo-subject {
    max-width: none;
  }

  .undo-toast.docked.message {
    min-height: 34px;
    padding: 8px 10px;
  }

  .message .undo-subject {
    white-space: normal;
    overflow-wrap: anywhere;
  }

  .undo-action {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 8px;
    height: 26px;
    padding: 0 10px;
    border: 0;
    border-radius: var(--radius-chip);
    background: transparent;
    color: var(--accent-ink);
    font-family: inherit;
    font-size: var(--font-size-md);
    font-weight: var(--font-weight-medium);
    cursor: pointer;
    transition: background var(--motion-duration-fast) var(--motion-ease-standard);
  }

  .undo-action:hover {
    background: var(--bg-hover);
  }

  .undo-action:focus-visible {
    outline: var(--focus-outline);
    outline-offset: 1px;
  }

  .docked .undo-action {
    border-radius: var(--radius-sm);
    color: var(--text-primary);
    font-size: var(--font-size-sm);
  }

  @media (prefers-reduced-motion: reduce) {
    .undo-toast {
      animation: undo-fade var(--motion-duration-reduced) ease both !important;
    }
  }

  @keyframes undo-fade {
    from {
      opacity: 0;
    }
  }
</style>
