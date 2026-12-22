// A split pane being dragged by its handle, drawn here (SplitPaneHandle) or by the native side, which reports the
// gesture in the same content-area fractions the pane frames use.

import { tabActions } from "../lib/bridge/actions";
import { on } from "../lib/bridge";
import type { BridgeEventPayloadMap } from "../lib/bridge/protocol";
import { paneMoveTarget } from "../lib/splitPaneMove";
import { getSplitPanes } from "./splitPanes.svelte";

export type SplitPaneDrag = { tabId: string; x: number; y: number };

let drag = $state.raw<SplitPaneDrag | null>(null);

export function initSplitPaneDragStore(): void {
	on("splitPaneDrag", dragSplitPane);
}

export function dragSplitPane({ tabId, phase, x, y }: BridgeEventPayloadMap["splitPaneDrag"]): void {
	drag = phase === "move" ? { tabId, x, y } : null;
	const target = phase === "end" ? paneMoveTarget(getSplitPanes(), x, y, tabId) : null;
	if (target) tabActions.splitTab(tabId, target.side, target.tabId);
}

/** Non-null while a pane is being moved. */
export function getSplitPaneDrag(): SplitPaneDrag | null {
	return drag;
}
