// What the native side shows in the content area itself: each pane of the visible split where it lays it out, and the
// active Stitch tab's own view (under docked DevTools or a dialog) instead of the interface's page surface.

import { on } from "../lib/bridge";
import type { BridgeSplitPaneFrame } from "../lib/bridge/protocol";

// Raw: each update swaps the whole list.
let splitPanes = $state.raw<BridgeSplitPaneFrame[]>([]);
/** The active Stitch tab shows in its own view, which the page surface would cover and take the pointer from. */
export const stitchPage = $state({ native: false });

export function initSplitPanesStore(): void {
	on("splitPanesChanged", ({ panes }) => {
		splitPanes = panes;
	});
	on("stitchView", ({ native }) => {
		stitchPage.native = native;
	});
}

/** Empty when no split is on screen. */
export function getSplitPanes(): BridgeSplitPaneFrame[] {
	return splitPanes;
}
