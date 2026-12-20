import { expect, test } from "@playwright/test";
import { bootChrome } from "./fakeHost";
import { initialWorld } from "./fixtures";

test("the sidebar follows fullscreen when the host only reports window mode", async ({ page }) => {
	await bootChrome(page, initialWorld());
	const header = page.locator(".sidebar-header");
	const toggle = header.locator(".nav-btn").first();
	const url = page.locator(".url-surface");
	const left = async () => (await toggle.boundingBox())!.x;
	const original = await left();
	const aligned = (await url.boundingBox())!.x;
	expect(original).toBeGreaterThan(aligned);
	const fullscreen = (full: boolean) => page.evaluate((isFullscreen) =>
		window.__lilo!.receive({ event: "windowFullscreenChanged", isFullscreen }), full);

	await fullscreen(true);
	await expect.poll(left).toBe(aligned);
	await fullscreen(false);
	await expect.poll(left).toBe(original);

	await page.evaluate(() => window.__lilo!.receive({ event: "windowChromeStateChanged", trafficLightsVisible: true }));
	await fullscreen(true);
	await expect(header).not.toHaveClass(/no-traffic-lights/);
});
