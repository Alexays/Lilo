import assert from "node:assert/strict";
import test from "node:test";
import { freshStores, stubBridgeWindow } from "./testHarness";

test("only a displayed preview measures its owner and a refresh reuses the anchor", async (t) => {
	stubBridgeWindow();
	const store = await (await freshStores())("/src/stores/tabPreview.svelte.ts");
	t.mock.timers.enable({ apis: ["setTimeout", "Date"], now: 0 });
	const tab = { id: "a", title: "A", url: "https://example.com/" };
	let reads = 0;
	const source = { getBoundingClientRect: () => ({ top: ++reads, bottom: 40, left: 0, right: 200 }) };
	const reply = (image: string) => window.__lilo!.receive({ event: "tabPreviewReady", tabId: tab.id, image });
	store.hoverTabPreview(tab, source);
	t.mock.timers.tick(519);
	store.leaveTabPreview();
	assert.equal(reads, 0);
	store.hoverTabPreview(tab, source);
	t.mock.timers.tick(520);
	assert.equal(reads, 0, "a request with no image does not need geometry");
	reply("first");
	assert.equal(store.getTabPreview().anchor.top, 1);
	store.leaveTabPreview();
	t.mock.timers.tick(1100);
	store.hoverTabPreview(tab, source);
	t.mock.timers.tick(520);
	assert.equal(store.getTabPreview().anchor.top, 2);
	reply("second");
	assert.equal(store.getTabPreview().image, "second");
	assert.equal(reads, 2, "refresh measured an unchanged anchor");
});

test("only the current element can retire a preview, even for the same tab", async (t) => {
	const posted = stubBridgeWindow();
	const store = await (await freshStores())("/src/stores/tabPreview.svelte.ts");
	t.mock.timers.enable({ apis: ["setTimeout"] });
	const tab = { id: "a", title: "A", url: "https://example.com/", glance: true };
	for (const before of [0, 519, 520]) {
		for (const after of [0, 519, 520]) {
			posted.length = 0;
			const source = (left: number) => ({ getBoundingClientRect: () => ({ top: 0, bottom: 40, left, right: 200 }) });
			const old = source(10);
			const next = source(30);
			const removeOld = store.previewSource(old);
			const removeNext = store.previewSource(next);
			store.hoverTabPreview(tab, old);
			t.mock.timers.tick(before);
			store.hoverTabPreview(tab, next);
			t.mock.timers.tick(after);
			removeOld();
			t.mock.timers.tick(520);
			assert.equal(store.getTabPreview()?.anchor.left, 30, JSON.stringify({ before, after }));
			removeNext();
			t.mock.timers.tick(1000);
			assert.equal(store.getTabPreview(), null);
			const pair = ["showTabGlance", "hideTabGlance"];
			const glances = posted.filter(m => m.action === "showTabGlance" || m.action === "hideTabGlance").map(m => m.action);
			assert.deepEqual(glances, pair, JSON.stringify({ before, after }));
		}
	}
});
