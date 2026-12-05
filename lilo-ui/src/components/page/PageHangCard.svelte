<!-- The active tab's page stopped responding: a modal over that page alone, which goes by itself once the
     page answers again. Native blurs the frozen page underneath. -->
<script lang="ts">
    import UiButton from "../ui/UiButton.svelte";
  import UiModal from "../ui/UiModal.svelte";
  import { tabActions } from "../../lib/bridge/actions";
  import { t } from "../../lib/i18n/state.svelte";
  import { announce } from "../../lib/announce";
  import {
    closeHungTab,
    getHangSeconds,
    getShownPageHang,
    reloadHungPage,
    waitForHungPage,
  } from "../../stores/pageHang.svelte";
  import { getSetting } from "../../stores/settings.svelte";
  import { getActiveTabId } from "../../stores/tabs.svelte";
  import { isBlockerAllowlisted } from "../../stores/urlBarDrawer.svelte";

  const tabId = $derived(getActiveTabId());
  const hang = $derived(getShownPageHang(tabId));
  const host = $derived(hang?.host || t("pageHang.thisPage"));
  const title = $derived(hang ? t(hang.repeat ? "pageHang.repeatTitle" : "pageHang.title", { host }) : "");
  const seconds = $derived(getHangSeconds(tabId) ?? 0);

  // Spoken once as the card shows: a live region over the card would re-read its seconds counter every tick.
  $effect(() => {
    if (title) announce(title);
  });

  // Turning the blocker off for the site only helps while it still blocks there.
  const offerBlockerOff = $derived(
    !!hang?.repeat && !!hang.host && getSetting("contentBlockerEnabled", "true") === "true" && !isBlockerAllowlisted(hang.host),
  );

  const message = $derived(
    hang?.repeat ? t(offerBlockerOff ? "pageHang.repeatMessage" : "pageHang.repeatMessagePlain") : t("pageHang.message"),
  );
  // A counter only from 5 s: under that it would read as a glitch.
  const counter = $derived(seconds >= 5 ? t("pageHang.stuck", { seconds: String(seconds) }) : "");
</script>

{#if hang}
  <!-- Not window-modal: the other tabs stay a click away while this one is stuck. -->
  <UiModal
    zone="page-hang-card"
    width={400}
    windowModal={false}
    oncancel={() => waitForHungPage(tabId)}
    ondefault={() => reloadHungPage(tabId, offerBlockerOff)}
  >
    {#snippet header(titleId)}
      <div class="hang-head">
        <span class="glyph" aria-hidden="true">
          <svg width="20" height="20" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round">
            <circle cx="10" cy="10" r="7.25" /><path d="M8.25 7.5v5M11.75 7.5v5" />
          </svg>
        </span>
        <h2 class="title" id={titleId}>{title}</h2>
      </div>
      <p class="message">{message}</p>
      {#if counter}
        <p class="counter">
          <svg class="spinner" width="12" height="12" viewBox="0 0 12 12" fill="none" aria-hidden="true">
            <circle cx="6" cy="6" r="4.75" stroke="var(--border)" stroke-width="1.5" />
            <circle cx="6" cy="6" r="4.75" stroke="var(--accent-ring)" stroke-width="1.5" stroke-linecap="round" stroke-dasharray="8.4 29.8" />
          </svg>
          {counter}
        </p>
      {/if}
    {/snippet}
    {#snippet leading()}
      {#if hang.repeat}
        <UiButton variant="ghost" onclick={() => tabActions.reportUnresponsivePage()}>{t("pageHang.report")}</UiButton>
      {:else}
        <UiButton variant="danger" onclick={() => closeHungTab(tabId)}>{t("pageHang.closeTab")}</UiButton>
      {/if}
    {/snippet}
    {#snippet actions()}
      {#if !hang.repeat}
        <UiButton onclick={() => waitForHungPage(tabId)}>{t("pageHang.wait")}</UiButton>
      {/if}
      {#if offerBlockerOff}
        <UiButton onclick={() => reloadHungPage(tabId)}>{t("pageHang.reload")}</UiButton>
        <UiButton variant="primary" onclick={() => reloadHungPage(tabId, true)}>{t("pageHang.reloadWithoutBlocker")}</UiButton>
      {:else}
        <UiButton variant="primary" onclick={() => reloadHungPage(tabId)}>{t("pageHang.reload")}</UiButton>
      {/if}
    {/snippet}
  </UiModal>
{/if}

<style>
  .hang-head {
    display: flex;
    align-items: center;
    gap: var(--space-12);
  }

  .glyph {
    display: grid;
    flex: none;
    place-items: center;
    width: 36px;
    height: 36px;
    border-radius: var(--radius-md);
    background: color-mix(in srgb, var(--attention) 12%, transparent);
    color: var(--attention);
  }

  .title {
    margin: 0;
    font-size: var(--font-size-modal);
    font-weight: var(--font-weight-semibold);
    letter-spacing: -0.01em;
    line-height: 1.3;
    overflow-wrap: anywhere;
  }

  .message {
    margin: var(--space-8) 0 0;
    font-size: var(--font-size-md);
    line-height: 1.5;
    color: var(--text-muted);
  }

  .counter {
    display: flex;
    align-items: center;
    gap: var(--space-6);
    margin: var(--space-8) 0 0;
    font-size: var(--font-size-xs);
    color: var(--text-muted);
    font-variant-numeric: tabular-nums;
  }

  .spinner {
    animation: hang-spin 900ms linear infinite;
  }

  @keyframes hang-spin {
    to {
      transform: rotate(360deg);
    }
  }

  /* A spinner keeps turning under Reduce motion: it says the page is still being watched. */
  @media (prefers-reduced-motion: reduce) {
    .spinner {
      animation: hang-spin 900ms linear infinite !important;
    }
  }
</style>
