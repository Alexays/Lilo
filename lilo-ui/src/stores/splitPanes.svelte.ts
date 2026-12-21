import { splitFrames } from "../lib/splitFrames";
import { getSpaceSidebar } from "./sidebar.svelte";
import { getActiveSpaceId } from "./spaces.svelte";
import type { BridgeSplitPaneFrame } from "../lib/bridge/protocol";

const layout = $derived.by(() => {
	const { activeTabId, view } = getSpaceSidebar(getActiveSpaceId());
	const parent = view.treeIndex.parentFolderIdById.get(activeTabId);
	return parent ? view.foldersById.get(parent)?.splitLayout : undefined;
});
const frames = $derived(layout ? splitFrames(layout) : []);

/** Empty when no split is on screen. */
export function getSplitPanes(): BridgeSplitPaneFrame[] {
	return frames;
}
