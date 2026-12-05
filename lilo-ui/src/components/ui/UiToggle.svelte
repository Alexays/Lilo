<script lang="ts">
  interface Props {
    checked?: boolean;
    disabled?: boolean;
    ariaLabel: string;
    onchange?: (checked: boolean) => void;
  }

  let {
    checked = false,
    disabled = false,
    ariaLabel,
    onchange,
  }: Props = $props();

  function handleChange(event: Event): void {
    checked = event.currentTarget instanceof HTMLInputElement ? event.currentTarget.checked : checked;
    onchange?.(checked);
  }
</script>

<label class="ui-toggle" class:disabled>
  <input
    type="checkbox"
    bind:checked
    {disabled}
    aria-label={ariaLabel}
    onchange={handleChange}
  />
  <span class="ui-toggle-track"></span>
</label>

<style>
  .ui-toggle {
    position: relative;
    display: inline-block;
    flex: none;
    width: 32px;
    height: 19px;
    cursor: pointer;
  }

  .ui-toggle input {
    position: absolute;
    opacity: 0;
    width: 0;
    height: 0;
  }

  .ui-toggle-track {
    position: absolute;
    inset: 0;
    border-radius: var(--radius-chip);
    background: var(--bg-pressed);
    box-shadow: inset 0 0 0 1px var(--separator);
    transition:
      background var(--motion-duration-normal) var(--motion-ease-spring),
      box-shadow var(--motion-duration-normal) var(--motion-ease-spring);
  }

  .ui-toggle-track::after {
    content: "";
    position: absolute;
    top: 2px;
    left: 2px;
    width: 15px;
    height: 15px;
    border-radius: var(--radius-chip);
    background: var(--on-color);
    box-shadow: var(--elev-1);
    transition: transform var(--motion-duration-normal) var(--motion-ease-spring);
  }

  .ui-toggle input:checked + .ui-toggle-track {
    background: var(--accent);
    box-shadow: none;
  }

  .ui-toggle input:checked + .ui-toggle-track::after {
    transform: translateX(13px);
  }

  .ui-toggle input:focus-visible + .ui-toggle-track {
    outline: var(--focus-outline);
    outline-offset: 1px;
  }

  .ui-toggle.disabled {
    cursor: default;
  }

  .ui-toggle input:disabled + .ui-toggle-track {
    opacity: var(--disabled-opacity);
  }
</style>
