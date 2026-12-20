import { expect, test } from "@playwright/test";
import { bootChrome, sentCommands } from "./fakeHost";
import { initialWorld } from "./fixtures";

test("refreshing the cached card does not rerun effects subscribed to the tab id", async ({ page }) => {
	await page.clock.install({ time: 1_000_000 });
	await bootChrome(page, initialWorld());
	await page.clock.pauseAt(1_060_000);
	const observer = await page.evaluateHandle(async () => {
		const path = "/e2e/previewEffects.svelte.ts";
		const { observe }: typeof import("./previewEffects.svelte") = await import(path);
		return observe();
	});
	const row = page.locator('[data-tab-id="tab-beta"]');
	const enter = async () => {
		await row.dispatchEvent("mouseenter");
		await page.clock.runFor(550);
	};
	const reply = (name: string) => page.evaluate((name) => window.__lilo!.receive({
		event: "tabPreviewReady", tabId: "tab-beta", image: `data:image/svg+xml,<svg xmlns="http://www.w3.org/2000/svg"><title>${name}</title></svg>`,
	}), name);
	await enter();
	await reply("one");
	await row.dispatchEvent("mouseleave");
	await page.clock.runFor(1100);
	await enter();
	expect((await sentCommands(page)).filter(c => c.action === "requestTabPreview")).toHaveLength(2);
	await reply("two");
	const { rows, card } = await observer.evaluate(({ rows, card, stop }) => {
		stop();
		return { rows, card: card.map(image => image?.match(/<title>(\w+)/)?.[1] ?? null) };
	});
	expect(card).toEqual([null, "one", null, "one", "two"]);
	expect(rows).toEqual([null, "tab-beta", null, "tab-beta"]);
});
