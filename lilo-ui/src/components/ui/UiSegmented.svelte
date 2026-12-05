<script lang="ts">
  import { tooltip } from "../../lib/tooltip";

  interface Option {
    value: string;
    label: string;
    /** SVG path (16x16 box) shown in place of the label when compact. */
    icon?: string;
  }

  interface Props {
    value: string;
    options: Option[];
    ariaLabel: string;
    onchange: (value: string) => void;
    /** Too narrow for the labels: options with an icon show it, their label as a tooltip. */
    compact?: boolean;
    disabled?: boolean;
  }

  let { value, options, ariaLabel, onchange, compact = false, disabled = false }: Props = $props();

  let track: HTMLDivElement;
  // The selected segment's box, which the thumb slides to; it snaps into place on first paint.
  let thumb = $state({ x: 0, width: 0 });
  let settled = $state(false);

  $effect(() => {
    const index = options.findIndex((option) => option.value === value);
    const measure = () => {
      const button = track.querySelectorAll<HTMLButtonElement>("button")[index];
      thumb = button ? { x: button.offsetLeft, width: button.offsetWidth } : { x: 0, width: 0 };
    };
    measure();
    // A label that changes width (language, compact) moves the segments under the thumb.
    const observer = new ResizeObserver(measure);
    observer.observe(track);
    const frame = requestAnimationFrame(() => (settled = true));
    return () => {
      observer.disconnect();
      cancelAnimationFrame(frame);
    };
  });

  function handleKeydown(event: KeyboardEvent): void {
    const step = event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0;
    if (step === 0) return;
    event.preventDefault();
    const index = options.findIndex((option) => option.value === value);
    const next = options[(index + step + options.length) % options.length];
    onchange(next.value);
    const buttons = (event.currentTarget as HTMLElement).querySelectorAll<HTMLButtonElement>("button");
    buttons[options.indexOf(next)]?.focus();
  }
</script>

<div class="ui-segmented" role="radiogroup" aria-label={ariaLabel} tabindex="-1" bind:this={track} onkeydown={handleKeydown}>
  {#if thumb.width > 0}
    <span class="thumb" class:settled aria-hidden="true" style:translate="{thumb.x}px 0" style:width="{thumb.width}px"></span>
  {/if}
  {#each options as option (option.value)}
    <button
      type="button"
      role="radio"
      aria-checked={option.value === value}
      tabindex={option.value === value ? 0 : -1}
      class:active={option.value === value}
      class:compact={compact && option.icon}
      {disabled}
      aria-label={compact && option.icon ? option.label : undefined}
      use:tooltip={{ text: option.label, disabled: !(compact && option.icon) }}
      onclick={() => onchange(option.value)}
    >
      {#if compact && option.icon}
        <svg width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d={option.icon} /></svg>
      {:else}
        {option.label}
      {/if}
    </button>
  {/each}
</div>

<style>
  .ui-segmented {
    position: relative;
    display: inline-flex;
    flex: none;
    padding: var(--space-2);
    border-radius: var(--radius-sm);
    background: var(--bg-hover);
    box-shadow: inset 0 0 0 1px var(--separator);
  }

  .thumb {
    position: absolute;
    top: var(--space-2);
    left: 0;
    height: calc(var(--control-height-sm) - 2 * var(--space-2));
    border-radius: var(--radius-xs);
    background: var(--bg-elevated);
    box-shadow: var(--elev-1);
  }

  .thumb.settled {
    transition:
      translate var(--motion-duration-normal) var(--motion-ease-spring),
      width var(--motion-duration-normal) var(--motion-ease-spring);
  }

  .ui-segmented button {
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: var(--space-6);
    height: calc(var(--control-height-sm) - 2 * var(--space-2));
    padding: 0 var(--space-10);
    border: 0;
    border-radius: var(--radius-xs);
    background: transparent;
    color: var(--text-secondary);
    font-family: inherit;
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-medium);
    white-space: nowrap;
    cursor: pointer;
    transition: color var(--transition-fast);
  }

  .ui-segmented button.compact {
    padding: 0 var(--space-8);
  }

  .ui-segmented button:not(:disabled):hover,
  .ui-segmented button.active {
    color: var(--text-primary);
  }

  .ui-segmented button:disabled {
    opacity: var(--disabled-opacity);
    cursor: default;
  }

  .ui-segmented button:focus-visible {
    outline: var(--focus-outline);
    outline-offset: 1px;
  }
</style>
