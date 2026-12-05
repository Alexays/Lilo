<!-- A glyph alone, named by its tooltip: the label (and shortcut) shows on hover and is the accessible name. -->
<script lang="ts">
  import type { Snippet } from "svelte";
  import type { HTMLButtonAttributes } from "svelte/elements";
  import { tooltip } from "../../lib/tooltip";
  import Icon from "./Icon.svelte";
  import type { IconName } from "./icons";

  interface Props extends Omit<HTMLButtonAttributes, "children"> {
    label: string;
    shortcut?: string;
    /** 28 in headers and toolbars, 24 in cards and popovers, 22 inside a field, 20 to close a row. */
    size?: 20 | 22 | 24 | 28;
    icon?: IconName;
    /** A glyph `icons.ts` lacks, drawn at the size's icon size. */
    children?: Snippet;
    /** `danger` hangs up; `off` is a muted mic or camera, its glyph slashed. */
    tone?: "danger" | "off";
    element?: HTMLButtonElement;
  }

  let { label, shortcut, size = 28, icon, children, tone, element = $bindable(), ...rest }: Props = $props();
</script>

<button
  {...rest}
  bind:this={element}
  class="ui-icon-button {tone ?? ''} {rest.class ?? ''}"
  type="button"
  style:--size="{size}px"
  aria-label={label}
  use:tooltip={{ text: label, shortcut }}
>
  {#if icon}<Icon name={icon} size={size === 28 ? 16 : size === 20 ? 10 : 14} />{:else}{@render children?.()}{/if}
</button>

<style>
  .ui-icon-button {
    flex: none;
    display: grid;
    place-items: center;
    width: var(--size);
    height: var(--size);
    padding: 0;
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-muted);
    cursor: pointer;
    transition:
      background var(--transition-fast),
      color var(--transition-fast);
  }

  .ui-icon-button:not(:disabled):hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .ui-icon-button:not(:disabled):active,
  .ui-icon-button[aria-expanded="true"],
  .ui-icon-button[aria-pressed="true"] {
    background: var(--bg-pressed);
    color: var(--text-primary);
  }

  .ui-icon-button.off,
  .ui-icon-button.off:not(:disabled):is(:hover, :active) {
    color: var(--danger-text);
  }

  .ui-icon-button.danger {
    background: color-mix(in srgb, var(--danger) 14%, transparent);
    color: var(--danger-text);
  }

  .ui-icon-button.danger:not(:disabled):is(:hover, :active) {
    background: var(--danger-hover);
    color: var(--on-color);
  }

  .ui-icon-button:focus-visible {
    outline: var(--focus-outline);
    outline-offset: 1px;
  }

  .ui-icon-button:disabled {
    opacity: var(--disabled-opacity);
    cursor: default;
  }
</style>
