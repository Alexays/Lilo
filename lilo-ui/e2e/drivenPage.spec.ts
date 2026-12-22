import { expect, test, type Locator, type Page } from "@playwright/test";
import { bootChrome } from "./fakeHost";
import { initialWorld, splitWorld } from "./fixtures";

const drive = (page: Page, drivers: Record<string, string>) =>
	page.evaluate((drivers) => {
		window.__lilo!.receive({
			event: "agentActivity", moods: {}, clients: [], drivers, agentsSpaceIds: [], agentsProfileId: "", hiddenAgentsSpaceIds: [], isolatedSpaceIds: [],
		});
	}, drivers);

const box = async (part: Locator) => (await part.boundingBox())!;

test("the edge and the badge of a driven page leave the page uncovered", async ({ page }) => {
	const world = initialWorld();
	await bootChrome(page, world);
	const surface = page.locator("stitch-surface[name=page]");
	const alone = await box(surface);

	await drive(page, { "tab-alpha": "Claude Code" });
	const badge = page.getByText("Claude Code controls this tab");
	await expect(badge).toBeVisible();
	const [label, driven] = [await box(badge), await box(surface)];
	expect(label.y + label.height).toBeLessThanOrEqual(driven.y);
	expect(driven.x).toBe(alone.x + 2);
	expect(driven.x + driven.width).toBe(alone.x + alone.width - 2);
	expect(driven.y + driven.height).toBe(alone.y + alone.height - 2);

	await drive(page, {});
	await expect(badge).toHaveCount(0);
	expect(await box(surface)).toEqual(alone);
});

test("in a split view only the driven pane has the edge", async ({ page }) => {
	await bootChrome(page, splitWorld());
	const other = page.locator("stitch-surface[name=page]");
	const alone = await box(other);
	await drive(page, { "tab-beta": "Codex" });

	const [label, driven] = [await box(page.getByText("Codex controls this tab")), await box(page.locator("stitch-surface[name=pane1]"))];
	expect(label.y + label.height).toBeLessThanOrEqual(driven.y);
	expect(label.x).toBe(driven.x);
	expect(await box(other)).toEqual(alone);
	if (process.env.SHOT) await page.screenshot({ path: process.env.SHOT });
});
