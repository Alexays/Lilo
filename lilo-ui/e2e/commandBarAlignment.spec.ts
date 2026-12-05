import { expect, test, type Locator, type Page } from "@playwright/test";
import { bootChrome } from "./fakeHost";
import { initialWorld } from "./fixtures";

type Box = { x: number; y: number; width: number; height: number };

const centerY = (box: Box) => box.y + box.height / 2;
const centerX = (box: Box) => box.x + box.width / 2;

async function box(locator: Locator): Promise<Box> {
	return (await locator.boundingBox())!;
}

// The box of an element's text itself, which can sit off-center inside the element's own box.
async function textBox(locator: Locator): Promise<Box> {
	return locator.evaluate((el) => {
		const range = document.createRange();
		range.selectNodeContents(el);
		const { x, y, width, height } = range.getBoundingClientRect();
		return { x, y, width, height };
	});
}

async function openActions(page: Page): Promise<void> {
	await page.emulateMedia({ reducedMotion: "reduce" });
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openCommandBar" }));
	await page.locator(".command-bar-input").fill(":");
	await expect(page.locator(".command-bar-result").first()).toBeVisible();
	// Some actions arrive a moment later and shift the rows: measure once the list holds still.
	let last = "";
	await expect
		.poll(async () => {
			const now = JSON.stringify(await page.locator(".command-bar-result").evaluateAll((rows) => rows.map((row) => row.getBoundingClientRect().y)));
			const settled = now === last;
			last = now;
			return settled;
		}, { intervals: [100] })
		.toBe(true);
}

test("action rows draw a line icon centered in its tile, the tile centered on the title block", async ({ page }) => {
	await openActions(page);

	const rows = await page.locator(".command-bar-result").all();
	expect(rows.length).toBeGreaterThan(3);
	for (const row of rows) {
		const tile = row.locator(".result-icon");
		await expect(tile).toHaveText("");
		const tileBox = await box(tile);
		const iconBox = await box(tile.locator("svg"));
		expect(Math.abs(centerX(iconBox) - centerX(tileBox))).toBeLessThanOrEqual(0.5);
		expect(Math.abs(centerY(iconBox) - centerY(tileBox))).toBeLessThanOrEqual(0.5);
		expect(Math.abs(centerY(tileBox) - centerY(await box(row.locator(".result-main"))))).toBeLessThanOrEqual(0.5);
	}
});

for (const width of [1000, 600]) {
	test(`the search icon, the section header and the row tiles share one left edge at ${width}px`, async ({ page }) => {
		await page.setViewportSize({ width, height: 640 });
		await openActions(page);

		const edge = (await box(page.locator(".command-bar-icon"))).x;
		expect(Math.abs((await textBox(page.locator(".command-bar-section-header").first())).x - edge)).toBeLessThanOrEqual(0.5);
		expect(Math.abs((await box(page.locator(".command-bar-result .result-icon").first())).x - edge)).toBeLessThanOrEqual(0.5);
	});
}

test("the chosen row's Return keycap shares the label's font, its text centered, the keycap centered on the label", async ({ page }) => {
	await openActions(page);
	await page.locator(".command-bar-input").fill("beta");
	const enter = page.locator(".command-bar-result.selected .result-enter");
	await expect(enter).toBeVisible();
	const label = enter.locator(".keycap");
	await expect(label).toHaveCSS("font-family", await enter.evaluate((el) => getComputedStyle(el).fontFamily));

	const pillBox = await box(label);
	const text = await textBox(label);
	expect(Math.abs(centerY(text) - centerY(pillBox))).toBeLessThanOrEqual(0.5);
	expect(Math.abs(centerX(text) - centerX(pillBox))).toBeLessThanOrEqual(0.5);
	const words = await enter.evaluate((el) => {
		const range = document.createRange();
		range.setStart(el.firstChild!, 0);
		range.setEnd(el.firstChild!, el.firstChild!.textContent!.length);
		const { x, y, width, height } = range.getBoundingClientRect();
		return { x, y, width, height };
	});
	expect(Math.abs(centerY(pillBox) - centerY(words))).toBeLessThanOrEqual(0.5);
});

test("reduced motion stills the list like the rest of the bar", async ({ page }) => {
	await openActions(page);

	// The panel only fades in, as every surface does under Reduce motion.
	await expect(page.locator(".command-bar")).toHaveCSS("transform", "none");
	await expect(page.locator(".command-bar-results")).toHaveCSS("animation-name", "none");
});

test("monogram tiles use the labels' font", async ({ page }) => {
	await openActions(page);
	await page.locator(".command-bar-input").fill("beta");
	const labelFont = await page.locator(".result-title").first().evaluate((el) => getComputedStyle(el).fontFamily);

	await expect(page.locator(".result-icon-letter, .result-favicon-fallback").first()).toHaveCSS("font-family", labelFont);
});
