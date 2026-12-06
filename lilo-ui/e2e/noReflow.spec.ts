// The interface never reflows: nothing moves, resizes or appears late unless the user moved it.
import { expect, test } from "@playwright/test";
import { bootChrome } from "./fakeHost";
import { initialWorld, SPACE_2 } from "./fixtures";

declare global {
	interface Window {
		__iconSets?: string[][];
	}
}

function extension(id: string, allowsPrivateAccess = false) {
	return {
		id,
		name: id,
		version: "1.0",
		description: "",
		isEnabled: true,
		hasPopup: true,
		hasBackground: false,
		hasContentScripts: false,
		allowsPrivateAccess,
	};
}

test("a switch to a private Space on another profile never shows an extension action neither Space shows", async ({ page }) => {
	const world = initialWorld();
	world.spaces[1] = { ...world.spaces[1], profileId: "profile-2", isPrivate: true };
	world.extensionsByProfile = {
		"profile-1": [extension("ext-home")],
		"profile-2": [extension("ext-public"), extension("ext-private", true)],
	};
	world.settings = { pinnedExtensions: "ext-home,ext-public,ext-private" };
	await bootChrome(page, world);
	const icons = page.locator(".extension-cluster .extension-icon:not(.extension-menu-btn)");
	await expect(icons).toHaveAttribute("aria-label", "ext-home");

	// Every state the address bar's icons pass through, frames or not.
	await page.evaluate(() => {
		const sets: string[][] = [];
		window.__iconSets = sets;
		const read = () => [...document.querySelectorAll(".extension-cluster .extension-icon:not(.extension-menu-btn)")].map((icon) => icon.getAttribute("aria-label") ?? "");
		new MutationObserver(() => sets.push(read())).observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ["aria-label"] });
	});
	await page.locator(`[data-space-dnd-id="${SPACE_2}"] .space-icon-btn`).click();
	await expect(icons).toHaveAttribute("aria-label", "ext-private");

	const shown = new Set((await page.evaluate(() => window.__iconSets!)).flat());
	expect([...shown].filter((id) => id !== "ext-home" && id !== "ext-private")).toEqual([]);
});
