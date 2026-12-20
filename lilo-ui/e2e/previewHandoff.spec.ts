import { expect, test } from "@playwright/test";
import { bootChrome, sentCommands } from "./fakeHost";
import { initialWorld } from "./fixtures";

for (const tabPosition of ["left", "top"] as const) {
	test(`a late ${tabPosition} row leave cannot cancel a different row's hover`, async ({ page }) => {
		await page.clock.install({ time: 1_000_000 });
		await bootChrome(page, { ...initialWorld(), tabPosition }, '[data-tab-id="tab-home"]');
		await page.clock.pauseAt(1_060_000);
		const first = page.locator('[data-tab-id="tab-beta"]');
		const next = page.locator('[data-tab-id="tab-home"]');
		await first.dispatchEvent("mouseenter");
		await next.dispatchEvent("mouseenter");
		await first.dispatchEvent("mouseleave");
		await page.clock.runFor(550);
		const actions = async () => (await sentCommands(page)).filter(c => c.action.endsWith("TabGlance")).map(c => c.action);
		expect(await actions()).toEqual(["showTabGlance"]);
		await first.dispatchEvent("mouseleave");
		await page.clock.runFor(300);
		expect(await actions()).toEqual(["showTabGlance"]);
		await next.dispatchEvent("mouseleave");
		await page.clock.runFor(300);
		expect(await actions()).toEqual(["showTabGlance", "hideTabGlance"]);
	});
}
