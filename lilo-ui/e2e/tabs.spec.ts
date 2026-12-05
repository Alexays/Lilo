import { expect, test, type Page } from "@playwright/test";
import { bootChrome, sentCommands } from "./fakeHost";
import { initialWorld, SPACE_1, SPACE_2 } from "./fixtures";
import { tab, treeItem } from "../src/stores/testFixtures";

test("clicking a space in the bottom bar switches the sidebar to it", async ({
	page,
}) => {
	await bootChrome(page, initialWorld());
	const targetPane = page.locator(".space-pane").nth(1);

	// The neighbour's rows come ahead of any switch, built while nothing moves.
	await expect(targetPane.locator(".tab-list [data-tab-id]")).toHaveCount(1);

	await page.locator(`[data-space-dnd-id="${SPACE_2}"] .space-icon-btn`).click();

	await expect(
		targetPane.locator('.tab-list [data-tab-id="tab-zeta"]'),
	).toHaveCount(1);
	await expect(targetPane.locator('[data-tab-id="tab-zeta"]')).toHaveAttribute(
		"aria-selected",
		"true",
	);
	await expect.poll(async () => (await sentCommands(page)).find((c) => c.action === "switchSpace")?.payload).toMatchObject({ id: SPACE_2 });
});

test("closing a tab removes its row; restoring brings it back", async ({
	page,
}) => {
	await bootChrome(page, initialWorld());
	const activePane = page.locator(".space-pane").nth(0);
	const row = activePane.locator('.tab-list [data-tab-id="tab-beta"]');

	// Click activates (and focuses) the row, then Delete closes it.
	await row.click();
	await expect(row).toHaveAttribute("aria-selected", "true");
	await row.press("Delete");

	await expect(activePane.locator(".tab-list [data-tab-id]")).toHaveCount(2);
	await expect(row).toHaveCount(0);

	// Restore through the real path: the command bar's Reopen Closed Tab command posts
	// restoreClosedTab, and the host reducer re-adds the tab and echoes.
	await page.evaluate(() => window.__lilo!.receive({ event: "openCommandBar" }));
	await page.locator(".command-bar-input").pressSequentially("reopen");
	await page
		.locator(".command-bar-result", { hasText: "Reopen Closed Tab" })
		.click();
	await expect(
		activePane.locator('.tab-list [data-tab-id="tab-beta"]'),
	).toHaveCount(1);
	await expect(
		activePane.locator('[data-tab-id="tab-beta"]'),
	).toHaveAttribute("aria-selected", "true");
});

test("the close button floats over the title without reflowing it", async ({
	page,
}) => {
	await bootChrome(page, initialWorld());

	// tab-beta is inactive, so its close button is hidden until hover.
	const row = page.locator('.tab-list [data-tab-id="tab-beta"]');
	const title = row.locator(".tab-title");
	const idle = (await title.boundingBox())!;

	await row.hover();
	await expect(row.locator(".close-btn")).toHaveClass(/visible/);

	expect(await title.boundingBox()).toEqual(idle);
	const close = (await row.locator(".close-btn").boundingBox())!;
	expect(close.x + close.width).toBeLessThanOrEqual(idle.x + idle.width + 0.5);
});

test("a tab's capture or else its sound takes the accessory slot, and the sound mutes it", async ({
	page,
}) => {
	const world = initialWorld();
	world.tabsBySpace[SPACE_1] = world.tabsBySpace[SPACE_1].map((entry) =>
		entry.id === "tab-beta" ? { ...entry, isAudioPlaying: true }
		: entry.id === "tab-gamma" ? { ...entry, isAudioPlaying: true, isMicrophoneActive: true }
		: entry,
	);
	await bootChrome(page, world);

	const beta = page.locator('.tab-list [data-tab-id="tab-beta"]');
	const gamma = page.locator('.tab-list [data-tab-id="tab-gamma"]');
	// One signal per row: the live microphone wins over the sound.
	await expect(gamma.locator(".capture-icon.live")).toHaveCount(1);
	await expect(gamma.locator(".sound-button")).toHaveCount(0);
	await expect(beta.locator(".capture-icon")).toHaveCount(0);
	await expect(beta.locator(".sound-button")).toHaveCount(1);

	// On hover the close button takes the slot and the sound steps aside, still there to mute.
	await beta.hover();
	await expect(beta.locator(".close-btn")).toHaveClass(/visible/);
	await beta.locator(".sound-button").click();
	const commands = await sentCommands(page);
	expect(commands.find((c) => c.action === "muteTab")?.payload).toMatchObject({ id: "tab-beta" });
	expect(commands.some((c) => c.action === "switchTab")).toBe(false);
});

test("the terminal button beside New Tab opens a terminal", async ({ page }) => {
	await bootChrome(page, initialWorld());
	const line = page.locator(".space-pane").nth(0).locator(".new-tab-line");

	await line.locator(".new-terminal-button").click();

	const commands = await sentCommands(page);
	expect(commands.some((c) => c.action === "newTerminal")).toBe(true);
	expect(commands.some((c) => c.action === "createTab")).toBe(false);
});

test("the New Tab row stays while a terminal is the active tab", async ({ page }) => {
	const world = initialWorld();
	world.tabsBySpace[SPACE_1] = [
		...world.tabsBySpace[SPACE_1],
		tab("tab-shell", SPACE_1, { title: "~", url: "", kind: "terminal" }),
	];
	world.treeItemsBySpace[SPACE_1] = [...world.treeItemsBySpace[SPACE_1], treeItem("tab-shell", SPACE_1, 5)];
	world.activeTabBySpace[SPACE_1] = "tab-shell";
	await bootChrome(page, world);

	await expect(page.locator(".space-pane").nth(0).locator(".new-tab-line .new-tab-row")).toBeVisible();
});

// A Space with nothing open: its only tab is blank, so dismissing the bar cannot close it.
async function bootOnALoneBlankTab(page: Page): Promise<void> {
	const world = initialWorld();
	world.tabsBySpace[SPACE_1] = [tab("tab-blank", SPACE_1, { url: "", title: "" })];
	world.treeItemsBySpace[SPACE_1] = [treeItem("tab-blank", SPACE_1, 0)];
	world.activeTabBySpace[SPACE_1] = "tab-blank";
	await bootChrome(page, world);
	await page.evaluate(() => window.__lilo!.receive({ event: "openCommandBar", newTab: true }));
	await page.locator(".command-bar-input").press("Escape");
	// Dismissing the floating bar leaves it in place on the blank tab.
	await expect(page.locator(".command-bar-backdrop.docked")).toBeVisible();
}

test("Command-T brings the bar back on a Space's lone blank tab", async ({ page }) => {
	await bootOnALoneBlankTab(page);

	await page.evaluate(() => window.__lilo!.receive({ event: "toggleNewTab" }));

	await expect(page.locator(".command-bar-input")).toBeFocused();
	expect((await sentCommands(page)).some((c) => c.action === "closeTab")).toBe(false);
});

test("clicking a Space's lone blank tab brings the bar back, with one New Tab row and no close button", async ({ page }) => {
	await bootOnALoneBlankTab(page);
	const pane = page.locator(".space-pane").nth(0);
	await expect(pane.locator(".new-tab-line .new-tab-row")).toHaveCount(0);
	// Closing it would do nothing: native keeps a Space's last blank tab.
	await expect(pane.locator('[data-tab-id="tab-blank"] .close-btn')).not.toHaveClass(/visible/);

	await pane.locator('[data-tab-id="tab-blank"]').click();

	await expect(page.locator(".command-bar-input")).toBeFocused();
	expect((await sentCommands(page)).some((c) => c.action === "createTab")).toBe(false);
});

test("a Space's lone Changes tab is not taken for a blank one", async ({ page }) => {
	const world = initialWorld();
	world.tabsBySpace[SPACE_1] = [tab("tab-changes", SPACE_1, { url: "", title: "Changes", kind: "changes" })];
	world.treeItemsBySpace[SPACE_1] = [treeItem("tab-changes", SPACE_1, 0)];
	world.activeTabBySpace[SPACE_1] = "tab-changes";
	await bootChrome(page, world);
	const row = page.locator(".space-pane").nth(0).locator('[data-tab-id="tab-changes"]');

	await row.hover();
	await expect(row.locator(".close-btn")).toHaveClass(/visible/);
	await row.click();
	await expect(page.locator(".command-bar-input")).toHaveCount(0);
});

test("the terminal button beside New Tab sits on the close buttons' column", async ({ page }) => {
	await bootChrome(page, initialWorld());
	const center = async (selector: string) => {
		const box = (await page.locator(selector).first().boundingBox())!;
		return box.x + box.width / 2;
	};

	expect(await center(".new-terminal-button")).toBeCloseTo(await center('.tab-item.active .close-btn'), 0);
});

test("Tab never lands on the sidebar while a panel covers it", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));
	await page.locator(".section-nav-button").first().waitFor();

	for (let i = 0; i < 40; i++) {
		await page.keyboard.press("Tab");
		expect(await page.evaluate(() => document.activeElement?.closest(".sidebar-layout") !== null)).toBe(false);
	}
});
