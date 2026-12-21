import { postMessage } from "../lib/bridge";
import { resized, splitGeometry, type Divider } from "../lib/splitGeometry";
import { getSpaceSidebar } from "./sidebar.svelte";
import { getActiveSpaceId } from "./spaces.svelte";

let layout = $derived.by(() => {
	const { activeTabId, view } = getSpaceSidebar(getActiveSpaceId());
	const parent = view.treeIndex.parentFolderIdById.get(activeTabId);
	return parent ? view.foldersById.get(parent)?.splitLayout : undefined;
});
const geometry = $derived(splitGeometry(layout));

export const getSplitPanes = () => geometry.panes;
export const getDividers = () => geometry.dividers;

export function previewRatio(cut: Divider, ratio: number) {
	if (layout && ratio !== (cut.node.ratio ?? 0.5)) layout = resized(layout, cut.node, ratio);
}

export function saveRatio({ before, after }: Divider, ratio: number) {
	postMessage("resizeSplit", { before, after, ratio });
}
