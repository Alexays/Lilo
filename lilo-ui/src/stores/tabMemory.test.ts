import assert from "node:assert/strict";
import test from "node:test";
import { tab } from "./testFixtures";
import { freshStores, stubBridgeWindow } from "./testHarness";

test("usage follows shared process snapshots without querying the host", async () => {
	const posted = stubBridgeWindow({ document: true });
	const loadStore = await freshStores();
	const { initTabMemoryStore, tabUsage } = await loadStore("/src/stores/tabMemory.svelte.ts");
	initTabMemoryStore();
	const receive = (globalThis as unknown as { window: { __lilo: { receive(msg: Record<string, unknown>): void } } }).window.__lilo.receive;
	const process = (mb: number, ...ids: string[]) => ({
		metrics: { residentSizeBytes: mb * 1024 ** 2 },
		tabs: ids.map((id) => ({ id })),
	});
	receive({ event: "processSnapshotUpdated", processes: [process(80, "a", "b"), process(10, "a")] });
	assert.equal(tabUsage("a")?.memory, "50 MB");
	assert.equal(tabUsage("b")?.memory, "40 MB");
	receive({ event: "processSnapshotUpdated", processes: [process(25, "a")] });
	assert.equal(tabUsage("a")?.memory, "25 MB");
	assert.equal(tabUsage("b"), null);
	assert.deepEqual(posted, []);
});

test("the usage label adds CPU once a reading has one", async () => {
	stubBridgeWindow({ document: true });
	const loadStore = await freshStores();
	const { initTabMemoryStore, tabUsageLabel } = await loadStore("/src/stores/tabMemory.svelte.ts");
	initTabMemoryStore();
	const receive = (globalThis as { window: { __lilo?: { receive(msg: Record<string, unknown>): void } } }).window.__lilo!.receive;

	assert.equal(tabUsageLabel("tab-1"), "");
	receive({ event: "tabMemoryUpdated", tabId: "tab-1", bytes: 120 * 1024 * 1024 });
	assert.match(tabUsageLabel("tab-1"), /^Memory ≈ 120/);
	assert.doesNotMatch(tabUsageLabel("tab-1"), /CPU/);

	receive({ event: "tabMemoryUpdated", tabId: "tab-1", bytes: 120 * 1024 * 1024, cpuPercent: 0.3 });
	assert.match(tabUsageLabel("tab-1"), /· CPU <1%$/);
	receive({ event: "tabMemoryUpdated", tabId: "tab-1", bytes: 120 * 1024 * 1024, cpuPercent: 142.6 });
	assert.match(tabUsageLabel("tab-1"), /· CPU 143%$/);
});

test("a closed tab's usage is dropped", async () => {
	stubBridgeWindow({ document: true });
	const loadStore = await freshStores();
	const memory = await loadStore("/src/stores/tabMemory.svelte.ts");
	(await loadStore("/src/stores/sidebar.svelte.ts")).initSidebarStore();
	memory.initTabMemoryStore();
	const receive = (globalThis as unknown as { window: { __lilo: { receive(msg: Record<string, unknown>): void } } })
		.window.__lilo.receive;
	receive({
		event: "browserStateChanged",
		changedSpaceId: "s1",
		states: [{ spaceId: "s1", activeTabId: "t2", tabs: [tab("t1", "s1"), tab("t2", "s1")], folders: [], treeItems: [] }],
	});
	receive({ event: "tabMemoryUpdated", tabId: "t1", bytes: 50 * 1024 ** 2, cpuPercent: 3 });
	assert.equal(memory.tabUsage("t1")?.memory, "50 MB");

	receive({
		event: "browserStatePatch",
		operations: [{ kind: "sidebarChanged", spaceId: "s1", activeTabId: "t2", removedTabIds: ["t1"] }],
	});

	assert.equal(memory.tabUsage("t1"), null);
});
