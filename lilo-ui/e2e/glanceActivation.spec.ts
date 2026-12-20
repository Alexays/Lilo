import { expect, test } from "@playwright/test";
import { bootChrome, sentCommands } from "./fakeHost";
import { initialWorld, SPACE_1 } from "./fixtures";

for (const source of ["card", "row", "tile", "strip"]) {
	test(`opening a closed tab from the ${source} promotes the live preview without hiding it first`, async ({ page }) => {
		const world = initialWorld();
		const tile = source === "card" || source === "tile";
		const id = tile ? "tab-wiki" : "tab-home";
		world.tabsBySpace[SPACE_1].find((tab) => tab.id === id)!.isClosed = true;
		if (source === "strip") world.tabPosition = "top";
		await bootChrome(page, world, source === "strip" ? ".tab-strip .strip-tab" : ".sidebar");
		const target = page.locator(tile ? ".bookmark-tile.closed" : `[data-tab-id="${id}"]`).first();
		await target.hover();
		const card = page.locator(".tab-preview-card.glance");
		await expect(card).toBeVisible();
		if (source === "card") await card.getByRole("button", { name: "Open", exact: true }).click();
		else await target.click();
		await expect(card).toHaveCount(0, { timeout: 1_000 });
		const commands = (await sentCommands(page)).filter(({ action }) => ["showTabGlance", "hideTabGlance", "switchTab"].includes(action));
		expect(commands.map(({ action, payload }) => [action, payload])).toEqual([
			["showTabGlance", { tabId: id }],
			["switchTab", { id }],
		]);
	});
}
