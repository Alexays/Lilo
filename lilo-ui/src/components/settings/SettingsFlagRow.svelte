<script lang="ts">
  import { featureFlagsActions } from "../../lib/bridge/actions";
  import type { BridgeFeatureFlagSnapshot } from "../../lib/bridge/protocol";
  import { t } from "../../lib/i18n/state.svelte";
  import UiBadge from "../ui/UiBadge.svelte";
  import UiListRow from "../ui/UiListRow.svelte";
  import UiToggle from "../ui/UiToggle.svelte";

  let { flag }: { flag: BridgeFeatureFlagSnapshot } = $props();
</script>

<!-- The key says which flag it is; its name and details, when WebKit has some, show on hover. -->
<div class="flag-row" title={[flag.name, flag.details].filter(Boolean).join("\n") || undefined}>
  <UiListRow title={flag.key}>
    {#snippet action()}
      {#if flag.modified}<UiBadge>{t("featureFlags.modifiedBadge")}</UiBadge>{/if}
      <UiToggle
        checked={flag.enabled}
        ariaLabel={flag.name || flag.key}
        onchange={(enabled) => featureFlagsActions.setFlag(flag.key, enabled)}
      />
    {/snippet}
  </UiListRow>
</div>

<style>
  .flag-row :global(.ui-list-row-title) {
    font-family: ui-monospace, "SF Mono", Menlo, monospace;
    font-size: var(--font-size-sm);
  }
</style>
