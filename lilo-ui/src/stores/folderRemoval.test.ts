import assert from "node:assert/strict";
import test from "node:test";
import { freshStores, stubBridgeWindow } from "./testHarness";

test("folder removal names the affected tabs, preserves literal names and answers once", async () => {
	const posted = stubBridgeWindow();
	const load = await freshStores();
	const store = await load("/src/stores/folderRemoval.svelte.ts");
	store.initFolderRemoval();
	const receive = (window as unknown as { __lilo: { receive(data: object): void } }).__lilo.receive;
	const request = { event: "confirmFolderRemoval", id: "folder", requestId: "a", name: "$& %d", count: 1, split: false };
	receive(request);
	assert.equal(store.removalPrompt().title, "Delete $& %d and its 1 tab?");
	assert.equal(posted.length, 0);
	store.answerRemoval(false);
	store.answerRemoval(true);
	assert.equal(store.removalPrompt(), null);
	receive({ ...request, requestId: "b", count: 2 });
	assert.equal(store.removalPrompt().title, "Delete $& %d and its 2 tabs?");
	receive({ ...request, requestId: "c", count: 2, split: true });
	assert.deepEqual(store.removalPrompt(), { title: "Delete $& %d?", message: "Its tabs stay in the sidebar." });
	store.answerRemoval(true);
	assert.deepEqual(posted, [
		{ action: "deleteTabFolder", payload: { id: "folder", requestId: "a", confirmed: false } },
		{ action: "deleteTabFolder", payload: { id: "folder", requestId: "c", confirmed: true } },
	]);
});
