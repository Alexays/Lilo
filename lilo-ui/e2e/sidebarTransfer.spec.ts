import { expect, test } from "@playwright/test";
import { bootChrome, sentCommands } from "./fakeHost";
import { initialWorld } from "./fixtures";

test("the sidebar reads protected drag data only at drop and prefers the URI list", async ({ page }) => {
	await bootChrome(page, initialWorld());
	const tab = page.locator('.tab-list [data-tab-id="tab-beta"]');
	await expect(tab).toBeVisible();
	const accepted = await tab.evaluate((row) => {
		const box = row.getBoundingClientRect();
		const dataTransfer = new DataTransfer();
		const send = (type: string) => !row.dispatchEvent(new DragEvent(type, {
			clientX: box.x + box.width / 2, clientY: box.y + box.height / 2,
			dataTransfer, bubbles: true, cancelable: true,
		}));
		dataTransfer.setData("text/uri-list", "");
		dataTransfer.setData("text/plain", "");
		const over = send("dragover");
		dataTransfer.setData("text/uri-list", "# links\r\nhttps://example.com/a\r\nhttps://example.com/b");
		dataTransfer.setData("text/plain", "https://example.com/duplicate");
		return [over, send("drop")];
	});
	expect(accepted).toEqual([true, true]);
	expect((await sentCommands(page)).filter((c) => c.action === "openDroppedLinks")).toEqual([
		{ action: "openDroppedLinks", payload: { urls: ["https://example.com/a", "https://example.com/b"], tabId: "tab-beta" } },
	]);
	await expect(page.locator(".sidebar-link-drop")).toHaveCount(0);
});
