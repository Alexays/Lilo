import { expect, test, type Page } from "@playwright/test";
import { bootChrome } from "./fakeHost";
import { initialWorld } from "./fixtures";

async function openWithProcesses(page: Page, processes: { id: string; tabIds: string[]; bytes: number }[]) {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openProcessManager" }));
	await page.getByRole("region", { name: "Process Manager" }).waitFor();
	await page.evaluate(
		(list) =>
			window.__lilo!.receive({
				event: "processSnapshotUpdated",
				processes: list.map(({ id, tabIds, bytes }, index) => ({
					id,
					kind: "webContent",
					pid: 100 + index,
					tabs: tabIds.map((tabId) => ({ id: tabId, spaceId: "space-1", title: tabId, url: `https://example.com/${tabId}`, lifecycle: "active", isAudioPlaying: false, isMicrophoneActive: false, isCameraActive: false, isScreenSharing: false })),
					metrics: { residentSizeBytes: bytes },
					webProcessStateLabel: "",
				})),
			}),
		processes,
	);
}

test("a process shared by two tabs counts one other tab", async ({ page }) => {
	await openWithProcesses(page, [{ id: "p1", tabIds: ["tab-alpha", "tab-beta"], bytes: 200_000_000 }]);

	const detail = page.locator(".table-row").first().locator(".detail");
	await expect(detail).toHaveText("shared with 1 other tab");
});

test("Force Quit asks first", async ({ page }) => {
	await openWithProcesses(page, [{ id: "p1", tabIds: ["tab-alpha"], bytes: 100_000_000 }]);
	const row = page.locator(".table-row").first();
	await row.hover();
	await row.getByRole("button", { name: "More actions" }).click();
	await page.getByRole("menuitem", { name: "Force Quit" }).click();

	await expect(page.locator('[data-modal="confirm-modal"]')).toBeVisible();
});
