<script lang="ts">
  import { t } from "../../lib/i18n/state.svelte";
  import type { SettingsSectionId } from "../../stores/panels.svelte";
  import { getSetting } from "../../stores/settings.svelte";
  import { isAgentsSpace } from "../../stores/agents.svelte";
  import { getSpaces } from "../../stores/spaces.svelte";
  import { isVerticalLayout } from "../../stores/tabLayout.svelte";
  import SettingRow from "./SettingRow.svelte";
  import { isToggleOn, parseBlockerSites, SETTINGS, type SettingId, sectionGroups } from "./settingsPanelModel";
  import SettingsAgentActivity from "./SettingsAgentActivity.svelte";
  import SettingsAgentRows from "./SettingsAgentRows.svelte";
  import SettingsProfiles from "./SettingsProfiles.svelte";
  import SettingsSpaceRow from "./SettingsSpaceRow.svelte";
  import UiInsetList from "../ui/UiInsetList.svelte";

  let { section }: { section: SettingsSectionId } = $props();

  // A short note at the right of a group's header.
  const HINTS: Record<string, string> = {
    "settings.groups.otherAppLinks": "settings.linkRules.hint",
    "settings.groups.profiles": "settings.items.newProfile.description",
  };

  // A setting under a switch shows only while that switch is on; the always-allowed sites while there are some,
  // Lilo's system prompt while it is the one chosen, Space names while the tabs run along the top or bottom.
  const groups = $derived(
    sectionGroups(
      section,
      (setting) =>
        (!setting.requires || isToggleOn(setting.requires, getSetting)) &&
        (setting.id !== "agentAlwaysAllowed" || parseBlockerSites(getSetting("agentAlwaysAllowedSites", "")).length > 0) &&
        (setting.id !== "agentSystemPromptText" || getSetting("agentSystemPrompt", "lilo") === "lilo") &&
        (setting.id !== "hideSpaceNames" || !isVerticalLayout()),
    ),
  );

  // Indented under its switch when that switch sits in the same box; Space names under the tab position.
  function nested(id: SettingId, settings: SettingId[]): boolean {
    const requires = SETTINGS.find((setting) => setting.id === id)?.requires;
    return id === "hideSpaceNames" || (!!requires && settings.includes(requires));
  }
</script>

{#each groups as group (group.groupKey)}
  {#if group.groupKey === "settings.groups.agentClients"}
    <SettingsAgentRows title={t(group.groupKey)} />
  {:else if group.groupKey === "settings.groups.agentActivity"}
    <SettingsAgentActivity title={t(group.groupKey)} />
  {:else}
    <UiInsetList title={t(group.groupKey)} accessory={HINTS[group.groupKey] ? hint : undefined}>
      {#snippet hint()}{t(HINTS[group.groupKey])}{/snippet}
      {#if group.groupKey === "settings.groups.spaces"}
        <!-- The Agents space is Lilo's, for agents: like the profiles page, the list leaves it out. -->
        {#each getSpaces().filter((space) => !isAgentsSpace(space.id)) as space (space.id)}<SettingsSpaceRow {space} />{/each}
      {/if}
      {#each group.settings as id (id)}
        <div class="setting-row" class:nested={nested(id, group.settings)} data-setting-id={id}>
          {#if id === "newProfile"}<SettingsProfiles />{:else}<SettingRow {id} />{/if}
        </div>
      {/each}
    </UiInsetList>
  {/if}
{/each}

<style>
  .setting-row {
    display: grid;
  }

  /* A hairline between the rows a setting draws itself (rules, sites, choices). */
  .setting-row > :global(* + *) {
    border-top: 1px solid var(--separator);
  }

  .nested {
    animation: settings-nested-in var(--motion-duration-normal) var(--motion-ease-spring);
  }

  .nested :global(.ui-list-row) {
    padding-left: 38px;
  }

  .nested :global(.ui-list-row-title) {
    color: var(--text-secondary);
  }

  @keyframes settings-nested-in {
    from {
      opacity: 0;
    }
  }
</style>
