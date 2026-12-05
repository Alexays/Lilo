<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon from "./Icon.svelte";
  import UiListRow from "./UiListRow.svelte";

  interface Props {
    title: string;
    description?: string;
    /** Shown before the chevron: how many entries the page behind holds. */
    count?: number;
    icon?: Snippet;
    /** Set on a row that folds content open under it: the chevron then turns down while open. */
    expanded?: boolean;
    onclick: () => void;
  }

  let { title, description, count = 0, icon, expanded, onclick }: Props = $props();
</script>

<!-- A row that opens a page: the whole row is the button, ending with a chevron. -->
<button class="ui-link-row" type="button" aria-expanded={expanded} {onclick}>
  <UiListRow {title} {description} {icon}>
    {#snippet action()}
      {#if count > 0}<span class="ui-link-row-count">{count}</span>{/if}
      <span class="ui-link-row-chevron" class:open={expanded}><Icon name="chevronRight" size={12} /></span>
    {/snippet}
  </UiListRow>
</button>

<style>
  .ui-link-row {
    display: block;
    width: 100%;
    padding: 0;
    border: 0;
    border-radius: 0;
    background: transparent;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
    transition: background var(--transition-fast);
  }

  .ui-link-row:hover {
    background: var(--bg-hover);
  }

  .ui-link-row:active {
    background: var(--bg-pressed);
  }

  .ui-link-row:focus-visible {
    outline: var(--focus-outline);
    outline-offset: -2px;
  }

  .ui-link-row-count {
    color: var(--text-muted);
    font-size: var(--font-size-sm);
    font-variant-numeric: tabular-nums;
  }

  .ui-link-row-chevron {
    display: grid;
    color: var(--text-muted);
    transition: transform var(--motion-duration-normal) var(--motion-ease-spring);
  }

  .ui-link-row-chevron.open {
    transform: rotate(90deg);
  }

  @media (prefers-reduced-motion: reduce) {
    .ui-link-row-chevron {
      transition: none;
    }
  }
</style>
