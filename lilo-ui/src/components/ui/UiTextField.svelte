<script lang="ts">
  interface Props {
    value?: string;
    placeholder?: string;
    ariaLabel?: string;
    type?: "text" | "email" | "password" | "url";
    disabled?: boolean;
    /** The value is refused: a red ring until it changes. */
    error?: boolean;
    onchange?: (value: string) => void;
    /** Fires once the edit is done: on Enter or when the field loses focus. */
    oncommit?: (value: string) => void;
  }

  let {
    value = "",
    placeholder = "",
    ariaLabel,
    type = "text",
    disabled = false,
    error = false,
    onchange,
    oncommit,
  }: Props = $props();

  function handleInput(event: Event): void {
    value = event.currentTarget instanceof HTMLInputElement ? event.currentTarget.value : value;
    onchange?.(value);
  }
</script>

<input
  class="ui-text-field"
  {type}
  bind:value
  {placeholder}
  {disabled}
  class:error
  aria-invalid={error || undefined}
  aria-label={ariaLabel}
  oninput={handleInput}
  onchange={() => oncommit?.(value)}
/>

<style>
  .ui-text-field {
    width: 100%;
    height: var(--control-height-lg);
    box-sizing: border-box;
    padding: 0 var(--space-10);
    border: 0;
    border-radius: var(--radius-sm);
    background: var(--bg-hover);
    box-shadow: inset 0 0 0 1px var(--separator);
    color: var(--text-primary);
    caret-color: var(--accent-ring);
    font-family: inherit;
    font-size: var(--font-size-md);
    transition: box-shadow var(--transition-fast);
  }

  .ui-text-field::placeholder {
    color: var(--text-muted);
  }

  .ui-text-field:hover:not(:disabled) {
    box-shadow: inset 0 0 0 1px var(--border);
  }

  /* A field shows focus by its accent ring and halo, not the outline. */
  .ui-text-field:focus {
    outline: none;
    box-shadow:
      inset 0 0 0 1px var(--accent-ring),
      0 0 0 3px var(--accent-tint-14);
  }

  .ui-text-field.error {
    box-shadow:
      inset 0 0 0 1px var(--danger-text),
      0 0 0 3px color-mix(in srgb, var(--danger-text) 18%, transparent);
  }

  .ui-text-field:disabled {
    opacity: var(--disabled-opacity);
  }
</style>
