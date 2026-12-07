<!-- The responsive-design preview's controls, floating over the band the native preview leaves free above the page. -->
<script lang="ts">
  import { t } from "../../lib/i18n/state.svelte";
  import { reportInteractiveZone } from "../../lib/actions/interactiveZone";
  import { getResponsiveMode, setResponsiveMode, clearResponsiveMode } from "../../stores/responsiveMode.svelte";
  import UiIconButton from "../ui/UiIconButton.svelte";
  import UiSegmented from "../ui/UiSegmented.svelte";
  import UiSelect from "../ui/UiSelect.svelte";
  import UiTextField from "../ui/UiTextField.svelte";

  const PRESETS = [
    { name: "iPhone SE", width: 375, height: 667 },
    { name: "iPhone 15", width: 393, height: 852 },
    { name: "iPhone 15 Pro Max", width: 430, height: 932 },
    { name: "iPad mini", width: 744, height: 1133 },
    { name: 'iPad Pro 11"', width: 834, height: 1194 },
    { name: 'iPad Pro 12.9"', width: 1024, height: 1366 },
    { name: "Laptop", width: 1280, height: 800 },
    { name: "Desktop", width: 1440, height: 900 },
  ];
  const MIN_SIZE = 100;

  const mode = $derived(getResponsiveMode());
  // A rotated preset is still that device.
  const presetIndex = $derived(
    PRESETS.findIndex(
      (preset) =>
        (preset.width === mode.width && preset.height === mode.height) ||
        (preset.width === mode.height && preset.height === mode.width),
    ),
  );
  const presetOptions = $derived([
    ...(presetIndex < 0 ? [{ value: "custom", label: t("responsiveDesign.customSize") }] : []),
    ...PRESETS.map((preset, index) => ({ value: String(index), label: preset.name })),
  ]);
  const ratioOptions = $derived([
    { value: "0", label: t("responsiveDesign.dprDefault") },
    { value: "1", label: "1x" },
    { value: "2", label: "2x" },
    { value: "3", label: "3x" },
  ]);

  function selectPreset(value: string): void {
    const preset = PRESETS[Number(value)];
    if (preset) setResponsiveMode({ width: preset.width, height: preset.height });
  }

  function commitSize(axis: "width" | "height", value: string): void {
    const size = Number.parseInt(value, 10);
    if (size >= MIN_SIZE && size !== mode[axis]) setResponsiveMode({ [axis]: size });
  }
</script>

<div class="device-toolbar float-surface" role="toolbar" aria-label={t("responsiveDesign.title")} use:reportInteractiveZone={{ id: "device-toolbar" }}>
  <UiSelect value={presetIndex < 0 ? "custom" : String(presetIndex)} options={presetOptions} ariaLabel={t("responsiveDesign.preset")} onchange={selectPreset} />
  <span class="size">
    <UiTextField value={String(mode.width)} ariaLabel={t("responsiveDesign.width")} oncommit={(value) => commitSize("width", value)} />
    <span class="by" aria-hidden="true">×</span>
    <UiTextField value={String(mode.height)} ariaLabel={t("responsiveDesign.height")} oncommit={(value) => commitSize("height", value)} />
  </span>
  <UiIconButton icon="rotate" label={t("responsiveDesign.rotate")} onclick={() => setResponsiveMode({ width: mode.height, height: mode.width })} />
  <UiSegmented
    value={String(mode.deviceScaleFactor)}
    options={ratioOptions}
    ariaLabel={t("responsiveDesign.pixelRatio")}
    onchange={(value) => setResponsiveMode({ deviceScaleFactor: Number(value) })}
  />
  <UiIconButton
    icon="smartphone"
    label={t("responsiveDesign.mobileUserAgent")}
    aria-pressed={mode.mobileUserAgent}
    onclick={() => setResponsiveMode({ mobileUserAgent: !mode.mobileUserAgent })}
  />
  <span class="divider" aria-hidden="true"></span>
  <UiIconButton icon="close" label={t("responsiveDesign.close")} shortcut="⌥⌘R" onclick={clearResponsiveMode} />
</div>

<style>
  .device-toolbar {
    /* Mirrors ResponsiveMode.margin and toolbarRoom in Swift: the preview starts under this band. */
    --device-toolbar-margin: 12px;
    --device-toolbar-room: 52px;
    position: fixed;
    top: calc(var(--chrome-content-top) + var(--device-toolbar-margin));
    left: var(--chrome-content-left);
    right: var(--chrome-content-right);
    z-index: 70;
    pointer-events: auto;
    display: flex;
    align-items: center;
    gap: var(--space-8);
    width: max-content;
    max-width: calc(100vw - var(--chrome-content-left) - var(--chrome-content-right));
    height: calc(var(--device-toolbar-room) - var(--device-toolbar-margin));
    box-sizing: border-box;
    margin: 0 auto;
    padding: 0 var(--space-6) 0 var(--space-8);
    border-radius: var(--radius-box);
    background: var(--bg-elevated);
    box-shadow: var(--elev-2);
    animation: pop-in var(--motion-duration-overlay) var(--motion-ease-spring) both;
  }

  .size {
    display: flex;
    align-items: center;
    gap: var(--space-4);
  }

  .size :global(.ui-text-field) {
    width: 60px;
    height: var(--control-height-sm);
    padding: 0 var(--space-6);
    font-size: var(--font-size-sm);
    font-variant-numeric: tabular-nums;
    text-align: center;
  }

  .by {
    color: var(--text-muted);
    font-size: var(--font-size-sm);
  }

  .divider {
    width: 1px;
    height: 16px;
    background: var(--separator);
  }

  .device-toolbar :global(:focus-visible) {
    outline: var(--focus-outline);
    outline-offset: 1px;
  }

  /* A field shows focus by its accent ring and halo, not the outline. */
  .device-toolbar :global(.ui-text-field:focus-visible) {
    outline: none;
  }

  @media (prefers-reduced-motion: reduce) {
    .device-toolbar {
      animation: pop-fade var(--motion-duration-reduced) linear both !important;
    }
  }
</style>
