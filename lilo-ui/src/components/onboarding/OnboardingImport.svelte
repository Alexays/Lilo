<script lang="ts">
  import { untrack } from "svelte";
  import { fade, slide } from "svelte/transition";
  import { t } from "../../lib/i18n/state.svelte";
  import { announce } from "../../lib/announce";
  import { importActions } from "../../lib/bridge/actions";
  import type { ImportSourceInfo } from "../../lib/bridge/protocol";
  import { prefersReducedMotion } from "../../lib/motion/reducedMotion";
  import { IMPORT_KINDS, importStatus, PASSWORD_MANAGERS, profileKey, toggleSource } from "./onboardingModel";
  import { getExtensions, getInstallOutcome, installStoreExtension, isExtensionInstalling } from "../../stores/extensions.svelte";
  import { getImportState, getOnboarding, goBack, goNext, importedSummary, runSelectedImport, setImportChoices } from "../../stores/onboarding.svelte";

  const onboarding = getOnboarding();
  const importState = getImportState();
  // Opened from Settings for a password manager: the browsers stay out of it.
  const browsers = $derived(onboarding.mode !== "passwords");
  const choices = $derived(importState.choices);
  const sources = $derived(importState.sources ?? []);
  const finished = $derived(importState.summary !== null);
  const importedList = $derived(importedSummary(IMPORT_KINDS));
  const doneText = $derived(importedList ? t("onboarding.import.done", { list: importedList }) : t("onboarding.import.nothing"));
  const status = $derived(importStatus(importState.plan, importState.progress));
  const stepKey = $derived(status.phase ? `${status.phase.sourceId}/${status.phase.profileId}/${status.phase.kind}` : "");
  const stepLabel = $derived.by(() => {
    const phase = status.phase;
    if (!phase) return "";
    const progress = importState.progress;
    if (phase.kind === "extensions" && progress?.kind === "extensions" && progress.total > 0) {
      return t("onboarding.import.step.extensionsCount", { current: progress.done + 1, total: progress.total });
    }
    const source = sources.find((candidate) => candidate.id === phase.sourceId);
    const profile = source?.profiles.find((candidate) => candidate.id === phase.profileId);
    const from = source && profile && source.profiles.length > 1 ? profile.name : (source?.name ?? phase.sourceId);
    return t(`onboarding.import.step.${phase.kind}`, { from });
  });
  const motion = prefersReducedMotion() ? 0 : 200;
  const chosenSources = $derived(sources.filter((source) => source.profiles.some((profile) => choices.profiles.includes(profileKey(source.id, profile.id)))));
  const chosenExtensions = $derived(
    chosenSources.flatMap((source) => source.profiles
      .filter((profile) => choices.profiles.includes(profileKey(source.id, profile.id)))
      .flatMap((profile) => profile.extensions)),
  );
  const failures = $derived(
    (importState.summary ?? []).filter((item) => item.error).map((item) => {
      const cause = item.error === "other" ? "" : `: ${t(`onboarding.import.cause.${item.error}`)}`;
      return `${sources.find((source) => source.id === item.sourceId)?.name ?? item.sourceId} (${t(`onboarding.import.kind.${item.kind}`)}${cause})`;
    }),
  );
  // Only Chromium cookies go through the Keychain prompt worth announcing, and only while they import.
  const keychainPrompt = $derived(importState.running && status.phase?.kind === "cookies"
    && sources.find((source) => source.id === status.phase?.sourceId)?.family === "chromium");
  const installed = $derived(new Set(getExtensions().map((ext) => ext.id)));
  const canImport = $derived(browsers && !finished && sources.length > 0);
  // Chrome and its kin keep sign-ins in the Keychain, which asks once.
  const asksKeychain = $derived(choices.kinds.includes("cookies") && chosenSources.some((source) => source.family === "chromium"));
  // A sub-step of Import; from Settings, the whole screen.
  let showPasswords = $state(false);
  const passwords = $derived(!browsers || showPasswords);
  let failedIcons = $state<Record<string, true>>({});
  let continueButton = $state<HTMLButtonElement | null>(null);

  // The import runs for a while with no focus change: its outcome is spoken once, as it lands, and Continue
  // takes the focus the disabled Import button lost.
  let outcomeSpoken = untrack(() => finished);
  $effect(() => {
    if (!finished || outcomeSpoken) return;
    outcomeSpoken = true;
    announce([
      doneText,
      failures.length > 0 ? t("onboarding.import.partial", { list: failures.join(", ") }) : "",
    ].filter(Boolean).join(" "));
    queueMicrotask(() => { if (document.activeElement === document.body) continueButton?.focus({ preventScroll: true }); });
  });

  function toggle<T>(list: T[], value: T): T[] {
    return list.includes(value) ? list.filter((item) => item !== value) : [...list, value];
  }

  /** The profile the card imports: the first chosen one, else the one a click would choose. */
  function profileLabel(source: ImportSourceInfo): string {
    const chosen = source.profiles.filter((profile) => choices.profiles.includes(profileKey(source.id, profile.id)));
    return (chosen[0] ?? source.profiles[0])?.name ?? "";
  }
</script>

{#snippet logo(source: ImportSourceInfo)}
  <span class="ob-tile">
    {#if source.iconDataURL}
      <img src={source.iconDataURL} alt="" width="28" height="28" />
    {:else}
      <span class="letter" data-family={source.family} aria-hidden="true">{source.name[0]}</span>
    {/if}
  </span>
{/snippet}

{#snippet managerIcon(id: string, name: string)}
  <span class="ob-tile">
    {#if !failedIcons[id]}
      <!-- Each extension's own icon, shipped in the app bundle (scripts/generate_password_manager_icons.py). -->
      <img src="./password-managers/{id}.png" alt="" width="28" height="28" onerror={() => (failedIcons[id] = true)} />
    {:else}
      <span aria-hidden="true">{name[0]}</span>
    {/if}
  </span>
{/snippet}

{#if passwords}
  <div class="ob-body">
    <div class="ob-head">
      <h2>{t("onboarding.passwords.title")}</h2>
      <p class="ob-sub">{t("onboarding.passwords.subtitle")}</p>
    </div>
    <div class="ob-group managers" role="list">
      {#each PASSWORD_MANAGERS as manager (manager.id)}
        <div class="ob-row" class:soon={manager.soon} role="listitem">
          {@render managerIcon(manager.id, manager.name)}
          <span class="ob-text name">{manager.name}<small>{getInstallOutcome(manager.id) === "failed" ? t("onboarding.passwords.failed") : t(`onboarding.passwords.managers.${manager.key}`)}</small></span>
          {#if manager.soon}
            <span class="ob-pill">{t("onboarding.passwords.soon")}</span>
          {:else if installed.has(manager.id)}
            <span class="ob-pill ok">{t("onboarding.passwords.added")}</span>
          {:else}
            <button class="ob-btn sm" aria-label={t("onboarding.passwords.addNamed", { name: manager.name })}
              disabled={isExtensionInstalling(manager.id)} onclick={() => installStoreExtension(manager.id)}>
              {isExtensionInstalling(manager.id) ? t("onboarding.passwords.adding") : t("onboarding.passwords.add")}
            </button>
          {/if}
        </div>
      {/each}
    </div>
  </div>
  <div class="ob-foot">
    {#if browsers}
      <button class="ob-btn ghost" onclick={() => (showPasswords = false)}>{t("onboarding.back")}</button>
      <button class="ob-btn primary" onclick={() => (showPasswords = false)}>{t("onboarding.essentials.defaultDone")}</button>
    {:else}
      <span></span>
      <button class="ob-btn primary" onclick={goNext}>{t("onboarding.essentials.defaultDone")}</button>
    {/if}
  </div>
{:else}
  <div class="ob-body">
    <div class="ob-head">
      <h2>{t("onboarding.import.title")}</h2>
      <p class="ob-sub">{t("onboarding.import.subtitle")}</p>
    </div>
    {#if importState.sources === null}
      <p class="note">{t("onboarding.import.scanning")}</p>
    {:else if sources.length === 0}
      <p class="note">{t("onboarding.import.none")}</p>
    {:else}
      <div class="sources" role="group" aria-label={t("onboarding.import.title")}>
        {#each sources as source (source.id)}
          {@const on = chosenSources.includes(source)}
          {#if source.needsFullDiskAccess}
            <button class="ob-option src" disabled={importState.running || finished} onclick={() => importActions.openFullDiskAccessSettings()}>
              {@render logo(source)}
              <span class="ob-text">{source.name}<small class="allow">{t("onboarding.import.allow")}</small></span>
            </button>
          {:else}
            <button class="ob-option src" class:on aria-pressed={on} disabled={importState.running || finished}
              onclick={() => setImportChoices(toggleSource(source, choices))}>
              {@render logo(source)}
              <span class="ob-text">{source.name}<small>{profileLabel(source)}</small></span>
              <span class="ob-mark square" aria-hidden="true"></span>
            </button>
          {/if}
        {/each}
      </div>

      <!-- What to import, then the import itself in the same place. -->
      {#if importState.running}
        <div class="progress">
          <p class="step">{#key stepKey}<span transition:fade={{ duration: motion }}>{stepLabel}</span>{/key}</p>
          <span class="import-track" role="progressbar" aria-label={t("onboarding.import.running")}
            aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(status.fraction * 100)} aria-valuetext={stepLabel}>
            <i style:transform="scaleX({status.fraction})"></i>
          </span>
          {#if keychainPrompt}<p class="notice">{t("onboarding.import.keychainNote")}</p>{/if}
        </div>
      {:else if finished}
        <div class="progress">
          <p class="note done">{doneText}</p>
          {#if failures.length > 0}<p class="note">{t("onboarding.import.partial", { list: failures.join(", ") })}</p>{/if}
        </div>
      {:else if chosenSources.length > 0}
        <p class="label" id="onboarding-kinds">{t("onboarding.import.kinds")}</p>
        <div class="checklist" role="group" aria-labelledby="onboarding-kinds">
          {#each IMPORT_KINDS as kind (kind)}
            {@const on = choices.kinds.includes(kind)}
            <button class="check" class:on role="checkbox" aria-checked={on} onclick={() => setImportChoices({ ...choices, kinds: toggle(choices.kinds, kind) })}>
              <span class="ob-mark square" aria-hidden="true"></span>{t(`onboarding.import.kind.${kind}`)}
            </button>
          {/each}
        </div>
        {#if asksKeychain}<p class="notice" transition:slide={{ duration: motion }}>{t("onboarding.import.keychainNote")}</p>{/if}
        {#each chosenSources as source (source.id)}
          {#if source.profiles.length > 1}
            <p class="label">{t("onboarding.import.profiles", { browser: source.name })}</p>
            <div class="checklist" role="group" aria-label={t("onboarding.import.profiles", { browser: source.name })}>
              {#each source.profiles as profile (profile.id)}
                {@const key = profileKey(source.id, profile.id)}
                {@const on = choices.profiles.includes(key)}
                <button class="check" class:on role="checkbox" aria-checked={on} onclick={() => setImportChoices({ ...choices, profiles: toggle(choices.profiles, key) })}>
                  <span class="ob-mark square" aria-hidden="true"></span>{profile.name}
                </button>
              {/each}
            </div>
          {/if}
        {/each}
        {#if choices.kinds.includes("extensions") && chosenExtensions.length > 0}
          <p class="label">{t("onboarding.import.extensions")}</p>
          <div class="checklist" role="group" aria-label={t("onboarding.import.extensions")}>
            {#each chosenExtensions as ext (ext.id)}
              {@const on = choices.extensionIds.includes(ext.id)}
              <button class="check" class:on role="checkbox" aria-checked={on} onclick={() => setImportChoices({ ...choices, extensionIds: toggle(choices.extensionIds, ext.id) })}>
                <span class="ob-mark square" aria-hidden="true"></span>{ext.name}
              </button>
            {/each}
          </div>
        {/if}
      {/if}
    {/if}

    <button class="ob-option passwords" onclick={() => (showPasswords = true)}>
      <span class="ob-tile" aria-hidden="true">
        <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
          <circle cx="5.5" cy="10.5" r="3" /><path d="M7.7 8.3 13.5 2.5M11.5 4.5l2 2M10 6l1.5 1.5" />
        </svg>
      </span>
      <span class="ob-text">{t("onboarding.passwords.title")}<small>{t("onboarding.passwords.subtitle")}</small></span>
      <svg class="chevron" width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
        <path d="M3.5 2l3 3-3 3" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" />
      </svg>
    </button>
  </div>

  <div class="ob-foot">
    {#if onboarding.mode === "full"}<button class="ob-btn ghost" disabled={importState.running} onclick={goBack}>{t("onboarding.back")}</button>{:else}<span></span>{/if}
    {#if canImport}
      <button class="ob-btn ghost" disabled={importState.running} onclick={goNext}>{t("onboarding.skip")}</button>
      <button class="ob-btn primary" disabled={importState.running || chosenSources.length === 0} onclick={runSelectedImport}>
        {importState.running ? t("onboarding.import.running") : t("onboarding.import.run")}
      </button>
    {:else}
      <button class="ob-btn primary" bind:this={continueButton} onclick={goNext}>{t("onboarding.continue")}</button>
    {/if}
  </div>
{/if}

<style>
  .sources { display: flex; flex-direction: column; gap: 8px; margin-top: 24px; }
  .ob-option.src { padding: 10px 14px; }
  .ob-option.src .ob-text { font-weight: var(--font-weight-medium); }
  .src .ob-text small.allow { color: var(--accent-ink); }
  .letter { width: 100%; height: 100%; display: grid; place-items: center; border-radius: inherit; color: #fff; font-size: var(--font-size-sm); font-weight: var(--font-weight-bold); background: #6d5ae6; }
  .letter[data-family="safari"] { background: #2f9cf0; } .letter[data-family="firefox"] { background: #ff7139; }

  .label { margin: 20px 4px 8px; font-size: var(--font-size-sm); font-weight: var(--font-weight-medium); color: var(--text-muted); }
  .checklist { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 2px 8px; }
  .check { display: flex; align-items: center; gap: 10px; height: 30px; padding: 0 10px; border: 0; border-radius: var(--radius-md);
    background: transparent; color: var(--text-primary); font: inherit; font-size: var(--font-size-md); text-align: left; cursor: pointer;
    transition: background-color var(--motion-duration-fast); }
  .check:hover { background: var(--bg-hover); }
  .check:focus-visible { outline: var(--focus-outline); outline-offset: -2px; }
  .notice { margin: 10px 0 0; padding: 10px 12px; border-radius: var(--radius-md); background: var(--bg-hover); font-size: var(--font-size-sm); color: var(--text-muted); }

  .progress { margin-top: 20px; }
  .note { margin: 16px 0 0; font-size: var(--font-size-md); color: var(--text-muted); }
  .progress .note { margin-top: 8px; }
  .note.done { margin: 0; color: var(--success-text); font-weight: var(--font-weight-medium); }
  /* Both labels share one cell while they crossfade. */
  .step { display: grid; margin: 0 0 8px; font-size: var(--font-size-md); color: var(--text-secondary); }
  .step span { grid-area: 1 / 1; }
  .import-track { display: block; height: 4px; border-radius: var(--radius-2xs); background: var(--bg-pressed); overflow: hidden; }
  .import-track i { display: block; height: 100%; background: var(--accent-ring); transform-origin: left; transition: transform var(--motion-duration-overlay) var(--motion-ease-standard); }

  .ob-option.passwords { margin-top: 24px; padding: 10px 14px; }
  .ob-option.passwords .ob-text { font-weight: var(--font-weight-medium); }
  .chevron { flex: none; color: var(--text-muted); }
  .managers { margin-top: 24px; }
  .managers .ob-row { padding: 8px 12px; }
  .managers .name { font-weight: var(--font-weight-medium); }
  .ob-row.soon .ob-tile { opacity: .6; }
  @media (prefers-reduced-motion: reduce) { .import-track i { transition: none; } }
</style>
