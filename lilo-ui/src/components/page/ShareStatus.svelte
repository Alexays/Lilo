<!-- While a call shares a tab: the shared page wears a ring and a capsule to stop it; another page offers to take its place. -->
<script lang="ts">
  import { tabShareActions } from "../../lib/bridge/actions";
  import { t } from "../../lib/i18n/state.svelte";
  import { getCallCardTab } from "../../stores/media.svelte";
  import { getActiveTab, getTabsById, tabDisplayTitle } from "../../stores/tabs.svelte";
  import { isSidebarVisible } from "../../stores/ui.svelte";

  const call = $derived(getCallCardTab());
  const share = $derived(call?.share?.tabId ? call.share : null);
  const shown = $derived(getActiveTab());
  const isShared = $derived(!!share && shown?.id === share.tabId);
  // The call's own page and terminals show nothing; a share the engine runs cannot move.
  const canTakeOver = $derived(
    !!share && !share.fixed && !!shown?.url && shown.kind !== "terminal" && shown.id !== call?.id && shown.id !== share.tabId,
  );
  const callHost = $derived.by(() => {
    try {
      return call ? new URL(getTabsById(call.spaceId).get(call.id)?.url ?? "").hostname : "";
    } catch {
      return "";
    }
  });
</script>

{#if share && (isShared || canTakeOver)}
  <div class="share-status chrome-content-overlay-root" class:shared={isShared} class:sidebar-hidden={!isSidebarVisible()}>
    <div class="capsule" role="status">
      {#if isShared}
        <span class="dot" aria-hidden="true"></span>
        <span class="text">{callHost ? t("tabShare.sharedWith", { host: callHost }) : t("mediaCard.sharing", { title: tabDisplayTitle(share.title ?? "") })}</span>
        <button class="stop" type="button" aria-label={t("mediaCard.stopSharing")} onclick={() => tabShareActions.stop(share.token)}>{t("tabShare.stop")}</button>
      {:else if shown}
        {@const tabId = shown.id}
        <span class="text muted">{t("tabShare.youreSharing", { title: tabDisplayTitle(share.title ?? "") })}</span>
        <button class="instead" type="button" onclick={() => tabShareActions.shareInstead(share.token, tabId)}>{t("mediaCard.shareThisTab")}</button>
      {/if}
    </div>
  </div>
{/if}

<style>
  .share-status {
    z-index: 40;
    display: flex;
    justify-content: center;
    align-items: flex-start;
    padding-top: 14px;
    pointer-events: none;
  }

  .share-status.shared {
    box-shadow: inset 0 0 0 2px var(--accent-ring);
  }

  .share-status.sidebar-hidden {
    left: var(--chrome-content-left-hidden);
  }

  .capsule {
    display: flex;
    align-items: center;
    gap: var(--space-8);
    max-width: calc(100% - 48px);
    height: 32px;
    padding: 0 var(--space-4) 0 var(--space-12);
    border-radius: var(--radius-chip);
    background: var(--bg-elevated);
    box-shadow: var(--elev-2);
    color: var(--text-primary);
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-medium);
    pointer-events: auto;
    animation: share-rise var(--motion-duration-normal) var(--motion-ease-spring) both;
  }

  .dot {
    flex: none;
    width: 6px;
    height: 6px;
    border-radius: var(--radius-chip);
    background: var(--accent-ring);
  }

  .text {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .text.muted {
    color: var(--text-muted);
  }

  .stop,
  .instead {
    flex: none;
    height: var(--control-height-sm);
    padding: 0 var(--space-10);
    border: 0;
    border-radius: var(--radius-chip);
    font: inherit;
    cursor: pointer;
    transition: background-color var(--motion-duration-fast), color var(--motion-duration-fast);
  }

  .stop {
    background: color-mix(in srgb, var(--danger) 14%, transparent);
    color: var(--danger-text);
  }

  .stop:hover,
  .stop:active {
    background: var(--danger-hover);
    color: var(--on-color);
  }

  .instead {
    background: var(--accent-tint-14);
    color: var(--accent-ink);
  }

  .instead:hover {
    background: var(--accent-tint-22);
  }

  .stop:focus-visible,
  .instead:focus-visible {
    outline: var(--focus-outline);
    outline-offset: 1px;
  }

  @keyframes share-rise {
    from {
      opacity: 0;
      transform: translateY(8px);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .capsule {
      animation: share-fade var(--motion-duration-reduced) linear both !important;
    }

    @keyframes share-fade {
      from {
        opacity: 0;
      }
    }
  }
</style>
