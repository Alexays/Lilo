<!-- A screen's commands behind one "..." button: a destructive one comes last, under a separator, in red. -->
<script lang="ts">
  import { dismissable } from "../../lib/actions/dismissable";
  import { menuKeys } from "../../lib/actions/menuKeys";
  import { portal } from "../../lib/actions/portal";
  import { popoverOut } from "../../lib/motion/restingTransitions";
  import UiIconButton from "./UiIconButton.svelte";

  interface Props {
    label: string;
    items: { label: string; onclick: () => void; shortcut?: string; danger?: boolean; disabled?: boolean }[];
  }

  let { label, items }: Props = $props();

  const menuId = $props.id();
  const GAP = 4;
  let open = $state(false);
  let button: HTMLButtonElement | undefined = $state();
  let menu: HTMLDivElement | undefined = $state();
  // Right-aligned under the button, or above it when the rows would not fit below.
  let position = $state({ right: 0, top: 0, bottom: 0, up: false });

  function toggle(): void {
    if (!open && button) {
      const rect = button.getBoundingClientRect();
      const height = 12 + items.length * 26 + (items.some((item) => item.danger) ? 9 : 0);
      position = {
        right: Math.max(8, window.innerWidth - rect.right),
        top: rect.bottom + GAP,
        bottom: window.innerHeight - rect.top + GAP,
        up: rect.bottom + GAP + height > window.innerHeight - 8 && rect.top - GAP - height > 8,
      };
    }
    open = !open;
  }

  $effect(() => {
    menu?.querySelector<HTMLElement>("[role='menuitem']:not(:disabled)")?.focus();
  });

  function handleKeydown(event: KeyboardEvent): void {
    if (event.key !== "Escape") return;
    // The menu, not the screen around it, takes this Escape.
    event.preventDefault();
    event.stopPropagation();
    open = false;
    button?.focus();
  }
</script>

<UiIconButton
  {label}
  data-more-menu={menuId}
  aria-haspopup="menu"
  aria-expanded={open}
  aria-controls={open ? menuId : undefined}
  bind:element={button}
  onclick={toggle}
>
  <svg width="16" height="16" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true">
    <circle cx="3.5" cy="8" r="1.25" /><circle cx="8" cy="8" r="1.25" /><circle cx="12.5" cy="8" r="1.25" />
  </svg>
</UiIconButton>

{#if open}
  <div
    id={menuId}
    class="ui-more-menu float-surface menu"
    class:up={position.up}
    out:popoverOut
    role="menu"
    tabindex="-1"
    aria-label={label}
    style:right="{position.right}px"
    style:top={position.up ? undefined : `${position.top}px`}
    style:bottom={position.up ? `${position.bottom}px` : undefined}
    bind:this={menu}
    use:portal
    onkeydown={handleKeydown}
    {@attach menuKeys}
    {@attach dismissable({ onDismiss: () => (open = false), ignore: `[data-more-menu="${menuId}"]`, returnFocus: button })}
  >
    {#each items as item (item.label)}
      {#if item.danger}<div class="menu-separator" role="separator"></div>{/if}
      <button
        type="button"
        class="menu-item"
        class:danger={item.danger}
        role="menuitem"
        disabled={item.disabled}
        onclick={() => {
          open = false;
          item.onclick();
        }}
      >{item.label}{#if item.shortcut}<span class="menu-shortcut" aria-hidden="true">{item.shortcut}</span>{/if}</button>
    {/each}
  </div>
{/if}

<style>
  .ui-more-menu {
    position: fixed;
    z-index: var(--z-popover);
    transform-origin: top right;
  }

  .ui-more-menu.up {
    transform-origin: bottom right;
  }
</style>
