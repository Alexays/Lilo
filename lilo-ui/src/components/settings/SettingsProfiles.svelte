<script lang="ts">
  import { profileActions } from "../../lib/bridge/actions";
  import { t } from "../../lib/i18n/state.svelte";
  import { getAgentsProfileId, getAgentsSpaceIds } from "../../stores/agents.svelte";
  import { getProfileExtensionCounts, getProfiles } from "../../stores/profiles.svelte";
  import { getSpaces } from "../../stores/spaces.svelte";
  import { nextProfileColor, spacesByProfile, userProfiles } from "./profilesModel";
  import SettingsProfileRow from "./SettingsProfileRow.svelte";
  import UiButton from "../ui/UiButton.svelte";
  import UiListRow from "../ui/UiListRow.svelte";
  import UiTextField from "../ui/UiTextField.svelte";

  const users = $derived(userProfiles(getProfiles(), getAgentsProfileId()));
  const usage = $derived(spacesByProfile(getSpaces(), getAgentsSpaceIds()));
  const counts = $derived(getProfileExtensionCounts());

  let newName = $state("");
  // Remounts the field once a profile is created, which empties it.
  let fieldKey = $state(0);

  $effect(() => {
    profileActions.loadStats();
  });

  function create(): void {
    const name = newName.trim();
    if (!name) return;
    profileActions.create(name, nextProfileColor(getProfiles()));
    newName = "";
    fieldKey += 1;
  }
</script>

{#each users as profile (profile.id)}
  <SettingsProfileRow {profile} {users} {usage} extensionCount={counts ? (counts[profile.id] ?? 0) : undefined} />
{/each}

<!-- The agents' throwaway profile is not one of the user's: one row says what it is. -->
{#if getAgentsProfileId()}
  <UiListRow title={t("settings.profiles.agentsTitle")} description={t("settings.profiles.agentsRowDetail")}>
    {#snippet icon()}<span class="agents-avatar">{Array.from(t("settings.profiles.agentsTitle"))[0]}</span>{/snippet}
  </UiListRow>
{/if}

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="create-row" onkeydown={(event) => event.key === "Enter" && create()}>
  {#key fieldKey}
    <UiTextField placeholder={t("settings.profiles.namePlaceholder")} ariaLabel={t("settings.profiles.namePlaceholder")} onchange={(value) => (newName = value)} />
  {/key}
  <UiButton disabled={!newName.trim()} onclick={create}>{t("settings.profiles.create")}</UiButton>
</div>

<style>
  .agents-avatar {
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    border-radius: 50%;
    background: var(--bg-tertiary);
    color: var(--text-muted);
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-semibold);
  }

  .create-row {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 8px 8px 14px;
  }
</style>
