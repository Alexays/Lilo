import { expect, test, type Page } from "@playwright/test";
import { bootChrome, sentCommands, type FakeHostWorld } from "./fakeHost";
import { initialWorld, SPACE_1 } from "./fixtures";

// Active tab (tab-alpha, https://example.com/tab-alpha) with a live camera: the site-controls
// button shows and opens the Site drawer.
function worldWithActiveCamera(): FakeHostWorld {
	const world = initialWorld();
	world.tabsBySpace[SPACE_1].find((tab) => tab.id === "tab-alpha")!.isCameraActive = true;
	return world;
}

async function receive(page: Page, message: Record<string, unknown>) {
	await page.evaluate((msg) => window.__lilo!.receive(msg), message);
}

test("the site-controls button opens the Site drawer, which sets a permission", async ({ page }) => {
	await bootChrome(page, worldWithActiveCamera());
	await page.locator(".permissions-btn").click();

	const drawer = page.locator(".url-drawer.open");
	await expect(drawer).toContainText("Camera");
	await drawer.getByRole("combobox", { name: "Camera" }).selectOption("blocked");

	const set = (await sentCommands(page)).find((c) => c.action === "setSitePermission");
	expect(set?.payload).toEqual({ origin: "https://example.com", type: "camera", allow: false });
});

test("the Site drawer counts the site's hidden elements and shows them again", async ({ page }) => {
	await bootChrome(page, worldWithActiveCamera());
	await receive(page, { event: "settingsLoaded", settings: { hiddenElements: JSON.stringify({ "example.com": [".promo", "#banner"] }) } });
	await page.locator(".permissions-btn").click();

	const drawer = page.locator(".url-drawer.open");
	await expect(drawer).toContainText("2 hidden elements");
	await drawer.getByRole("button", { name: "Show again" }).click();

	const commands = await sentCommands(page);
	expect(commands.find((c) => c.action === "setSetting")?.payload).toEqual({ key: "hiddenElements", value: "{}" });
	expect(commands.some((c) => c.action === "reload")).toBe(true);
	await expect(drawer).not.toContainText("hidden elements");
});

test("the Site drawer takes the pointer up over its arrow to the address", async ({ page }) => {
	await bootChrome(page, worldWithActiveCamera());
	await page.locator(".permissions-btn").click();
	const drawer = page.locator(".url-drawer.open");
	await expect(drawer).toBeVisible();
	await page.waitForFunction(() => document.querySelector(".url-drawer")!.getAnimations().length === 0);

	const address = await page.locator(".url-display").evaluate((el) => el.getBoundingClientRect().bottom);
	const hit = await drawer.evaluate((el, address) => {
		const box = el.getBoundingClientRect();
		return !!document.elementFromPoint(box.x + box.width / 2, (address + box.top) / 2)?.closest(".url-drawer");
	}, address);
	expect(hit).toBe(true);
});

test("Escape closes the Site drawer", async ({ page }) => {
	await bootChrome(page, worldWithActiveCamera());
	await page.locator(".permissions-btn").click();
	await expect(page.locator(".url-drawer.open")).toBeVisible();

	await page.keyboard.press("Escape");
	await expect(page.locator(".url-drawer.open")).toHaveCount(0);
});

test("Escape taken by the command bar leaves the Site drawer open", async ({ page }) => {
	await bootChrome(page, worldWithActiveCamera());
	await page.locator(".permissions-btn").click();
	await expect(page.locator(".url-drawer.open")).toBeVisible();
	await receive(page, { event: "openCommandBar" });
	const input = page.locator(".command-bar-input");
	await input.fill(":");

	await input.press("Escape");

	await expect(page.locator(".command-bar")).toBeHidden();
	await expect(page.locator(".url-drawer.open")).toBeVisible();
});

test("no capture on the active tab means no site-controls button", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await expect(page.locator(".permissions-btn")).toHaveCount(0);
});

test("a site permission request asks in plain language and sends the answer", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await receive(page, {
		event: "permissionRequest",
		requestId: "req-1",
		tabId: "tab-alpha",
		type: "camera",
		origin: "meet.example.com",
	});

	const drawer = page.locator(".url-drawer.open");
	await expect(drawer).toContainText("meet.example.com wants to use your camera");
	await drawer.getByRole("button", { name: "Allow", exact: true }).click();

	await expect(page.locator(".url-drawer.open")).toHaveCount(0);
	const response = (await sentCommands(page)).find((c) => c.action === "permissionResponse");
	expect(response?.payload).toEqual({ requestId: "req-1", granted: true });
});

test("the site-controls button showing up keeps the address bar's height", async ({ page }) => {
	await bootChrome(page, initialWorld());
	const without = (await page.locator(".url-trigger").first().boundingBox())!.height;

	await bootChrome(page, worldWithActiveCamera());
	await expect(page.locator(".permissions-btn")).toBeVisible();

	expect((await page.locator(".url-trigger").first().boundingBox())!.height).toBe(without);
});

test("a refused pop-up shows in the address and its site can be allowed", async ({ page }) => {
	const world = initialWorld();
	world.tabsBySpace[SPACE_1].find((tab) => tab.id === "tab-alpha")!.hasBlockedPopup = true;
	await bootChrome(page, world);

	await page.locator(".popup-blocked-btn").click();
	const drawer = page.locator(".url-drawer.open");
	await expect(drawer).toContainText("https://example.com tried to open a pop-up window");
	await drawer.getByRole("button", { name: "Always Allow" }).click();

	await expect(drawer).toContainText("Try again on the page.");
	expect((await sentCommands(page)).some((c) => c.action === "allowPopups")).toBe(true);
});

test("no refused pop-up means no pop-up button", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await expect(page.locator(".popup-blocked-btn")).toHaveCount(0);
});

test("with Stitch on, the Site drawer's engine card reads the page's load times once and keeps its site on WebKit", async ({ page }) => {
	await bootChrome(page, worldWithActiveCamera());
	await receive(page, { event: "settingsLoaded", settings: { stitchWebTabs: "true" } });
	await page.locator(".permissions-btn").click();

	const drawer = page.locator(".url-drawer.open");
	const values = drawer.locator(".metric dd");
	await expect(drawer).toContainText("WebKit");
	await expect(values).toHaveText(Array(12).fill("-"));
	expect((await sentCommands(page)).filter((c) => c.action === "getPageMetrics")).toHaveLength(1);

	await receive(page, {
		event: "pageMetricsLoaded",
		tabId: "tab-alpha",
		firstPaint: 120.4,
		contentfulPaint: 180,
		domReady: 420,
		load: 900,
		memoryBytes: 88_080_384,
		cpuMs: 1234,
	});
	await expect(values).toHaveText([...Array(6).fill("-"), "120 ms", "180 ms", "420 ms", "900 ms", "84 MB", "1,234 ms"]);

	await drawer.locator(".ui-toggle", { has: page.getByRole("checkbox", { name: "Always use WebKit for this site" }) }).click();
	const set = (await sentCommands(page)).find((c) => c.action === "setAlwaysWebKit");
	expect(set?.payload).toEqual({ always: true });
});
