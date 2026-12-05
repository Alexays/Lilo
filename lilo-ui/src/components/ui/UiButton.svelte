<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon from "./Icon.svelte";
  import UiSpinner from "./UiSpinner.svelte";
  import type { IconName } from "./icons";

  interface Props {
    /** `danger` is tinted red and fills on hover; `danger-text` is plain red text, for Settings and detail pages. */
    variant?: "primary" | "secondary" | "ghost" | "danger" | "danger-text";
    /** `md` in modals, sheets and error pages; `sm` everywhere else. */
    size?: "sm" | "md";
    /** A 12 px glyph before the label. */
    icon?: IconName;
    /** The keys that run it, as a keycap after the label. */
    shortcut?: string;
    disabled?: boolean;
    /** Waiting on what the click started: a spinner, and no second click. */
    busy?: boolean;
    onclick?: (event: MouseEvent) => void;
    children?: Snippet;
  }

  let {
    variant = "secondary",
    size = "sm",
    icon,
    shortcut,
    disabled = false,
    busy = false,
    onclick,
    children,
  }: Props = $props();
</script>

<button
  class="ui-button {variant}"
  class:md={size === "md"}
  class:busy
  class:overlaid={busy && !icon}
  class:keyed={!!shortcut}
  type="button"
  disabled={disabled || busy}
  aria-busy={busy}
  {onclick}
>
  {#if busy && icon}
    <UiSpinner size={12} />
  {:else if icon}
    <Icon name={icon} size={12} />
  {/if}
  <span class="ui-button-label">{@render children?.()}</span>
  <!-- Without a leading glyph to take its place, the spinner stacks over the label: the width stays. -->
  {#if busy && !icon}<span class="ui-button-overlay"><UiSpinner size={12} /></span>{/if}
  {#if shortcut}<kbd class="keycap sm">{shortcut}</kbd>{/if}
</button>

<style>
  .ui-button {
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: var(--space-6);
    height: var(--control-height-sm);
    /* Clipping would let a flex row shrink it under its label: it only ever gives way to max-width. */
    flex-shrink: 0;
    max-width: 100%;
    padding: 0 var(--space-10);
    border: 0;
    border-radius: var(--radius-sm);
    background: var(--bg-hover);
    box-shadow: inset 0 0 0 1px var(--border);
    color: var(--text-primary);
    font-family: inherit;
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-medium);
    white-space: nowrap;
    cursor: pointer;
    transition:
      background var(--transition-fast),
      color var(--transition-fast),
      filter var(--transition-fast);
  }

  .ui-button.md {
    height: var(--control-height-md);
    padding: 0 var(--space-12);
    font-size: var(--font-size-md);
  }

  .ui-button.keyed {
    padding-right: var(--space-4);
  }

  .ui-button-label {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .ui-button:not(:disabled):hover {
    background: var(--bg-pressed);
  }

  .ui-button:not(:disabled):active {
    background: var(--bg-pressed);
    box-shadow:
      inset 0 0 0 1px var(--border),
      inset 0 1px 2px color-mix(in srgb, black 15%, transparent);
  }

  .ui-button.primary {
    --spinner-track: color-mix(in srgb, white 35%, transparent);
    --spinner-arc: white;
    background: var(--accent);
    box-shadow: inset 0 1px 0 color-mix(in srgb, white 18%, transparent), var(--elev-1);
    color: var(--accent-text);
  }

  .ui-button.primary:not(:disabled):hover {
    background: var(--accent);
    filter: brightness(1.08);
  }

  .ui-button.primary:not(:disabled):active {
    background: var(--accent);
    box-shadow: inset 0 1px 0 color-mix(in srgb, white 18%, transparent), var(--elev-1);
    filter: brightness(0.92);
  }

  .ui-button:is(.ghost, .danger-text) {
    background: transparent;
    box-shadow: none;
  }

  .ui-button.ghost {
    color: var(--text-secondary);
  }

  .ui-button.ghost:not(:disabled):hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .ui-button.danger-text {
    color: var(--danger-text);
  }

  .ui-button.danger-text:not(:disabled):hover {
    background: var(--bg-hover);
  }

  .ui-button:is(.ghost, .danger-text):not(:disabled):active {
    background: var(--bg-pressed);
    box-shadow: none;
  }

  .ui-button.danger {
    background: color-mix(in srgb, var(--danger) 14%, transparent);
    box-shadow: none;
    color: var(--danger-text);
  }

  .ui-button.danger:not(:disabled):is(:hover, :active) {
    --spinner-track: color-mix(in srgb, white 35%, transparent);
    --spinner-arc: white;
    background: var(--danger-hover);
    box-shadow: none;
    color: var(--on-color);
  }

  .ui-button.danger:not(:disabled):active {
    filter: brightness(0.92);
  }

  .ui-button:focus-visible {
    outline: var(--focus-outline);
    outline-offset: 1px;
  }

  .ui-button:disabled:not(.busy) {
    opacity: var(--disabled-opacity);
  }

  .ui-button:disabled {
    cursor: default;
  }

  /* Transparent rather than hidden, the label stays the button's accessible name; it gives way when the spinner shows. */
  .ui-button.overlaid .ui-button-label {
    animation: ui-button-label-out 0s 300ms both;
  }

  @keyframes ui-button-label-out {
    to {
      opacity: 0;
    }
  }

  .ui-button-overlay {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
  }
</style>
