import { expect, test } from "@playwright/test";
import { bootChrome, sentCommands } from "./fakeHost";
import { SPACE_1, splitWorld } from "./fixtures";

test("nested separators have distinct names and resize only their branch", async ({ page }) => {
	const world = splitWorld();
	world.foldersBySpace![SPACE_1][0].splitLayout = {
		vertical: false, ratio: 0.4,
		first: { vertical: false, first: { tabId: "tab-alpha" }, second: { tabId: "tab-beta" } },
		second: { tabId: "tab-gamma" },
	};
	world.treeItemsBySpace[SPACE_1].find((item) => item.itemId === "tab-gamma")!.parentFolderId = "folder-split";
	await bootChrome(page, world);
	const left = page.locator('stitch-surface[name="page"]');
	const right = page.locator('stitch-surface[name="pane2"]');
	const width = (await left.boundingBox())!.width;
	const outside = await right.boundingBox();
	const inner = page.getByRole("separator", { name: "Split view 1" });
	const outer = page.getByRole("separator", { name: "Split view 2" });
	await expect(outer).toHaveAttribute("aria-valuenow", "40");
	await inner.hover();
	const box = (await inner.boundingBox())!;
	await page.mouse.down();
	await page.mouse.move(box.x + box.width / 2 + width / 2, box.y + 20);
	await page.mouse.up();
	await expect(inner).toHaveAttribute("aria-valuenow", "75");
	expect(await right.boundingBox()).toEqual(outside);
	expect((await sentCommands(page)).filter((m) => m.action === "resizeSplit")).toMatchObject([
		{ payload: { before: "tab-alpha", after: "tab-beta" } },
	]);
	await outer.press("ArrowRight");
	await expect(outer).toHaveAttribute("aria-valuenow", "45");
	await expect(inner).toHaveAttribute("aria-valuenow", "75");
});
