<script lang="ts">
  import UiButton from "../ui/UiButton.svelte";
  import { emptySpaceHintKey, hasClosedSavedTabs, shouldShowEmptySpace } from "./emptySpaceModel";
  import { t } from "../../lib/i18n/state.svelte";
  import { getContentPlaceholderTabId } from "../../stores/banners.svelte";
  import { openCommandBar } from "../../stores/commandBar.svelte";
  import { getOnboarding } from "../../stores/onboarding.svelte";
  import { getPageShell, isDesignSystemShellOpen } from "../../stores/panels.svelte";
  import { shortcutKeys } from "../../stores/shortcutKeys.svelte";
  import { getActiveSpace } from "../../stores/spaces.svelte";
  import { getSplitPanes } from "../../stores/splitPanes.svelte";
  import { getActiveTab, getTabs, isSpaceHydrated } from "../../stores/tabs.svelte";
  import { isSidebarVisible } from "../../stores/ui.svelte";

  const space = $derived(getActiveSpace());
  const onboarding = getOnboarding();
  const visible = $derived(
    shouldShowEmptySpace({
      hydrated: isSpaceHydrated(),
      hasSpace: space !== undefined,
      hasActiveTab: getActiveTab() !== undefined,
      splitPaneCount: getSplitPanes().length,
      hasContentPlaceholder: getContentPlaceholderTabId() !== null,
      onboardingCovering: onboarding.visible && !onboarding.collapsed,
      pageShellOpen: getPageShell() !== null || isDesignSystemShellOpen(),
    }),
  );
  const hasSavedTabs = $derived(hasClosedSavedTabs(getTabs()));
  const hintKey = $derived(emptySpaceHintKey(hasSavedTabs));
  const newTabShortcut = $derived(shortcutKeys("tab.new"));

  function openNewTab(): void {
    openCommandBar("", false, false, true);
  }
</script>

{#if visible && space}
  <section class="empty-space chrome-content-overlay-root" class:sidebar-hidden={!isSidebarVisible()} aria-label={space.name || t("emptySpace.regionLabel")}>
    <div class="empty-space-card">
      <div class="space-mark" aria-hidden="true">{space.icon || "🌐"}</div>
      {#if space.name}
        <h1 class="space-name">{space.name}</h1>
      {/if}
      <p class="space-hint">{t(hintKey)}</p>
      <div class="space-actions">
        <UiButton size="md" icon="plus" shortcut={newTabShortcut} onclick={openNewTab}>
          {t("tabSection.newTab")}
        </UiButton>
      </div>
    </div>
  </section>
{/if}

<style>
  .empty-space {
    display: flex;
    align-items: center;
    justify-content: center;
    padding: var(--space-24);
    background: var(--shell-bg);
    box-shadow: inset 0 0 0 1px var(--separator);
    pointer-events: auto;
    animation: empty-space-in var(--motion-duration-normal) var(--motion-ease-spring) both;
  }

  .empty-space-card {
    display: flex;
    flex-direction: column;
    align-items: center;
    max-width: 360px;
    text-align: center;
  }

  .space-mark {
    display: grid;
    place-items: center;
    width: 52px;
    height: 52px;
    margin-bottom: var(--space-16);
    border-radius: var(--radius-lg);
    background: var(--bg-hover);
    box-shadow: inset 0 0 0 1px var(--separator);
    font-size: var(--font-size-headline);
    line-height: 1;
  }

  .space-name {
    margin: 0;
    font-size: var(--font-size-2xl);
    font-weight: var(--font-weight-semibold);
    letter-spacing: -0.015em;
    color: var(--text-primary);
  }

  .space-hint {
    margin: var(--space-6) 0 0;
    font-size: var(--font-size-md);
    line-height: 1.45;
    color: var(--text-muted);
  }

  .space-actions {
    margin-top: var(--space-20);
  }

  @keyframes empty-space-in {
    from {
      opacity: 0;
      transform: translateY(4px);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .empty-space {
      animation: pop-fade var(--motion-duration-reduced) linear both !important;
    }
  }
</style>
