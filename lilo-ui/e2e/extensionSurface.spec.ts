import { expect, test } from "@playwright/test";
import { bootChrome, sentCommands } from "./fakeHost";
import { initialWorld } from "./fixtures";

test("the extension surface overlays as a popup and reserves space only as a panel", async ({ page }) => {
	await bootChrome(page, initialWorld());
	const show = (id?: string, panel = false) => page.evaluate((data) => window.__lilo!.receive(data), {event: "extensionSurfaceChanged", id, panel});
	const content = page.locator('stitch-surface[name="page"]');
	const surface = page.locator('stitch-surface[name="extension"]');
	const width = async () => (await content.boundingBox())!.width;
	const full = await width();
	await show("sample");
	await expect(surface).toBeVisible();
	expect(await width()).toBe(full);
	await page.keyboard.press("Escape");
	await expect.poll(async () => (await sentCommands(page)).some((c) => c.action === "closeExtensionSurface")).toBe(true);
	await show("sample", true);
	await expect.poll(width).toBeLessThan(full);
	const panel = (await surface.boundingBox())!;
	const tab = (await content.boundingBox())!;
	expect(panel.x).toBeGreaterThanOrEqual(tab.x + tab.width - 1);
	await show();
	await expect(surface).toHaveCount(0);
	await expect.poll(width).toBe(full);
});
