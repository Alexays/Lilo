import { expect, test } from "@playwright/test";
import { bootChrome } from "./fakeHost";
import { initialWorld, SPACE_1 } from "./fixtures";

function emptyWorld() {
	const world = initialWorld();
	world.activeTabBySpace[SPACE_1] = "";
	world.tabsBySpace[SPACE_1] = world.tabsBySpace[SPACE_1]
		.filter((tab) => tab.isPinned || tab.isBookmarked)
		.map((tab) => ({ ...tab, isClosed: true }));
	world.treeItemsBySpace[SPACE_1] = world.treeItemsBySpace[SPACE_1].filter((item) => item.section !== "unpinned");
	return world;
}

for (const sidebarVisible of [true, false]) {
	test(`a Space with no open tab fills the page's place, sidebar ${sidebarVisible ? "shown" : "hidden"}`, async ({ page }) => {
		await bootChrome(page, { ...emptyWorld(), sidebarVisible }, ".empty-space");
		const empty = page.locator(".empty-space");
		await expect(empty.getByRole("heading", { name: "Work" })).toBeVisible();
		await expect(empty).toContainText("pick a saved tab");
		await empty.evaluate((node) => Promise.all(node.getAnimations().map((animation) => animation.finished)));
		expect(await empty.boundingBox()).toEqual(await page.locator(".chrome-content-overlay-root:has(> .pane)").boundingBox());
		await empty.getByRole("button", { name: "New Tab" }).click();
		await expect(page.locator(".command-bar input, .command-bar textarea").first()).toBeFocused();
	});
}

test("an active tab leaves no empty state", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await expect(page.locator("stitch-surface[name=page]")).toBeAttached();
	await expect(page.locator(".empty-space")).toHaveCount(0);
});
