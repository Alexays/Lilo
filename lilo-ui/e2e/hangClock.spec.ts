import { expect, test } from "@playwright/test";
import { bootChrome } from "./fakeHost";
import { initialWorld } from "./fixtures";

test("only visible hang counters tick and refocusing catches up after Wait", async ({ page }) => {
	await page.clock.install({ time: 1_000_000 });
	await bootChrome(page, initialWorld());
	await page.clock.pauseAt(1_060_000);
	await page.evaluate(() => {
		const root = document.documentElement;
		root.dataset.ticks = "0";
		const browser: Window = window;
		const interval = browser.setInterval;
		browser.setInterval = (callback, ms, ...args) => {
			if (ms !== 1000 || typeof callback !== "function") return interval(callback, ms, ...args);
			return interval(() => {
				root.dataset.ticks = String(Number(root.dataset.ticks) + 1);
				callback(...args);
			}, ms);
		};
	});
	const ticks = () => page.evaluate(() => Number(document.documentElement.dataset.ticks));
	const hang = (tabId: string, responsive = false) => page.evaluate(
		(msg) => window.__lilo!.receive(msg),
		{ event: "pageResponsivenessChanged", tabId, responsive, host: "example.com", site: "example.com" },
	);
	const focus = (focused: boolean) => page.evaluate((focused) => window.__lilo!.receive({ event: "windowFocusChanged", focused }), focused);
	await hang("tab-beta");
	await page.clock.runFor(5000);
	expect(await ticks(), "background tab").toBe(0);
	await hang("tab-alpha");
	const card = page.locator('[data-modal="page-hang-card"]');
	const counter = page.locator('[data-tab-id="tab-alpha"] .hang-timer');
	const start = await ticks();
	await page.clock.runFor(2000);
	expect(await ticks() - start, "one clock for the card and the row").toBe(2);
	await expect(counter).toHaveText("2 s");
	await card.getByRole("button", { name: "Wait" }).click();
	await expect(card).toHaveCount(0);
	await focus(false);
	const paused = await ticks();
	await page.clock.runFor(12000);
	expect(await ticks() - paused, "unfocused window").toBe(0);
	await focus(true);
	await expect(card).toBeVisible();
	await expect(counter).toHaveText("14 s");
	await hang("tab-alpha", true);
	const resumed = await ticks();
	await page.clock.runFor(5000);
	expect(await ticks() - resumed, "only the background tab is still hung").toBe(0);
	const beta = page.locator('[data-tab-id="tab-beta"]');
	await beta.click();
	await expect(beta.locator(".hang-timer")).toHaveText("24 s");
	await page.clock.runFor(1000);
	await expect(beta.locator(".hang-timer")).toHaveText("25 s");
	await page.locator('[data-tab-id="tab-alpha"]').click();
	await expect(card).toHaveCount(0);
	const switched = await ticks();
	await page.clock.runFor(5000);
	expect(await ticks() - switched).toBe(0);
});
