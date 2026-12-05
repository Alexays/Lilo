<script lang="ts">
  import type { AddressPlacement } from "../../lib/bridge";
  import { tooltip } from "../../lib/tooltip";
  import { getAddressPlacement, setAddressPlacement } from "../../stores/tabLayout.svelte";
  import LayoutPicker from "./LayoutPicker.svelte";
  import { extensionActions, settingsActions } from "../../lib/bridge/actions";
  import { isAgentsSpace } from "../../stores/agents.svelte";
  import { getFormatLocale, getLocale, setLocale, t } from "../../lib/i18n/state.svelte";
  import { isSupportedLocale, SUPPORTED_LOCALES } from "../../lib/i18n/translate";
  import { parseSearchEngines } from "../../lib/searchEngineModel";
  import {
    checkExtensionUpdates,
    getExtensionUpdateCheck,
  } from "../../stores/extensions.svelte";
  import { PASSWORD_MANAGERS } from "../onboarding/onboardingModel";
  import { getExtensions } from "../../stores/extensions.svelte";
  import { startOnboarding } from "../../stores/onboarding.svelte";
  import {
    closeSettingsShell,
    openClearBrowsingData,
    openAddEditor,
    openDesignSystem,
    openDiagnostics,
    openProcessManager,
    openSettingsSubpage,
  } from "../../stores/panels.svelte";
  import {
    getContentBlockerStatus,
    getAppIcons,
    getDefaultBrowserStatus,
    getDeviceSetup,
    getHiddenElements,
    getSetting,
    getSitePermissions,
    getUpdaterStatus,
    getWebsiteData,
    getZoomLevels,
    setSetting,
  } from "../../stores/settings.svelte";
  import { getSpaces } from "../../stores/spaces.svelte";
  import { shortcutKeys } from "../../stores/shortcutKeys.svelte";
  import {
    buildSites,
    formatDownloadsFolderLabel,
    parseBlockerSites,
    SETTING_TOGGLES,
    type SettingId,
    type SettingsGlyph,
    settingDescriptionKey,
    settingTitleKey,
  } from "./settingsPanelModel";
  import AgentPromptPicker from "./AgentPromptPicker.svelte";
  import AppIconPicker from "./AppIconPicker.svelte";
  import SettingsIcon from "./SettingsIcon.svelte";
  import SettingsLinkRules from "./SettingsLinkRules.svelte";
  import SiteFavicon from "../ui/SiteFavicon.svelte";
  import ThemePicker from "./ThemePicker.svelte";
  import UiBadge from "../ui/UiBadge.svelte";
  import UiButton from "../ui/UiButton.svelte";
  import UiLinkRow from "../ui/UiLinkRow.svelte";
  import UiListRow from "../ui/UiListRow.svelte";
  import UiSegmented from "../ui/UiSegmented.svelte";
  import UiSelect from "../ui/UiSelect.svelte";
  import UiTextField from "../ui/UiTextField.svelte";
  import UiToggle from "../ui/UiToggle.svelte";

  interface Props {
    id: SettingId;
  }

  let { id }: Props = $props();

  // Rows that open a page.
  const LINKS: Partial<Record<SettingId, () => void>> = {
    sites: () => openSettingsSubpage("privacy", "sites"),
    agentSystemPromptText: () => openSettingsSubpage("agents", "agentPrompt"),
    agentList: () => openSettingsSubpage("agents", "agentList"),
  };

  // Rows whose button opens a page or a screen.
  const OPENERS: Partial<Record<SettingId, { labelKey: string; open: () => void }>> = {
    searchEngines: { labelKey: "settings.items.searchEngines.action", open: () => openSettingsSubpage("general", "engines") },
    shortcuts: { labelKey: "settings.items.shortcuts.action", open: () => openSettingsSubpage("general", "shortcuts") },
    processManager: { labelKey: "common.open", open: openProcessManager },
    diagnostics: { labelKey: "common.open", open: openDiagnostics },
    designSystem: { labelKey: "common.open", open: openDesignSystem },
  };

  // Default answer to a site asking for a permission, by setting, and the glyph its row shows.
  const PERMISSION_DEFAULTS: Partial<Record<SettingId, { key: string; glyph: SettingsGlyph }>> = {
    permissionNotifications: { key: "permissionDefault.notifications", glyph: "bell" },
    permissionMedia: { key: "permissionDefault.media", glyph: "camera" },
    permissionLocation: { key: "permissionDefault.location", glyph: "location" },
  };

  const ZOOM_LEVELS = ["0.75", "0.9", "1.0", "1.1", "1.25", "1.5"];
  const MINIMUM_FONT_SIZES = ["0", "9", "12", "14", "16", "18", "24"];
  const LIFECYCLE_PRESETS = ["conservative", "balanced", "aggressive"];
  const ADDRESS_PLACEMENTS: AddressPlacement[] = ["tabs", "page", "hidden"];

  // Seven clicks on the version row unlock the Develop menu's tools for Lilo itself, as Android's build number does.
  let versionClicks = $state(0);
  function clickVersion(event: MouseEvent): void {
    if ((event.target as HTMLElement).closest("button") || ++versionClicks !== 7) return;
    settingsActions.unlockDeveloperTools();
  }

  const toggle = $derived(SETTING_TOGGLES[id]);
  // The Halloween version of the chosen icon: what the seasonal switch turns on.
  const seasonalPreview = $derived(
    id === "seasonalAppIcon" ? getAppIcons().find((icon) => icon.id === getSetting("appIcon", "classic"))?.seasonalDataURL : undefined,
  );
  const link = $derived(LINKS[id]);
  const opener = $derived(OPENERS[id]);
  const permission = $derived(PERMISSION_DEFAULTS[id]);
  const blockerStatus = $derived(getContentBlockerStatus());
  const deviceSetup = $derived(getDeviceSetup());
  const updater = $derived(getUpdaterStatus());
  const updateCheck = $derived(getExtensionUpdateCheck());
  const blockerSites = $derived(id === "blockerSites" ? parseBlockerSites(getSetting("contentBlockerAllowlist", "")) : []);
  const siteCount = $derived(id === "sites" ? buildSites(getSitePermissions(), getWebsiteData(), getZoomLevels(), getHiddenElements()).length : 0);
  const alwaysAllowed = $derived(id === "agentAlwaysAllowed" ? parseBlockerSites(getSetting("agentAlwaysAllowedSites", "")) : []);
  const downloadsFolder = $derived(getSetting("downloadsFolder", ""));
  const percentFormat = $derived(new Intl.NumberFormat(getFormatLocale(), { style: "percent" }));

  // The passwords row names the manager the user already has, by its own short name rather than its store title.
  const passwordManagers = $derived(
    id === "passwordManager"
      ? PASSWORD_MANAGERS.filter((manager) => getExtensions().some((extension) => extension.id === manager.id && extension.isEnabled)).map((manager) => manager.name)
      : [],
  );

  // The memory row describes the preset in effect, the device row the displays connected now and
  // what is remembered for them, and the version row the build running.
  const title = $derived.by(() => {
    if (id === "deviceSetup") return deviceSetup.label || t("settings.devices.builtinOnly");
    if (id === "appUpdates") return t("settings.items.appUpdates.title", { version: updater?.version ?? "" });
    if (passwordManagers.length > 0) return t("settings.items.passwordManager.installedTitle");
    return t(settingTitleKey(id));
  });
  const description = $derived.by(() => {
    if (passwordManagers.length > 0) return new Intl.ListFormat(getFormatLocale(), { type: "conjunction" }).format(passwordManagers);
    if (id === "appUpdates") {
      if (versionClicks >= 7) return t("settings.items.appUpdates.developerTools");
      // The engine follows the update status, so a report can say which WebKit ran, the system's or Lilo's fork.
      const version = updater?.webKitVersion;
      const engine = version ? ` · ${updater.webKitFork ? t("settings.items.appUpdates.webKitFork", { version }) : `WebKit ${version}`}` : "";
      if (updater && !updater.available) return t("settings.items.appUpdates.unavailable") + engine;
      if (!updater?.lastCheck) return t(settingDescriptionKey(id)) + engine;
      const time = new Intl.DateTimeFormat(getFormatLocale(), { dateStyle: "medium", timeStyle: "short" }).format(updater.lastCheck * 1000);
      return t("settings.items.appUpdates.lastChecked", { time }) + engine;
    }
    if (id === "checkExtensionUpdates") {
      if (updateCheck.checking) return t("settings.extensionUpdates.checking");
      if (!updateCheck.lastCheck) return t(settingDescriptionKey(id));
      const parts = [
        updateCheck.updated
          ? t("settings.extensionUpdates.updated", { count: updateCheck.updated })
          : updateCheck.available
            ? t("settings.extensionUpdates.available", { count: updateCheck.available })
            : t("settings.extensionUpdates.upToDate"),
      ];
      if (updateCheck.failed) parts.push(t("settings.extensionUpdates.failed", { count: updateCheck.failed }));
      const time = new Intl.DateTimeFormat(getFormatLocale(), { timeStyle: "short" }).format(updateCheck.lastCheck * 1000);
      parts.push(t("settings.extensionUpdates.lastChecked", { time }));
      return parts.join(" · ");
    }
    if (id === "filterLists" && blockerStatus) {
      if (!blockerStatus.updated) return t(settingDescriptionKey(id));
      const updated = new Intl.DateTimeFormat(getFormatLocale(), { dateStyle: "medium", timeStyle: "short" })
        .format(blockerStatus.updated * 1000);
      return [t("settings.filterLists.summary", { count: blockerStatus.lists }), t("settings.filterLists.updated", { time: updated })].join(" · ");
    }
    if (id !== "deviceSetup") return t(settingDescriptionKey(id));
    const remembered = (["camera", "input", "output"] as const)
      .filter((role) => deviceSetup[role])
      .map((role) => t(`settings.devices.${role}`, { name: deviceSetup[role] ?? "" }));
    return remembered.length > 0 ? remembered.join(" · ") : t("settings.devices.nothingYet");
  });

  function changeLocale(value: string): void {
    if (!isSupportedLocale(value)) return;
    setLocale(value);
    setSetting("locale", value);
  }
</script>

{#snippet tile(glyph: SettingsGlyph)}
  <span class="glyph" aria-hidden="true"><SettingsIcon name={glyph} /></span>
{/snippet}

{#snippet plus()}
  <svg width="12" height="12" viewBox="0 0 12 12" fill="none" aria-hidden="true"><path d="M6 2v8M2 6h8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" /></svg>
{/snippet}

{#if id === "externalLinkRules"}
  <SettingsLinkRules />
{:else if id === "theme"}
  <div class="picker-row"><ThemePicker /></div>
{:else if id === "lifecyclePreset"}
  <!-- One radio row per preset, its description under it. -->
  {#each LIFECYCLE_PRESETS as preset (preset)}
    <label class="choice-row">
      <input
        type="radio"
        name="lifecyclePreset"
        value={preset}
        checked={getSetting("lifecyclePreset", "balanced") === preset}
        onchange={() => setSetting("lifecyclePreset", preset)}
      />
      <span class="choice-copy">
        <span class="choice-title">{t(`settings.lifecycle.${preset}`)}</span>
        <span class="choice-description">{t(`settings.lifecycle.${preset}Desc`)}</span>
      </span>
    </label>
  {/each}
{:else if id === "blockerSites"}
  {#each blockerSites as host (host)}
    <UiListRow title={host}>
      {#snippet icon()}<SiteFavicon url={`https://${host}`} title={host} size={20} tile />{/snippet}
      {#snippet action()}
        <UiButton variant="ghost" onclick={() => settingsActions.toggleBlockerAllowlist(host)}>{t("settings.blockerSites.resume")}</UiButton>
      {/snippet}
    </UiListRow>
  {:else}
    <UiListRow {title} {description} />
  {/each}
{:else if id === "agentAlwaysAllowed"}
  <UiListRow {title} {description} />
  {#each alwaysAllowed as host (host)}
    <UiListRow title={host}>
      {#snippet icon()}<SiteFavicon url={`https://${host}`} title={host} size={20} tile />{/snippet}
      {#snippet action()}
        <button
          class="remove"
          type="button"
          aria-label={t("settings.items.agentAlwaysAllowed.remove", { host })}
          use:tooltip={t("settings.items.agentAlwaysAllowed.remove", { host })}
          onclick={() => setSetting("agentAlwaysAllowedSites", JSON.stringify(alwaysAllowed.filter((entry) => entry !== host)))}
        >
          <svg width="10" height="10" viewBox="0 0 10 10" fill="none" aria-hidden="true"><path d="m2.5 2.5 5 5m0-5-5 5" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" /></svg>
        </button>
      {/snippet}
    </UiListRow>
  {/each}
{:else if id === "newSpace"}
  <div class="add-row">
    <UiButton variant="ghost" onclick={openAddEditor}>{@render plus()}{title}</UiButton>
  </div>
{:else if link}
  <UiLinkRow {title} {description} count={siteCount} onclick={link} />
{:else if id === "appUpdates"}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div onclick={clickVersion}>
    <UiListRow {title} {description}>
      {#snippet action()}
        <UiButton disabled={!updater?.available} onclick={() => settingsActions.checkForUpdates()}>{t("settings.items.appUpdates.check")}</UiButton>
      {/snippet}
    </UiListRow>
  </div>
{:else}
<UiListRow {title} {description} icon={permission ? permissionIcon : undefined}>
  {#if id === "appIcon"}
    <AppIconPicker />
  {:else if id === "tabPosition"}
    <LayoutPicker />
  {/if}
  {#snippet action()}
    {#if id === "littleWindowHotKey" && shortcutKeys("littleWindow.new")}
      <kbd class="keycap" aria-hidden="true">{shortcutKeys("littleWindow.new")}</kbd>
    {:else if id === "seasonalAppIcon" && seasonalPreview}
      <img class="seasonal-preview" src={seasonalPreview} alt="" width="28" height="28" />
    {/if}
    {#if id === "dockCallsInSidebar"}
      <UiSegmented
        value={getSetting("dockCallsInSidebar", "true")}
        options={[
          { value: "true", label: t("settings.callDock.sidebar") },
          { value: "false", label: t("settings.callDock.floating") },
        ]}
        ariaLabel={title}
        onchange={(value) => setSetting("dockCallsInSidebar", value)}
      />
    {:else if toggle}
      <UiToggle
        ariaLabel={title}
        checked={getSetting(toggle.key, String(toggle.fallback)) === "true"}
        onchange={(checked) => setSetting(toggle.key, checked ? "true" : "false")}
      />
    {:else if permission}
      <UiSelect
        value={getSetting(permission.key, "ask")}
        options={[
          { value: "ask", label: t("settings.permissionDefaults.ask") },
          { value: "block", label: t("settings.permissionDefaults.block") },
        ]}
        ariaLabel={title}
        onchange={(value) => setSetting(permission.key, value)}
      />
    {:else if opener}
      <UiButton onclick={opener.open}>{t(opener.labelKey)}</UiButton>
    {:else if id === "defaultBrowser"}
      {#if getDefaultBrowserStatus().isDefault}
        <UiBadge tone="success">{t("settings.defaultBrowserActive")}</UiBadge>
      {:else}
        <UiButton onclick={() => settingsActions.setDefaultBrowser()}>{t("urlBar.defaultBrowserSet")}</UiButton>
      {/if}
    {:else if id === "importBrowsers"}
      <UiButton onclick={() => { closeSettingsShell(); startOnboarding("import"); }}>{t("settings.importBrowsersAction")}</UiButton>
    {:else if id === "passwordManager"}
      <UiButton onclick={() => { closeSettingsShell(); startOnboarding("passwords"); }}>{t(passwordManagers.length > 0 ? "settings.passwordManagerChange" : "settings.passwordManagerAction")}</UiButton>
    {:else if id === "replayOnboarding"}
      <UiButton onclick={() => { closeSettingsShell(); startOnboarding("full"); }}>{t("settings.replayOnboardingAction")}</UiButton>
    {:else if id === "language"}
      <UiSelect
        value={getLocale()}
        options={SUPPORTED_LOCALES.map((entry) => ({ value: entry.code, label: entry.label }))}
        ariaLabel={title}
        onchange={changeLocale}
      />
    {:else if id === "addressPlacement"}
      <UiSegmented
        value={getAddressPlacement()}
        options={ADDRESS_PLACEMENTS.map((placement) => ({ value: placement, label: t(`settings.addressPlacement.${placement}`) }))}
        ariaLabel={title}
        onchange={(value) => setAddressPlacement(value as AddressPlacement)}
      />
    {:else if id === "defaultZoom"}
      <UiSelect
        value={getSetting("defaultZoom", "1.0")}
        options={ZOOM_LEVELS.map((level) => ({ value: level, label: percentFormat.format(Number(level)) }))}
        ariaLabel={title}
        onchange={(value) => setSetting("defaultZoom", value)}
      />
    {:else if id === "minimumFontSize"}
      <UiSelect
        value={getSetting("minimumFontSize", "0")}
        options={MINIMUM_FONT_SIZES.map((size) => ({
          value: size,
          label: size === "0" ? t("settings.items.minimumFontSize.none") : t("settings.items.minimumFontSize.points", { size }),
        }))}
        ariaLabel={title}
        onchange={(value) => setSetting("minimumFontSize", value)}
      />
    {:else if id === "externalLinkDefault"}
      <UiSelect
        value={getSetting("externalLinkDefault", "current")}
        options={[
          { value: "current", label: t("settings.linkRules.currentSpace") },
          { value: "little", label: t("settings.linkRules.littleWindow") },
          ...getSpaces()
            .filter((space) => !space.isPrivate && !isAgentsSpace(space.id))
            .map((space) => ({ value: space.id, label: `${space.icon} ${space.name}` })),
        ]}
        ariaLabel={title}
        onchange={(value) => setSetting("externalLinkDefault", value)}
      />
    {:else if id === "agentConversationPlacement"}
      <UiSelect
        value={getSetting("agentConversationPlacement", "mini")}
        options={[
          { value: "mini", label: t("settings.items.agentConversationPlacement.mini") },
          { value: "tab", label: t("settings.items.agentConversationPlacement.tab") },
        ]}
        ariaLabel={title}
        onchange={(value) => setSetting("agentConversationPlacement", value)}
      />
    {:else if id === "agentSystemPrompt"}
      <AgentPromptPicker />
    {:else if id === "searchEngine"}
      <UiSelect
        value={getSetting("searchEngine", "google")}
        options={parseSearchEngines(getSetting("searchEngines", "")).map((engine) => ({ value: engine.id, label: engine.name }))}
        ariaLabel={title}
        onchange={(value) => setSetting("searchEngine", value)}
      />
    {:else if id === "downloadsFolder"}
      <!-- The folder in use, and Other... to pick another, as macOS folder menus do. -->
      <UiSelect
        value="current"
        options={[
          { value: "current", label: formatDownloadsFolderLabel(downloadsFolder, t("settings.downloadsFolderFallback")) },
          { value: "other", label: t("settings.downloadsFolderOther") },
        ]}
        ariaLabel={title}
        onchange={(value) => {
          if (value === "other") settingsActions.chooseDownloadsFolder();
        }}
      />
    {:else if id === "autoplay"}
      <UiSegmented
        value={getSetting("autoplayPolicy", "audio")}
        options={["none", "audio", "all"].map((policy) => ({ value: policy, label: t(`settings.autoplay.${policy}`) }))}
        ariaLabel={title}
        onchange={(value) => setSetting("autoplayPolicy", value)}
      />
    {:else if id === "autoUpdate"}
      <UiToggle
        ariaLabel={title}
        disabled={!updater?.available}
        checked={updater?.automatic ?? false}
        onchange={(checked) => settingsActions.setAutomaticUpdates(checked)}
      />
    {:else if id === "folderAutoLock"}
      <UiSelect
        value={getSetting("folderAutoLockMinutes", "15")}
        options={["5", "15", "30", "60"].map((minutes) => ({ value: minutes, label: t("settings.folderAutoLock.minutes", { count: minutes }) }))}
        ariaLabel={title}
        onchange={(value) => setSetting("folderAutoLockMinutes", value)}
      />
    {:else if id === "blockerAllowedDomains"}
      <span class="mono-field">
        <UiTextField
          value={getSetting("contentBlockerAllowedDomains", "")}
          placeholder={t("settings.items.blockerAllowedDomains.placeholder")}
          ariaLabel={title}
          oncommit={(value) => setSetting("contentBlockerAllowedDomains", value.trim())}
        />
      </span>
    {:else if id === "filterLists"}
      <UiButton busy={blockerStatus?.updating} onclick={() => settingsActions.updateFilterLists()}>
        {t("settings.filterLists.update")}
      </UiButton>
    {:else if id === "clearData"}
      <UiButton variant="danger" onclick={openClearBrowsingData}>{t("settings.items.clearData.button")}</UiButton>
    {:else if id === "checkExtensionUpdates"}
      <UiButton disabled={updateCheck.checking} onclick={checkExtensionUpdates}>{t("settings.extensionUpdates.checkNow")}</UiButton>
    {:else if id === "loadUnpacked"}
      <UiButton onclick={() => extensionActions.loadUnpacked()}>{t("extensions.loadUnpacked")}</UiButton>
    {:else if id === "deviceSetup"}
      <UiButton variant="ghost" onclick={() => settingsActions.forgetDeviceSetup()}>{t("settings.devices.forget")}</UiButton>
    {/if}
  {/snippet}
</UiListRow>
{/if}

{#snippet permissionIcon()}{@render tile(permission!.glyph)}{/snippet}

<style>
  .glyph {
    display: grid;
    place-items: center;
    width: 16px;
    height: 16px;
    color: var(--text-muted);
  }

  .glyph :global(.settings-icon-svg) {
    width: 16px;
    height: 16px;
  }

  .picker-row {
    padding: 16px 14px 14px;
  }

  .add-row {
    display: flex;
    padding: 6px 8px;
  }

  .add-row :global(.ui-button-label) {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }

  .seasonal-preview {
    border-radius: var(--radius-sm);
  }

  .mono-field {
    width: 220px;
  }

  .mono-field :global(.ui-text-field) {
    font-family: ui-monospace, "SF Mono", Menlo, monospace;
    font-size: var(--font-size-xs);
  }

  .remove {
    display: grid;
    place-items: center;
    width: 22px;
    height: 22px;
    padding: 0;
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-muted);
    cursor: pointer;
    transition: background var(--motion-duration-fast), color var(--motion-duration-fast);
  }

  .remove:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .remove:focus-visible {
    outline: var(--focus-outline);
    outline-offset: 1px;
  }

  .choice-row {
    display: flex;
    align-items: flex-start;
    gap: 12px;
    padding: 11px 14px;
    cursor: pointer;
  }

  .choice-row input {
    flex: none;
    width: 14px;
    height: 14px;
    margin: 2px 0 0;
    accent-color: var(--accent);
  }

  .choice-row input:focus-visible {
    outline: var(--focus-outline);
    outline-offset: 1px;
  }

  .choice-copy {
    display: grid;
    gap: 2px;
  }

  .choice-title {
    color: var(--text-primary);
    font-size: var(--font-size-md);
  }

  .choice-description {
    color: var(--text-muted);
    font-size: var(--font-size-sm);
    line-height: 1.4;
  }
</style>
