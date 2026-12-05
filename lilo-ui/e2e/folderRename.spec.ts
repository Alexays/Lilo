import { expect, test, type Page } from "@playwright/test";
import { bootChrome } from "./fakeHost";
import { initialWorld, SPACE_1 } from "./fixtures";
import { treeItem } from "../src/stores/testFixtures";

const FOLDER = {
	id: "folder-docs",
	spaceId: SPACE_1,
	name: "Docs",
	color: "#5b7cff",
	isCollapsed: false,
};

// The fake host has no folder model, so the folder is pushed as a plain state snapshot.
async function bootWithFolder(page: Page, children: string[] = []) {
	const world = initialWorld();
	await bootChrome(page, world);
	await page.evaluate(
		(state) => window.__lilo!.receive({
			event: "browserStateChanged",
			changedSpaceId: state.spaceId,
			activeTabId: state.activeTabId,
			states: [state],
		}),
		{
			spaceId: SPACE_1,
			activeTabId: "tab-alpha",
			tabs: world.tabsBySpace[SPACE_1],
			folders: [FOLDER],
			treeItems: [
				...world.treeItemsBySpace[SPACE_1].map((item) =>
					children.includes(item.itemId) ? { ...item, parentFolderId: FOLDER.id } : item),
				treeItem(FOLDER.id, SPACE_1, 5, "unpinned", "folder"),
			],
		},
	);
	await page.locator(".folder-row").waitFor();
}

test("a folder name accepts spaces while renaming", async ({ page }) => {
	await bootWithFolder(page);

	await page.locator(".folder-row").hover();
	// A click on the button still scaling in retries with other scroll alignments, which snap the pager to the next Space.
	await expect(page.locator(".folder-row").getByRole("button", { name: "Edit folder" })).toHaveCSS("transform", "none");
	await page.locator(".folder-row").getByRole("button", { name: "Edit folder" }).click();
	const input = page.locator(".folder-title-input");
	await expect(input).toBeFocused();

	await input.fill("");
	await page.keyboard.type("Read later");

	await expect(input).toHaveValue("Read later");
	// The row must not have taken the space as its own activation.
	await expect(page.locator(".folder-row")).not.toHaveClass(/collapsed/);
});

// An open folder's well groups its rows, so its first-level tabs sit flush: icons and titles in the header's columns.
test("a folder's title lines up with its tabs' titles", async ({ page }) => {
	await bootWithFolder(page, ["tab-gamma"]);
	const child = '[data-dnd-item-id="folder-docs"] [data-tab-id="tab-gamma"]';
	await page.locator(child).waitFor();

	const folderTitle = (await page.locator(".folder-title").boundingBox())!;
	const tabTitle = (await page.locator(`${child} .tab-title`).boundingBox())!;
	expect(folderTitle.x).toBeCloseTo(tabTitle.x, 0);

	const center = async (selector: string) => {
		const box = (await page.locator(selector).first().boundingBox())!;
		return box.x + box.width / 2;
	};
	expect(await center(".folder-icon")).toBeCloseTo(await center(`${child} .tab-icon`), 0);
});

test("a folder's buttons are the size of a tab row's buttons", async ({ page }) => {
	await bootWithFolder(page);
	await page.locator('[data-tab-id="tab-alpha"]').hover();

	const close = (await page.locator('[data-tab-id="tab-alpha"] .close-btn').boundingBox())!;
	await page.locator(".folder-row").hover();
	await expect(page.locator(".folder-actions")).toHaveCSS("opacity", "1");
	const edit = (await page.locator(".folder-row").getByRole("button", { name: "Edit folder" }).boundingBox())!;
	expect([edit.width, edit.height]).toEqual([close.width, close.height]);

	const glyph = (selector: string) => page.locator(selector).first().evaluate((svg) => ({
		size: svg.getAttribute("width"),
		strokes: [...new Set([...svg.querySelectorAll("[stroke-width]")].map((path) => path.getAttribute("stroke-width")))],
	}));
	const closeGlyph = await glyph('[data-tab-id="tab-alpha"] .close-btn svg');
	expect(await glyph(".folder-actions .ui-icon-button:first-child svg")).toEqual(closeGlyph);
	expect(await glyph(".folder-row .delete-btn svg")).toEqual(closeGlyph);
});

test("a folder's buttons stay shown while the keyboard is on them", async ({ page }) => {
	await bootWithFolder(page);
	await page.locator(".folder-row").focus();

	await page.keyboard.press("Tab");
	const edit = page.locator(".folder-row").getByRole("button", { name: "Edit folder" });
	await expect(edit).toBeFocused();
	await expect(page.locator(".folder-actions")).toHaveCSS("opacity", "1");
	expect((await edit.boundingBox())!.width).toBeGreaterThan(0);
});
