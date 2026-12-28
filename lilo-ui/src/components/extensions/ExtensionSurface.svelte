<script lang="ts">
  import { on, postMessage } from "../../lib/bridge";
  import { dismissable } from "../../lib/actions/dismissable";
  import { t } from "../../lib/i18n/state.svelte";
  import { getExtensions } from "../../stores/extensions.svelte";
  import UiIconButton from "../ui/UiIconButton.svelte";

  const POPUP_MAX_WIDTH = 360;
  const POPUP_MAX_HEIGHT = 480;
  const ARROW_INSET = 18;

  let id = $state("");
  let panel = $state(false);
  let open = $state(false);
  let anchor = $state.raw<DOMRect>();
  const label = $derived(getExtensions().find((ext) => ext.id === id)?.name || t("extensions.addressBarMenu"));
  const close = () => postMessage("closeExtensionSurface");

  const popup = $derived.by(() => {
    if (panel || !id) return null;
    const width = Math.min(POPUP_MAX_WIDTH, window.innerWidth - 16);
    const height = Math.min(POPUP_MAX_HEIGHT, window.innerHeight - 16);
    const left = anchor
      ? Math.max(8, Math.min(anchor.right + 14 - width, window.innerWidth - width - 8))
      : Math.max(8, window.innerWidth - width - 8);
    const top = anchor
      ? Math.max(8, Math.min(anchor.bottom + 10, window.innerHeight - height - 8))
      : 8;
    const arrowX = anchor
      ? Math.max(ARROW_INSET, Math.min(anchor.left + anchor.width / 2 - left, width - ARROW_INSET))
      : width / 2;
    return { width, height, left, top, arrowX };
  });

  $effect(() => on("extensionSurfaceChanged", (data) => {
    const nextId = data.id ?? "";
    const nextPanel = !!data.panel;
    id = nextId;
    panel = nextPanel;
    open = false;
    if (!nextId || nextPanel) {
      anchor = undefined;
      return;
    }
    const pin = [...document.querySelectorAll<HTMLElement>("[data-extension-id]")].find((node) => node.dataset.extensionId === nextId);
    anchor = (pin ?? document.querySelector(".extension-menu-btn"))?.getBoundingClientRect();
    // Mount one frame closed so the popover springs in from its arrow.
    requestAnimationFrame(() => {
      if (id === nextId && !panel) open = true;
    });
  }));
</script>

{#if id}
  {#if !panel}
    <div
      class="popover-hit-shield"
      aria-hidden="true"
      onpointerdown={(e) => {
        e.preventDefault();
        e.stopPropagation();
        close();
      }}
    ></div>
  {/if}
  <section
    class="extension-surface float-surface"
    class:panel
    class:open
    class:anchored={!!anchor && !panel}
    aria-label={label}
    style:left={popup ? `${popup.left}px` : undefined}
    style:top={popup ? `${popup.top}px` : undefined}
    style:width={popup ? `${popup.width}px` : undefined}
    style:height={popup ? `${popup.height}px` : undefined}
    style:--arrow-x={popup ? `${popup.arrowX}px` : undefined}
    {@attach panel ? undefined : dismissable({ onDismiss: close, escape: true })}
  >
    <div class="extension-body">
      <header>
        <span>{label}</span>
        <UiIconButton label={t("common.close")} icon="close" size={24} onclick={close} />
      </header>
      <!-- svelte-ignore a11y_no_noninteractive_tabindex (Stitch routes focus to the hosted document.) -->
      <stitch-surface role="document" name="extension" aria-label={label} tabindex="0" onfocus={() => postMessage("focusExtensionSurface")}
        {@attach (node: HTMLElement) => node.focus({ preventScroll: true })}></stitch-surface>
    </div>
  </section>
{/if}

<style>
  .extension-surface {
    position: fixed;
    display: flex;
    flex-direction: column;
    pointer-events: auto;
    overflow: hidden;
    border-radius: var(--radius-md);
  }

  .extension-surface:not(.panel) {
    overflow: visible;
    border-radius: var(--radius-lg);
    z-index: var(--z-popover);
    opacity: 0;
    transform: translateY(-6px) scale(0.97);
    transform-origin: var(--arrow-x, 50%) 0;
    transition:
      opacity var(--motion-duration-fast) ease,
      transform var(--motion-duration-overlay) var(--motion-ease-spring);
  }

  .extension-surface:not(.panel).open {
    opacity: 1;
    transform: none;
  }

  /* Points at the extension button that opened the popup. */
  .extension-surface.anchored::before {
    content: "";
    position: absolute;
    top: -6px;
    left: calc(var(--arrow-x) - 6px);
    width: 12px;
    height: 12px;
    border-radius: var(--radius-2xs) 0 0;
    background: inherit;
    box-shadow: -1px -1px 0 var(--border);
    transform: rotate(45deg);
  }

  .extension-body {
    position: relative;
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
    overflow: hidden;
    border-radius: inherit;
  }

  .panel {
    inset: var(--chrome-content-top) var(--tabs-right) var(--chrome-content-bottom) auto;
    width: var(--side-panel-width);
  }

  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: var(--space-4) var(--space-8);
  }

  span {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  stitch-surface {
    flex: 1;
    min-height: 0;
  }

  @media (prefers-reduced-motion: reduce) {
    .extension-surface:not(.panel) {
      transform: none;
      transition: opacity var(--motion-duration-reduced) ease;
    }
  }
</style>
