<!-- A split pane's handle: a grip on its top edge that opens into a pill, to close the pane, keep it alone or drag it
     onto another. -->
<script lang="ts">
  import { tabActions } from "../../lib/bridge/actions";
  import type { BridgeSplitPaneFrame } from "../../lib/bridge/protocol";
  import { t } from "../../lib/i18n/state.svelte";
  import { dragSplitPane } from "../../stores/splitPaneDrag.svelte";
  import Icon from "../ui/Icon.svelte";

  let { pane, title }: { pane: BridgeSplitPaneFrame; title: string } = $props();
  let handle: HTMLElement;
  let pointer = $state<number>();

  function move(phase: "move" | "end", event: PointerEvent) {
    if (event.pointerId !== pointer) return;
    if (phase === "end") pointer = undefined;
    const area = handle.parentElement!.getBoundingClientRect();
    const x = (event.clientX - area.left) / area.width;
    const y = (event.clientY - area.top) / area.height;
    dragSplitPane({ tabId: pane.tabId, phase, x, y });
  }

  function begin(event: PointerEvent) {
    if (event.button !== 0 || (event.target as HTMLElement).closest("button")) return;
    handle.setPointerCapture(event.pointerId);
    pointer = event.pointerId;
  }

  function cancel() {
    if (pointer === undefined) return;
    pointer = undefined;
    dragSplitPane({ tabId: pane.tabId, phase: "cancel", x: 0, y: 0 });
  }

  function key(event: KeyboardEvent) {
    if (event.key !== "Escape" || pointer === undefined) return;
    event.preventDefault();
    cancel();
  }

  function maximize() {
    tabActions.switchTo(pane.tabId);
    tabActions.closeSplitView();
  }
</script>

<svelte:window onkeydown={key} />

<div
  bind:this={handle}
  class="handle"
  class:dragging={pointer !== undefined}
  role="group"
  aria-label={title}
  style:left="{100 * (pane.x + pane.width / 2)}%"
  style:top="{100 * pane.y}%"
  onpointerdown={begin}
  onpointermove={(event) => move("move", event)}
  onpointerup={(event) => move("end", event)}
  onpointercancel={cancel}
  onlostpointercapture={cancel}
>
  <div class="pill">
    <button type="button" title={t("tabItem.removeFromSplit")} aria-label={t("tabItem.removeFromSplit")}
      onclick={() => tabActions.unsplitTab(pane.tabId)}><Icon name="close" size={12} /></button>
    <button type="button" title={t("tabSection.maximizePane")} aria-label={t("tabSection.maximizePane")}
      onclick={maximize}><Icon name="expand" size={12} /></button>
  </div>
</div>

<style>
  /* At rest only the grip takes the pointer from the page. */
  .handle {
    position: absolute;
    display: flex;
    justify-content: center;
    width: 66px;
    height: 10px;
    overflow: hidden;
    transform: translateX(-50%);
    cursor: grab;
    touch-action: none;
  }
  .handle:is(:hover, :focus-within, .dragging) {
    height: 38px;
  }
  .dragging {
    cursor: grabbing;
  }
  .handle::before {
    content: "";
    position: absolute;
    top: 4px;
    width: 32px;
    height: 4px;
    border-radius: var(--radius-chip);
    background: color-mix(in srgb, var(--text-primary) 45%, var(--bg-primary));
  }
  .handle:is(:hover, :focus-within, .dragging)::before {
    display: none;
  }
  .pill {
    display: flex;
    justify-content: space-between;
    align-items: center;
    box-sizing: border-box;
    width: 66px;
    height: 26px;
    margin-top: 6px;
    padding: 0 4px;
    border: 1px solid var(--border);
    border-radius: var(--radius-chip);
    background: var(--bg-primary);
    opacity: 0;
    transition: opacity var(--motion-duration-fast) var(--motion-ease-standard);
  }
  .handle:is(:hover, :focus-within, .dragging) .pill {
    opacity: 1;
  }
  button {
    display: grid;
    place-items: center;
    width: 24px;
    height: 20px;
    padding: 0;
    border: 0;
    border-radius: var(--radius-chip);
    background: transparent;
    color: var(--text-secondary);
    cursor: pointer;
  }
  button:hover { background: color-mix(in srgb, var(--text-primary) 10%, transparent); }
  button:focus-visible { outline: var(--focus-outline); }
  @media (prefers-reduced-motion: reduce) {
    .pill { transition: none; }
  }
</style>
