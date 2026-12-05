<script lang="ts">
  import { on } from "../../lib/bridge";
  import { extensionActions, tabActions } from "../../lib/bridge/actions";
  import { t } from "../../lib/i18n/state.svelte";
  import { getAgentsProfileId } from "../../stores/agents.svelte";
  import {
    areShownExtensionsLive,
    getShownExtensions,
    getShownExtensionsProfileId,
    loadLiveShownExtensions,
    showProfileExtensions,
    uninstallExtension,
  } from "../../stores/extensions.svelte";
  import { closeSettingsShell, closeSettingsSubpage, openSettingsSubpage } from "../../stores/panels.svelte";
  import { getActiveProfileId, getProfileById, getProfiles } from "../../stores/profiles.svelte";
  import UiButton from "../ui/UiButton.svelte";
  import UiConfirmModal from "../ui/UiConfirmModal.svelte";
  import UiInsetList from "../ui/UiInsetList.svelte";
  import UiListRow from "../ui/UiListRow.svelte";
  import UiSelect from "../ui/UiSelect.svelte";
  import ExtensionDetail from "../extensions/ExtensionDetail.svelte";
  import { takePendingExtensionRemoval } from "../extensions/ExtensionIcons.svelte";
  import ExtensionRow from "../extensions/ExtensionRow.svelte";
  import ExtensionSpinner from "../extensions/ExtensionSpinner.svelte";
  import { filterExtensions, resolveDisplayName } from "../extensions/extensionPanelModel";
  import SettingsGroups from "./SettingsGroups.svelte";

  let { subpage }: { subpage: string | null } = $props();

  const extensions = $derived(getShownExtensions());
  const otherProfileId = $derived(getShownExtensionsProfileId());
  // The agents' throwaway profile is listed only while this window shows it.
  const profiles = $derived(getProfiles().filter((profile) => profile.id !== getAgentsProfileId() || profile.id === getActiveProfileId()));
  const shownProfile = $derived(getProfileById(otherProfileId || getActiveProfileId()));
  const live = $derived(areShownExtensionsLive());
  const detailId = $derived(subpage?.startsWith("extension:") ? subpage.slice("extension:".length) : null);
  const detail = $derived(extensions?.find((extension) => extension.id === detailId) ?? null);
  let removeId = $state<string | null>(takePendingExtensionRemoval());
  const removeTarget = $derived(extensions?.find((extension) => extension.id === removeId) ?? null);

  // Uninstalled elsewhere while its detail page is open: fall back to the list.
  $effect(() => {
    if (detailId && extensions && !detail) closeSettingsSubpage();
  });

  // Stored rows lack what only a loaded extension knows (permissions, shortcuts, site access).
  $effect(() => {
    if (detailId && !live) loadLiveShownExtensions();
  });

  $effect(() =>
    on("extensionMenuAction", (data) => {
      if (data.action === "details") openSettingsSubpage("extensions", `extension:${data.id}`);
      if (data.action === "remove") removeId = data.id;
    }),
  );

  function addExtensions(): void {
    tabActions.create("https://chromewebstore.google.com");
    closeSettingsShell();
  }

  function confirmRemove(): void {
    if (removeId) uninstallExtension(removeId, removeTarget?.profileId);
    removeId = null;
  }
</script>

{#if detail}
  {#if live}
    <ExtensionDetail extension={detail} onremove={() => (removeId = detail.id)} />
  {:else}
    <div class="detail-loading"><ExtensionSpinner /></div>
  {/if}
{:else}
  <UiInsetList title={t("extensions.installed")} accessory={profiles.length > 1 ? profilePicker : undefined}>
    {#snippet profilePicker()}
      <UiSelect
        value={shownProfile?.id ?? ""}
        options={profiles.map((profile) => ({ value: profile.id, label: profile.name }))}
        ariaLabel={t("extensions.profileTitle")}
        onchange={showProfileExtensions}
      />
    {/snippet}
    {#each filterExtensions(extensions ?? [], "") as extension (extension.id)}
      <ExtensionRow
        {extension}
        onopen={() => openSettingsSubpage("extensions", `extension:${extension.id}`)}
        onmenu={(anchor) =>
          extensionActions.showContextMenu(extension.id, anchor.x, anchor.y, anchor.width, anchor.height, undefined, otherProfileId || undefined)}
      />
    {:else}
      {#if extensions}<UiListRow title={t("extensions.emptyTitle")} />{/if}
    {/each}
    <div class="add-row">
      <UiButton variant="ghost" onclick={addExtensions}>
        <svg width="12" height="12" viewBox="0 0 12 12" fill="none" aria-hidden="true"><path d="M6 2v8M2 6h8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" /></svg>
        {t("extensions.addExtensions")}
      </UiButton>
      <!-- The store installs into the profile of the window it opens in. -->
      {#if otherProfileId}
        <span class="add-note">{t("extensions.addInstallsIn", { profile: getProfileById(getActiveProfileId())?.name ?? "" })}</span>
      {/if}
    </div>
  </UiInsetList>
  <SettingsGroups section="extensions" />
{/if}

<UiConfirmModal
  visible={removeTarget !== null}
  title={t("extensions.removeConfirmTitle", { name: removeTarget ? resolveDisplayName(removeTarget) : "" })}
  message={t("extensions.removeConfirmMessage")}
  confirmLabel={t("common.remove")}
  confirmAction={confirmRemove}
  cancelAction={() => (removeId = null)}
/>

<style>
  .add-row {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 8px;
  }

  .add-row :global(.ui-button-label) {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }

  .add-note {
    color: var(--text-muted);
    font-size: var(--font-size-sm);
  }

  .detail-loading {
    display: grid;
    place-items: center;
    padding: 48px 0;
  }
</style>
