<script lang="ts">
  import { dismissable } from "../../lib/actions/dismissable";
  import { menuKeys } from "../../lib/actions/menuKeys";
  import type { BridgeProfileSnapshot } from "../../lib/bridge/protocol";
  import { profileActions } from "../../lib/bridge/actions";
  import { getFormatLocale, t } from "../../lib/i18n/state.svelte";
  import { tooltip } from "../../lib/tooltip";
  import { popoverOut } from "../../lib/motion/restingTransitions";
  import { showProfileExtensions } from "../../stores/extensions.svelte";
  import { openClearBrowsingData, openSettings } from "../../stores/panels.svelte";
  import { getActiveProfileId } from "../../stores/profiles.svelte";
  import type { SpaceState } from "../../stores/spaces.svelte";
  import UiConfirmModal from "../ui/UiConfirmModal.svelte";
  import { PASTEL_COLORS, profileRemoval } from "./profilesModel";
  import UiSelect from "../ui/UiSelect.svelte";
  import UiTextField from "../ui/UiTextField.svelte";

  let {
    profile,
    users,
    usage,
    extensionCount,
  }: {
    profile: BridgeProfileSnapshot;
    users: BridgeProfileSnapshot[];
    usage: Map<string, SpaceState[]>;
    extensionCount: number | undefined;
  } = $props();

  let menuOpen = $state(false);
  let renaming = $state(false);
  let recoloring = $state(false);
  let confirmingRemove = $state(false);
  let moveTo = $state("");
  let moreButton: HTMLButtonElement | undefined = $state();

  const spaces = $derived(usage.get(profile.id) ?? []);
  const removal = $derived(profileRemoval(profile, users, usage));
  const isActive = $derived(getActiveProfileId() === profile.id);
  const listFormat = $derived(new Intl.ListFormat(getFormatLocale(), { type: "conjunction" }));
  const detail = $derived(
    new Intl.ListFormat(getFormatLocale(), { type: "unit" }).format([
      t("settings.notes.spaces", { count: spaces.length }),
      ...(extensionCount === undefined ? [] : [t("settings.profiles.extensionCount", { count: extensionCount })]),
    ]),
  );

  function rename(value: string): void {
    renaming = false;
    const name = value.trim();
    if (name && name !== profile.name) profileActions.update({ id: profile.id, name });
  }

  function closeColors(): void {
    recoloring = false;
    moreButton?.focus();
  }

  function recolor(color: string): void {
    closeColors();
    if (color !== profile.color) profileActions.update({ id: profile.id, color });
  }

  function pick(action: () => void): void {
    menuOpen = false;
    action();
  }

  function manageExtensions(): void {
    showProfileExtensions(profile.id);
    openSettings("extensions");
  }

  function startRemove(): void {
    const targets = removal.targets;
    moveTo = (targets.find((candidate) => candidate.isDefault) ?? targets[0])?.id ?? "";
    confirmingRemove = true;
  }
</script>

<div class="profile-row" style:--profile-color={profile.color}>
  <div class="card-top">
    <span class="avatar" aria-hidden="true">{Array.from(profile.name)[0]?.toUpperCase()}</span>
    {#if renaming}
      <!-- The field commits on change only: leaving it unchanged, by Enter, Escape or a click
           away, has to close it here. -->
      <span
        class="rename-field"
        role="presentation"
        {@attach (node) => node.querySelector("input")?.select()}
        onfocusout={() => (renaming = false)}
        onkeydown={(event) => {
          const input = event.target as HTMLInputElement;
          if (event.key === "Escape") {
            // Restored before the blur so the field reports no change.
            event.preventDefault();
            input.value = profile.name;
          }
          if (event.key === "Enter" || event.key === "Escape") input.blur();
        }}
      >
        <UiTextField value={profile.name} ariaLabel={t("settings.profiles.rename")} oncommit={rename} />
      </span>
    {:else}
      <span class="card-copy">
        <span class="card-name">{profile.name}</span>
        <span class="card-detail">{detail}</span>
      </span>
    {/if}
    <div class="menu-anchor" data-profile-menu={profile.id}>
      <button
        bind:this={moreButton}
        class="more-btn"
        aria-label={t("settings.profiles.actions", { name: profile.name })}
        aria-haspopup="menu"
        aria-expanded={menuOpen}
        onclick={() => (menuOpen = !menuOpen)}
      >
        <svg width="14" height="14" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true">
          <circle cx="3.5" cy="8" r="1.3" /><circle cx="8" cy="8" r="1.3" /><circle cx="12.5" cy="8" r="1.3" />
        </svg>
      </button>
      {#if menuOpen}
        <div
          class="profile-menu float-surface float-popover"
          out:popoverOut
          role="menu"
          tabindex="-1"
          {@attach dismissable({ onDismiss: () => (menuOpen = false), ignore: ".more-btn", returnFocus: moreButton })}
          {@attach menuKeys}
          {@attach (node) => node.querySelector("button")?.focus()}
          onkeydown={(event) => {
            // Handled here so the settings surface, which also closes on Escape, keeps open.
            if (event.key !== "Escape") return;
            event.preventDefault();
            menuOpen = false;
            moreButton?.focus();
          }}
        >
          <button class="float-row" role="menuitem" onclick={() => pick(() => (renaming = true))}>
            {t("settings.profiles.rename")}
          </button>
          <button class="float-row" role="menuitem" onclick={() => pick(() => (recoloring ? closeColors() : (recoloring = true)))}>
            {t("settings.profiles.changeColor")}
          </button>
          <button class="float-row" role="menuitem" onclick={() => pick(manageExtensions)}>
            {t("settings.profiles.manageExtensions")}
          </button>
          <!-- The clear-data flow acts on the window's own profile only. -->
          {#if isActive}
            <button class="float-row" role="menuitem" onclick={() => pick(openClearBrowsingData)}>
              {t("settings.profiles.clearData")}
            </button>
          {/if}
          <div class="menu-separator" role="separator"></div>
          <!-- Tooltip on a wrapper span: disabled buttons swallow the pointer events. -->
          <span use:tooltip={{ text: t("settings.profiles.lastProfile"), disabled: removal.removable }}>
            <button
              class="float-row danger"
              role="menuitem"
              disabled={!removal.removable}
              onclick={() => pick(startRemove)}
            >
              {t("settings.profiles.remove")}
            </button>
          </span>
        </div>
      {/if}
    </div>
  </div>

  {#if recoloring}
    <!-- Opens on the current color; Escape keeps it, handled here so Settings stays open. A press
         in the card's menu keeps it open, so Change color toggles it rather than reopening it. -->
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <div
      class="recolor-row"
      role="group"
      aria-label={t("settings.profiles.changeColor")}
      {@attach dismissable({ onDismiss: () => (recoloring = false), ignore: `[data-profile-menu="${profile.id}"]` })}
      {@attach (node) => (node.querySelector<HTMLElement>(".mini-swatch.selected") ?? node.querySelector<HTMLElement>(".mini-swatch"))?.focus()}
      onkeydown={(event) => {
        if (event.key !== "Escape") return;
        event.preventDefault();
        closeColors();
      }}
    >
      {#each PASTEL_COLORS as color, index (color)}
        <button
          class="mini-swatch"
          class:selected={profile.color === color}
          style:background={color}
          aria-label={t("common.colorSwatch", { number: String(index + 1) })}
          aria-pressed={profile.color === color}
          onclick={() => recolor(color)}
        ></button>
      {/each}
    </div>
  {/if}

</div>

<UiConfirmModal
  visible={confirmingRemove}
  title={t("settings.profiles.deleteTitle", { name: profile.name })}
  message={removal.moving.length > 0 ? t("settings.profiles.deleteMessageSpaces") : t("settings.profiles.deleteMessage")}
  confirmLabel={t("settings.profiles.removeNamed", { name: profile.name })}
  confirmDisabled={!removal.removable}
  confirmAction={() => {
    confirmingRemove = false;
    profileActions.delete(profile.id, moveTo);
  }}
  cancelAction={() => (confirmingRemove = false)}
>
  {#if removal.moving.length > 0}
    <div class="move-row">
      <span>{t("settings.profiles.moveSpaces", { spaces: listFormat.format(removal.moving.map((space) => `${space.icon} ${space.name}`)) })}</span>
      <UiSelect
        value={moveTo}
        options={removal.targets.map((target) => ({ value: target.id, label: target.name }))}
        ariaLabel={t("settings.profiles.moveTarget")}
        onchange={(value) => (moveTo = value)}
      />
    </div>
  {/if}
</UiConfirmModal>

<style>
  .profile-row {
    display: grid;
    gap: 10px;
    padding: 11px 14px;
  }

  .avatar {
    flex: none;
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    border-radius: 50%;
    background: var(--profile-color);
    /* Profile colors are pastels: the initial takes a deep shade of the same hue. */
    color: color-mix(in srgb, var(--profile-color) 30%, black);
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-semibold);
  }

  .card-top {
    display: flex;
    align-items: center;
    gap: 14px;
    min-width: 0;
  }

  .card-copy {
    flex: 1;
    display: grid;
    gap: 2px;
    min-width: 0;
  }

  .card-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-primary);
    font-size: var(--font-size-md);
  }

  .card-detail {
    color: var(--text-muted);
    font-size: var(--font-size-sm);
    font-variant-numeric: tabular-nums;
  }

  .rename-field {
    flex: 1;
    min-width: 0;
  }

  .menu-anchor {
    position: relative;
    margin-left: auto;
    flex: none;
  }

  .more-btn {
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    padding: 0;
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-muted);
    cursor: pointer;
  }

  .more-btn:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .more-btn:focus-visible {
    outline: var(--focus-outline);
  }

  .profile-menu {
    position: absolute;
    top: calc(100% + 4px);
    right: 0;
    z-index: 5;
    min-width: 180px;
  }

  .float-row.danger {
    color: var(--danger-text);
  }

  .float-row:disabled {
    opacity: var(--disabled-opacity);
    cursor: default;
  }

  .menu-separator {
    margin: 2px 6px;
    border-top: 1px solid var(--separator);
  }

  .recolor-row {
    display: flex;
    padding-left: 42px;
    flex-wrap: wrap;
    gap: 6px;
  }

  .mini-swatch {
    width: 20px;
    height: 20px;
    padding: 0;
    border: 1px solid var(--text-primary-tint-12);
    border-radius: 50%;
    cursor: pointer;
  }

  .mini-swatch.selected {
    box-shadow: 0 0 0 2px var(--bg-primary), 0 0 0 3.5px var(--text-primary);
  }

  .mini-swatch:focus-visible {
    outline: var(--focus-outline);
    outline-offset: 2px;
  }

  .move-row {
    display: grid;
    gap: 8px;
    margin-top: 12px;
    color: var(--text-primary);
    font-size: var(--font-size-md);
  }
</style>
