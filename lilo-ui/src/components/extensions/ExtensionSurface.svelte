<script lang="ts">
  import { on, postMessage } from "../../lib/bridge";
  import { dismissable } from "../../lib/actions/dismissable";
  import { t } from "../../lib/i18n/state.svelte";
  import { getExtensions } from "../../stores/extensions.svelte";
  import UiIconButton from "../ui/UiIconButton.svelte";

  let id = $state("");
  let panel = $state(false);
  let anchor = $state.raw<DOMRect>();
  const label = $derived(getExtensions().find((ext) => ext.id === id)?.name || t("extensions.addressBarMenu"));
  const close = () => postMessage("closeExtensionSurface");

  $effect(() => on("extensionSurfaceChanged", (data) => {
    id = data.id ?? "";
    panel = !!data.panel;
    if (!id || panel) return;
    const pin = [...document.querySelectorAll<HTMLElement>("[data-extension-id]")].find((node) => node.dataset.extensionId === id);
    anchor = (pin ?? document.querySelector(".extension-menu-btn"))?.getBoundingClientRect();
  }));
</script>

{#if id}
  <section class="extension-surface float-surface" class:panel aria-label={label}
    style:--x="{anchor?.right ?? 0}px" style:--y="{anchor?.bottom ?? 0}px"
    {@attach panel ? undefined : dismissable({ onDismiss: close, escape: true })}>
    <header>
      <span>{label}</span>
      <UiIconButton label={t("common.close")} icon="close" size={24} onclick={close} />
    </header>
    <!-- svelte-ignore a11y_no_noninteractive_tabindex (Stitch routes focus to the hosted document.) -->
    <stitch-surface role="document" name="extension" aria-label={label} tabindex="0" onfocus={() => postMessage("focusExtensionSurface")}
      {@attach (node: HTMLElement) => node.focus({ preventScroll: true })}></stitch-surface>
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
    --width: min(360px, 100vw - 16px);
    --height: min(480px, 100vh - 16px);
    width: var(--width);
    height: var(--height);
    left: clamp(8px, var(--x) - var(--width), 100vw - var(--width) - 8px);
    top: clamp(8px, var(--y) + 6px, 100vh - var(--height) - 8px);
    z-index: 65;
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
</style>
