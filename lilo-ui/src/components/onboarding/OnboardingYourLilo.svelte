<script lang="ts">
  import UiBadge from "../ui/UiBadge.svelte";
  import { MediaQuery } from "svelte/reactivity";
  import UiSegmented from "../ui/UiSegmented.svelte";
  import UiToggle from "../ui/UiToggle.svelte";
  import { t } from "../../lib/i18n/state.svelte";
  import "../../lib/i18n/settingsCatalog";
  import { settingsActions, spaceActions } from "../../lib/bridge/actions";
  import type { AddressPlacement, SpaceMaterial, TabPosition } from "../../lib/bridge/protocol";
  import { PASTEL_COLOR_NAMES, PASTEL_COLORS } from "../settings/profilesModel";
  import { deriveSidebarThemeVariables, spaceSurfaceHex } from "../../lib/sidebarTheme";
  import { effectiveSpaceColor } from "../../lib/spaceColor";
  import { getDefaultBrowserStatus, getSetting, setSetting } from "../../stores/settings.svelte";
  import { getOnboarding, goBack, goNext } from "../../stores/onboarding.svelte";
  import { getActiveSpace } from "../../stores/spaces.svelte";
  import { getDayPart, getWallpaperColor, watchWallpaperColor } from "../../stores/spaceColor.svelte";
  import { getAddressPlacement, getTabPosition, setAddressPlacement, setTabPosition } from "../../stores/tabLayout.svelte";
  import { getActiveTab } from "../../stores/tabs.svelte";
  import { onboardingSteps } from "./onboardingModel";

  const onboarding = getOnboarding();
  const last = $derived(onboardingSteps(onboarding.usage).at(-2) === "yourLilo");
  // The first Space is the one on screen: its color answers the choice right away.
  const space = $derived(getActiveSpace());
  const isDefault = $derived(getDefaultBrowserStatus().isDefault);
  const dark = new MediaQuery("(prefers-color-scheme: dark)");
  const moreContrast = new MediaQuery("(prefers-contrast: more)");
  const SWATCHES = PASTEL_COLORS.slice(0, 5);

  // The preview derives its colors as the sidebar does, from the color the Space's mode makes of its own.
  const mode = $derived(space?.colorMode ?? "fixed");
  const material = $derived(space?.material ?? "solid");
  const windowStyle = $derived.by(() => {
    const color = effectiveSpaceColor(mode, space?.color ?? "", {
      dayPart: getDayPart(),
      pageColor: getActiveTab()?.faviconDominantColor,
      wallpaperColor: getWallpaperColor(),
    });
    return Object.entries(deriveSidebarThemeVariables(color, dark.current, material === "glass", moreContrast.current)).map(([name, value]) => `${name}: ${value}`).join("; ");
  });
  const position = $derived(getTabPosition());
  const address = $derived(getAddressPlacement());
  const vertical = $derived(position === "left" || position === "right");

  // The Wallpaper color source needs its color.
  $effect(() => watchWallpaperColor());

  const THEMES = ["system", "light", "dark"] as const;
  const POSITIONS: TabPosition[] = ["left", "right", "top", "bottom"];
  const ADDRESSES: AddressPlacement[] = ["tabs", "page", "hidden"];
  const MATERIALS: SpaceMaterial[] = ["solid", "glass", "grain"];
</script>

<div class="ob-head">
  <h2>{t("onboarding.yourLilo.title")}</h2>
  <p class="ob-sub">{t("onboarding.yourLilo.subtitle")}</p>
</div>
<div class="ob-body">
  <div class="layout">
    <div class="controls">
      <div class="control">
        <span class="label">{t("onboarding.yourLilo.theme")}</span>
        <UiSegmented value={getSetting("theme", "system")} ariaLabel={t("onboarding.yourLilo.theme")}
          options={THEMES.map((value) => ({ value, label: t(`onboarding.yourLilo.${value}`) }))}
          onchange={(value) => setSetting("theme", value)} />
      </div>
      <div class="control">
        <span class="label">{t("onboarding.yourLilo.tabs")}</span>
        <UiSegmented value={position} ariaLabel={t("onboarding.yourLilo.tabs")}
          options={POSITIONS.map((value) => ({ value, label: t(`settings.tabPosition.${value}`) }))}
          onchange={(value) => setTabPosition(value as TabPosition)} />
      </div>
      <div class="control">
        <span class="label">{t("settings.items.addressPlacement.title")}</span>
        <UiSegmented value={address} ariaLabel={t("settings.items.addressPlacement.title")}
          options={ADDRESSES.map((value) => ({ value, label: t(`settings.addressPlacement.${value}`) }))}
          onchange={(value) => setAddressPlacement(value as AddressPlacement)} />
      </div>
      {#if space}
        <div class="control">
          <span class="label" id="onboarding-color-label">{t("onboarding.yourLilo.color")}</span>
          <div class="swatches" role="radiogroup" aria-labelledby="onboarding-color-label">
            {#each SWATCHES as color, i (color)}
              {@const on = mode !== "page" && mode !== "wallpaper" && space.color === color}
              <button class="swatch" class:on role="radio" aria-checked={on} style:--swatch={spaceSurfaceHex(color, dark.current, moreContrast.current)}
                aria-label={t(`spaceEditor.colorName.${PASTEL_COLOR_NAMES[i]}`)}
                onclick={() => spaceActions.update({ id: space.id, color, colorMode: mode === "time" ? "time" : "fixed" })}></button>
            {/each}
          </div>
        </div>
        <div class="control">
          <span class="label">{t("spaceEditor.materialLabel")}</span>
          <UiSegmented value={material} ariaLabel={t("spaceEditor.materialLabel")}
            options={MATERIALS.map((value) => ({ value, label: t(`spaceEditor.material.${value}`) }))}
            onchange={(value) => spaceActions.update({ id: space.id, material: value as SpaceMaterial })} />
        </div>
      {/if}
    </div>

    <!-- The window as it will look; the real one behind the sheet follows too. -->
    <div class="well" aria-hidden="true">
      <div class="win {material} tabs-{position}" style={windowStyle}>
        <span class="lights"><i></i><i></i><i></i></span>
        <div class="tabs">
          {#if address === "tabs"}<b class="url"></b>{/if}
          {#if vertical}
            {#each [62, 48, 72, 54, 66] as width, i (i)}
              <span class="row" class:sel={i === 1}><i></i><b style:width="{width}%"></b></span>
            {/each}
          {:else}
            {#each [0, 1, 2, 3] as i (i)}
              <span class="row" class:sel={i === 1}><i></i><b></b></span>
            {/each}
          {/if}
        </div>
        <div class="page">{#if address === "page"}<b class="addr"></b>{/if}<b class="title"></b><b></b><b style:width="80%"></b><b style:width="60%"></b></div>
      </div>
    </div>
  </div>

  <h3 class="ob-section">{t("onboarding.yourLilo.essentials")}</h3>
  <div class="ob-group">
    <div class="ob-row">
      <span class="ob-text">{t("onboarding.essentials.blocker")}<small>{t("onboarding.essentials.blockerDesc")}</small></span>
      <UiToggle checked={getSetting("contentBlockerEnabled", "true") === "true"} ariaLabel={t("onboarding.essentials.blocker")}
        onchange={(checked) => setSetting("contentBlockerEnabled", checked ? "true" : "false")} />
    </div>
    <!-- The time of day changes a chosen color only: Lilo's picks bring their own. -->
    {#if space && (mode === "fixed" || mode === "time")}
      <div class="ob-row">
        <span class="ob-text">{t("spaceEditor.followDay")}<small>{t("spaceEditor.followDayHint")}</small></span>
        <UiToggle checked={mode === "time"} ariaLabel={t("spaceEditor.followDay")}
          onchange={(on) => spaceActions.update({ id: space.id, colorMode: on ? "time" : "fixed" })} />
      </div>
    {/if}
    <div class="ob-row">
      <span class="ob-text">{t("onboarding.essentials.default")}<small>{t("onboarding.essentials.defaultDesc")}</small></span>
      {#if isDefault}
        <UiBadge dot="on">{t("onboarding.essentials.defaultDone")}</UiBadge>
      {:else}
        <button class="ob-btn sm" onclick={() => settingsActions.setDefaultBrowser()}>{t("onboarding.essentials.defaultSet")}</button>
      {/if}
    </div>
  </div>
</div>

<div class="ob-foot">
  <button class="ob-btn ghost" onclick={goBack}>{t("onboarding.back")}</button>
  <button class="ob-btn primary" onclick={goNext}>{last ? t("onboarding.letsGo") : t("onboarding.continue")}</button>
</div>

<style>
  .layout { display: flex; flex-wrap: wrap; align-items: flex-start; gap: 24px; margin-top: 24px; }
  .controls { flex: 1 1 280px; min-width: 0; display: flex; flex-direction: column; gap: 16px; }
  .control { display: flex; flex-direction: column; align-items: flex-start; gap: 6px; }
  .label { font-size: var(--font-size-sm); font-weight: var(--font-weight-medium); color: var(--text-muted); }
  .swatches { display: flex; gap: 8px; padding: 2px; }
  .swatch { width: 22px; height: 22px; padding: 0; border: 0; border-radius: var(--radius-chip); background: var(--swatch); cursor: pointer;
    box-shadow: inset 0 0 0 1px var(--separator); transition: box-shadow var(--motion-duration-fast); }
  .swatch.on { box-shadow: 0 0 0 2px var(--bg-elevated), 0 0 0 3.5px var(--swatch); }
  .swatch:focus-visible { outline: var(--focus-outline); outline-offset: 4px; }

  .well { flex: none; padding: 10px; border-radius: var(--radius-lg); background: var(--bg-hover); box-shadow: inset 0 0 0 1px var(--separator); }
  /* A miniature of the window: the sidebar in the Space's color, the page inset in it. */
  .win { position: relative; display: grid; gap: 4px; width: 268px; height: 168px; padding: 4px; border-radius: var(--radius-md);
    background: var(--sidebar-bg); box-shadow: var(--elev-1); transition: background-color var(--motion-duration-normal); }
  .win.glass { background: color-mix(in srgb, var(--sidebar-bg) 55%, transparent); }
  .win.grain { background-image: var(--grain-texture); background-size: 120px; background-blend-mode: overlay; }
  .tabs b.url { flex: none; height: 8px; margin-bottom: 4px; border-radius: var(--radius-xs); background: color-mix(in srgb, var(--sidebar-contrast) 12%, transparent); }
  .win.tabs-top .tabs b.url, .win.tabs-bottom .tabs b.url { width: 30%; margin: 0; }
  .page b.addr { height: 8px; margin-bottom: 4px; border-radius: var(--radius-xs); background: rgba(0, 0, 0, .05); }
  .win.tabs-left { grid-template: "tabs page" 1fr / 26% 1fr; padding-left: 0; }
  .win.tabs-right { grid-template: "page tabs" 1fr / 1fr 26%; padding-top: 16px; padding-right: 0; }
  .win.tabs-top { grid-template: "tabs" 14px "page" 1fr / 1fr; }
  .win.tabs-bottom { grid-template: "page" 1fr "tabs" 14px / 1fr; padding-top: 16px; }
  .lights { position: absolute; top: 6px; left: 7px; display: flex; gap: 3px; }
  .lights i { width: 5px; height: 5px; border-radius: var(--radius-chip); background: #ff5f57; }
  .lights i:nth-child(2) { background: #febc2e; } .lights i:nth-child(3) { background: #28c840; }
  .tabs { grid-area: tabs; display: flex; flex-direction: column; gap: 4px; min-width: 0; padding: 18px 5px 0; }
  .win.tabs-right .tabs { padding-top: 0; }
  .win.tabs-top .tabs, .win.tabs-bottom .tabs { flex-direction: row; align-items: center; padding: 0 5px; }
  .win.tabs-top .tabs { padding-left: 30px; }
  .tabs b, .tabs i { display: block; border-radius: var(--radius-2xs); }
  .row { display: flex; align-items: center; gap: 4px; height: 10px; padding: 0 4px; border-radius: var(--radius-xs); }
  .row i { flex: none; width: 4px; height: 4px; background: color-mix(in srgb, var(--sidebar-contrast) 30%, transparent); }
  .row b { height: 3px; background: color-mix(in srgb, var(--sidebar-contrast) 28%, transparent); }
  .win.tabs-top .row, .win.tabs-bottom .row { flex: 0 1 20%; }
  .win.tabs-top .row b, .win.tabs-bottom .row b { flex: 1; }
  .row.sel { background: var(--sidebar-sel); }
  /* A page is white, whatever the theme. */
  .page { grid-area: page; display: flex; flex-direction: column; gap: 5px; min-height: 0; padding: 12px; border-radius: var(--radius-xs); background: #fff; }
  .page b { display: block; height: 3px; border-radius: var(--radius-2xs); background: rgba(0, 0, 0, .07); }
  .page b.title { width: 40%; height: 6px; margin-bottom: 3px; background: rgba(0, 0, 0, .12); }
  @media (prefers-reduced-motion: reduce) { .win, .swatch { transition: none; } }
</style>
