import type { BridgeSplitLayout, BridgeSplitPaneFrame } from "./bridge/protocol";

export function splitFrames(layout: BridgeSplitLayout): BridgeSplitPaneFrame[] {
	const panes: BridgeSplitPaneFrame[] = [];
	function place(node: BridgeSplitLayout, x: number, y: number, width: number, height: number) {
		if ("tabId" in node) {
			panes.push({ tabId: node.tabId, x, y, width, height });
			return;
		}
		const ratio = node.ratio ?? 0.5;
		if (node.vertical) {
			const top = height * ratio;
			place(node.first, x, y, width, top);
			place(node.second, x, y + top, width, height - top);
		} else {
			const left = width * ratio;
			place(node.first, x, y, left, height);
			place(node.second, x + left, y, width - left, height);
		}
	}
	place(layout, 0, 0, 1, 1);
	return panes;
}
