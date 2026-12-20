import { expect, test } from "@playwright/test";
import { bootChrome } from "./fakeHost";
import { initialWorld, SPACE_1 } from "./fixtures";

test("the selected document changes name in place and the hover preview stays separate", async ({ page }) => {
	await bootChrome(page, initialWorld());
	const slot = page.locator('stitch-surface[name="page"]');
	const original = await slot.elementHandle();
	const bounds = await slot.boundingBox();
	await expect(slot).toHaveRole("document");
	await expect(slot).toHaveAccessibleName("Alpha Docs");
	await page.locator('[data-tab-id="tab-beta"]').click();
	await expect(slot).toHaveAccessibleName("Beta Mail");
	await page.locator('[data-tab-id="tab-home"]').hover();
	const preview = page.getByRole("document", { name: "Pinned Home" });
	await expect(preview).toBeVisible();
	await expect(slot).toHaveAccessibleName("Beta Mail");
	await page.locator(".tab-preview-card").getByRole("button", { name: "Close" }).click();
	await expect(preview).toHaveCount(0);
	expect(await original?.evaluate((node) => node.isConnected)).toBe(true);
	expect(await slot.boundingBox()).toEqual(bounds);
});

test("a blank tab exposes no hosted document until navigation", async ({ page }) => {
	const world = initialWorld();
	const active = world.tabsBySpace[SPACE_1][0];
	active.url = "";
	active.title = "";
	await bootChrome(page, world);
	const slot = page.locator('stitch-surface[name="page"]');
	await expect(slot).toBeAttached();
	await expect(slot).not.toHaveRole("document");
	await page.evaluate(({ spaceId, id }) => window.__lilo!.receive({
		event: "browserStatePatch", changedSpaceId: spaceId,
		operations: [{ kind: "tabUpdated", spaceId, tab: { id, title: "Example", url: "https://example.com/" } }],
	}), active);
	await expect(slot).toHaveRole("document");
	await expect(slot).toHaveAccessibleName("Example");
});

test("Peek and extension panels expose their own named documents", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "peekChanged", visible: true }));
	const peek = page.locator('stitch-surface[name="peek"]');
	await expect(peek).toHaveRole("document");
	await expect(peek).toHaveAccessibleName(/\S/);
	await page.evaluate(() => window.__lilo!.receive({ event: "peekChanged", visible: false }));
	await expect(peek).toHaveCount(0);
	await page.evaluate(() => window.__lilo!.receive({ event: "extensionSurfaceChanged", id: "sample", panel: true }));
	const panel = page.locator('stitch-surface[name="extension"]');
	await expect(panel).toHaveRole("document");
	await expect(panel).toHaveAccessibleName(/\S/);
	await expect(page.getByRole("document", { name: "Alpha Docs" })).toBeVisible();
});
