import { getTabPreview, getTabPreviewTabId } from "../src/stores/tabPreview.svelte";

export function observe() {
	const rows: (string | null)[] = [];
	const card: (string | undefined)[] = [];
	const stop = $effect.root(() => {
		$effect(() => { rows.push(getTabPreviewTabId()); });
		$effect(() => { card.push(getTabPreview()?.image); });
	});
	return { rows, card, stop };
}
