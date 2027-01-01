<script lang="ts">
  import Icon from "../ui/Icon.svelte";
  import { announce } from "../../lib/announce";
  import { t } from "../../lib/i18n/state.svelte";
  import { getOnboarding } from "../../stores/onboarding.svelte";
  import { getMigrationState, runWebkitMigration, skipWebkitMigration } from "../../stores/webkitMigration.svelte";

  const migration = getMigrationState();
  const hasError = $derived(migration.error !== null);
  const errorTitle = $derived(
    migration.error === "denied"
      ? t("onboarding.migration.deniedTitle")
      : t("onboarding.migration.failedTitle"),
  );
  const errorBody = $derived(
    migration.error === "denied"
      ? t("onboarding.migration.deniedBody")
      : t("onboarding.migration.failedBody"),
  );
  const primaryLabel = $derived(
    migration.running
      ? t("onboarding.migration.running")
      : hasError
        ? t("onboarding.migration.retry")
        : t("onboarding.continue"),
  );
  const secondaryLabel = $derived(
    hasError
      ? t("onboarding.migration.continueWithoutCookies")
      : t("onboarding.migration.skip"),
  );

  let primaryButton = $state<HTMLButtonElement | null>(null);

  $effect(() => {
    if (!migration.error) return;
    announce(`${errorTitle}. ${errorBody}`);
    queueMicrotask(() => {
      primaryButton?.focus({ preventScroll: true });
    });
  });
</script>

<div class="ob-head">
  <h2>{t("onboarding.migration.title")}</h2>
  <p class="ob-sub">{t("onboarding.migration.subtitle", { count: getOnboarding().migrationProfiles })}</p>
</div>

<div class="ob-body">
  <div class="ob-group details">
    <div class="ob-row">
      <span class="ob-tile" aria-hidden="true"><Icon name="shield" size={16} /></span>
      <span class="ob-text">
        <span class="row-title">{t("onboarding.migration.keychainTitle")}</span>
        <small>{t("onboarding.migration.keychainBody")}</small>
      </span>
    </div>
    <div class="ob-row">
      <span class="ob-tile" aria-hidden="true"><Icon name="check" size={16} /></span>
      <span class="ob-text">
        <span class="row-title">{t("onboarding.migration.localTitle")}</span>
        <small>{t("onboarding.migration.localBody")}</small>
      </span>
    </div>
  </div>

  {#if hasError}
    <div class="callout" role="alert">
      <span class="callout-icon" aria-hidden="true"><Icon name="alert" size={16} /></span>
      <div class="callout-copy">
        <strong>{errorTitle}</strong>
        <span>{errorBody}</span>
      </div>
    </div>
  {/if}
</div>

<div class="ob-foot">
  <span></span>
  <button class="ob-btn ghost" disabled={migration.running} onclick={skipWebkitMigration}>
    {secondaryLabel}
  </button>
  <button
    class="ob-btn primary"
    bind:this={primaryButton}
    disabled={migration.running}
    aria-busy={migration.running}
    onclick={runWebkitMigration}
  >
    {primaryLabel}
  </button>
</div>

<style>
  .details { margin-top: 24px; }
  .row-title { font-weight: var(--font-weight-medium); }
  .callout {
    display: flex;
    align-items: flex-start;
    gap: 12px;
    margin-top: 16px;
    padding: 12px 14px;
    border-radius: var(--radius-box);
    background: color-mix(in srgb, var(--danger) 10%, transparent);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--danger) 28%, transparent);
    color: var(--danger-text);
  }
  .callout-icon { flex: none; display: grid; place-items: center; margin-top: 1px; }
  .callout-copy { flex: 1; min-width: 0; font-size: var(--font-size-md); line-height: 1.4; }
  .callout-copy strong { display: block; font-weight: var(--font-weight-semibold); }
  .callout-copy span { display: block; margin-top: 2px; font-size: var(--font-size-sm); color: var(--text-secondary); }
</style>
