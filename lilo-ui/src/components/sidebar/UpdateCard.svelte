<!-- A downloaded update, fixed above the bottom bar: Restart installs it now, otherwise it installs on quit. -->
<script lang="ts">
  import { slide } from "svelte/transition";
  import { settingsActions } from "../../lib/bridge/actions";
  import { t } from "../../lib/i18n/state.svelte";
  import { prefersReducedMotion } from "../../lib/motion/reducedMotion";
  import { tooltip } from "../../lib/tooltip";
  import { getReadyUpdate, isRestartingForUpdate, restartForUpdate } from "../../stores/settings.svelte";
  import UiSpinner from "../ui/UiSpinner.svelte";

  const version = $derived(getReadyUpdate());
  const restarting = $derived(isRestartingForUpdate());
</script>

{#if version}
  <div class="update-dock" transition:slide={{ duration: prefersReducedMotion() ? 0 : 200 }}>
    <div class="update-card" class:restarting>
      <button
        class="update-main"
        aria-label={t("updateCard.restartLabel", { version })}
        disabled={restarting}
        onclick={restartForUpdate}
      >
        <span class="update-text">
          <span class="update-title">Lilo {version}</span>
          <span class="update-sub">{t(restarting ? "updateCard.restarting" : "updateCard.ready")}</span>
        </span>
        {#if restarting}
          <UiSpinner />
        {:else}
          <span class="update-go">
            <svg width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <path d="M13 8a5 5 0 1 1-1.5-3.55M13 2.5v3h-3" />
            </svg>
            {t("updateCard.restart")}
          </span>
        {/if}
      </button>
      {#if !restarting}
        <button
          class="update-close"
          aria-label={t("updateCard.later")}
          use:tooltip={t("updateCard.later")}
          onclick={() => settingsActions.dismissUpdate()}
        >
          <svg width="8" height="8" viewBox="0 0 8 8" aria-hidden="true">
            <path d="M1 1l6 6M7 1L1 7" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" />
          </svg>
        </button>
      {/if}
    </div>
  </div>
{/if}

<style>
  .update-dock {
    flex-shrink: 0;
    margin: 0 var(--sidebar-right-pad, 8px) 0 8px;
  }

  /* A tab strip opens it in a popover, whose padding keeps room for the close button. */
  :global(.strip-popover) .update-dock {
    margin: 0;
  }

  .update-card {
    position: relative;
    border-radius: var(--radius-md);
    background: var(--bg-selected);
    box-shadow: var(--elev-1);
    container-type: inline-size;
    animation: update-rise var(--motion-duration-normal) var(--motion-ease-spring) both;
  }

  /* One sweep of light as the card lands, and again on hover; never on a timer. */
  .update-main {
    position: relative;
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    padding: 10px 8px 10px 12px;
    border: none;
    border-radius: inherit;
    background: none;
    color: var(--text-primary);
    font-family: inherit;
    text-align: left;
    cursor: pointer;
    overflow: hidden;
  }

  .update-main::after {
    content: "";
    position: absolute;
    inset: 0;
    width: 40%;
    background: linear-gradient(90deg, transparent, color-mix(in srgb, white 10%, transparent), transparent);
    transform: translateX(-100%);
    animation: update-shine 1.2s var(--motion-ease-standard);
    pointer-events: none;
  }

  .update-card:not(.restarting):hover .update-main::after {
    animation: update-reshine 1.2s var(--motion-ease-standard);
  }

  .update-main:disabled {
    cursor: default;
  }

  .update-main:focus-visible {
    outline: var(--focus-outline);
    outline-offset: 1px;
  }

  .update-text {
    display: flex;
    flex-direction: column;
    gap: 2px;
    flex: 1;
    min-width: 0;
    font-size: var(--font-size-sm);
    white-space: nowrap;
  }

  .update-title {
    overflow: hidden;
    text-overflow: ellipsis;
    font-weight: var(--font-weight-semibold);
  }

  .update-sub {
    overflow: hidden;
    text-overflow: ellipsis;
    color: var(--text-muted);
  }

  .update-go {
    flex-shrink: 0;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: var(--control-height-sm);
    padding: 0 10px;
    border-radius: var(--radius-sm);
    background: var(--accent);
    color: var(--accent-text);
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-medium);
    box-shadow: var(--elev-1);
    transition: background var(--transition-fast);
  }

  .update-main:hover .update-go {
    background: var(--accent-hover);
  }

  .update-main:active .update-go {
    background: var(--accent);
    filter: brightness(0.94);
  }

  .update-close {
    position: absolute;
    top: -6px;
    right: -6px;
    display: grid;
    place-items: center;
    width: 18px;
    height: 18px;
    padding: 0;
    border: none;
    border-radius: 50%;
    background: var(--bg-tertiary);
    box-shadow: var(--elev-1);
    color: var(--text-secondary);
    opacity: 0;
    cursor: pointer;
    transition: opacity var(--transition-fast);
  }

  .update-card:hover .update-close,
  .update-close:focus-visible {
    opacity: 1;
  }

  .update-close:hover {
    color: var(--text-primary);
  }

  .update-close:focus-visible {
    outline: var(--focus-outline);
  }

  @keyframes update-rise {
    from {
      transform: translateY(8px);
      opacity: 0;
    }
  }

  @keyframes update-shine {
    to {
      transform: translateX(260%);
    }
  }

  @keyframes update-reshine {
    to {
      transform: translateX(260%);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .update-main::after {
      display: none;
    }
  }
</style>
