import { expect, test, type Page } from "@playwright/test";
import { bootChrome, sentCommands } from "./fakeHost";
import { initialWorld } from "./fixtures";

const previews = async (page: Page) => (await sentCommands(page))
	.filter(({ action }) => ["showTabGlance", "hideTabGlance", "requestTabPreview"].includes(action))
	.map(({ action }) => action);

// Removing a row under a stationary pointer does not deliver mouseleave.
async function remove(page: Page, id: string, selector: string) {
	await page.evaluate((id) => window.webkit!.messageHandlers!.lilo!.postMessage({ action: "closeTab", payload: { id } }), id);
	await page.clock.runFor(350);
	await expect(page.locator(selector)).toHaveCount(0);
}

for (const [tabPosition, id, selector] of [
	["left", "tab-home", '[data-tab-id="tab-home"]'],
	["top", "tab-home", '[data-tab-id="tab-home"]'],
	["left", "tab-wiki", ".bookmark-tile"],
] as const) {
	for (const phase of ["pending", "shown", "replaced"] as const) {
		test(`${tabPosition} ${id} preview owner disappears while ${phase}`, async ({ page }) => {
			await page.clock.install();
			await bootChrome(page, { ...initialWorld(), tabPosition }, selector);
			await page.clock.pauseAt(new Date(await page.evaluate(() => Date.now() + 1000)));
			await page.locator(selector).dispatchEvent("mouseenter");
			if (phase !== "pending") {
				await page.clock.runFor(550);
				await expect(page.locator(".tab-preview-card.glance")).toBeVisible();
			}
			if (phase === "replaced") {
				await page.locator('[data-tab-id="tab-beta"]').dispatchEvent("mouseenter");
			}
			await remove(page, id, selector);
			await page.clock.runFor(1000);
			const expected = phase === "pending" ? [] : ["showTabGlance", "hideTabGlance"];
			if (phase === "replaced") expected.push("requestTabPreview");
			expect(await previews(page)).toEqual(expected);
			await expect(page.locator(".tab-preview-card")).toHaveCount(0);
		});
	}
}
