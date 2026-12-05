<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon from "./Icon.svelte";

  interface Props {
    label: string;
    /** A 14px visual before the label: a favicon, a file icon. */
    icon?: Snippet;
    /** Names the remove button for assistive tech. */
    removeLabel: string;
    onremove: () => void;
  }

  let { label, icon, removeLabel, onremove }: Props = $props();
</script>

<!-- A removable value, like the extension page's site chips. -->
<span class="ui-chip">
  {@render icon?.()}
  {label}
  <button class="ui-chip-remove" type="button" aria-label={removeLabel} onclick={onremove}>
    <Icon name="close" size={10} />
  </button>
</span>

<style>
  .ui-chip {
    display: inline-flex;
    align-items: center;
    gap: var(--space-4);
    min-height: 22px;
    padding: 0 var(--space-4) 0 var(--space-8);
    border-radius: var(--radius-sm);
    background: var(--bg-hover);
    color: var(--text-primary);
    font-size: var(--font-size-sm);
    overflow-wrap: anywhere;
  }

  .ui-chip-remove {
    display: inline-grid;
    place-items: center;
    flex: none;
    width: 16px;
    height: 16px;
    padding: 0;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--text-muted);
    cursor: pointer;
  }

  .ui-chip-remove:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .ui-chip-remove:active {
    background: var(--bg-pressed);
  }

  .ui-chip-remove:focus-visible {
    outline: var(--focus-outline);
    outline-offset: 1px;
  }
</style>
