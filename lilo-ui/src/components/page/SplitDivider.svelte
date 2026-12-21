<script lang="ts">
  import { t } from "../../lib/i18n/state.svelte";
  import type { Divider } from "../../lib/splitGeometry";
  import { previewRatio, saveRatio } from "../../stores/splitPanes.svelte";

  let { cut }: { cut: Divider } = $props();
  const alongY = $derived(cut.node.vertical);
  const ratio = $derived(cut.node.ratio ?? 0.5);
  let drag = $state.raw<{ id: number; start: number; length: number; original: number }>();
  const clamp = (value: number) => Math.min(0.9, Math.max(0.1, value));
  const position = (event: PointerEvent) => alongY ? event.clientY : event.clientX;

  function begin(event: PointerEvent & { currentTarget: HTMLElement }) {
    if (event.button !== 0 || drag) return;
    const handle = event.currentTarget;
    const rect = handle.parentElement!.getBoundingClientRect();
    const length = alongY ? rect.height * cut.height : rect.width * cut.width;
    if (!length) return;
    handle.setPointerCapture(event.pointerId);
    handle.focus({ preventScroll: true });
    drag = { id: event.pointerId, start: position(event), length, original: ratio };
  }

  function move(event: PointerEvent) {
    if (drag?.id !== event.pointerId) return;
    const next = clamp(drag.original + (position(event) - drag.start) / drag.length);
    previewRatio(cut, next);
  }

  function cancel() {
    if (drag) previewRatio(cut, drag.original);
    drag = undefined;
  }

  function end(event: PointerEvent) {
    if (drag?.id !== event.pointerId) return;
    move(event);
    if (ratio !== drag.original) saveRatio(cut, ratio);
    drag = undefined;
  }

  function set(value: number) {
    if (value === ratio) return;
    previewRatio(cut, value);
    saveRatio(cut, value);
  }

  function key(event: KeyboardEvent) {
    if (event.key === "Escape" && drag) {
      cancel();
    } else if (!drag) {
      const percent = Math.round(ratio * 100);
      switch (event.key) {
        case alongY ? "ArrowUp" : "ArrowLeft": set(clamp((percent - 5) / 100)); break;
        case alongY ? "ArrowDown" : "ArrowRight": set(clamp((percent + 5) / 100)); break;
        case "Home": set(0.1); break;
        case "End": set(0.9); break;
        case "Enter": set(0.5); break;
        default: return;
      }
    } else return;
    event.preventDefault();
    event.stopPropagation();
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions (A focusable separator exposes a keyboard-adjustable value.) -->
<div role="separator" tabindex="0" aria-label={t("tabSection.splitView")}
  aria-orientation={alongY ? "horizontal" : "vertical"}
  aria-valuenow={Math.round(100 * ratio)} aria-valuemin="10" aria-valuemax="90"
  class:horizontal={alongY} class:dragging={!!drag}
  style:left={`${100 * (cut.x + (alongY ? 0 : cut.width * ratio))}%`}
  style:top={`${100 * (cut.y + (alongY ? cut.height * ratio : 0))}%`}
  style:width={alongY ? `${100 * cut.width}%` : "10px"}
  style:height={alongY ? "10px" : `${100 * cut.height}%`}
  onpointerdown={begin} onpointermove={move} onpointerup={end}
  onpointercancel={cancel} onlostpointercapture={cancel}
  onkeydown={key} ondblclick={() => set(0.5)}
></div>

<style>
  div {
    position: absolute;
    transform: translateX(-50%);
    cursor: col-resize;
    touch-action: none;
    outline: none;
  }
  div.horizontal { transform: translateY(-50%); cursor: row-resize; }
  div::after {
    content: "";
    position: absolute;
    inset: 0 4px;
    background: var(--sidebar-bg);
  }
  div.horizontal::after { inset: 4px 0; }
  div:is(:hover, :focus-visible, .dragging)::after { background: var(--accent); }
</style>
