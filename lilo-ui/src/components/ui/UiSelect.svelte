<script lang="ts">
  import Icon from "./Icon.svelte";

  interface UiSelectOption {
    value: string;
    label: string;
  }

  interface Props {
    value?: string;
    options: UiSelectOption[];
    ariaLabel?: string;
    disabled?: boolean;
    onchange?: (value: string) => void;
  }

  let {
    value = "",
    options,
    ariaLabel,
    disabled = false,
    onchange,
  }: Props = $props();

  function handleChange(event: Event): void {
    value = event.currentTarget instanceof HTMLSelectElement ? event.currentTarget.value : value;
    onchange?.(value);
  }
</script>

<!-- Block-level so a form field stretches it; a row action (flex: none) sizes it to the label. -->
<span class="ui-select" class:disabled>
  <select
    bind:value
    aria-label={ariaLabel}
    {disabled}
    onchange={handleChange}
  >
    {#each options as option (option.value)}
      <option value={option.value}>
        {option.label}
      </option>
    {/each}
  </select>
  <Icon name="chevronUpDown" size={12} />
</span>

<style>
  .ui-select {
    position: relative;
    display: grid;
    align-items: center;
    color: var(--text-muted);
  }

  .ui-select > :global(svg) {
    grid-area: 1 / 1;
    justify-self: end;
    margin-right: var(--space-6);
    pointer-events: none;
  }

  .ui-select select {
    grid-area: 1 / 1;
    width: 100%;
    height: var(--control-height-sm);
    appearance: none;
    border: 0;
    border-radius: var(--radius-sm);
    background: var(--bg-hover);
    box-shadow: inset 0 0 0 1px var(--border);
    color: var(--text-primary);
    font-family: inherit;
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-medium);
    padding: 0 var(--space-24) 0 var(--space-10);
    cursor: pointer;
    transition: background var(--transition-fast);
  }

  .ui-select select:hover:not(:disabled) {
    background: var(--bg-pressed);
  }

  .ui-select select:focus-visible {
    outline: var(--focus-outline);
    outline-offset: 1px;
  }

  .ui-select.disabled {
    opacity: var(--disabled-opacity);
  }

  .ui-select select:disabled {
    cursor: default;
  }
</style>
