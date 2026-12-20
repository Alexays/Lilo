import { expect, test } from "@playwright/test";
import { bootChrome, sentCommands } from "./fakeHost";
import { initialWorld } from "./fixtures";

test("Peek keeps the page mounted and routes Escape, open and close", async ({ page }) => {
	await bootChrome(page, initialWorld());
	const original = await page.locator('stitch-surface[name="page"]').elementHandle();
	const show = (visible: boolean) => page.evaluate((visible) => window.__lilo!.receive({ event: "peekChanged", visible }), visible);
	for (const [label, command] of [["Escape", "closePeek"], ["Open in New Tab", "openPeek"], ["Close", "closePeek"]]) {
		await show(true);
		const dialog = page.getByRole("dialog").filter({ has: page.locator('stitch-surface[name="peek"]') });
		await expect(dialog).toBeVisible();
		if (label === "Escape") {
			await page.keyboard.press("Shift+Tab");
			await expect(dialog.locator("stitch-surface")).toBeFocused();
			await expect.poll(async () => (await sentCommands(page)).some((c) => c.action === "focusPeek")).toBe(true);
			await page.keyboard.press(label);
		} else await dialog.getByRole("button", { name: label }).click();
		await expect.poll(async () => (await sentCommands(page)).filter((c) => c.action.endsWith("Peek")).at(-1)?.action).toBe(command);
		await show(false);
		await expect(dialog).toHaveCount(0);
		expect(await original?.evaluate((node) => node.isConnected)).toBe(true);
	}
});
