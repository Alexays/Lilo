import { expect, test, type Locator, type Page } from "@playwright/test";
import { bootChrome, sentCommands } from "./fakeHost";
import { initialWorld, SPACE_1 } from "./fixtures";
import { tab, treeItem } from "../src/stores/testFixtures";

test("Enter runs the chosen tab even when an engine suggestion shows as ghost text", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openCommandBar" }));
	const input = page.locator(".command-bar-input");
	await input.pressSequentially("beta");

	// Typed slowly, a prefix asks first: the reply and Enter must come after the full query's debounced search.
	await expect
		.poll(async () => (await sentCommands(page)).some((c) => c.action === "searchSuggestions" && c.payload.query === "beta"))
		.toBe(true);
	await page.evaluate(() =>
		window.__lilo!.receive({ event: "searchSuggestions", query: "beta", suggestions: ["beta blockers"] }),
	);
	// The typed text leads as a web search: the tab row comes next.
	await input.press("ArrowDown");
	await expect(page.locator(".command-bar-result.selected")).toContainText("Beta Mail");

	await input.press("Enter");

	await expect
		.poll(async () => (await sentCommands(page)).filter((c) => c.action === "switchTab").map((c) => c.payload.id))
		.toEqual(["tab-beta"]);
	expect((await sentCommands(page)).some((c) => c.action === "navigate")).toBe(false);
});

test("Move Tab is a level that Escape, or Backspace in its empty field, leaves for the query it came from", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openCommandBar" }));
	const input = page.locator(".command-bar-input");
	const crumb = page.locator(".command-bar-crumb");
	await input.fill("@beta");
	await expect(crumb).toHaveCount(0);

	await input.press("Meta+m");
	await expect(input).toHaveAttribute("placeholder", /Space/);
	await expect(crumb).toHaveText("Move Tab");
	await expect(page.locator(".command-bar-result").first()).toContainText("Play");
	await input.press("Escape");
	await expect(input).toHaveValue("@beta");
	await expect(crumb).toHaveCount(0);

	await input.press("Meta+m");
	await expect(crumb).toBeVisible();
	await input.press("Backspace");
	await expect(input).toHaveValue("@beta");
	await expect(crumb).toHaveCount(0);
	await expect(page.locator(".command-bar")).toBeVisible();
});

test("Escape closing the command bar hands the keyboard back to the page", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openCommandBar" }));
	const input = page.locator(".command-bar-input");
	await input.fill("@beta");
	await input.press("Meta+m");
	await expect(input).toHaveAttribute("placeholder", /Space/);
	await input.press("Escape");
	await expect(input).toHaveValue("@beta");
	expect((await sentCommands(page)).some((c) => c.action === "focusPage")).toBe(false);

	await input.press("Escape");

	await expect(page.locator(".command-bar")).toBeHidden();
	await expect.poll(async () => (await sentCommands(page)).some((c) => c.action === "focusPage")).toBe(true);
});

test("IME key events do not run command bar shortcuts or prevent the browser default", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openCommandBar" }));
	const input = page.locator(".command-bar-input");
	await input.fill("@");
	const selected = page.locator(".command-bar-result.selected");
	const selectedText = await selected.textContent();

	for (const composing of [true, false]) {
		for (const key of ["Enter", "ArrowDown", "ArrowUp", "ArrowLeft", "ArrowRight", "Tab", "Escape"]) {
			const notPrevented = await input.evaluate((el, init) => el.dispatchEvent(new KeyboardEvent("keydown", {
				key: init.key,
				keyCode: init.composing ? 0 : 229,
				isComposing: init.composing,
				bubbles: true,
				cancelable: true,
			})), { key, composing });
			expect(notPrevented, `${key} with isComposing=${composing}`).toBe(true);
		}
	}

	await expect(page.locator(".command-bar")).toBeVisible();
	await expect(selected).toHaveText(selectedText!);
	await expect(input).toHaveValue("@");
	expect((await sentCommands(page)).some((c) => c.action === "switchTab" || c.action === "focusPage")).toBe(false);

	await input.press("ArrowDown");
	await expect(selected).not.toHaveText(selectedText!);
});

test("a chosen action keeps its shortcut, any other chosen row names what Enter does there", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openCommandBar" }));
	const input = page.locator(".command-bar-input");
	await input.fill(":");

	const selected = page.locator(".command-bar-result.selected");
	await expect(selected).toContainText("New Tab");
	await expect(selected.locator(".result-helper")).toHaveText("⌘T");
	await expect(page.locator(".result-enter")).toHaveCount(0);

	await input.fill("beta");
	await expect(selected.locator(".result-enter")).toHaveText("Search↩");
	await expect(page.locator(".result-enter")).toHaveCount(1);
});

test("row shortcuts spell keys with the shortcut symbols", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openCommandBar" }));
	const input = page.locator(".command-bar-input");

	await input.fill(":sidebar");
	await expect(page.locator(".command-bar-result.selected .result-helper")).toHaveText("⇧⌘S");
	await input.fill(":terminal");
	await expect(page.locator(".command-bar-result", { hasText: "New Terminal" }).locator(".result-helper")).toHaveText("⌃`");
});

test("a scope that finds nothing says so", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openCommandBar" }));
	await page.locator(".command-bar-input").fill("< zzz");
	await page.evaluate(() => window.__lilo!.receive({ event: "archivedTabs", tabs: [] }));

	await expect(page.locator(".command-bar-empty")).toHaveText("No matches");
});

test("arrows walk a long list under a resting pointer without the pointer taking the selection back", async ({ page }) => {
	await page.setViewportSize({ width: 1000, height: 600 });
	const world = initialWorld();
	for (let i = 0; i < 30; i++) {
		world.tabsBySpace[SPACE_1].push(tab(`tab-x${i}`, SPACE_1, { title: `Extra ${i}` }));
		world.treeItemsBySpace[SPACE_1].push(treeItem(`tab-x${i}`, SPACE_1, 10 + i));
	}
	await bootChrome(page, world);
	await page.evaluate(() => window.__lilo!.receive({ event: "openCommandBar" }));
	const input = page.locator(".command-bar-input");
	await input.fill("@");
	const rows = page.locator(".command-bar-result");
	await expect(rows).toHaveCount(8);
	const titles = await rows.locator(".result-title").allTextContents();
	const row = (await rows.nth(3).boundingBox())!;
	await page.mouse.move(row.x + 50, row.y + 10);
	const selected = page.locator(".command-bar-result.selected .result-title");
	await expect(selected).toHaveText(titles[3]);

	// The list scrolls under the still pointer on the way down, and back up when the selection wraps.
	for (let step = 1; step <= 8; step++) {
		await input.press("ArrowDown");
		// The engine replays the pointer over what scrolled under it a beat after the scroll.
		await page.waitForTimeout(120);
		await expect(selected).toHaveText(titles[(3 + step) % 8]);
	}
});

async function showTerminal(page: Page, title: string, spaceName: string, gitBranch: string) {
	await page.setViewportSize({ width: 1100, height: 640 });
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openCommandBar" }));
	await page.locator(".command-bar-input").fill(">");
	await page.evaluate((terminal) => window.__lilo!.receive({
		event: "terminalCompletionResults",
		query: "",
		items: [],
		// A busy terminal sorts first and is chosen: the measured row keeps its helper.
		terminals: [
			{ tabId: "t0", title: "build", command: "", state: "busy", awaitingInputSince: 0, startedAt: 0, exitCode: 0, duration: 0, spaceId: "space-2", spaceName: "", gitBranch: "" },
			{ tabId: "t1", command: "", state: "idle", awaitingInputSince: 0, startedAt: 0, exitCode: 0, duration: 0, spaceId: "space-2", ...terminal },
		],
	}), { title, spaceName, gitBranch });
	const row = page.locator(".command-bar-result").filter({ hasText: title });
	await expect(row).toBeVisible();
	return row;
}

const fitsWhole = (el: Element) => el.scrollWidth <= el.clientWidth;

test("a helper chip that fits beside the title shows whole", async ({ page }) => {
	const row = await showTerminal(page, "zsh", "A Space With A Long Name", "feature/some-long-branch-name");

	expect(await row.locator(".result-helper").evaluate(fitsWhole)).toBe(true);
});

test("a long helper chip gives way before the title gets too narrow", async ({ page }) => {
	const row = await showTerminal(
		page,
		"zsh in a folder with a fairly long name that keeps going",
		"A Space With A Long Name",
		"feature/some-really-long-branch-name-that-keeps-going",
	);

	expect(await row.locator(".result-helper").evaluate(fitsWhole)).toBe(false);
	// Layout width: the panel's opening scale would shrink a bounding box.
	expect(await row.locator(".result-main").evaluate((el) => el.clientWidth)).toBeGreaterThanOrEqual(160);
});

test("the ghost completion shows only with the caret at the end, and only then does Tab take it", async ({ page }) => {
	const world = initialWorld();
	world.tabsBySpace[SPACE_1].find((t) => t.id === "tab-beta")!.url = "https://github.com/";
	await bootChrome(page, world);
	await page.evaluate(() => window.__lilo!.receive({ event: "openCommandBar" }));
	const input = page.locator(".command-bar-input");
	const ghost = page.locator(".command-bar-autocomplete");
	await input.pressSequentially("git");
	await expect(ghost).toHaveText("github.com");

	await input.press("Home");
	await expect(ghost).toHaveCount(0);
	await expect(page.locator(".command-bar-footer kbd", { hasText: /^Tab$/ })).toHaveCount(0);
	await input.press("Tab");
	await expect(input).toHaveValue("git");

	await input.press("End");
	await expect(ghost).toHaveText("github.com");
	await input.press("Tab");
	await expect(input).toHaveValue("github.com");
});

test("Backspace over the ghost completion removes the completion and keeps the typed text", async ({ page }) => {
	const world = initialWorld();
	world.tabsBySpace[SPACE_1].find((t) => t.id === "tab-beta")!.url = "https://github.com/";
	await bootChrome(page, world);
	await page.evaluate(() => window.__lilo!.receive({ event: "openCommandBar" }));
	const input = page.locator(".command-bar-input");
	const ghost = page.locator(".command-bar-autocomplete");
	await input.pressSequentially("gi");
	await expect(ghost).toHaveText("github.com");

	await input.press("Backspace");
	await expect(input).toHaveValue("gi");
	await expect(ghost).toHaveCount(0);

	await input.press("Backspace");
	await expect(input).toHaveValue("g");
});

async function showClosedTerminal(page: Page, closedMinutesAgo: number) {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openCommandBar" }));
	await page.locator(".command-bar-input").fill(">");
	await page.evaluate((closedAt) => window.__lilo!.receive({
		event: "terminalCompletionResults",
		query: "",
		items: [],
		terminals: [],
		closedTerminals: [{ index: 0, title: "old shell", resumeCommand: "", gitBranch: "", folder: "~/x", closedAt, hasScreen: false, spaceName: "Work" }],
	}), Date.now() - closedMinutesAgo * 60_000);
	return page.locator(".command-bar-result", { hasText: "old shell" }).locator(".result-detail");
}

test("a closed terminal says when it closed like the tab switcher does", async ({ page }) => {
	await expect(await showClosedTerminal(page, 61)).toHaveText("Closed 1 h ago");
});

test.describe("in French", () => {
	test.use({ locale: "fr-FR" });

	test("a closed terminal says il y a 1 h, without minutes", async ({ page }) => {
		await expect(await showClosedTerminal(page, 61)).toHaveText("Fermé il y a 1 h");
	});

	test("a blank tab's result reads Nouvel onglet", async ({ page }) => {
		const world = initialWorld();
		world.tabsBySpace[SPACE_1].push(tab("tab-blank", SPACE_1, { url: "", title: "" }));
		world.treeItemsBySpace[SPACE_1].push(treeItem("tab-blank", SPACE_1, 5));
		await bootChrome(page, world);
		await page.evaluate(() => window.__lilo!.receive({ event: "openCommandBar" }));
		await page.locator(".command-bar-input").fill("@");

		const results = page.locator(".command-bar-result");
		await expect(results.filter({ hasText: "Beta Mail" })).toHaveCount(1);
		await expect(results.filter({ hasText: "Nouvel onglet" }).first()).toBeVisible();
		await expect(results.filter({ hasText: "New Tab" })).toHaveCount(0);
	});
});

for (const [query, name, action] of [
	["reader", "Reader View", "toggleReader"],
	["find on page", "Find on Page", "showFindBar"],
	["copy url", "Copy Page URL", "copyPageURL"],
	["pin tab", "Pin or Unpin Tab", "togglePinActiveTab"],
	["duplicate", "Duplicate Tab", "duplicateActiveTab"],
	["capture area", "Capture Selected Area", "screenshotPage"],
] as const) {
	test(`the command bar runs ${name} from ":${query}"`, async ({ page }) => {
		await bootChrome(page, initialWorld());
		await page.evaluate(() => window.__lilo!.receive({ event: "openCommandBar" }));
		const input = page.locator(".command-bar-input");
		await input.fill(`:${query}`);

		await expect(page.locator(".command-bar-result.selected")).toContainText(name);
		await input.press("Enter");

		await expect.poll(async () => (await sentCommands(page)).some((c) => c.action === action)).toBe(true);
		await expect(page.locator(".command-bar")).toBeHidden();
	});
}

test("the command bar opens the downloads list, its row naming the Downloads keys", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openCommandBar" }));
	const input = page.locator(".command-bar-input");
	await input.fill(":downloads");

	await expect(page.locator(".command-bar-result.selected")).toContainText("Show Downloads");
	await expect(page.locator(".command-bar-result.selected .result-helper")).toHaveText("⌥⌘L");
	await input.press("Enter");

	await expect(page.locator("section[aria-label=\"Downloads\"]")).toBeVisible();
});

for (const [how, click] of [
	["a Command-click", { modifiers: ["Meta"] }],
	["a middle click", { button: "middle" }],
] satisfies [string, Parameters<Locator["click"]>[0]][]) {
	test(`${how} on a row opens it in a new tab, as Command-Return does`, async ({ page }) => {
		await bootChrome(page, initialWorld());
		await page.evaluate(() => window.__lilo!.receive({ event: "openCommandBar" }));
		await page.locator(".command-bar-input").fill("example.com");

		await page.locator(".command-bar-result", { hasText: "example.com" }).first().click(click);

		await expect
			.poll(async () => (await sentCommands(page)).filter((c) => c.action === "createTab").map((c) => c.payload.url))
			.toEqual(["https://example.com"]);
		expect((await sentCommands(page)).some((c) => c.action === "navigate")).toBe(false);
	});
}

test("a result's favicon hides its initial, which comes back when the favicon fails", async ({ page }) => {
	const world = initialWorld();
	const transparent = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=";
	world.tabsBySpace[SPACE_1].find((tab) => tab.id === "tab-beta")!.url = "https://mail.example.com/";
	await bootChrome(page, world);
	await page.evaluate(() => window.__lilo!.receive({ event: "openCommandBar" }));
	const icon = page.getByRole("option", { name: /Beta Mail/ }).locator(".result-icon-site");
	const push = (src: string) => page.evaluate((src) => window.__lilo!.receive({
		event: "browserStatePatch", operations: [], favicons: { "mail.example.com": src },
	}), src);
	await push("data:image/png;base64,broken");
	await expect(icon.locator(".result-favicon-fallback")).toBeVisible();
	await push(transparent);
	await expect(icon.locator("img")).toBeVisible();
	await expect(icon.locator(".result-favicon-fallback")).toBeHidden();
});

test("a bar in place opens on frequent sites, a strip of tiles that the side arrows walk", async ({ page }) => {
	const world = initialWorld();
	world.tabsBySpace[SPACE_1] = [tab("tab-blank", SPACE_1, { url: "", title: "" })];
	world.treeItemsBySpace[SPACE_1] = [treeItem("tab-blank", SPACE_1, 0)];
	world.activeTabBySpace[SPACE_1] = "tab-blank";
	await page.emulateMedia({ reducedMotion: "reduce" });
	await bootChrome(page, world);
	await page.evaluate(() => window.__lilo!.receive({ event: "openCommandBar", newTab: true }));
	const input = page.locator(".command-bar-input");
	await input.press("Escape");
	await expect(page.locator(".command-bar-backdrop.docked")).toBeVisible();
	await page.evaluate(() => window.__lilo!.receive({
		event: "historyResults",
		query: "",
		results: [
			{ url: "https://one.example/", title: "One", visitCount: 9 },
			{ url: "https://two.example/", title: "Two", visitCount: 4 },
		],
		favicons: {},
	}));

	const tiles = page.locator(".command-bar-tiles .command-bar-tile");
	await expect(tiles).toHaveCount(2);
	const [first, second] = [(await tiles.nth(0).boundingBox())!, (await tiles.nth(1).boundingBox())!];
	expect(second.y).toBe(first.y);
	expect(second.x).toBeGreaterThan(first.x + first.width);
	await expect(tiles.nth(0)).toHaveClass(/selected/);

	await input.press("ArrowRight");
	await expect(tiles.nth(1)).toHaveClass(/selected/);
	await input.press("ArrowRight");
	await expect(tiles.nth(1)).toHaveClass(/selected/);
	await input.press("ArrowLeft");
	await expect(tiles.nth(0)).toHaveClass(/selected/);
});

test("new-tab overlay defers creation until submission", async ({ page }) => {
 await bootChrome(page, initialWorld());
 await page.evaluate(() => window.__lilo!.receive({ event: "openCommandBar", createOnSubmit: true }));
 const bar = page.locator(".command-bar");
 const input = page.locator(".command-bar-input");
 await expect(bar).toBeVisible();
 const mutations = async () => (await sentCommands(page)).filter((command) => ["createTab", "navigate", "closeTab"].includes(command.action));
 expect(await mutations()).toEqual([]);
 await input.press("Escape");
 await expect(bar).toBeHidden();
 expect(await mutations()).toEqual([]);
 await page.evaluate(() => window.__lilo!.receive({ event: "openCommandBar", createOnSubmit: true }));
 await input.fill("https://destination.example/new");
 await input.press("Enter");
 await expect(bar).toBeHidden();
 await expect.poll(async () => (await mutations()).map((command) => command.action)).toEqual(["createTab"]);
 expect((await mutations())[0].payload.url).toBe("https://destination.example/new");
});


test("a terminal command run from the new-tab overlay opens no split", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openCommandBar", createOnSubmit: true }));
	const input = page.locator(".command-bar-input");
	await input.fill(">ls");
	await expect(page.locator(".command-bar-result.selected")).toBeVisible();
	await input.press("Enter");
	await expect
		.poll(async () => (await sentCommands(page)).filter((c) => c.action === "runInTerminal").map((c) => c.payload.split))
		.toEqual([false]);
});

test("dismissal focus reflects the opening intent", async ({ page }) => {
  await bootChrome(page, initialWorld());
  await page.evaluate(() => window.__lilo!.receive({ event: "openCommandBar", createOnSubmit: true }));
  const input = page.locator(".command-bar-input");
  const bar = page.locator(".command-bar");
  const focusRequests = async () => (await sentCommands(page)).filter((command) => command.action === "focusPage").length;
  await input.fill("https://destination.example/new");
  await input.press("Escape");
  await expect(bar).toBeHidden();
  await expect.poll(focusRequests).toBe(1);
  await page.evaluate(() => window.__lilo!.receive({ event: "openCommandBar" }));
  await input.fill("https://destination.example/new");
  const backdrop = await page.locator(".command-bar-backdrop").boundingBox();
  await page.mouse.click(backdrop!.x + 4, backdrop!.y + 4);
  await expect(bar).toBeHidden();
  await expect.poll(focusRequests).toBe(2);
  await page.evaluate(() => {
   const button = document.createElement("button");
   button.textContent = "Focus target";
   button.style.cssText = "position:fixed;left:4px;top:4px;z-index:100001;pointer-events:auto";
   document.body.appendChild(button);
   window.__lilo!.receive({ event: "openCommandBar", createOnSubmit: true });
  });
  const target = page.getByRole("button", { name: "Focus target", exact: true });
  await target.click();
  await expect(bar).toBeHidden();
  await expect(target).toBeFocused();
  expect(await focusRequests()).toBe(2);
 });


test("Enter in an empty tab or bookmark scope searches the web", async ({ page }) => {
  await bootChrome(page, initialWorld());
  const input = page.locator(".command-bar-input");
  for (const prefix of ["@", "#"]) {
   await page.evaluate(() => window.__lilo!.receive({ event: "openCommandBar", createOnSubmit: true }));
   await input.fill(`${prefix} unlikely-test-query-987`);
   await expect(page.locator(".command-bar-empty")).toBeVisible();
   await input.press("Enter");
   await expect(page.locator(".command-bar")).toBeHidden();
   const command = (await sentCommands(page)).filter((entry) => entry.action === "createTab").at(-1);
   expect(command?.payload.url).toContain("unlikely-test-query-987");
   expect((await sentCommands(page)).some((entry) => entry.action === "navigate")).toBe(false);
  }
 });

 for (const constrainedContainer of [false, true]) {
  test(`long destinations and larger text fit constrained layouts (container=${constrainedContainer})`, async ({ page }) => {
   await page.setViewportSize({ width: constrainedContainer ? 820 : 390, height: 480 });
   await page.emulateMedia({ reducedMotion: "reduce" });
   const world = initialWorld();
   world.sidebarVisible = false;
   await bootChrome(page, world);
   await page.evaluate((constrain) => {
    if (constrain) document.documentElement.style.setProperty("--chrome-content-left", "450px");
    window.__lilo!.receive({ event: "openCommandBar", createOnSubmit: true });
   }, constrainedContainer);
   await page.addStyleTag({ content: ".command-bar { --font-size-md: 20px; --font-size-sm: 18px; }" });
   const input = page.locator(".command-bar-input");
   await input.fill("https://destination.example/" + "long-path/".repeat(24));
   const bar = page.locator(".command-bar");
   const row = page.locator(".command-bar-result.selected");
   await expect(row).toBeVisible();
   const bounds = (await bar.boundingBox())!;
   expect(bounds.x).toBeGreaterThanOrEqual(0);
   expect(bounds.x + bounds.width).toBeLessThanOrEqual(page.viewportSize()!.width);
   expect(bounds.y + bounds.height).toBeLessThanOrEqual(page.viewportSize()!.height);
   const sizes = await page.locator(".command-bar-results").evaluate((el) => ({ content: el.scrollWidth, visible: el.clientWidth }));
   expect(sizes.content).toBeLessThanOrEqual(sizes.visible + 1);
   expect((await row.locator(".result-title").boundingBox())!.width).toBeGreaterThan(0);
   await expect(row.locator(".result-title")).toHaveAttribute("title", /long-path/);
   await page.evaluate(() => document.documentElement.classList.add("reduced-transparency"));
   await expect(bar).toHaveCSS("backdrop-filter", "none");
  });
 }
