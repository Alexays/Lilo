// The interface never reflows: nothing moves, resizes or appears late unless the user moved it. Every flow records
// the layout shifts the engine reports with no input before them, and the boxes it watches on each frame.
import { expect, test, type Page } from "@playwright/test";
import { bootChrome, installFakeHost, sentCommands } from "./fakeHost";
import { folderWorld, initialWorld, SPACE_1, SPACE_2 } from "./fixtures";

interface Box { x: number; y: number; w: number; h: number }
type Frames = Record<string, Box>[];

declare global {
	interface Window {
		__shifts?: string[];
		__frames?: Frames;
		__watch?: (selector: string, key: string) => void;
		__stopWatch?: () => void;
		__iconSets?: string[][];
	}
}

// Installed before the chrome boots, so the first frame's shifts count too.
async function record(page: Page): Promise<void> {
	await page.addInitScript(() => {
		const shifts: string[] = [];
		window.__shifts = shifts;
		new PerformanceObserver((list) => {
			for (const entry of list.getEntries() as (PerformanceEntry & { hadRecentInput: boolean; value: number; sources?: { node?: Node }[] })[]) {
				if (entry.hadRecentInput) continue;
				const nodes = (entry.sources ?? []).map(({ node }) => {
					const element = node instanceof Element ? node : node?.parentElement;
					return element ? `${element.tagName.toLowerCase()}.${[...element.classList].join(".")}` : "?";
				});
				shifts.push(`${entry.value.toFixed(4)} ${nodes.join(", ")}`);
			}
		}).observe({ type: "layout-shift", buffered: true });

		let frame = 0;
		window.__watch = (selector, key) => {
			const frames: Frames = [];
			window.__frames = frames;
			const sample = () => {
				const boxes: Record<string, Box> = {};
				for (const element of document.querySelectorAll<HTMLElement>(selector)) {
					const id = element.getAttribute(key) ?? element.getAttribute("aria-label") ?? element.className;
					const rect = element.getBoundingClientRect();
					boxes[id] = { x: rect.x, y: rect.y, w: rect.width, h: rect.height };
				}
				frames.push(boxes);
				frame = requestAnimationFrame(sample);
			};
			sample();
		};
		window.__stopWatch = () => cancelAnimationFrame(frame);
	});
}

async function expectNoShifts(page: Page): Promise<void> {
	expect(await page.evaluate(() => window.__shifts)).toEqual([]);
}

// Waits for two frames, so a change made in the last one has been sampled.
async function settle(page: Page): Promise<Frames> {
	return page.evaluate(async () => {
		await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
		window.__stopWatch!();
		return window.__frames!;
	});
}

function extension(id: string, allowsPrivateAccess = false) {
	return {
		id,
		name: id,
		version: "1.0",
		description: "",
		isEnabled: true,
		hasPopup: true,
		hasBackground: false,
		hasContentScripts: false,
		badgeText: "",
		badgeColor: "",
		allowsPrivateAccess,
	};
}

test("a switch to a private Space on another profile never shows an extension action neither Space shows", async ({ page }) => {
	const world = initialWorld();
	world.spaces[1] = { ...world.spaces[1], profileId: "profile-2", isPrivate: true };
	world.extensionsByProfile = {
		"profile-1": [extension("ext-home")],
		"profile-2": [extension("ext-public"), extension("ext-private", true)],
	};
	world.settings = { pinnedExtensions: "ext-home,ext-public,ext-private" };
	await record(page);
	await bootChrome(page, world);
	const icons = page.locator(".extension-cluster .extension-icon:not(.extension-menu-btn)");
	await expect(icons).toHaveAttribute("aria-label", "ext-home");

	// Every state the address bar's icons pass through, frames or not.
	await page.evaluate(() => {
		const sets: string[][] = [];
		window.__iconSets = sets;
		const read = () => [...document.querySelectorAll(".extension-cluster .extension-icon:not(.extension-menu-btn)")].map((icon) => icon.getAttribute("aria-label") ?? "");
		new MutationObserver(() => sets.push(read())).observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ["aria-label"] });
	});
	await page.locator(`[data-space-dnd-id="${SPACE_2}"] .space-icon-btn`).click();
	await expect(icons).toHaveAttribute("aria-label", "ext-private");

	const shown = new Set((await page.evaluate(() => window.__iconSets!)).flat());
	expect([...shown].filter((id) => id !== "ext-home" && id !== "ext-private")).toEqual([]);
	await expectNoShifts(page);
});

test("the address bar keeps its place and its buttons through a Space switch", async ({ page }) => {
	await record(page);
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__watch!(".url-trigger, .extension-menu-btn, .sidebar-header, .bottom-bar", "class"));
	await page.locator(`[data-space-dnd-id="${SPACE_2}"] .space-icon-btn`).click();
	await expect(page.locator('[data-tab-id="tab-zeta"]').first()).toHaveAttribute("aria-selected", "true");
	const frames = await settle(page);
	for (const frame of frames) expect(frame).toEqual(frames[0]);
	await expectNoShifts(page);
});

test("the first frame holds every row, and icons arriving later move nothing", async ({ page }) => {
	await record(page);
	await bootChrome(page, folderWorld());
	await page.evaluate(() => window.__watch!(".tab-list [data-tab-id], .folder-row", "data-tab-id"));
	await page.evaluate((spaceId) => {
		const icon = "data:image/svg+xml," + encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="red"/></svg>');
		window.__lilo!.receive({ event: "browserStatePatch", changedSpaceId: spaceId, operations: [], favicons: { "example.com": icon } });
		window.__lilo!.receive({
			event: "browserStatePatch",
			operations: [
				{ kind: "tabUpdated", spaceId, tab: { id: "tab-beta", isLoading: true, progress: 0.4 } },
				{ kind: "tabUpdated", spaceId, tab: { id: "tab-gamma", isPlayingAudio: true } },
			],
		});
	}, SPACE_1);
	await expect(page.locator(".tab-list .site-favicon-image").first()).toBeVisible();
	const frames = await settle(page);
	for (const frame of frames) expect(frame).toEqual(frames[0]);
	await expectNoShifts(page);
});

test("the sidebar paints its whole list in the first frame", async ({ page }) => {
	await record(page);
	await installFakeHost(page, folderWorld());
	// Every frame from the first paint on: the rows must be there at once, in their final place.
	await page.addInitScript(() => {
		const frames: string[] = [];
		(window as unknown as { __rowFrames: string[] }).__rowFrames = frames;
		const sample = () => {
			const rows = [...document.querySelectorAll<HTMLElement>(".tab-list [data-tab-id], .folder-row")].filter((row) => row.checkVisibility({ visibilityProperty: true }));
			if (rows.length) frames.push(rows.map((row) => `${row.getAttribute("data-tab-id") ?? row.textContent?.trim()}@${row.getBoundingClientRect().y}`).join("|"));
			if (frames.length < 30) requestAnimationFrame(sample);
		};
		requestAnimationFrame(sample);
	});
	await page.goto("/");
	await page.waitForSelector(".banner-host", { state: "attached" });
	await page.waitForFunction(() => (window as unknown as { __rowFrames: string[] }).__rowFrames.length >= 30);
	const frames = await page.evaluate(() => (window as unknown as { __rowFrames: string[] }).__rowFrames);
	expect(new Set(frames).size).toBe(1);
	await expectNoShifts(page);
});

test("the command bar, its results, Settings and History open and fill in without moving what is shown", async ({ page }) => {
	await record(page);
	await bootChrome(page, initialWorld());
	const receive = (message: Record<string, unknown>) => page.evaluate((m) => window.__lilo!.receive(m), message);

	await receive({ event: "openCommandBar" });
	await page.locator(".command-bar-input").pressSequentially("beta");
	await expect.poll(async () => (await sentCommands(page)).some((c) => c.action === "searchSuggestions" && c.payload.query === "beta")).toBe(true);
	// Suggestions arrive with no input before them: the rows already shown stay where they are.
	await receive({ event: "searchSuggestions", query: "beta", suggestions: ["beta blockers", "beta testing"] });
	await expect(page.locator(".command-bar-result", { hasText: "beta testing" })).toBeVisible();
	await page.keyboard.press("Escape");

	await receive({ event: "openSettings" });
	await expect(page.locator(".section-nav-button").first()).toBeVisible();
	await page.keyboard.press("Escape");

	await receive({ event: "openHistory" });
	let requestId = 0;
	await expect.poll(async () => {
		requestId = Number((await sentCommands(page)).filter((c) => c.action === "loadHistoryPage").at(-1)?.payload.requestId ?? 0);
		return requestId;
	}).toBeGreaterThan(0);
	const dayStart = new Date().setHours(0, 0, 0, 0);
	const rows = ["one", "two", "three"].map((name, index) => ({
		pageId: name, url: `https://${name}.example.com/`, title: name, host: `${name}.example.com`,
		lastVisitAt: dayStart + 3_600_000 * (3 - index), visits: 1, dayStart,
	}));
	await receive({ event: "historyPage", requestId, rows, favicons: {} });
	await expect(page.getByRole("tree", { name: "All History" }).getByRole("treeitem")).toHaveCount(3);
	await expectNoShifts(page);
});

// Space 1 with a closed folder holding tab-alpha above tab-beta and tab-gamma, and a name too long for its row.
function closedFolderWorld() {
	const world = folderWorld();
	world.foldersBySpace![SPACE_1] = world.foldersBySpace![SPACE_1].map((folder) =>
		folder.id === "folder-docs" ? { ...folder, name: "A folder whose name is far too long to fit", isCollapsed: true } : folder,
	);
	return world;
}

const folderRow = '[data-dnd-item-id="folder-docs"] .folder-row';
const watchedRows = ".tab-list [data-tab-id], .tab-list .folder-row";

test("hovering a folder shows its buttons over the title's end and moves nothing", async ({ page }) => {
	await record(page);
	await bootChrome(page, closedFolderWorld());
	const title = page.locator(`${folderRow} .folder-title`);
	const before = await title.boundingBox();
	await page.locator(folderRow).hover();
	await expect(page.locator(`${folderRow} .folder-actions`)).toHaveCSS("opacity", "1");
	expect(await title.boundingBox()).toEqual(before);
	await expectNoShifts(page);
});

// Each row's top through the frames: a row above `from` stays put, the others move one way only, to `final`.
function expectOneWay(frames: Frames, from: number, final: Record<string, Box>): void {
	for (const [id, end] of Object.entries(final)) {
		const tops = frames.map((frame) => frame[id]?.y).filter((y): y is number => y !== undefined);
		const start = tops[0];
		if (start <= from) {
			expect(tops.every((y) => y === start), `${id} stays put: ${tops.join(",")}`).toBe(true);
			continue;
		}
		const direction = Math.sign(end.y - start);
		for (let i = 1; i < tops.length; i++) {
			expect(Math.sign(tops[i] - tops[i - 1]) * direction, `${id} moves one way: ${tops.join(",")}`).toBeGreaterThanOrEqual(0);
		}
		expect(tops.at(-1), id).toBe(end.y);
	}
}

const rowTops = (selector: string) =>
	Object.fromEntries([...document.querySelectorAll(selector)].map((row) => [row.getAttribute("data-tab-id") ?? row.getAttribute("aria-label"), row.getBoundingClientRect().y]));

test("a folder opens and closes with its head still and the rows below moving one way", async ({ page }) => {
	await record(page);
	await bootChrome(page, closedFolderWorld());
	const closed = await page.evaluate(rowTops, watchedRows);
	const head = (await page.locator(folderRow).boundingBox())!;

	await page.evaluate((selector) => window.__watch!(selector, "data-tab-id"), watchedRows);
	await page.locator(folderRow).click();
	await expect(page.locator(folderRow)).toHaveAttribute("aria-expanded", "true");
	await page.waitForFunction(() => document.getAnimations().length === 0);
	let frames = await settle(page);
	// The opened rows are in the list from the first frame of the opening.
	const opened = frames.findIndex((frame) => frame["tab-alpha"]);
	expect(frames.slice(0, opened).every((frame) => frame["tab-beta"].y === closed["tab-beta"])).toBe(true);
	const open = frames.at(-1)!;
	expect(open["tab-beta"].y - closed["tab-beta"]).toBe(32 + 2);
	expectOneWay(frames.slice(opened), head.y, open);
	expect(await page.locator(folderRow).boundingBox()).toEqual(head);

	await page.evaluate((selector) => window.__watch!(selector, "data-tab-id"), watchedRows);
	await page.locator(folderRow).click();
	await expect(page.locator(folderRow)).toHaveAttribute("aria-expanded", "false");
	await page.waitForFunction(() => document.getAnimations().length === 0);
	frames = await settle(page);
	const shut = frames.at(-1)!;
	for (const [id, y] of Object.entries(closed)) expect(shut[id]?.y, id).toBe(y);
	const withoutChild = frames.map((frame) => Object.fromEntries(Object.entries(frame).filter(([id]) => id !== "tab-alpha")));
	expectOneWay(withoutChild, head.y, shut);
	expect(await page.locator(folderRow).boundingBox()).toEqual(head);
});
