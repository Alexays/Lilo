import { flushSync } from "svelte";
import { getSpaceSidebar } from "../src/stores/sidebar.svelte";
import { activateTab } from "../src/stores/tabs.svelte";

export function exercise() {
	const work: string[] = [];
	const play: string[] = [];
	const stop = $effect.root(() => {
		$effect(() => { work.push(getSpaceSidebar("space-1").activeTabId); });
		$effect(() => { play.push(getSpaceSidebar("space-2").activeTabId); });
	});
	flushSync();
	flushSync(() => activateTab("tab-beta"));
	flushSync(() => activateTab("tab-beta"));
	flushSync(() => activateTab("tab-other"));
	stop();
	return { work, play };
}
