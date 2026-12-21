import { expect, test, type Page } from "@playwright/test";
import { bootChrome, sentCommands } from "./fakeHost";
import { folderWorld, initialWorld, SPACE_1 } from "./fixtures";

type Dragged = { urls?: string[]; text?: string };

const offers = new WeakMap<Page, Dragged>();

function offer(page: Page, dragged: Dragged): void {
	offers.set(page, dragged);
}

// A point at `share` of the element's height (or width), in its middle on the other axis.
async function pointIn(page: Page, selector: string, share: number, horizontal = false): Promise<{ x: number; y: number }> {
	const box = await page.locator(selector).first().boundingBox();
	if (!box) throw new Error(`No bounding box for ${selector}`);
	return horizontal
		? { x: box.x + box.width * share, y: box.y + box.height / 2 }
		: { x: box.x + box.width / 2, y: box.y + box.height * share };
}

function transfer(page: Page, point: { x: number; y: number }, type: "dragover" | "drop"): Promise<boolean> {
	return page.evaluate(({ x, y, type, urls, text }) => {
		const dataTransfer = new DataTransfer();
		if (urls) dataTransfer.setData("text/uri-list", type === "drop" ? urls.join("\r\n") : "");
		if (text) dataTransfer.setData("text/plain", type === "drop" ? text : "");
		const event = new DragEvent(type, { clientX: x, clientY: y, dataTransfer, bubbles: true, cancelable: true });
		(document.elementFromPoint(x, y) ?? document.body).dispatchEvent(event);
		return event.defaultPrevented;
	}, { ...point, type, ...offers.get(page) });
}

async function dropped(page: Page): Promise<Record<string, unknown>[]> {
	return (await sentCommands(page)).filter((c) => c.action === "openDroppedLinks").map((c) => c.payload);
}

test("a link dropped between two tabs opens a new tab there, with a line between them while aimed", async ({ page }) => {
	await bootChrome(page, initialWorld());
	offer(page, { urls: ["https://example.com/a"] });

	const point = await pointIn(page, '.tab-list [data-tab-id="tab-beta"]', 0.1);
	expect(await transfer(page, point, "dragover")).toBe(true);
	// Inside the sidebar column, so it scrolls and stacks with the rows.
	const line = page.locator(".space-stack .sidebar-link-drop.line");
	await expect(line).toBeVisible();
	const lineBox = await line.boundingBox();
	const alpha = await page.locator('.tab-list [data-tab-id="tab-alpha"]').boundingBox();
	const beta = await page.locator('.tab-list [data-tab-id="tab-beta"]').boundingBox();
	expect(lineBox!.y).toBeGreaterThanOrEqual(alpha!.y + alpha!.height - 2);
	expect(lineBox!.y + lineBox!.height).toBeLessThanOrEqual(beta!.y + 2);

	await transfer(page, point, "drop");
	await expect(line).toHaveCount(0);
	expect(await dropped(page)).toEqual([{
		urls: ["https://example.com/a"],
		section: "unpinned",
		parentFolderId: null,
		fallbackIndex: 1,
		insertBeforeId: "tab-beta",
		insertAfterId: "tab-alpha",
	}]);
});

test("a link dropped on the middle of a tab, a pin or a favorite loads in it", async ({ page }) => {
	await bootChrome(page, initialWorld());
	for (const [selector, tabId] of [
		['.tab-list [data-tab-id="tab-gamma"]', "tab-gamma"],
		['.pinned-list [data-tab-id="tab-home"]', "tab-home"],
	] as const) {
		offer(page, { urls: ["https://example.com/b"] });
		const point = await pointIn(page, selector, 0.5);
		expect(await transfer(page, point, "dragover")).toBe(true);
		await expect(page.locator(".sidebar-link-drop:not(.line)")).toBeVisible();
		await transfer(page, point, "drop");
		expect((await dropped(page)).at(-1)).toEqual({ urls: ["https://example.com/b"], tabId });
	}

	offer(page, { urls: ["https://example.com/c"] });
	const tile = await pointIn(page, ".bookmark-tile", 0.5, true);
	expect(await transfer(page, tile, "dragover")).toBe(true);
	await transfer(page, tile, "drop");
	expect((await dropped(page)).at(-1)).toEqual({ urls: ["https://example.com/c"], tabId: "tab-wiki" });
});

test("the sidebar forwards explicit file URLs and parses URL text like the address bar", async ({ page }) => {
	await bootChrome(page, initialWorld());
	const point = await pointIn(page, '.tab-list [data-tab-id="tab-gamma"]', 0.9);

	offer(page, { urls: ["file:///Users/someone/Notes%20Folder/page.html"] });
	expect(await transfer(page, point, "dragover")).toBe(true);
	await transfer(page, point, "drop");
	offer(page, { text: "example.com/path" });
	expect(await transfer(page, point, "dragover")).toBe(true);
	await transfer(page, point, "drop");

	expect((await dropped(page)).map((payload) => [payload.urls, payload.insertAfterId])).toEqual([
		[["file:///Users/someone/Notes%20Folder/page.html"], "tab-gamma"],
		[["https://example.com/path"], "tab-gamma"],
	]);
});

test("non-address text and script URLs are rejected when the drag values become readable", async ({ page }) => {
	await bootChrome(page, initialWorld());
	const point = await pointIn(page, '.tab-list [data-tab-id="tab-beta"]', 0.5);

	for (const dragged of [{ text: "some words to look up" }, { urls: ["javascript:alert(1)"] }]) {
		offer(page, dragged);
		expect(await transfer(page, point, "dragover")).toBe(true);
		await transfer(page, point, "drop");
		await expect(page.locator(".sidebar-link-drop")).toHaveCount(0);
	}
	expect(await dropped(page)).toEqual([]);
});

test("a link dropped on a folder opens in it, and between its tabs at that place", async ({ page }) => {
	await bootChrome(page, folderWorld());

	offer(page, { urls: ["https://example.com/d"] });
	const header = await pointIn(page, '[role="treeitem"][aria-label="Docs"]', 0.7);
	expect(await transfer(page, header, "dragover")).toBe(true);
	await transfer(page, header, "drop");

	offer(page, { urls: ["https://example.com/e"] });
	const child = await pointIn(page, '.folder-contents [data-tab-id="tab-alpha"]', 0.1);
	expect(await transfer(page, child, "dragover")).toBe(true);
	await transfer(page, child, "drop");

	offer(page, { urls: ["https://example.com/f"] });
	const shut = await pointIn(page, '[role="treeitem"][aria-label="Shut"]', 0.6);
	expect(await transfer(page, shut, "dragover")).toBe(true);
	await transfer(page, shut, "drop");

	expect((await dropped(page)).map(({ parentFolderId, insertBeforeId, insertAfterId }) =>
		({ parentFolderId, insertBeforeId, insertAfterId }))).toEqual([
		{ parentFolderId: "folder-docs", insertBeforeId: null, insertAfterId: "tab-alpha" },
		{ parentFolderId: "folder-docs", insertBeforeId: "tab-alpha", insertAfterId: null },
		{ parentFolderId: "folder-shut", insertBeforeId: null, insertAfterId: null },
	]);
});

test("a locked folder takes no link, and a split's pane loads one even at its edge", async ({ page }) => {
	const world = folderWorld();
	const folders = world.foldersBySpace![SPACE_1];
	folders[0] = { ...folders[0], isLocked: true };
	folders.push({
		id: "folder-split", spaceId: SPACE_1, name: "", color: "#4a90d9", isCollapsed: false, isSplit: true,
		splitLayout: { vertical: false, first: { tabId: "tab-beta" }, second: { tabId: "tab-gamma" } },
	});
	const items = world.treeItemsBySpace[SPACE_1];
	for (const item of items) {
		if (item.itemId === "tab-beta" || item.itemId === "tab-gamma") item.parentFolderId = "folder-split";
	}
	items.push({ ...items.find((item) => item.itemId === "folder-empty")!, itemId: "folder-split", sortOrder: 8 });
	await bootChrome(page, world, '.tab-list [data-tab-id="tab-gamma"]');

	offer(page, { urls: ["https://example.com/g"] });
	const locked = await pointIn(page, '[role="treeitem"][aria-label*="Docs"]', 0.7);
	expect(await transfer(page, locked, "dragover")).toBe(true);
	await expect(page.locator(".sidebar-link-drop.line")).toBeVisible();
	await transfer(page, locked, "drop");

	offer(page, { urls: ["https://example.com/h"] });
	const paneEdge = await pointIn(page, '.split-row [data-tab-id="tab-gamma"]', 0.05);
	expect(await transfer(page, paneEdge, "dragover")).toBe(true);
	await transfer(page, paneEdge, "drop");

	const [intoLocked, intoPane] = await dropped(page);
	expect(intoLocked).toMatchObject({ parentFolderId: null, insertAfterId: "folder-docs" });
	expect(intoPane).toEqual({ urls: ["https://example.com/h"], tabId: "tab-gamma" });
});

test("the sidebar leaves a drag that carries nothing to open, or has left the chrome, to the page", async ({ page }) => {
	await bootChrome(page, initialWorld());
	const point = await pointIn(page, '.tab-list [data-tab-id="tab-beta"]', 0.5);
	expect(await transfer(page, point, "dragover")).toBe(false);

	offer(page, { urls: ["https://example.com/i"] });
	expect(await transfer(page, point, "dragover")).toBe(true);
	await expect(page.locator(".sidebar-link-drop")).toBeVisible();
	await page.evaluate(() => window.dispatchEvent(new DragEvent("dragleave")));
	offer(page, {});
	await expect(page.locator(".sidebar-link-drop")).toHaveCount(0);
	expect(await transfer(page, point, "dragover")).toBe(false);
	await transfer(page, point, "drop");
	expect(await dropped(page)).toEqual([]);
});
