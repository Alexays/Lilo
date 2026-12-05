<script lang="ts" generics="Id extends string">
  import type { ComponentProps, Snippet } from "svelte";
  import PanelHeader from "./PanelHeader.svelte";
  import SettingsIcon from "../settings/SettingsIcon.svelte";
  import { tooltip } from "../../lib/tooltip";

  interface SectionNavSection {
    id: Id;
    label: string;
    icon?: ComponentProps<typeof SettingsIcon>["name"];
    /** Search hits or items in this section, or a running timer; shown at the row's end. */
    count?: number | string;
    /** Counts failures: the count turns red. */
    countDanger?: boolean;
    dimmed?: boolean;
    disabled?: boolean;
  }

  interface SectionNavGroup {
    id: string;
    /** Unlabelled groups are set apart by a separator instead. */
    label?: string;
    sections: SectionNavSection[];
  }

  interface Props {
    title: string;
    ariaLabel: string;
    groups: SectionNavGroup[];
    /** null while no row is current (search results). */
    activeId: Id | null;
    onSelect: (id: Id) => void;
    onclose: () => void;
    /** Rendered under the header, above the rows (the settings search). */
    toolbar?: Snippet;
    /** Icons only, each named by a tooltip: the toolbar and group labels step aside. */
    compact?: boolean;
  }

  let { title, ariaLabel, groups, activeId, onSelect, onclose, toolbar, compact = false }: Props = $props();
</script>

<div class="panel-shell section-nav-panel" class:compact>
  <PanelHeader {title} {onclose} />

  {#if toolbar && !compact}
    <div class="section-nav-toolbar">{@render toolbar()}</div>
  {/if}

  <nav class="section-nav" aria-label={ariaLabel}>
    {#each groups as group, index (group.id)}
      {#if group.label && !compact}
        <div class="section-nav-group-label">{group.label}</div>
      {:else if index > 0}
        <div class="section-nav-separator" role="separator"></div>
      {/if}
      <section class="section-nav-group" aria-label={group.label}>
        {#each group.sections as section (section.id)}
          <button
            class:active={section.id === activeId}
            class:dimmed={section.dimmed}
            class="section-nav-button"
            type="button"
            disabled={section.disabled}
            aria-current={section.id === activeId ? "page" : undefined}
            onclick={() => onSelect(section.id)}
            use:tooltip={{ text: section.label, placement: "right", disabled: !compact }}
          >
            {#if section.icon != null}
              <span class="section-nav-icon" aria-hidden="true">
                <SettingsIcon name={section.icon} />
              </span>
            {/if}
            <span class="section-nav-label">{section.label}</span>
            {#if section.count}
              <span class="section-nav-count" class:danger={section.countDanger}>{section.count}</span>
            {/if}
          </button>
        {/each}
      </section>
    {/each}
  </nav>
</div>

<style>
  .section-nav-panel {
    min-height: 0;
  }

  .section-nav-toolbar {
    padding: 0 var(--sidebar-right-pad, 8px) 10px 8px;
  }

  /* minmax(0, ...) so a long label ellipsizes instead of widening every row past the panel. */
  .section-nav {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    align-content: start;
    min-height: 0;
    overflow-y: auto;
    padding: 0 var(--sidebar-right-pad, 8px) 8px 8px;
  }

  .section-nav-group {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 1px;
  }

  .section-nav-group-label {
    padding: 14px 8px 4px;
    color: var(--text-muted);
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-medium);
  }

  .section-nav-separator {
    height: 1px;
    margin: 8px;
    background: var(--separator);
  }

  .section-nav-button {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    height: 30px;
    padding: 0 8px;
    border: 0;
    border-radius: var(--radius-md);
    background: transparent;
    color: var(--text-secondary);
    font-family: inherit;
    font-size: var(--font-size-md);
    font-weight: var(--font-weight-medium);
    text-align: left;
    cursor: pointer;
    transition:
      background var(--motion-duration-fast) var(--motion-ease-standard),
      box-shadow var(--motion-duration-fast) var(--motion-ease-standard),
      color var(--motion-duration-fast) var(--motion-ease-standard);
  }

  .section-nav-button:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .section-nav-button:active {
    background: var(--bg-pressed);
  }

  .section-nav-button.active {
    background: var(--bg-selected);
    box-shadow: var(--elev-1);
    color: var(--text-primary);
  }

  .section-nav-button.dimmed {
    color: var(--text-muted);
  }

  .section-nav-button:disabled {
    opacity: var(--disabled-opacity);
    cursor: default;
  }

  .section-nav-button:disabled:hover {
    background: transparent;
  }

  .section-nav-button:focus-visible {
    outline: var(--focus-outline);
    outline-offset: -2px;
  }

  .section-nav-icon {
    flex: none;
    display: grid;
    place-items: center;
    width: 16px;
    height: 16px;
    color: var(--text-muted);
  }

  .section-nav-button:hover .section-nav-icon,
  .section-nav-button.active .section-nav-icon {
    color: var(--text-primary);
  }

  .section-nav-label {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .section-nav-count {
    flex: none;
    color: var(--text-muted);
    font-size: var(--font-size-xs);
    font-weight: var(--font-weight-semibold);
    font-variant-numeric: tabular-nums;
  }

  .section-nav-count.danger {
    color: var(--danger-text);
  }

  .compact .section-nav {
    padding-inline: var(--space-8);
  }

  .compact .section-nav-button {
    justify-content: center;
    padding: 0;
  }

  .compact .section-nav-count {
    display: none;
  }

  /* Out of sight, still the button's name. */
  .compact .section-nav-label {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }
</style>
