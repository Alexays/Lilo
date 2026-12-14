<!-- A call in any tab, shown or not: jump to it, mute its sound and steer the tab it shares. Above the media card. -->
<script lang="ts">
  import SiteFavicon from "../ui/SiteFavicon.svelte";
  import { tabActions, tabShareActions, terminalActions } from "../../lib/bridge/actions";
  import { t } from "../../lib/i18n/state.svelte";
  import { tooltip } from "../../lib/tooltip";
  import { getCallCardTab } from "../../stores/media.svelte";
  import { getActiveTab, tabDisplayTitle } from "../../stores/tabs.svelte";

  const call = $derived(getCallCardTab());
  const soundLabel = $derived(t(call?.muted ? "tabItem.unmute" : "tabItem.mute"));
  const activeTab = $derived(getActiveTab());
  // The shown page can take over the share, unless it is the call itself, what is already shared, or a terminal.
  const canShareShown = $derived(
    !!call?.share?.tabId && !call.share.fixed && !!activeTab?.url && activeTab.kind !== "terminal" && activeTab.id !== call.id && activeTab.id !== call.share.tabId,
  );
</script>

{#if call}
  <div class="call-card">
  <div class="call-row">
    <!-- revealTerminal reveals any tab, switching Space when it is elsewhere. -->
    <button class="call-tab" use:tooltip={t("mediaCard.show")} onclick={() => terminalActions.reveal(call.id)}>
      <SiteFavicon src={call.faviconDataURL} title={call.title} />
      <span class="call-title">{call.title}</span>
    </button>
    <div class="call-controls">
      <button
        class="call-btn"
        aria-label={soundLabel}
        aria-pressed={call.muted}
        use:tooltip={soundLabel}
        onclick={() => tabActions.setMuted(call.id, !call.muted)}
      >
        <svg width="12" height="12" viewBox="0 0 12 12" fill="none" aria-hidden="true">
          {#if call.muted}
            <path d="M2 4.5H3.5L6.5 2V10L3.5 7.5H2V4.5Z" fill="currentColor" opacity="0.5" />
            <path d="M8.5 4.5L10.5 6.5M10.5 4.5L8.5 6.5" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" />
          {:else}
            <path d="M2 4.5H3.5L6.5 2V10L3.5 7.5H2V4.5Z" fill="currentColor" />
            <path d="M8 4.5C8.83 5 8.83 7 8 7.5" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" />
            <path d="M9.5 3.5C11 4.5 11 7.5 9.5 8.5" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" />
          {/if}
        </svg>
      </button>
    </div>
  </div>
  {#if call.share}
    {@const share = call.share}
    <div class="call-row share-row">
      {#if share.tabId}
        {@const tabId = share.tabId}
        <button class="call-tab share-tab" use:tooltip={t("mediaCard.show")} onclick={() => terminalActions.reveal(tabId)}>
          <span class="live-dot" aria-hidden="true"></span>
          <span class="call-title">{t("mediaCard.sharing", { title: tabDisplayTitle(share.title ?? "") })}</span>
        </button>
      {:else}
        <span class="call-tab share-tab">
          <span class="live-dot" aria-hidden="true"></span>
          <span class="call-title">{t(share.surface === "window" ? "mediaCard.sharingWindow" : "mediaCard.sharingScreen")}</span>
        </span>
      {/if}
      {#if canShareShown && activeTab}
        {@const shown = activeTab}
        <button class="share-instead" onclick={() => tabShareActions.shareInstead(share.token, shown.id)}>
          {t("mediaCard.shareThisTab")}
        </button>
      {/if}
      <button
        class="call-btn"
        aria-label={t("mediaCard.stopSharing")}
        use:tooltip={t("mediaCard.stopSharing")}
        onclick={() => tabShareActions.stop(share.token)}
      >
        <svg width="12" height="12" viewBox="0 0 12 12" fill="currentColor" aria-hidden="true">
          <rect x="2.5" y="2.5" width="7" height="7" rx="1.4" />
        </svg>
      </button>
    </div>
  {/if}
  </div>
{/if}

<style>
  .call-card {
    display: flex;
    flex-direction: column;
    gap: 2px;
    flex-shrink: 0;
    padding: 2px;
    animation: live-card-rise var(--motion-duration-normal) var(--motion-ease-spring);
  }

  @keyframes live-card-rise {
    from {
      opacity: 0;
      transform: translateY(8px);
    }
  }

  .call-row {
    display: flex;
    align-items: center;
    gap: 2px;
  }

  .share-row {
    padding-top: 2px;
    border-top: 1px solid var(--separator);
  }

  .share-tab {
    color: var(--text-secondary);
  }

  /* The share is live: the others see this tab right now. */
  .live-dot {
    flex-shrink: 0;
    width: 7px;
    height: 7px;
    margin: 0 4px;
    border-radius: 50%;
    background: var(--danger);
  }

  .share-instead {
    flex-shrink: 0;
    height: 22px;
    padding: 0 8px;
    border: none;
    border-radius: var(--radius-sm);
    background: var(--accent);
    color: var(--accent-text);
    font-family: inherit;
    font-size: var(--font-size-xs);
    font-weight: var(--font-weight-medium);
    cursor: pointer;
  }

  .share-instead:hover {
    background: var(--accent-hover);
  }

  .share-instead:focus-visible {
    outline: var(--focus-outline);
    outline-offset: 1px;
  }

  .call-tab {
    display: flex;
    align-items: center;
    gap: 8px;
    flex: 1;
    min-width: 0;
    height: 26px;
    padding: 0 6px;
    border: none;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-primary);
    font-family: inherit;
    font-size: var(--font-size-sm);
    text-align: left;
    cursor: pointer;
  }

  .call-title {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .call-controls {
    display: flex;
    flex-shrink: 0;
    gap: 1px;
  }

  .call-btn {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 24px;
    height: 24px;
    padding: 0;
    border: none;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-primary);
    cursor: pointer;
    transition: background var(--transition-fast), color var(--transition-fast);
  }

  .call-tab:hover,
  .call-btn:hover {
    background: var(--text-primary-tint-12);
  }

  .call-tab:focus-visible,
  .call-btn:focus-visible {
    outline: var(--focus-outline);
    outline-offset: -2px;
  }
</style>
