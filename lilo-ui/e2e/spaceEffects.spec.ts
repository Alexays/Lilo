import { expect, test } from "@playwright/test";
import { bootChrome, sentCommands } from "./fakeHost";
import { initialWorld, SPACE_2 } from "./fixtures";

test("selection invalidates only its own space and ignores a late click from another space", async ({ page }) => {
	const world = initialWorld();
	await bootChrome(page, world);
	const history = await page.evaluate(async (tabs) => {
		window.__lilo!.receive({
			event: "browserStateChanged", changedSpaceId: "space-1", profileId: "profile-1",
			states: [{
				spaceId: "space-2", activeTabId: "tab-zeta",
				tabs: [...tabs, { ...tabs[0], id: "tab-other" }], folders: [], treeItems: [],
			}],
		});
		const path = "/e2e/spaceEffects.svelte.ts";
		const { exercise }: typeof import("./spaceEffects.svelte") = await import(path);
		return exercise();
	}, world.tabsBySpace[SPACE_2]);
	expect(history).toEqual({ work: ["tab-alpha", "tab-beta"], play: ["tab-zeta"] });
	const switches = (await sentCommands(page)).filter(c => c.action === "switchTab");
	expect(switches.map(c => c.payload.id)).toEqual(["tab-beta"]);
});
