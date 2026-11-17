import { expect, test, type Page } from "@playwright/test";
import { bootChrome, sentCommands } from "./fakeHost";
import { initialWorld, SPACE_1 } from "./fixtures";

function startDownload(page: Page): Promise<void> {
	return page.evaluate(() => window.__lilo!.receive({
		event: "downloadUpdated",
		id: 1, url: "https://example.com/a.zip", filename: "a.zip", bytesReceived: 0, totalBytes: 10,
		state: "inProgress", startedAt: Date.now(), fileMissing: false, source: "wk",
	}));
}

test("a system screen takes the focus when it opens and hands it back to its button when it closes", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await startDownload(page);
	const button = page.getByRole("button", { name: /^Downloads/ });
	await button.click();
	await page.getByRole("menuitem", { name: "Show all downloads" }).click();

	const panel = page.getByRole("region", { name: "Downloads" });
	await expect(panel).toBeVisible();
	// Its navigation in the sidebar takes it: the search field.
	await expect(page.locator(".section-nav-toolbar input")).toBeFocused();

	await page.keyboard.press("Escape");
	await expect(panel).toHaveCount(0);
	await expect(button).toBeFocused();
});

test("Escape closes the screen a menu opened while the menu still fades out", async ({ page }) => {
	// Every animation 20 times slower: the menu's fade-out still runs when Escape comes.
	await page.addInitScript(() => {
		const animate = Element.prototype.animate;
		Element.prototype.animate = function (keyframes, options) {
			return animate.call(this, keyframes, typeof options === "object" ? { ...options, duration: Number(options.duration ?? 0) * 20 } : options);
		};
	});
	await bootChrome(page, initialWorld());
	await startDownload(page);
	await page.getByRole("button", { name: /^Downloads/ }).click();
	await page.getByRole("menuitem", { name: "Show all downloads" }).click();
	const panel = page.getByRole("region", { name: "Downloads" });
	await expect(panel).toBeVisible();
	await expect(page.locator(".strip-popover")).toHaveAttribute("inert", "");

	await page.keyboard.press("Escape");
	await expect(panel).toHaveCount(0);
});

test("Escape closes the command bar over a panel, not the panel", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openDownloads" }));
	await expect(page.getByRole("region", { name: "Downloads" })).toBeVisible();
	await page.evaluate(() => window.__lilo!.receive({ event: "openCommandBar" }));
	// Escape reaches the command bar through its focused field.
	await expect(page.locator(".command-bar-input")).toBeFocused();

	await page.keyboard.press("Escape");

	await expect(page.locator(".command-bar")).toBeHidden();
	await expect(page.getByRole("region", { name: "Downloads" })).toBeVisible();
});

test("Return on the delete confirmation's focused Keep button keeps the space", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate((id) => window.__lilo!.receive({ event: "openSpaceEditor", id }), SPACE_1);
	await page.locator(".editor-panel").getByRole("button", { name: "Delete Space..." }).click();
	const keep = page.getByRole("button", { name: "Keep Space" });
	await expect(keep).toBeFocused();

	await page.keyboard.press("Enter");

	await expect(page.getByRole("dialog", { name: /Delete/ })).toBeHidden();
	await expect(page.locator(".editor-panel")).toBeVisible();
	expect((await sentCommands(page)).some((command) => command.action === "deleteSpace")).toBe(false);
});

test("Tab stays inside the delete confirmation", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate((id) => window.__lilo!.receive({ event: "openSpaceEditor", id }), SPACE_1);
	await page.locator(".editor-panel").getByRole("button", { name: "Delete Space..." }).click();
	const keep = page.getByRole("button", { name: "Keep Space" });
	await expect(keep).toBeFocused();

	await page.keyboard.press("Tab");
	await expect(page.getByRole("button", { name: "Delete Space", exact: true })).toBeFocused();
	await page.keyboard.press("Tab");
	await expect(keep).toBeFocused();
	await page.keyboard.press("Shift+Tab");
	await expect(page.getByRole("button", { name: "Delete Space", exact: true })).toBeFocused();
});

test("the next onboarding step takes the focus from the button that led to it", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "onboardingState", show: true, step: 2, usage: "browse" }));
	const card = page.locator(".onb");
	const next = card.locator(".ob-foot .ob-btn").last();
	await next.focus();

	await page.keyboard.press("Enter");

	await expect(card).toHaveAttribute("aria-label", /.+/);
	await expect.poll(() => card.evaluate((el) => el.contains(document.activeElement) && document.activeElement !== document.body)).toBe(true);
});

test("Escape in the space editor closes it alone", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate((id) => window.__lilo!.receive({ event: "openSpaceEditor", id }), SPACE_1);
	const name = page.locator(".identity-name-input");
	await name.focus();

	const prevented = await page.evaluate(() => new Promise<boolean>((resolve) => {
		window.addEventListener("keydown", (event) => resolve(event.defaultPrevented), { once: true });
		document.activeElement!.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
	}));

	expect(prevented).toBe(true);
	await expect(page.locator(".editor-panel")).toHaveCount(0);
});
