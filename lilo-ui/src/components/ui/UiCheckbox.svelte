<!-- A native checkbox or radio in Lilo's skin. Wrap it in a <label> with its text: the label is the hit target. -->
<script lang="ts">
  import type { HTMLInputAttributes } from "svelte/elements";

  interface Props extends Omit<HTMLInputAttributes, "type"> {
    type?: "checkbox" | "radio";
    /** Some of what it stands for is on: a bar instead of the check. */
    indeterminate?: boolean;
  }

  let { type = "checkbox", indeterminate = false, ...rest }: Props = $props();
</script>

<input
  {...rest}
  {type}
  class="ui-checkbox {rest.class ?? ''}"
  {@attach (node: HTMLInputElement) => {
    node.indeterminate = indeterminate;
  }}
/>

<style>
  .ui-checkbox {
    flex: none;
    appearance: none;
    width: 14px;
    height: 14px;
    margin: 0;
    border-radius: var(--radius-xs);
    background: var(--bg-hover) center / 10px 10px no-repeat;
    box-shadow: inset 0 0 0 1px var(--border);
    cursor: pointer;
    transition:
      background-color var(--transition-fast),
      box-shadow var(--transition-fast);
  }

  .ui-checkbox[type="radio"] {
    border-radius: var(--radius-chip);
  }

  .ui-checkbox:checked,
  .ui-checkbox:indeterminate {
    background-color: var(--accent);
    box-shadow: none;
  }

  .ui-checkbox[type="checkbox"]:checked {
    background-image: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 10 10'%3E%3Cpath d='M2 5.25l2 2 4-4.5' fill='none' stroke='white' stroke-width='2' stroke-linecap='round' stroke-linejoin='round'/%3E%3C/svg%3E");
  }

  .ui-checkbox[type="checkbox"]:indeterminate {
    background-image: linear-gradient(var(--on-color), var(--on-color));
    background-size: 8px 2px;
  }

  .ui-checkbox[type="radio"]:checked {
    background-image: radial-gradient(circle, var(--on-color) 2.5px, transparent 3px);
    background-size: 100% 100%;
  }

  .ui-checkbox:focus-visible {
    outline: var(--focus-outline);
    outline-offset: 1px;
  }

  .ui-checkbox:disabled {
    opacity: var(--disabled-opacity);
    cursor: default;
  }
</style>
