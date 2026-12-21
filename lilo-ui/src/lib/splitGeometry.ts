import type { BridgeSplitLayout as Layout, BridgeSplitPaneFrame } from "./bridge/protocol";

type Cut = Extract<Layout, { vertical: boolean }>;
export interface Divider extends Omit<BridgeSplitPaneFrame, "tabId"> {
	node: Cut;
	before: string;
	after: string;
}

export function splitGeometry(layout?: Layout) {
	const panes: BridgeSplitPaneFrame[] = [];
	const dividers: Divider[] = [];
	function place(node: Layout, x: number, y: number, width: number, height: number) {
		if ("tabId" in node) {
			panes.push({ tabId: node.tabId, x, y, width, height });
			return;
		}
		const ratio = node.ratio ?? 0.5;
		const dx = node.vertical ? 0 : width * ratio;
		const dy = node.vertical ? height * ratio : 0;
		place(node.first, x, y, node.vertical ? width : dx, node.vertical ? dy : height);
		const boundary = panes.length;
		place(node.second, x + dx, y + dy, width - dx, height - dy);
		dividers[boundary - 1] = {
			node, x, y, width, height, before: panes[boundary - 1].tabId, after: panes[boundary].tabId,
		};
	}
	if (layout) place(layout, 0, 0, 1, 1);
	return { panes, dividers };
}

export function resized(layout: Layout, cut: Cut, ratio: number): Layout {
	if (layout === cut) return { ...cut, ratio };
	if ("tabId" in layout) return layout;
	const first = resized(layout.first, cut, ratio);
	const second = resized(layout.second, cut, ratio);
	return first === layout.first && second === layout.second ? layout : { ...layout, first, second };
}
