import { expect, test, type Page } from "@playwright/test";
import { bootChrome, sentCommands } from "./fakeHost";
import { SPACE_1, splitWorld } from "./fixtures";

async function writes(page: Page) {
	return (await sentCommands(page)).filter((m) => m.action === "resizeSplit").map((m) => m.payload);
}

test("drag previews both documents, cancels and commits once without remounting", async ({ page }) => {
	await bootChrome(page, splitWorld());
	const divider = page.getByRole("separator", { name: /split view/i });
	await expect(divider).toHaveAttribute("aria-orientation", "vertical");
	const left = page.locator('stitch-surface[name="page"]');
	const right = page.locator('stitch-surface[name="pane1"]');
	const node = await left.elementHandle();
	const start = (await left.boundingBox())!.width;
	const move = async () => {
		await divider.hover();
		await page.mouse.down();
		const box = (await divider.boundingBox())!;
		await page.mouse.move(box.x + box.width / 2 + start / 2, box.y + 20, { steps: 4 });
		await expect.poll(async () => (await left.boundingBox())!.width).toBeCloseTo(start * 1.5, -1);
		expect((await right.boundingBox())!.width).toBeCloseTo(start / 2, -1);
		expect(await writes(page)).toEqual([]);
	};
	await move();
	await page.keyboard.press("Escape");
	await page.mouse.up();
	await expect.poll(async () => (await left.boundingBox())!.width).toBe(start);
	await move();
	await page.mouse.up();
	const saved = await writes(page);
	expect(saved).toHaveLength(1);
	expect(saved[0]).toMatchObject({ before: "tab-alpha", after: "tab-beta" });
	expect(saved[0].ratio).toBeCloseTo(0.75, 2);
	expect(await node!.evaluate((n) => n.isConnected)).toBe(true);
});

test("a horizontal divider follows its axis, limits and reset", async ({ page }) => {
	const world = splitWorld();
	world.foldersBySpace![SPACE_1][0].splitLayout = {
		vertical: true, ratio: 0.4, first: { tabId: "tab-alpha" }, second: { tabId: "tab-beta" },
	};
	await bootChrome(page, world);
	const divider = page.getByRole("separator", { name: /split view/i });
	await expect(divider).toHaveAttribute("aria-orientation", "horizontal");
	await divider.focus();
	for (const key of ["ArrowRight", "ArrowDown", "Home", "Home", "End", "Enter"]) {
		await page.keyboard.press(key);
	}
	expect((await writes(page)).map((item) => item.ratio)).toEqual([0.45, 0.1, 0.9, 0.5]);
	await expect(divider).toHaveAttribute("aria-valuenow", "50");
	await expect(divider).toBeFocused();
});

test("the release position wins even without an intervening move", async ({ page }) => {
	await bootChrome(page, splitWorld());
	const divider = page.getByRole("separator", { name: /split view/i });
	await divider.hover();
	await page.mouse.down();
	await divider.evaluate((element) => {
		const { x, y } = element.getBoundingClientRect();
		const length = element.parentElement!.getBoundingClientRect().width;
		element.dispatchEvent(new PointerEvent("pointerup", {
			pointerId: 1, bubbles: true, clientX: x + 5 - length / 4, clientY: y + 20,
		}));
	});
	await page.mouse.up();
	const saved = await writes(page);
	expect(saved).toHaveLength(1);
	expect(saved[0].ratio).toBeCloseTo(0.25, 2);
});
