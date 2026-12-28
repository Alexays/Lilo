import assert from "node:assert/strict";
import test from "node:test";
import { freshStores, stubBridgeWindow } from "./testHarness";

test("hovering an inactive tab prepares it after 70ms and releases on leave, never on quick sweep", async (t) => {
	const posted = stubBridgeWindow();
	const store = await (await freshStores())("/src/stores/tabPreview.svelte.ts");
	t.mock.timers.enable({ apis: ["setTimeout"] });
	const anchor = { getBoundingClientRect: () => ({ top: 0, bottom: 32, left: 0, right: 200 }) };
	const prepares = () => posted.filter((m) => m.action === "prepareTab").map((m) => m.payload.id);

	// Quick sweep under 70ms emits nothing.
	store.hoverTabPreview({ id: "t1", title: "One", url: "https://one.example/" }, anchor);
	t.mock.timers.tick(69);
	store.leaveTabPreview();
	t.mock.timers.tick(100);
	assert.deepEqual(prepares(), []);

	// Hovering an active tab or URL-less tab emits nothing.
	store.hoverTabPreview({ id: "t1", title: "One", url: "https://one.example/", active: true }, anchor);
	t.mock.timers.tick(100);
	store.leaveTabPreview();
	store.hoverTabPreview({ id: "term", title: "Shell", url: "" }, anchor);
	t.mock.timers.tick(100);
	store.leaveTabPreview();
	assert.deepEqual(prepares(), []);

	// Dwelling 70ms prepares once, and leaving releases with an empty id.
	store.hoverTabPreview({ id: "t2", title: "Two", url: "https://two.example/" }, anchor);
	t.mock.timers.tick(70);
	assert.deepEqual(prepares(), ["t2"]);
	store.leaveTabPreview();
	assert.deepEqual(prepares(), ["t2", ""]);

	// Activating the already-prepared tab keeps it awake (no release before switchTab).
	posted.length = 0;
	store.hoverTabPreview({ id: "t3", title: "Three", url: "https://three.example/" }, anchor);
	t.mock.timers.tick(70);
	store.clearTabPreview(true, "t3");
	assert.deepEqual(prepares(), ["t3"]);
});
