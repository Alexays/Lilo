import { expect, test, type Page } from "@playwright/test";
import { frameBackground, bootChrome } from "./fakeHost";
import { initialWorld } from "./fixtures";
import { PASTEL_COLORS } from "../src/components/settings/profilesModel";
import { colorToSliders, SPACE_TONE } from "../src/lib/colorSliders";
import { apcaContrast, ICON_CONTRAST, MORE_TEXT_CONTRAST, parseHexColor, TEXT_CONTRAST } from "../src/lib/sidebarTheme";

const sidebarBackground = (page: Page) =>
	page.evaluate(() => document.documentElement.style.getPropertyValue("--sidebar-bg").trim());

test("the shared tints mix the sidebar's own palette on a dark Space", async ({ page }) => {
	const world = initialWorld();
	world.spaces[0].color = "#20242e";
	await page.emulateMedia({ colorScheme: "dark" });
	await bootChrome(page, world);

	const colors = await page.evaluate(() => {
		// The calm sidebar's text matches the document's: a palette of its own makes the tint checks below mean something.
		const sidebar = document.querySelector<HTMLElement>(".sidebar")!;
		sidebar.style.setProperty("--sidebar-contrast", "#f0c0a0");
		sidebar.style.setProperty("--sidebar-accent", "#20a060");
		const probe = document.createElement("div");
		const read = (value: string) => {
			probe.style.color = value;
			return getComputedStyle(probe).color;
		};
		document.body.append(probe);
		const rootText = read("var(--text-primary)");
		const rootAccentMixed = read("color-mix(in srgb, var(--accent) 12%, transparent)");
		document.querySelector(".sidebar-layout")!.append(probe);
		const result = {
			rootText,
			rootAccentMixed,
			sidebarText: read("var(--text-primary)"),
			tint: read("var(--text-primary-tint-10)"),
			mixed: read("color-mix(in srgb, var(--text-primary) 10%, transparent)"),
			accentTint: read("var(--accent-tint-12)"),
			accentMixed: read("color-mix(in srgb, var(--accent) 12%, transparent)"),
		};
		probe.remove();
		return result;
	});

	expect(colors.sidebarText).not.toBe(colors.rootText);
	expect(colors.accentMixed).not.toBe(colors.rootAccentMixed);
	expect(colors.tint).toBe(colors.mixed);
	expect(colors.accentTint).toBe(colors.accentMixed);
});

test("a new private space behind the hidden Agents space tints the sidebar and the window frame alike", async ({ page }) => {
	const world = initialWorld();
	// Same color as the space the window leaves: a theme read from the wrong space would not change.
	world.spaces.push({ ...world.spaces[0], id: "agents", name: "Agents", sortOrder: 2 });
	await bootChrome(page, world);
	await page.evaluate(() => window.__lilo!.receive({
		event: "agentActivity", moods: {}, clients: [], agentsSpaceIds: ["agents"], agentsProfileId: "profile-1", hiddenAgentsSpaceIds: ["agents"],
	}));
	await expect.poll(() => frameBackground(page)).toBe(await sidebarBackground(page));
	const workBackground = await sidebarBackground(page);

	await page.evaluate(() => [
		{ event: "spaceCreated", id: "private", name: "Private", icon: "P", color: "#3f4656", profileId: "profile-1", isPrivate: true, sortOrder: 3 },
		{
			event: "browserStateChanged",
			changedSpaceId: "private",
			profileId: "profile-1",
			states: [{ spaceId: "private", activeTabId: "", tabs: [], folders: [], treeItems: [] }],
		},
	].forEach((message) => window.__lilo!.receive(message)));

	await expect.poll(() => sidebarBackground(page)).not.toBe(workBackground);
	await expect.poll(() => frameBackground(page)).toBe(await sidebarBackground(page));
});

const hex = (rgb: string) => "#" + rgb.match(/\d+/g)!.slice(0, 3).map((channel) => Number(channel).toString(16).padStart(2, "0")).join("");

for (const [scheme, contrast] of [["light", "no-preference"], ["dark", "no-preference"], ["light", "more"], ["dark", "more"]] as const) {
	test(`the color picked is the color the sidebar and the window wear, in ${scheme} with ${contrast} contrast`, async ({ page }) => {
		await page.emulateMedia({ colorScheme: scheme, contrast, reducedMotion: "reduce" });
		await bootChrome(page, initialWorld());
		await page.evaluate(() => window.__lilo!.receive({ event: "openAddSpaceEditor" }));
		const well = page.getByRole("button", { name: "Pick a color from the screen" });
		const hue = page.getByRole("slider", { name: "Hue" });
		const intensity = page.getByRole("slider", { name: "Intensity" });
		// Each preset, then a slider position no preset is near.
		const picks = [...PASTEL_COLORS.map((color) => colorToSliders(color, SPACE_TONE)), { hue: 150, intensity: 1 }];
		for (const pick of picks) {
			await hue.fill(String(Math.round(pick.hue)));
			await intensity.fill(String(Math.round(pick.intensity * 100)));
			const label = `hue ${pick.hue.toFixed(0)}`;
			const swatch = hex(await well.evaluate((element) => getComputedStyle(element).backgroundColor));
			await expect.poll(() => sidebarBackground(page), label).toBe(swatch);
			await expect.poll(() => frameBackground(page), label).toBe(swatch);
			// Each text level as the sidebar shows it, at its role's bar and under the level above.
			const levels = await page.locator(".sidebar").evaluate((sidebar) => {
				const style = getComputedStyle(sidebar);
				return ["--text-primary", "--text-secondary", "--text-muted"].map((name) => style.getPropertyValue(name).trim());
			});
			const lc = levels.map((level) => apcaContrast(parseHexColor(level)!, parseHexColor(swatch)!));
			const bars = contrast === "more" ? [MORE_TEXT_CONTRAST, MORE_TEXT_CONTRAST, MORE_TEXT_CONTRAST] : [TEXT_CONTRAST, TEXT_CONTRAST, ICON_CONTRAST];
			lc.forEach((value, i) => expect(value, `${label} level ${i}`).toBeGreaterThanOrEqual(bars[i]));
			expect(lc[0], `${label} primary over secondary`).toBeGreaterThan(lc[1]);
			expect(lc[1], `${label} secondary over muted`).toBeGreaterThan(lc[2]);
		}
		await expect(page.locator(".note[aria-live]")).toHaveText("Custom color");
	});
}

test("glass falls back to solid for accessibility without losing the choice", async ({ page }) => {
	const world = initialWorld();
	world.spaces[0].material = "glass";
	await bootChrome(page, world);
	const root = page.locator("html");
	await expect(root).toHaveAttribute("data-material", "glass");
	const session = await page.context().newCDPSession(page);
	for (const [name, value] of [["prefers-contrast", "more"], ["prefers-reduced-transparency", "reduce"]]) {
		await session.send("Emulation.setEmulatedMedia", { features: [{ name, value }] });
		await expect(root).toHaveAttribute("data-material", "solid");
		await session.send("Emulation.setEmulatedMedia", { features: [] });
		await expect(root).toHaveAttribute("data-material", "glass");
	}
});
