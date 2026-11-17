// A swipe crossing the middle of two Spaces moves the focus there, but switches the active one, mounts and
// re-renders no pane: those wait for the pager to come to rest.
import { expect, test, type Page } from "@playwright/test";
import { bootChrome, sentCommands } from "./fakeHost";
import { initialWorld, SPACE_1, SPACE_2 } from "./fixtures";
import { tab, treeItem } from "../src/stores/testFixtures";

const SPACE_3 = "space-3";

function threeSpaces() {
	const world = initialWorld();
	world.spaces.push({ ...world.spaces[1], id: SPACE_3, name: "Read", icon: "R", sortOrder: 2 });
	world.tabsBySpace[SPACE_3] = [tab("tab-eta", SPACE_3, { title: "Eta Books" })];
	world.treeItemsBySpace[SPACE_3] = [treeItem("tab-eta", SPACE_3, 0)];
	world.activeTabBySpace[SPACE_3] = "tab-eta";
	return world;
}

// Moves the pager as fingers on the trackpad do: snapping off and the scroll's end held back, so it rests between
// two pages until the fingers lift.
async function scrollPager(page: Page, pages: number, lift = false): Promise<void> {
	await page.locator(".space-track").evaluate(async (track, { pages, lift }) => {
		const state = window as unknown as { heldScrollEnd?: boolean };
		if (state.heldScrollEnd === undefined) {
			track.parentElement!.addEventListener("scrollend", (event) => { if (state.heldScrollEnd) event.stopPropagation(); }, true);
			track.style.scrollSnapType = "none";
		}
		state.heldScrollEnd = true;
		track.scrollLeft = track.clientWidth * pages;
		await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
		if (!lift) return;
		state.heldScrollEnd = false;
		track.dispatchEvent(new Event("scrollend"));
	}, { pages, lift });
}

test("crossing the middle of a swipe leaves the Space and the panes as they were until the pager rests", async ({ page }) => {
	await bootChrome(page, threeSpaces());
	const pane = (index: number) => page.locator(".space-pane").nth(index);
	const switched = async () => (await sentCommands(page)).filter((c) => c.action === "switchSpace").map((c) => c.payload?.id);
	await expect(pane(2).locator(".space-page")).toHaveCount(0);
	// At rest a pane out of view is hidden, so it takes no click and no focus.
	await expect(pane(1)).toBeHidden();

	await scrollPager(page, 0.6);
	await expect(pane(1)).toBeVisible();
	expect(await switched()).toEqual([]);
	await expect(pane(2).locator(".space-page")).toHaveCount(0);

	await scrollPager(page, 1, true);
	await expect.poll(switched).toEqual([SPACE_2]);
	await expect(pane(2).locator(".space-page")).toHaveCount(1);
	await expect(pane(0)).toBeHidden();
	await expect(pane(1)).toBeVisible();
});

test("a window opening on the middle Space holds both neighbours' rows before any gesture", async ({ page }) => {
	const world = threeSpaces();
	world.activeSpaceId = SPACE_2;
	await bootChrome(page, world);
	const pane = (index: number) => page.locator(".space-pane").nth(index);
	await expect(pane(0).locator('.tab-item[data-tab-id="tab-alpha"]')).toHaveCount(1);
	await expect(pane(2).locator('.tab-item[data-tab-id="tab-eta"]')).toHaveCount(1);
	const requested = (await sentCommands(page)).filter((c) => c.action === "requestBrowserStateSync").map((c) => c.payload?.spaceId);
	expect(requested.sort()).toEqual([SPACE_1, SPACE_3].sort());
});

test("the pager coming to rest on another Space changes no row of the two panes", async ({ page }) => {
	await bootChrome(page, threeSpaces());
	await scrollPager(page, 0.6);
	await page.evaluate(() => {
		const state = window as unknown as { rowChanges?: string[] };
		state.rowChanges = [];
		const observer = new MutationObserver((records) => {
			for (const r of records) if (!(r.target as Element).matches?.(".space-pane")) state.rowChanges!.push(`${(r.target as Element).className} ${r.attributeName ?? r.type} ${(r.target as Element).getAttribute?.("data-dnd-item-id") ?? ""}`);
		});
		for (const pane of [...document.querySelectorAll(".space-pane")].slice(0, 2)) observer.observe(pane, { subtree: true, attributes: true, childList: true });
	});
	await scrollPager(page, 1, true);
	await expect(page.locator(".space-pane").nth(0)).toHaveClass(/\bpane-hidden\b/);
	expect(await page.evaluate(() => (window as unknown as { rowChanges: string[] }).rowChanges)).toEqual([]);
});

test("a row out of view takes its new state at once, where one in view plays its transition", async ({ page }) => {
	await bootChrome(page, initialWorld());
	// A visit fills the neighbour's pane, which then stays mounted out of view.
	await scrollPager(page, 1, true);
	await expect(page.locator(".tab-item[data-tab-id=\"tab-zeta\"]")).toHaveCount(1);
	await scrollPager(page, 0, true);
	await expect(page.locator(".space-pane").nth(1)).toHaveClass(/\bpane-hidden\b/);
	const row = (id: string) => page.locator(`.tab-item[data-tab-id="${id}"]`);
	// Native's patch for a tab's load, and the row's icons one frame later.
	const load = (id: string, spaceId: string, isLoading: boolean) => page.evaluate(async ({ id, spaceId, isLoading }) => {
		window.__lilo!.receive({ event: "browserStatePatch", operations: [{ kind: "tabUpdated", spaceId, tab: { id, isLoading } }] } as never);
		await new Promise((resolve) => requestAnimationFrame(resolve));
		return document.querySelectorAll(`.tab-item[data-tab-id="${id}"] .tab-icon-inner`).length;
	}, { id, spaceId, isLoading });

	await load("tab-zeta", SPACE_2, true);
	await load("tab-beta", SPACE_1, true);
	await expect(row("tab-zeta")).toHaveClass(/\bloading\b/);
	await expect(row("tab-beta").locator(".tab-icon-inner")).toHaveCount(1);

	expect(await load("tab-zeta", SPACE_2, false)).toBe(1);
	await expect(row("tab-zeta")).not.toHaveClass(/\bloading\b/);
	expect(await load("tab-beta", SPACE_1, false), "the shown row cross-fades its two icons").toBe(2);
});

test("a swipe takes over from a host switch whose pager hold never let go", async ({ page }) => {
	await bootChrome(page, threeSpaces());
	// A switch made outside the sidebar holds the pager on its Space until frames show it settled: here none comes.
	await page.evaluate(() => {
		const frame = window.requestAnimationFrame;
		window.requestAnimationFrame = () => 0;
		window.__lilo!.receive({ event: "browserStateChanged", changedSpaceId: "space-2", profileId: "profile", states: [] } as never);
		window.requestAnimationFrame = frame;
	});
	await expect(page.locator(".space-pane").nth(1)).toBeVisible();
	await page.locator(".space-track").hover();
	await page.mouse.wheel(-40, 0);
	await scrollPager(page, 0, true);
	await expect.poll(async () => (await sentCommands(page)).some((c) => c.action === "switchSpace" && c.payload?.id === SPACE_1)).toBe(true);
});

test("a host switch made while the window draws no frames lets go of the pager once it lands", async ({ page }) => {
	await bootChrome(page, threeSpaces());
	// An occluded window runs no animation frame: the switch and the scroll it starts come without any.
	await page.evaluate(async () => {
		const frame = window.requestAnimationFrame;
		window.requestAnimationFrame = () => 0;
		window.__lilo!.receive({ event: "browserStateChanged", changedSpaceId: "space-2", profileId: "profile", states: [] } as never);
		await new Promise((resolve) => setTimeout(resolve, 100));
		window.requestAnimationFrame = frame;
	});
	await expect.poll(() => page.locator(".space-track").evaluate((track) => track.scrollLeft / track.clientWidth)).toBe(1);

	// The fingers alone, with no wheel event dropping the hold for them.
	await scrollPager(page, 0, true);
	await expect.poll(async () => (await sentCommands(page)).some((c) => c.action === "switchSpace" && c.payload?.id === SPACE_1)).toBe(true);
});

test("a click on another Space takes over from the one still sliding", async ({ page }) => {
	const world = threeSpaces();
	for (let i = 4; i <= 6; i++) world.spaces.push({ ...world.spaces[1], id: `space-${i}`, name: `Space ${i}`, icon: String(i), sortOrder: i });
	await bootChrome(page, world);
	const switched = (id: string) => expect.poll(async () => (await sentCommands(page)).some((c) => c.action === "switchSpace" && c.payload?.id === id)).toBe(true);
	// A slide across five Spaces switches past its middle and runs on: the second click comes while it does.
	await page.locator('[data-space-dnd-id="space-6"] .space-icon-btn').click();
	await switched("space-6");
	await page.locator(`[data-space-dnd-id="${SPACE_2}"] .space-icon-btn`).click();
	await switched(SPACE_2);
	await expect.poll(() => page.locator(".space-track").evaluate((track) => track.scrollLeft / track.clientWidth)).toBe(1);
});

// Brings a swipe past its middle to rest on the second Space, then reports the far pane's mount two frames on.
async function landOnSecondSpace(page: Page): Promise<number> {
	await scrollPager(page, 0.6);
	return page.locator(".space-track").evaluate(async (track) => {
		const frame = () => new Promise((resolve) => requestAnimationFrame(resolve));
		track.scrollLeft = track.clientWidth;
		await frame();
		await frame();
		return document.querySelectorAll(".space-pane")[2].querySelectorAll(".space-page").length;
	});
}

test("the far neighbour mounts on the frame after the pager rests, not in it", async ({ page }) => {
	await bootChrome(page, threeSpaces());
	expect(await landOnSecondSpace(page)).toBe(0);
	await expect(page.locator(".space-pane").nth(2).locator(".space-page")).toHaveCount(1);
});

test("a swipe begun before the far neighbour mounts still switches", async ({ page }) => {
	await bootChrome(page, threeSpaces());
	expect(await landOnSecondSpace(page)).toBe(0);
	await scrollPager(page, 2, true);
	await expect.poll(async () => (await sentCommands(page)).filter((c) => c.action === "switchSpace").at(-1)?.payload?.id).toBe(SPACE_3);
});
