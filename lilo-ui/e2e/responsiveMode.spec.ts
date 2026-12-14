import { expect, type Page, test } from "@playwright/test";
import { bootChrome, sentCommands } from "./fakeHost";
import { initialWorld } from "./fixtures";

async function enterMode(page: Page, width: number, height: number): Promise<void> {
	await bootChrome(page, initialWorld());
	// The toolbar mounts with the deferred chrome, a beat after boot.
	await expect(async () => {
		await page.evaluate(
			([width, height]) =>
				window.__lilo!.receive({ event: "responsiveModeChanged", active: true, width, height, deviceScaleFactor: 0, mobileUserAgent: false }),
			[width, height],
		);
		await expect(page.getByRole("toolbar", { name: "Responsive Design Mode" })).toBeVisible({ timeout: 200 });
	}).toPass();
}

const sizeCommands = async (page: Page) => (await sentCommands(page)).filter((command) => command.action === "setResponsiveMode");

test("a size no preset has reads as a custom size, a preset's size as that preset, rotated or not", async ({ page }) => {
	await enterMode(page, 500, 700);
	const preset = page.getByRole("combobox", { name: "Device preset" });
	await expect(preset.locator("option:checked")).toHaveText("Custom size");

	await page.evaluate(() => window.__lilo!.receive({ event: "responsiveModeChanged", active: true, width: 852, height: 393 }));
	await expect(preset.locator("option:checked")).toHaveText("iPhone 15");
	await expect(preset.locator("option", { hasText: "Custom size" })).toHaveCount(0);
});

test("Enter in a size field sends the size once", async ({ page }) => {
	await enterMode(page, 393, 852);
	const width = page.getByRole("textbox", { name: "Width in points" });
	await width.fill("600");
	await width.press("Enter");
	await width.blur();
	expect(await sizeCommands(page)).toEqual([
		{ action: "setResponsiveMode", payload: { width: 600, height: 852, deviceScaleFactor: 0, mobileUserAgent: false } },
	]);
});

test("the toolbar leaves with the mode", async ({ page }) => {
	await enterMode(page, 393, 852);
	await page.getByRole("button", { name: "Leave responsive design mode" }).click();
	expect((await sizeCommands(page)).at(-1)?.payload).toEqual({});
	await page.evaluate(() => window.__lilo!.receive({ event: "responsiveModeChanged", active: false }));
	await expect(page.getByRole("toolbar", { name: "Responsive Design Mode" })).toBeHidden();
});
