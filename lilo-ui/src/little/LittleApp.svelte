<!-- A Little window's whole interface: the command bar as its start view, then the strip over the page it opened. -->
<script lang="ts">
  import { onMount } from "svelte";
  import CommandBar from "../components/commandbar/CommandBar.svelte";
  import Icon from "../components/ui/Icon.svelte";
    import { chromeActions, littleActions } from "../lib/bridge/actions";
  import { t } from "../lib/i18n/state.svelte";
  import { deriveSidebarThemeVariables } from "../lib/sidebarTheme";
  import { closeCommandBar, dockCommandBar, isCommandBarDocked } from "../stores/commandBar.svelte";
  import { getActiveUrlBarDrawer } from "../stores/urlBarDrawer.svelte";
  import LittleBar from "./LittleBar.svelte";
  import { getLittleState } from "./little.svelte";

  const little = $derived(getLittleState());
  // Its page is in no tab, as is its request.
  const request = $derived.by(() => {
    const drawer = getActiveUrlBarDrawer();
    return drawer?.kind === "sitePermission" ? drawer : null;
  });
  const colorScheme = window.matchMedia("(prefers-color-scheme: dark)");
  const contrast = window.matchMedia("(prefers-contrast: more)");
  let dark = $state(colorScheme.matches);
  let moreContrast = $state(contrast.matches);

  onMount(() => {
    // The command bar sits in the whole window, not beside a sidebar.
    for (const edge of ["left", "right", "top", "bottom"]) {
      document.documentElement.style.setProperty(`--chrome-content-${edge}`, "0px");
    }
    const follow = () => {
      dark = colorScheme.matches;
      moreContrast = contrast.matches;
    };
    colorScheme.addEventListener("change", follow);
    contrast.addEventListener("change", follow);
    return () => {
      colorScheme.removeEventListener("change", follow);
      contrast.removeEventListener("change", follow);
    };
  });

  // The Space's palette, as its sidebar wears it.
  $effect(() => {
    const variables = deriveSidebarThemeVariables(little.space.color || undefined, dark, false, moreContrast);
    for (const [name, value] of Object.entries(variables)) document.documentElement.style.setProperty(name, value);
  });

  // The start view is the bar in place; a page replaces it. The bar over the page (⌘L) closes back to the page.
  $effect(() => {
    if (little.mode === "start") dockCommandBar();
    else if (isCommandBarDocked()) closeCommandBar();
  });

  // Escape closes the window once nothing of the bar is left to leave: the bar takes its own first.
  function handleKeydown(event: KeyboardEvent) {
    if (event.key !== "Escape" || event.defaultPrevented || event.isComposing || little.mode !== "page" || request) return;
    event.preventDefault();
    littleActions.close();
  }

  function startDrag(event: PointerEvent) {
    if (event.button === 0) chromeActions.startWindowDrag();
  }
</script>

<svelte:window onkeydown={handleKeydown} />

<div class="little-app" class:start={little.mode === "start"}>
  {#if little.mode === "start"}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="drag" onpointerdown={startDrag}></div>
    <button type="button" class="close" title={t("common.close")} aria-label={t("common.close")} onclick={littleActions.close}>
      <Icon name="close" size={12} />
    </button>
  {:else}
    <LittleBar {little} />
    <div class="page">
      <stitch-surface name="page" role="document" aria-label={little.url}></stitch-surface>
    </div>
    {#if request}
      <div class="request float-surface">
        {#await import("../components/urlbar/PermissionRequestDrawer.svelte") then drawer}
          <drawer.default {request} />
        {/await}
      </div>
    {/if}
  {/if}
  <CommandBar
    onEscape={littleActions.close}
    copy={{ placeholder: t("little.placeholder"), empty: t("little.emptySubtitle") }}
  />
</div>

<style>
  .little-app :global(.command-bar-backdrop.docked) {
    --bar-top: 44px;
    padding-bottom: 16px;
  }
  .little-app :global(.docked .command-bar) {
    height: 320px;
  }

  .page {
    position: fixed;
    inset: 52px 8px 8px;
    overflow: hidden;
    border-radius: 10px;
  }

  .request {
    position: fixed;
    top: 58px;
    left: 16px;
    z-index: 30;
    box-sizing: border-box;
    width: min(320px, 100% - 32px);
    padding: 16px;
    border-radius: var(--radius-lg);
  }

  .drag {
    position: fixed;
    inset: 0 0 auto 0;
    z-index: 61;
    height: 44px;
  }

  .close {
    position: fixed;
    top: var(--space-8);
    right: var(--space-8);
    z-index: 62;
    display: grid;
    place-items: center;
    width: var(--control-height-md);
    height: var(--control-height-md);
    padding: 0;
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--sidebar-secondary, var(--text-secondary));
    cursor: pointer;
  }
  .close:hover { background: color-mix(in srgb, var(--sidebar-contrast) 10%, transparent); }
  .close:focus-visible { outline: var(--focus-outline); }
</style>
