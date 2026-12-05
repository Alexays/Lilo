<!-- A default button carrying the variants of its choice ("always", "for this site") in a menu
     attached to it, rather than as more buttons beside it. -->
<script lang="ts">
  import type { Snippet } from "svelte";
  import { dismissable } from "../../lib/actions/dismissable";
  import { menuKeys } from "../../lib/actions/menuKeys";
  import { portal } from "../../lib/actions/portal";
  import { popoverOut } from "../../lib/motion/restingTransitions";
  import Icon from "./Icon.svelte";

  interface Props {
    /** Names the chevron to VoiceOver ("More ways to answer"). */
    menuLabel: string;
    /** A variant's shortcut shows at the row's end, as a menu item's does. */
    variants: { label: string; shortcut?: string; onclick: () => void }[];
    disabled?: boolean;
    /** `md` in modals and sheets, as `UiButton`. */
    size?: "sm" | "md";
    onclick: () => void;
    children: Snippet;
  }

  let { menuLabel, variants, disabled = false, size = "sm", onclick, children }: Props = $props();

  const menuId = $props.id();
  const MARGIN = 8;
  let open = $state(false);
  let root: HTMLDivElement | undefined = $state();
  let chevron: HTMLButtonElement | undefined = $state();
  let menu: HTMLDivElement | undefined = $state();
  // Right-aligned under the button, or above it when there is no room below.
  let position = $state({ right: 0, top: 0, bottom: 0, up: false });

  function toggle(): void {
    if (!open && root) {
      const rect = root.getBoundingClientRect();
      position = {
        right: Math.max(MARGIN, window.innerWidth - rect.right),
        top: rect.bottom + 4,
        bottom: window.innerHeight - rect.top + 4,
        up: rect.bottom + 4 + 12 + variants.length * 26 > window.innerHeight - MARGIN,
      };
    }
    open = !open;
  }

  $effect(() => {
    menu?.querySelector<HTMLElement>("[role='menuitem']")?.focus();
  });

  function handleKeydown(event: KeyboardEvent): void {
    if (event.key !== "Escape") return;
    // The menu, not the drawer or card around it, takes this Escape.
    event.preventDefault();
    event.stopPropagation();
    open = false;
    chevron?.focus();
  }
</script>

<div class="ui-split-button" class:md={size === "md"} class:open bind:this={root}>
  <button type="button" class="main" {disabled} {onclick}>{@render children()}</button>
  <button
    type="button"
    class="chevron"
    data-split-menu={menuId}
    aria-label={menuLabel}
    aria-haspopup="menu"
    aria-expanded={open}
    aria-controls={open ? menuId : undefined}
    {disabled}
    bind:this={chevron}
    onclick={(event) => {
      event.stopPropagation();
      toggle();
    }}
  >
    <Icon name="chevronDown" size={10} stroke={2} />
  </button>
</div>

{#if open}
  <div
    id={menuId}
    class="ui-split-menu float-surface menu"
    out:popoverOut
    class:up={position.up}
    role="menu"
    tabindex="-1"
    aria-label={menuLabel}
    style:right="{position.right}px"
    style:top={position.up ? undefined : `${position.top}px`}
    style:bottom={position.up ? `${position.bottom}px` : undefined}
    bind:this={menu}
    use:portal
    onkeydown={handleKeydown}
    {@attach menuKeys}
    {@attach dismissable({ onDismiss: () => (open = false), ignore: `[data-split-menu="${menuId}"]`, returnFocus: chevron })}
  >
    {#each variants as variant (variant.label)}
      <button
        type="button"
        class="menu-item"
        role="menuitem"
        onclick={(event) => {
          event.stopPropagation();
          open = false;
          variant.onclick();
        }}
      >{variant.label}{#if variant.shortcut}<span class="menu-shortcut" aria-hidden="true">{variant.shortcut}</span>{/if}</button>
    {/each}
  </div>
{/if}

<style>
  /* Two primary segments a hairline apart: the surface shows through, no divider is drawn. */
  .ui-split-button {
    display: inline-flex;
    flex: none;
    gap: 1px;
    max-width: 100%;
    height: var(--control-height-sm);
  }

  .ui-split-button.md {
    height: var(--control-height-md);
  }

  .ui-split-button button {
    border: 0;
    background: var(--accent);
    box-shadow: inset 0 1px 0 color-mix(in srgb, white 18%, transparent), var(--elev-1);
    color: var(--accent-text);
    font-family: inherit;
    cursor: pointer;
    transition: filter var(--transition-fast);
  }

  .main {
    display: inline-flex;
    align-items: center;
    gap: var(--space-6);
    min-width: 0;
    padding: 0 var(--space-10);
    border-radius: var(--radius-sm) 0 0 var(--radius-sm);
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-medium);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .md .main {
    padding: 0 var(--space-12);
    font-size: var(--font-size-md);
  }

  .chevron {
    flex: none;
    display: grid;
    place-items: center;
    padding: 0 var(--space-6);
    border-radius: 0 var(--radius-sm) var(--radius-sm) 0;
  }

  .ui-split-button button:not(:disabled):hover {
    filter: brightness(1.08);
  }

  .ui-split-button button:not(:disabled):active,
  .ui-split-button.open .chevron {
    filter: brightness(0.92);
  }

  .ui-split-button button:focus-visible {
    outline: var(--focus-outline);
    outline-offset: 1px;
  }

  .ui-split-button button:disabled {
    cursor: default;
    opacity: var(--disabled-opacity);
  }

  .ui-split-menu {
    position: fixed;
    z-index: var(--z-popover);
    transform-origin: top right;
  }
</style>
