import { expect, test } from "@playwright/test";
import { bootChrome } from "./fakeHost";
import { initialWorld, SPACE_1 } from "./fixtures";

test("the address bar sleeps while unfocused and at the progress ceiling", async ({ page }) => {
	await page.clock.install({ time: 1_000_000 });
	await bootChrome(page, initialWorld());
	await page.clock.pauseAt(1_060_000);
	const track = page.locator(".url-progress-track").first();
	const fill = track.locator(".url-progress-fill");
	const focus = (focused: boolean) => page.evaluate((focused) => {
		window.__lilo!.receive({ event: "windowFocusChanged", focused });
	}, focused);
	const update = (progress: number, isLoading = true) => page.evaluate(({ spaceId, progress, isLoading }) => {
		window.__lilo!.receive({ event: "browserStatePatch", operations: [
			{ kind: "tabUpdated", spaceId, tab: { id: "tab-alpha", isLoading, progress } },
		] });
	}, { spaceId: SPACE_1, progress, isLoading });
	// An early return inside the timer still wakes the window.
	const counter = await page.evaluateHandle(() => {
		const timers: Window = window;
		const count = { ticks: 0 };
		for (const name of ["setTimeout", "setInterval"] as const) {
			timers[name] = new Proxy(timers[name], {
				apply(fn, receiver, args) {
					const [callback, delay] = args;
					if (delay === 400) args[0] = () => {
						count.ticks++;
						callback();
					};
					return Reflect.apply(fn, receiver, args);
				},
			});
		}
		return count;
	});
	const ticks = () => counter.evaluate((count) => count.ticks);
	await update(0.4);
	await expect(track).toBeVisible();
	await focus(false);
	const before = await ticks();
	await page.clock.runFor(4_000);
	expect(await ticks()).toBe(before);
	await focus(true);
	await page.clock.runFor(450);
	await expect(fill).toHaveAttribute("style", /scaleX\(0\.46\)/);
	await update(0.95);
	await page.clock.runFor(3_000);
	await expect(track).toHaveClass(/stalled/);
	expect(await ticks()).toBeGreaterThan(before);
	const stalled = await ticks();
	await page.clock.runFor(5_000);
	expect(await ticks()).toBe(stalled);
	await focus(false);
	await page.clock.runFor(26_000);
	await focus(true);
	await expect(track).toHaveClass(/capped/);
	await update(0.97);
	await expect(track).not.toHaveClass(/capped|stalled/);
	await update(1, false);
	await page.clock.runFor(1_000);
	await expect(track).toHaveCount(0);
});
