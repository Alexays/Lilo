<script lang="ts">
  import { t } from "../../lib/i18n/state.svelte";
  import Icon from "./Icon.svelte";

  interface Props {
    value?: string;
    placeholder?: string;
    ariaLabel?: string;
    /** The keys that focus it, shown at its end while it is empty. */
    shortcut?: string;
    onchange?: (value: string) => void;
  }

  let {
    value = "",
    placeholder,
    ariaLabel,
    shortcut,
    onchange,
  }: Props = $props();

  function handleInput(event: Event): void {
    value = event.currentTarget instanceof HTMLInputElement ? event.currentTarget.value : value;
    onchange?.(value);
  }

  function clearSearch(): void {
    value = "";
    onchange?.(value);
  }

  // Esc clears a query, then leaves the field; that second one still reaches the screen around it.
  function handleKeydown(event: KeyboardEvent): void {
    if (event.key !== "Escape") return;
    if (value) {
      event.preventDefault();
      event.stopPropagation();
      clearSearch();
    } else if (event.currentTarget instanceof HTMLInputElement) {
      event.currentTarget.blur();
    }
  }
</script>

<label class="ui-search-field">
  <Icon name="search" size={14} />
  <input
    type="search"
    bind:value
    placeholder={placeholder ?? t("common.search")}
    aria-label={ariaLabel ?? t("common.search")}
    oninput={handleInput}
    onkeydown={handleKeydown}
  />
  {#if value}
    <button class="ui-search-field-clear" type="button" aria-label={t("common.clearSearch")} onclick={clearSearch}>
      <Icon name="close" size={10} stroke={1.5} />
    </button>
  {:else if shortcut}
    <kbd class="keycap sm" aria-hidden="true">{shortcut}</kbd>
  {/if}
</label>

<style>
  .ui-search-field {
    display: flex;
    align-items: center;
    gap: var(--space-8);
    width: 100%;
    height: var(--control-height-lg);
    box-sizing: border-box;
    padding: 0 var(--space-8) 0 var(--space-10);
    border-radius: var(--radius-sm);
    background: var(--bg-hover);
    box-shadow: inset 0 0 0 1px var(--separator);
    color: var(--text-muted);
    cursor: text;
    transition: box-shadow var(--transition-fast);
  }

  .ui-search-field:hover {
    box-shadow: inset 0 0 0 1px var(--border);
  }

  .ui-search-field:focus-within {
    box-shadow:
      inset 0 0 0 1px var(--accent-ring),
      0 0 0 3px var(--accent-tint-14);
  }

  .ui-search-field input {
    flex: 1;
    min-width: 0;
    height: 100%;
    appearance: none;
    border: 0;
    outline: 0;
    background: transparent;
    color: var(--text-primary);
    caret-color: var(--accent-ring);
    font-family: inherit;
    font-size: var(--font-size-md);
    padding: 0;
    text-overflow: ellipsis;
  }

  .ui-search-field input::-webkit-search-cancel-button {
    appearance: none;
    display: none;
  }

  .ui-search-field input::placeholder {
    color: var(--text-muted);
  }

  .ui-search-field-clear {
    flex: none;
    display: grid;
    place-items: center;
    width: 16px;
    height: 16px;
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

  .ui-search-field-clear:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .ui-search-field-clear:active {
    background: var(--bg-pressed);
  }

  .ui-search-field-clear:focus-visible {
    outline: var(--focus-outline);
    outline-offset: 1px;
  }
</style>
