import { expect, test } from "@playwright/test";
import { bootChrome, sentCommands } from "./fakeHost";
import { initialWorld } from "./fixtures";

test("the pointer can leave a live preview while its controls have keyboard focus", async ({ page }) => {
	await page.clock.install();
	await bootChrome(page, initialWorld());
	await page.locator('[data-tab-id="tab-home"]').hover();
	const card = page.locator(".tab-preview-card.glance");
	const open = card.getByRole("button", { name: "Open" });
	const close = card.getByRole("button", { name: "Close" });
	await open.hover();
	await open.focus();
	await page.mouse.move(1100, 650);
	await page.clock.runFor(500);
	await expect(open).toBeFocused();
	await page.keyboard.press("Tab");
	await expect(close).toBeFocused();
	await page.clock.runFor(500);
	await page.keyboard.press("Tab");
	await page.clock.runFor(500);
	await expect(card).toHaveCount(0);
	expect((await sentCommands(page)).filter((c) => c.action === "hideTabGlance")).toHaveLength(1);
});
