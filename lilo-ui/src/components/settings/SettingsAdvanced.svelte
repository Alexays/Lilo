<script lang="ts">
  import { featureFlagsActions } from "../../lib/bridge/actions";
  import { t } from "../../lib/i18n/state.svelte";
  import { getFeatureFlags } from "../../stores/settings.svelte";
  import SettingsFlagRow from "./SettingsFlagRow.svelte";
  import SettingsGroups from "./SettingsGroups.svelte";
  import UiButton from "../ui/UiButton.svelte";
  import UiInsetList from "../ui/UiInsetList.svelte";
  import UiLinkRow from "../ui/UiLinkRow.svelte";
  import UiListRow from "../ui/UiListRow.svelte";

  const flags = $derived(getFeatureFlags());
  const experimental = $derived(flags.filter((flag) => flag.kind === "experimental"));
  const debug = $derived(flags.filter((flag) => flag.kind === "debug"));
  const modifiedCount = $derived(flags.filter((flag) => flag.modified).length);
  let showDebug = $state(false);
</script>

<SettingsGroups section="advanced" />

<UiInsetList title={t("featureFlags.title")} accessory={modifiedCount > 0 ? changed : undefined}>
  {#snippet changed()}{t("featureFlags.changedCount", { count: modifiedCount })}{/snippet}
  <UiListRow title={t("featureFlags.resetTitle")} description={t("featureFlags.reloadNote")}>
    {#snippet action()}
      <UiButton variant="ghost" disabled={modifiedCount === 0} onclick={() => featureFlagsActions.resetAll()}>
        {t("featureFlags.resetAll")}
      </UiButton>
    {/snippet}
  </UiListRow>
  {#each experimental as flag (flag.key)}<SettingsFlagRow {flag} />{/each}
  <!-- Internal WebKit switches can break sites: folded away until asked for. -->
  {#if debug.length > 0}
    <UiLinkRow
      title={t("featureFlags.sectionDebug", { count: debug.length })}
      expanded={showDebug}
      onclick={() => (showDebug = !showDebug)}
    />
    {#if showDebug}
      {#each debug as flag (flag.key)}<SettingsFlagRow {flag} />{/each}
    {/if}
  {/if}
  <p class="flags-warning">{t("featureFlags.warning")}</p>
</UiInsetList>

<style>
  .flags-warning {
    margin: 0;
    padding: 11px 14px;
    color: var(--text-muted);
    font-size: var(--font-size-sm);
    line-height: 1.4;
  }
</style>
