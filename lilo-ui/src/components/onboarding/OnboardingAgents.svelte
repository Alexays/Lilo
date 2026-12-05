<script lang="ts">
  import UiBadge from "../ui/UiBadge.svelte";
  import SettingsIcon from "../settings/SettingsIcon.svelte";
  import SettingsAgentConfigSheet from "../settings/SettingsAgentConfigSheet.svelte";
  import UiToggle from "../ui/UiToggle.svelte";
  import { t } from "../../lib/i18n/state.svelte";
  import "../../lib/i18n/settingsCatalog";
  import { settingsActions } from "../../lib/bridge/actions";
  import { getAgentClientsSnapshot, getAgentPreview, getSetting, isConnectingAgentClient, previewAgentClient, setSetting } from "../../stores/settings.svelte";
  import { goBack, goNext } from "../../stores/onboarding.svelte";

  settingsActions.loadAgentClients();

  const enabled = $derived(getSetting("agentControlEnabled", "false") === "true");
  // Only the apps on this Mac, or already pointed at Lilo.
  const clients = $derived(getAgentClientsSnapshot().clients.filter((client) => client.icon || client.configured));
  const preview = $derived(getAgentPreview());
  let otherCopied = $state(false);
</script>

{#if preview}
  <SettingsAgentConfigSheet {preview} repair={false} />
{/if}

<div class="ob-body">
  <div class="ob-head">
    <h2>{t("onboarding.agents.title")}</h2>
    <p class="ob-sub">{t("onboarding.agents.subtitle")}</p>
  </div>

  <div class="ob-group first">
    <div class="ob-row">
      <span class="ob-text title">{t("onboarding.agents.allow")}</span>
      <UiToggle checked={enabled} ariaLabel={t("onboarding.agents.allow")}
        onchange={(checked) => setSetting("agentControlEnabled", checked ? "true" : "false")} />
    </div>
  </div>

  {#if enabled}
    <h3 class="ob-section">{t("onboarding.agents.onThisMac")}</h3>
    <div class="ob-group">
      {#each clients as client (client.id)}
        {@const name = t(`settings.agents.names.${client.id}`)}
        <div class="ob-row">
          <span class="ob-tile">{#if client.icon}<img src={client.icon} alt="" width="28" height="28" />{:else}<SettingsIcon name="agents" />{/if}</span>
          <span class="ob-text">{name}{#if !client.configured}<small>{t("settings.agents.clientDescription")}</small>{/if}</span>
          {#if client.configured}
            <UiBadge dot="on">{t("settings.agents.status.connected")}</UiBadge>
          {:else}
            {@const busy = isConnectingAgentClient(client.id)}
            <button class="ob-btn sm" disabled={busy} aria-busy={busy}
              aria-label={t("onboarding.agents.connectNamed", { name })} onclick={() => previewAgentClient(client.id)}>
              {t("settings.agents.connect")}
            </button>
          {/if}
        </div>
      {/each}
      <div class="ob-row">
        <span class="ob-tile"><SettingsIcon name="grid" /></span>
        <span class="ob-text">{t("settings.items.agentOther.title")}<small>{t("settings.items.agentOther.description")}</small></span>
        {#if otherCopied}
          <UiBadge dot="on">{t("onboarding.agents.copied")}</UiBadge>
        {:else}
          <button class="ob-btn sm ghost" onclick={() => { settingsActions.connectAgentClient("other"); otherCopied = true; }}>
            {t("settings.agents.copy")}
          </button>
        {/if}
      </div>
    </div>
  {/if}
</div>

<div class="ob-foot">
  <button class="ob-btn ghost" onclick={goBack}>{t("onboarding.back")}</button>
  <button class="ob-btn primary" onclick={goNext}>{t("onboarding.letsGo")}</button>
</div>

<style>
  .ob-group.first { margin-top: 24px; }
  .title { font-weight: var(--font-weight-medium); }
</style>
