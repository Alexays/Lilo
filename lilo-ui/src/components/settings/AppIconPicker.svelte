<script lang="ts">
  import { settingsActions } from "../../lib/bridge/actions";
  import { t } from "../../lib/i18n/state.svelte";
  import { getAppIcons, getSetting, setSetting } from "../../stores/settings.svelte";

  const selected = $derived(getSetting("appIcon", "classic"));

  $effect(() => {
    if (getAppIcons().length === 0) settingsActions.loadAppIcons();
  });
</script>

<div class="picker" role="radiogroup" aria-label={t("settings.items.appIcon.title")}>
  {#each getAppIcons() as icon (icon.id)}
    <button
      class="tile"
      class:on={selected === icon.id}
      role="radio"
      aria-checked={selected === icon.id}
      onclick={() => setSetting("appIcon", icon.id)}
    >
      <img src={icon.dataURL} alt="" width="40" height="40" />
      {t(`settings.appIcons.${icon.id}`)}
    </button>
  {/each}
</div>

<style>
  .picker {
    display: flex;
    flex-wrap: wrap;
    gap: 12px 14px;
    margin-top: 12px;
  }

  .tile {
    display: grid;
    justify-items: center;
    gap: 4px;
    min-width: 48px;
    padding: 0;
    border: 0;
    background: transparent;
    color: var(--text-secondary);
    font: inherit;
    font-size: var(--font-size-xs);
    cursor: pointer;
  }

  .tile.on {
    color: var(--text-primary);
    font-weight: var(--font-weight-medium);
  }

  img {
    display: block;
    width: 40px;
    height: 40px;
    border-radius: var(--radius-md);
    transition: box-shadow var(--motion-duration-fast);
  }

  .tile:hover img {
    box-shadow: 0 0 0 4px var(--bg-hover);
  }

  .tile.on img {
    box-shadow: 0 0 0 2px var(--accent-ring), 0 0 0 5px var(--accent-tint-14);
  }

  .tile:focus-visible {
    outline: none;
  }

  .tile:focus-visible img {
    outline: var(--focus-outline);
    outline-offset: 6px;
  }
</style>
