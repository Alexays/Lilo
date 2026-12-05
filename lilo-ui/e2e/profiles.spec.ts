import { expect, test, type Locator, type Page } from "@playwright/test";
import { bootChrome, sentCommands } from "./fakeHost";
import { initialWorld } from "./fixtures";
import { apcaContrast, ICON_CONTRAST, TEXT_CONTRAST } from "../src/lib/sidebarTheme";

async function openProfiles(page: Page, spaceName: string): Promise<void> {
	const world = initialWorld();
	world.spaces[0].name = spaceName;
	await bootChrome(page, world);
	await page.evaluate(() => [
		{ event: "profileCreated", id: "profile-1", name: "Personal", isDefault: true, color: "#f1a7a5" },
		{ event: "profileCreated", id: "profile-2", name: "Work", isDefault: false, color: "#b39df4" },
		{ event: "openSettings" },
	].forEach((message) => window.__lilo!.receive(message)));
	await page.locator(".section-nav-button").filter({ hasText: "Tabs and spaces" }).click();
}

test("Rename opens the name ready to type, and Escape leaves it as it was", async ({ page }) => {
	await openProfiles(page, "Work");
	const card = page.locator(".profile-row").nth(1);

	await card.locator(".more-btn").click();
	await card.getByRole("menuitem", { name: "Rename" }).click();
	await page.keyboard.type("Clients");
	await page.keyboard.press("Enter");
	await expect.poll(async () => (await sentCommands(page)).findLast((c) => c.action === "updateProfile")?.payload)
		.toEqual({ id: "profile-2", name: "Clients" });
	await expect(card.locator("input")).toHaveCount(0);

	await card.locator(".more-btn").click();
	await card.getByRole("menuitem", { name: "Rename" }).click();
	await page.keyboard.type("Nope");
	await page.keyboard.press("Escape");
	await expect(card.locator("input")).toHaveCount(0);
	await expect(page.locator(".ui-shell-frame")).toBeVisible();
	expect((await sentCommands(page)).filter((c) => c.action === "updateProfile")).toHaveLength(1);
});

async function openColors(page: Page): Promise<Locator> {
	await openProfiles(page, "Work");
	const card = page.locator(".profile-row").nth(1);
	await card.locator(".more-btn").click();
	await card.getByRole("menuitem", { name: "Change color" }).click();
	await expect(card.locator(".mini-swatch:focus")).toHaveCount(1);
	return card;
}

async function expectColorsClosed(page: Page, card: Locator): Promise<void> {
	await expect(card.locator(".mini-swatch")).toHaveCount(0);
	await expect(card.locator(".more-btn")).toBeFocused();
	await expect(page.locator(".ui-shell-frame")).toBeVisible();
}

const colorUpdates = async (page: Page) =>
	(await sentCommands(page)).filter((c) => c.action === "updateProfile").map((c) => c.payload);

test("Change color opens on the swatches, and Escape closes them without closing Settings", async ({ page }) => {
	const card = await openColors(page);
	await page.keyboard.press("Escape");

	await expectColorsClosed(page, card);
	expect(await colorUpdates(page)).toEqual([]);
});

test("picking a color applies it and closes the swatches", async ({ page }) => {
	const card = await openColors(page);
	await card.locator(".mini-swatch:not(.selected)").first().click();

	await expectColorsClosed(page, card);
	const updates = await colorUpdates(page);
	expect(updates).toEqual([{ id: "profile-2", color: expect.any(String) }]);
	expect(updates[0].color).not.toBe("#b39df4");
});

test("a click outside the swatches closes them without changing the color", async ({ page }) => {
	const card = await openColors(page);
	await card.locator(".card-name").click();

	await expect(card.locator(".mini-swatch")).toHaveCount(0);
	await expect(page.locator(".ui-shell-frame")).toBeVisible();
	expect(await colorUpdates(page)).toEqual([]);
});

test("choosing Change color again closes the swatches without changing the color", async ({ page }) => {
	const card = await openColors(page);
	await card.locator(".more-btn").click();
	await card.getByRole("menuitem", { name: "Change color" }).click();

	await expectColorsClosed(page, card);
	expect(await colorUpdates(page)).toEqual([]);
});

const lc = ([[r, g, b], [br, bg, bb]]: number[][]) => apcaContrast({ r, g, b }, { r: br, g: bg, b: bb });

/** Each row's avatar fill and the APCA Lc of its name on the list and of its initial on the avatar. */
const rowColors = async (page: Page) => (await page.locator(".profile-row").evaluateAll((rows) => {
	const canvas = document.createElement("canvas").getContext("2d", { willReadFrequently: true })!;
	// Paints the colors over each other (translucent ones blend) and reads the result back.
	const paint = (...colors: string[]) => {
		canvas.clearRect(0, 0, 1, 1);
		for (const color of colors) {
			canvas.fillStyle = color;
			canvas.fillRect(0, 0, 1, 1);
		}
		return [...canvas.getImageData(0, 0, 1, 1).data.slice(0, 3)];
	};
	// The backgrounds an element sits on, outermost first, over the page color.
	const layers = (element: Element) => {
		const colors: string[] = [];
		for (let node: Element | null = element; node; node = node.parentElement) colors.unshift(getComputedStyle(node).backgroundColor);
		return [getComputedStyle(document.documentElement).getPropertyValue("--bg-primary"), ...colors];
	};
	return rows.map((row) => {
		const name = row.querySelector(".card-name")!;
		const avatar = row.querySelector(".avatar")!;
		return {
			avatar: getComputedStyle(avatar).backgroundColor,
			name: [paint(getComputedStyle(name).color), paint(...layers(name))],
			initial: [paint(getComputedStyle(avatar).color), paint(...layers(avatar))],
		};
	});
})).map(({ name, initial, ...row }) => ({ ...row, nameContrast: lc(name), initialContrast: lc(initial) }));

for (const colorScheme of ["light", "dark"] as const) {
	test(`a profile row shows its color as an avatar, with readable text, in ${colorScheme} mode`, async ({ page }) => {
		await page.emulateMedia({ colorScheme, reducedMotion: "reduce" });
		await openProfiles(page, "Work");
		const rows = page.locator(".profile-row");
		await expect(rows).toHaveCount(2);
		await expect(rows.first().locator(".card-name")).toHaveText("Personal");
		await expect(rows.first().locator(".avatar")).toHaveText("P");
		await page.waitForTimeout(300);

		const [personal, work] = await rowColors(page);
		expect(work.avatar).not.toBe(personal.avatar);
		for (const row of [personal, work]) {
			expect(row.nameContrast).toBeGreaterThanOrEqual(TEXT_CONTRAST);
			// The initial is a hidden glyph beside the name it repeats, held to the icon target.
			expect(row.initialContrast).toBeGreaterThanOrEqual(ICON_CONTRAST);
		}
	});
}
