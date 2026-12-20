import { expect, test } from "@playwright/test";
import { bootChrome } from "./fakeHost";
import { initialWorld } from "./fixtures";

test("the frame and overlays respect either transparency signal until both clear", async ({ page }) => {
	const world = initialWorld();
	world.spaces[0].material = "glass";
	await bootChrome(page, world);
	const root = page.locator("html");
	const host = (reduce: boolean) => page.evaluate((reduce) => window.__lilo!.receive({ event: "reduceTransparencyChanged", reduce }), reduce);
	const session = await page.context().newCDPSession(page);
	const media = (reduce: boolean) => session.send("Emulation.setEmulatedMedia", {
		features: reduce ? [{ name: "prefers-reduced-transparency", value: "reduce" }] : [],
	});
	await expect(root).toHaveAttribute("data-material", "glass");
	await host(true);
	await expect(root).toHaveAttribute("data-material", "solid");
	await media(true);
	await host(false);
	await expect(root).toHaveClass(/reduced-transparency/);
	await expect(root).toHaveAttribute("data-material", "solid");
	await media(false);
	await expect(root).not.toHaveClass(/reduced-transparency/);
	await expect(root).toHaveAttribute("data-material", "glass");
});
