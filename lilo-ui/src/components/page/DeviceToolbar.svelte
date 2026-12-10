<script lang="ts">
  import { t } from "../../lib/i18n/state.svelte";
  import { reportInteractiveZone } from "../../lib/actions/interactiveZone";
  import { tooltip } from "../../lib/tooltip";
  import { getResponsiveMode, setResponsiveMode, clearResponsiveMode } from "../../stores/responsiveMode.svelte";
  import Icon from "../ui/Icon.svelte";

  const PRESETS: { name: string; width: number; height: number }[] = [
    { name: "iPhone SE", width: 375, height: 667 },
    { name: "iPhone 15", width: 393, height: 852 },
    { name: "iPhone 15 Pro Max", width: 430, height: 932 },
    { name: "iPad Mini", width: 744, height: 1133 },
    { name: "iPad Pro 11\"", width: 834, height: 1194 },
    { name: "iPad Pro 12.9\"", width: 1024, height: 1366 },
    { name: "Laptop", width: 1280, height: 800 },
    { name: "Desktop", width: 1440, height: 900 },
  ];

  const DPR_OPTIONS = [0, 1, 2, 3];

  let mode = $derived(getResponsiveMode());
  let widthInput = $state("");
  let heightInput = $state("");

  $effect(() => {
    if (mode.active) {
      widthInput = String(mode.width);
      heightInput = String(mode.height);
    }
  });

  function applySize() {
    const width = parseInt(widthInput, 10);
    const height = parseInt(heightInput, 10);
    if (width >= 100 && height >= 100) {
      setResponsiveMode({ width, height });
    }
  }

  function rotate() {
    setResponsiveMode({ width: mode.height, height: mode.width });
  }

  function setDpr(dpr: number) {
    setResponsiveMode({ deviceScaleFactor: dpr });
  }

  function toggleMobileUA() {
    setResponsiveMode({ mobileUserAgent: !mode.mobileUserAgent });
  }

  function selectPreset(event: Event) {
    const value = (event.target as HTMLSelectElement).value;
    const preset = PRESETS[parseInt(value, 10)];
    if (preset) {
      setResponsiveMode({ width: preset.width, height: preset.height });
    }
  }
</script>

{#if mode.active}
  <div
    class="device-toolbar"
    use:reportInteractiveZone={{ id: "device-toolbar" }}
  >
    <select
      class="preset-select"
      aria-label={t("responsiveDesign.preset")}
      onchange={selectPreset}
    >
      <option value="" selected={false} disabled>{t("responsiveDesign.customSize")}</option>
      {#each PRESETS as preset, i (preset.name)}
        <option
          value={i}
          selected={preset.width === mode.width && preset.height === mode.height}
        >
          {preset.name}
        </option>
      {/each}
    </select>

    <div class="size-inputs">
      <input
        type="number"
        bind:value={widthInput}
        onchange={applySize}
        onkeydown={(e) => e.key === "Enter" && applySize()}
        aria-label={t("responsiveDesign.width")}
        min="100"
      />
      <span class="size-separator">×</span>
      <input
        type="number"
        bind:value={heightInput}
        onchange={applySize}
        onkeydown={(e) => e.key === "Enter" && applySize()}
        aria-label={t("responsiveDesign.height")}
        min="100"
      />
    </div>

    <button
      type="button"
      class="toolbar-button"
      onclick={rotate}
      aria-label={t("responsiveDesign.rotate")}
      use:tooltip={{ text: t("responsiveDesign.rotate"), placement: "bottom" }}
    >
      <Icon name="rotate" />
    </button>

    <div class="dpr-group" role="group" aria-label={t("responsiveDesign.pixelRatio")}>
      {#each DPR_OPTIONS as dpr (dpr)}
        <button
          type="button"
          class="dpr-button"
          class:active={mode.deviceScaleFactor === dpr}
          onclick={() => setDpr(dpr)}
          aria-label={dpr === 0 ? t("responsiveDesign.dprDefault") : `${dpr}x`}
        >
          {dpr === 0 ? t("responsiveDesign.dprDefault") : `${dpr}x`}
        </button>
      {/each}
    </div>

    <button
      type="button"
      class="toolbar-button"
      class:active={mode.mobileUserAgent}
      onclick={toggleMobileUA}
      aria-label={t("responsiveDesign.mobileUserAgent")}
      aria-pressed={mode.mobileUserAgent}
      use:tooltip={{ text: t("responsiveDesign.mobileUserAgent"), placement: "bottom" }}
    >
      <Icon name="smartphone" />
    </button>

    <button
      type="button"
      class="toolbar-button close-button"
      onclick={clearResponsiveMode}
      aria-label={t("responsiveDesign.close")}
      use:tooltip={{ text: t("responsiveDesign.close"), placement: "bottom" }}
    >
      <Icon name="close" />
    </button>
  </div>
{/if}

<style>
  .device-toolbar {
    position: fixed;
    top: calc(var(--chrome-content-top) + 4px);
    left: 50%;
    transform: translateX(-50%);
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 10px;
    border-radius: var(--radius-md);
    background: var(--bg-primary);
    border: 1px solid var(--border-primary);
    box-shadow: var(--shadow-md);
    z-index: 70;
    pointer-events: auto;
    font-size: var(--font-size-sm);
    color: var(--text-primary);
  }

  .preset-select {
    padding: 4px 8px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border-primary);
    background: var(--bg-secondary);
    color: var(--text-primary);
    font-size: var(--font-size-sm);
    cursor: pointer;
  }

  .size-inputs {
    display: flex;
    align-items: center;
    gap: 4px;
  }

  .size-inputs input {
    width: 56px;
    padding: 4px 6px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border-primary);
    background: var(--bg-secondary);
    color: var(--text-primary);
    font-size: var(--font-size-sm);
    text-align: center;
  }

  .size-separator {
    color: var(--text-secondary);
  }

  .toolbar-button {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 28px;
    border-radius: var(--radius-sm);
    border: none;
    background: transparent;
    color: var(--text-secondary);
    cursor: pointer;
  }

  .toolbar-button:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .toolbar-button.active {
    background: var(--bg-active);
    color: var(--accent-primary);
  }

  .dpr-group {
    display: flex;
    gap: 2px;
    padding: 2px;
    border-radius: var(--radius-sm);
    background: var(--bg-secondary);
  }

  .dpr-button {
    padding: 2px 8px;
    border-radius: var(--radius-sm);
    border: none;
    background: transparent;
    color: var(--text-secondary);
    font-size: var(--font-size-xs);
    cursor: pointer;
  }

  .dpr-button:hover {
    color: var(--text-primary);
  }

  .dpr-button.active {
    background: var(--bg-primary);
    color: var(--text-primary);
    box-shadow: var(--shadow-sm);
  }

  .close-button {
    margin-left: 4px;
  }
</style>
