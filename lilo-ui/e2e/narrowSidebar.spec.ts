import { expect, test, type Page } from "@playwright/test";
import { bootChrome, sentCommands } from "./fakeHost";
import { initialWorld, SPACE_1 } from "./fixtures";
import { tab } from "../src/stores/testFixtures";
import type { AddressPlacement } from "../src/lib/bridge/protocol";

// The active tab can go both ways and shares its camera, so every button the top line can hold shows.
async function bootNarrow(page: Page, addressPlacement: AddressPlacement, sidebarWidth: number) {
	const world = { ...initialWorld(), addressPlacement, sidebarWidth };
	world.tabsBySpace[SPACE_1][0] = tab("tab-alpha", SPACE_1, {
		title: "Alpha Docs",
		url: "https://example.com/docs",
		canGoBack: true,
		canGoForward: true,
		isCameraActive: true,
	});
	await bootChrome(page, world);
	await page.evaluate(() => {
		const extension = { id: "ext-1", name: "Alpha", version: "1.0", description: "", isEnabled: true, hasPopup: true };
		window.__lilo!.receive({ event: "extensionsChanged", ids: [extension.id], extensions: [extension] });
		window.__lilo!.receive({ event: "settingsLoaded", settings: { agentsEnabled: "true" } });
	});
}

// Every visible button of the top line sits inside the sidebar, whole, apart from its neighbors.
async function expectLineFits(page: Page) {
	const sidebar = (await page.locator(".sidebar-viewport").boundingBox())!;
	const boxes = await page.locator(".sidebar-header button").evaluateAll((buttons) =>
		buttons.filter((b) => b.getClientRects().length).map((b) => b.getBoundingClientRect().toJSON() as DOMRect),
	);
	boxes.sort((a, b) => a.left - b.left);
	for (const [i, box] of boxes.entries()) {
		expect(box.width).toBeGreaterThanOrEqual(20);
		// The sidebar ends 8 px before the viewport's edge, at the page's inset.
		expect(box.right).toBeLessThanOrEqual(sidebar.x + sidebar.width - 8);
		if (i > 0) expect(box.left).toBeGreaterThanOrEqual(boxes[i - 1].right);
	}
	return boxes;
}

test("at its minimum with the address in the sidebar, the history buttons keep the top line and Agents ends the New Tab row", async ({ page }) => {
	await bootNarrow(page, "tabs", 203);
	await expect(page.locator(".sidebar-header .agents-button")).toHaveCount(0);

	const [toggle, back, forward, reload] = await expectLineFits(page);
	expect(back.left - toggle.right).toBeGreaterThanOrEqual(6);
	expect(forward.width).toBe(28);
	expect(reload.width).toBe(28);

	const sidebar = (await page.locator(".sidebar-viewport").boundingBox())!;
	const terminal = (await page.locator(".space-pane:not(.pane-hidden)").locator(".new-terminal-button").boundingBox())!;
	const agents = page.locator(".space-pane:not(.pane-hidden)").locator(".new-tab-line .agents-button");
	const agentsBox = (await agents.boundingBox())!;
	expect(agentsBox.x).toBeGreaterThanOrEqual(terminal.x + terminal.width);
	expect(agentsBox.x + agentsBox.width).toBeLessThanOrEqual(sidebar.x + sidebar.width);

	await page.evaluate(() => {
		const conversation = { tabId: "tab-agent", agentId: "agent", title: "Example task", state: "idle", unread: false, spaceId: "space-1", spaceName: "Work", running: false };
		window.__lilo!.receive({ event: "conversationsChanged", conversations: [conversation] });
	});
	// A click of Playwright may scroll the pager of the Spaces to the next one first.
	await agents.press("Enter");
	await expect(page.locator(".float-popover")).toBeVisible();
});

test("with the address hidden, a too narrow sidebar widens to the line's minimum and the page's buttons wait behind one", async ({ page }) => {
	await bootNarrow(page, "hidden", 203);
	// The page actions button needs 215 px beside the history buttons.
	await expect.poll(() => page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--sidebar-width"))).toBe("215px");

	const header = page.locator(".sidebar-header");
	await expect(header.locator(".nav-btn.history")).toHaveCount(3);
	await expect(header.locator(".forward")).toBeVisible();
	const more = header.locator(".page-actions-btn");
	await expect(more).toBeVisible();
	await expect(header.locator(".url-actions")).toHaveCount(0);
	await expectLineFits(page);

	// Hovering a button never brings another over its neighbors.
	for (const button of [more, header.locator(".reload")]) {
		await button.hover();
		await expectLineFits(page);
	}

	// The page's buttons open in a row under the line, each whole.
	await more.click();
	const row = page.locator(".url-trigger.actions-only");
	await expect(row.locator(".permissions-btn")).toBeVisible();
	await expect(row.locator(".url-screenshot-btn")).toBeVisible();
	await expect(row.locator(".extension-menu-btn")).toBeVisible();
	const moreBox = (await more.boundingBox())!;
	expect((await row.boundingBox())!.y).toBeGreaterThan(moreBox.y + moreBox.height);
	await row.locator(".url-copy-btn").hover();
	const buttons = await row.locator(".permissions-btn, .url-action-btn, .extension-menu-btn").evaluateAll((items) =>
		items.map((item) => item.getBoundingClientRect().toJSON() as DOMRect),
	);
	for (let i = 1; i < buttons.length; i++) expect(buttons[i].left).toBeGreaterThanOrEqual(buttons[i - 1].right);

	await page.keyboard.press("Escape");
	await expect(row).toHaveCount(0);
});

// The arrows run on under the minimum to the drag's floor outside the rail, and stop there rather than fold.
test("under the minimum, the arrows narrow the sidebar to the rail's detent", async ({ page }) => {
	await bootNarrow(page, "tabs", 203);
	const sidebarWidth = () => page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--sidebar-width"));

	await page.locator(".sidebar-resize-handle").focus();
	for (let i = 0; i < 5; i++) await page.keyboard.press("ArrowLeft");
	await expect.poll(sidebarWidth).toBe("163px");
	await page.locator(".tab-item").first().hover();
	await expect(page.locator(".tab-item .close-btn.visible").first()).toBeVisible();

	for (let i = 0; i < 5; i++) await page.keyboard.press("ArrowLeft");
	await expect.poll(sidebarWidth).toBe("150px");
	await expect(page.locator(".sidebar-resize-handle")).toBeFocused();
	expect((await sentCommands(page)).filter((c) => c.action === "setSidebarRail")).toEqual([]);
	await expect(page.locator(".tab-item .tab-title").first()).toBeVisible();
});

// The New Tab row keeps its terminal and agents buttons down to the detent, whole and inside the
// sidebar; its label shows the longest of its forms that fits, never truncated.
test("the New Tab row keeps its buttons and steps its label down to the detent", async ({ page }) => {
	for (const [locale, width, label] of [["en", 260, "New Tab"], ["en", 170, "New Tab"], ["en", 150, "New Tab"], ["fr", 203, "Nouvel onglet"], ["fr", 170, "Nouveau"], ["fr", 150, "Nouveau"]] as const) {
		await bootNarrow(page, "tabs", width);
		await page.evaluate((locale) => window.__lilo!.receive({ event: "settingsLoaded", settings: { agentsEnabled: "true", locale } }), locale);
		const line = page.locator(".space-pane:not(.pane-hidden)").locator(".new-tab-line");
		await expect(line.locator(".new-terminal-button")).toBeVisible();
		await expect(line.locator(".agents-button")).toBeVisible();
		const shown = line.locator(".new-tab-label");
		await expect(shown).toHaveText(label);
		expect(await shown.evaluate((span) => span.scrollWidth <= span.clientWidth)).toBe(true);
		const sidebar = (await page.locator(".sidebar-viewport").boundingBox())!;
		const rights = await line.locator("button").evaluateAll((buttons) => buttons.map((b) => b.getBoundingClientRect().right));
		for (const right of rights) expect(right).toBeLessThanOrEqual(sidebar.x + sidebar.width - 8);
	}
});

// The lights keep their place down the narrow range: the history buttons give way, the toggle stays, and
// nothing passes the sidebar's edge, in either appearance.
for (const scheme of ["light", "dark"] as const) {
	for (const address of ["tabs", "hidden"] as const) {
		test(`in ${scheme} with the address ${address === "tabs" ? "in the sidebar" : "hidden"}, the top line fits beside the lights down to the detent`, async ({ page }) => {
			await page.emulateMedia({ colorScheme: scheme });
			for (const width of [260, 203, 170, 150]) {
				await bootNarrow(page, address, width);
				await expect(page.locator(".sidebar-header .header-spacer")).toHaveCSS("width", "81px");
				const [toggle] = await expectLineFits(page);
				expect(toggle.left).toBe(81);
				const sidebar = (await page.locator(".sidebar-viewport").boundingBox())!;
				const row = await page.locator(".space-pane:not(.pane-hidden)").locator(".new-tab-line button").evaluateAll((buttons) =>
					buttons.filter((b) => b.getClientRects().length).map((b) => b.getBoundingClientRect().right),
				);
				for (const right of row) expect(right).toBeLessThanOrEqual(sidebar.x + sidebar.width - 8);
			}
		});
	}
}
