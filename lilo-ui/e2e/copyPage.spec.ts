import { expect, test } from "@playwright/test";
import { bootChrome, sentCommands } from "./fakeHost";
import { initialWorld } from "./fixtures";

for (const key of ["click", "Enter", "Space"]) {
	test(`Copy link via ${key} asks the host once and waits for its result`, async ({ page }) => {
		await page.addInitScript(() => {
			const attempted = () => {
				document.documentElement.dataset.directCopy = "true";
				return false;
			};
			Object.defineProperty(navigator, "clipboard", {
				value: { writeText: () => { attempted(); throw Error("unavailable"); } },
			});
			document.execCommand = attempted;
		});
		await page.emulateMedia({ reducedMotion: "reduce" });
		await bootChrome(page, initialWorld());
		await page.locator(".url-trigger").hover();
		const copy = page.locator(".url-copy-btn");
		if (key === "click") await copy.click();
		else await copy.press(key);
		const calls = (await sentCommands(page)).filter(c => c.action === "copyPageURL");
		expect(calls).toEqual([{ action: "copyPageURL", payload: {} }]);
		await expect(page.locator("html")).not.toHaveAttribute("data-direct-copy", "true");
		const feedback = page.locator(".url-host.feedback");
		await expect(feedback).toHaveCount(0);
		await expect(page.locator(".command-bar")).toHaveCount(0);
		const success = key !== "Space";
		await page.evaluate((ok) => window.__lilo!.receive({ event: ok ? "urlCopied" : "urlCopyFailed" }), success);
		await expect(feedback).toHaveText(success ? "Copied" : "Failed");
		if (key !== "click") await expect(copy).toBeFocused();
	});
}
