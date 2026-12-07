import assert from "node:assert/strict";
import test from "node:test";
import { freshStores, stubBridgeWindow } from "./testHarness";

type LiloWindow = {
	window: { __lilo?: { receive(msg: Record<string, unknown>): void } };
};

function receive(msg: Record<string, unknown>): void {
	(globalThis as unknown as LiloWindow).window.__lilo?.receive(msg);
}

test("the stores read as saved until a write fails, and again once every write is done", async () => {
	stubBridgeWindow();
	const loadStore = await freshStores();
	const store = await loadStore("/src/stores/saved.svelte.ts");
	store.initSavedStore();
	assert.equal(store.isSaved(), true);
	receive({ event: "storesSaved", saved: false });
	assert.equal(store.isSaved(), false);
	receive({ event: "storesSaved", saved: true });
	assert.equal(store.isSaved(), true);
});
