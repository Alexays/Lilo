import { expect, test } from "@playwright/test";
import { bootChrome } from "./fakeHost";
import { initialWorld } from "./fixtures";

test("holding the quit shortcut shows its prompt until the hold ends", async ({ page }) => {
	await bootChrome(page, initialWorld());
	const told = (label: string | null) => page.evaluate((text) => window.__lilo!.receive({ event: "quitHeld", label: text }), label);
	const prompt = page.locator(".hold-to-quit");
	await expect(prompt).toHaveCount(0);
	await told("Hold ⌘Q to Quit");
	await expect(prompt).toHaveText("Hold ⌘Q to Quit");
	const wide = () => prompt.locator(".fill").evaluate((fill) => fill.getBoundingClientRect().width);
	await expect.poll(wide).toBe(180);
	await told(null);
	await expect(prompt).toHaveCount(0);
});
