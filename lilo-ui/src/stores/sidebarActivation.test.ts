import assert from "node:assert/strict";
import test from "node:test";
import { tab } from "./testFixtures";
import { freshStores, stubBridgeWindow } from "./testHarness";

test("selection reads only indexed tabs, including after a close and reopen", async () => {
	stubBridgeWindow();
	const sidebar = await (await freshStores())("/src/stores/sidebar.svelte.ts");
	sidebar.initSidebarStore();
	const spaceId = "s";
	const state = () => sidebar.getSpaceSidebar(spaceId);
	sidebar.applySidebarTabInitialState({
		activeSpaceId: spaceId, activeTabId: "a", spaces: [{ id: spaceId }],
		tabs: ["other", "a", "b"].map((id) => tab(id, spaceId)),
	});
	const patch = (activeTabId: string, changes = {}, ...updates: object[]) => window.__lilo!.receive({
		event: "browserStatePatch", changedSpaceId: spaceId,
		operations: [...updates, { kind: "sidebarChanged", spaceId, activeTabId, ...changes }],
	});
	const seen: (string | undefined)[] = [];
	sidebar.onSidebarApplied(({ activeTab }: { activeTab?: { id: string } }) => seen.push(activeTab?.id));
	let reads = 0;
	Object.defineProperty(state().tabs[0], "id", { get() { reads++; return "other"; } });
	sidebar.optimisticallyActivateTab(spaceId, "b");
	const optimistic = state();
	patch("a");
	patch("b", { upsertTabs: [], removedTabIds: [] });
	assert.equal(state(), optimistic);
	patch("a");
	assert.equal(state().view, optimistic.view);
	assert.deepEqual(seen, ["b", "a"], "stale and confirming patches replayed selection effects");
	assert.equal(reads, 0, "selection scanned an unrelated tab");

	patch("b", { upsertTabs: [tab("b", spaceId, { isClosed: true })] });
	patch("b");
	assert.equal(state().activeTabId, "");
	patch("b", { upsertTabs: [tab("b", spaceId)] });
	assert.equal(state().activeTabId, "b");
	patch("b", {}, { kind: "tabUpdated", spaceId, tab: { id: "b", title: "Updated" } });
	patch("b", { removedTabIds: ["b"] });
	assert.equal(state().activeTabId, "");
	assert.deepEqual(seen.slice(2), [undefined, "b", "b", undefined]);
});
