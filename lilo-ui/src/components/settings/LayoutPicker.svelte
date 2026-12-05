<script lang="ts">
  import { t } from "../../lib/i18n/state.svelte";
  import type { TabPosition } from "../../lib/bridge";
  import { getAddressPlacement, getTabPosition, setTabPosition } from "../../stores/tabLayout.svelte";
  import { getActiveSpace } from "../../stores/spaces.svelte";

  // Where the tabs go, each choice drawn as a small window with the address where it is now.
  const POSITIONS: TabPosition[] = ["left", "right", "top", "bottom"];
  const selected = $derived(getTabPosition());
  const address = $derived(getAddressPlacement());

  function handleKeydown(event: KeyboardEvent): void {
    const step = event.key === "ArrowRight" || event.key === "ArrowDown" ? 1 : event.key === "ArrowLeft" || event.key === "ArrowUp" ? -1 : 0;
    if (step === 0) return;
    event.preventDefault();
    const next = POSITIONS[(POSITIONS.indexOf(selected) + step + POSITIONS.length) % POSITIONS.length];
    setTabPosition(next);
    (event.currentTarget as HTMLElement).querySelectorAll<HTMLButtonElement>("button")[POSITIONS.indexOf(next)]?.focus();
  }
</script>

<div
  class="options"
  style:--space-color={getActiveSpace()?.color}
  role="radiogroup"
  tabindex="-1"
  aria-label={t("settings.items.tabPosition.title")}
  onkeydown={handleKeydown}
>
  {#each POSITIONS as option (option)}
    <button
      class="option"
      class:on={selected === option}
      role="radio"
      aria-checked={selected === option}
      tabindex={selected === option ? 0 : -1}
      onclick={() => setTabPosition(option)}
    >
      <span class="shot {option}" aria-hidden="true">
        <span class="tabs">
          {#if address === "tabs"}<span class="url"></span>{/if}
        </span>
        <span class="page">
          {#if address === "page"}<span class="url"></span>{/if}
        </span>
      </span>
      {t(`settings.tabPosition.${option}`)}
    </button>
  {/each}
</div>

<style>
  .options {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 20px;
    padding-top: 16px;
  }

  .option {
    display: grid;
    justify-items: center;
    gap: 8px;
    padding: 0;
    border: 0;
    background: transparent;
    color: var(--text-secondary);
    font: inherit;
    font-size: var(--font-size-sm);
    cursor: pointer;
  }

  .option.on {
    color: var(--text-primary);
    font-weight: var(--font-weight-medium);
  }

  /* A window: the tabs on their edge, the page in the rest. */
  .shot {
    position: relative;
    width: 96px;
    height: 60px;
    overflow: hidden;
    border-radius: var(--radius-md);
    box-shadow: inset 0 0 0 1px var(--border);
    transition: box-shadow var(--motion-duration-fast);
    /* The window as it looks: the active Space's color around the page. */
    background: color-mix(in srgb, var(--space-color, var(--accent)) 16%, var(--bg-hover));
  }

  .option:hover .shot {
    box-shadow: inset 0 0 0 1px var(--border), 0 0 0 4px var(--bg-hover);
  }

  .option.on .shot {
    box-shadow: 0 0 0 2px var(--accent-ring), 0 0 0 5px var(--accent-tint-14);
  }

  .option:focus-visible {
    outline: none;
  }

  .option:focus-visible .shot {
    outline: var(--focus-outline);
    outline-offset: 6px;
  }

  .tabs,
  .page {
    position: absolute;
    border-radius: var(--radius-2xs);
  }

  /* Faded by its color, not its opacity, which would fade the address drawn in it too. */
  .tabs {
    background: color-mix(in srgb, var(--text-muted) 55%, transparent);
  }

  .option.on .tabs {
    background: var(--space-color, var(--accent));
  }

  .page {
    background: var(--bg-primary);
  }

  .url {
    position: absolute;
    height: 4px;
    border-radius: var(--radius-2xs);
    background: var(--text-muted);
    opacity: 0.7;
  }

  /* In the sidebar's top corner, centered in a strip, or at the top of the page. */
  .left .tabs .url,
  .right .tabs .url { left: 3px; right: 3px; top: 3px; }
  .top .tabs .url,
  .bottom .tabs .url { left: 30%; right: 30%; top: calc(50% - 2px); }
  .page .url { left: 25%; right: 25%; top: 3px; }

  .left .tabs { left: 4px; top: 4px; bottom: 4px; width: 22%; }
  .left .page { left: calc(22% + 8px); top: 4px; right: 4px; bottom: 4px; }
  .right .tabs { right: 4px; top: 4px; bottom: 4px; width: 22%; }
  .right .page { left: 4px; top: 12%; right: calc(22% + 8px); bottom: 4px; }
  .top .tabs { left: 4px; right: 4px; top: 4px; height: 14%; }
  .top .page { left: 4px; right: 4px; top: calc(14% + 8px); bottom: 4px; }
  .bottom .tabs { left: 8px; right: 8px; bottom: 4px; height: 14%; }
  .bottom .page { left: 4px; right: 4px; top: 10%; bottom: calc(14% + 8px); }
</style>
