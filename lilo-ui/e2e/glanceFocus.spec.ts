import { expect, test } from "@playwright/test";
import { bootChrome, sentCommands } from "./fakeHost";
import { initialWorld } from "./fixtures";

for (const phase of ["waiting", "visible"]) {
	test(`losing window focus cancels a ${phase} strip preview`, async ({ page }) => {
		await page.clock.install({ time: 1_000_000 });
		await bootChrome(page, { ...initialWorld(), tabPosition: "top" }, ".tab-strip .strip-tab");
		await page.clock.pauseAt(1_060_000);
		await page.locator('.tab-strip [data-tab-id="tab-home"]').hover();
		const card = page.locator(".tab-preview-card.glance");
		if (phase === "visible") {
			await page.clock.runFor(600);
			await expect(card).toBeVisible();
			// Handing the keyboard to the embedded page leaves the window focused.
			await page.evaluate(() => window.dispatchEvent(new Event("blur")));
			await page.clock.runFor(500);
			await expect(card).toBeVisible();
		}
		await page.evaluate(() => window.__lilo!.receive({ event: "windowFocusChanged", focused: false }));
		await page.clock.runFor(1_000);
		await expect(card).toHaveCount(0, { timeout: 1_000 });
		const actions = (await sentCommands(page)).map((c) => c.action).filter((action) => action.endsWith("TabGlance"));
		expect(actions).toEqual(phase === "visible" ? ["showTabGlance", "hideTabGlance"] : []);
	});
}
