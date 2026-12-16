import { expect, test, type Locator, type Page } from "@playwright/test";
import { bootChrome, sentCommands } from "./fakeHost";
import { initialWorld } from "./fixtures";

test("new tab position defaults to bottom and saves the chosen position", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));
	await page.locator(".section-nav-button").filter({ hasText: "Tabs and spaces" }).click();

	const positions = page.getByRole("radiogroup", { name: "New tab position" });
	await expect(positions.getByRole("radio", { name: "Bottom" })).toBeChecked();
	await positions.getByRole("radio", { name: "Top" }).click();
	await expect(positions.getByRole("radio", { name: "Top" })).toBeChecked();
	await positions.getByRole("radio", { name: "After active tab" }).click();
	expect((await sentCommands(page)).filter((command) => command.action === "setSetting").map((command) => command.payload)).toEqual([
		{ key: "newTabPosition", value: "top" },
		{ key: "newTabPosition", value: "afterActive" },
	]);
});

test("a new profile's color swatches are named, not read out as hex codes", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));
	await page.locator(".section-nav-button").filter({ hasText: "Tabs and spaces" }).click();

	await page.locator(".add-card").click();

	const swatches = page.locator(".new-swatch");
	await expect(swatches.first()).toHaveAttribute("aria-label", "Color 1");
	await expect(swatches.last()).toHaveAttribute("aria-label", `Color ${await swatches.count()}`);
});

test("the shortcuts' Reset all button shows its whole label beside the search field", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));
	await page.locator(".ui-link-row").filter({ hasText: "Keyboard shortcuts" }).click();

	const reset = page.locator(".shortcuts-toolbar .ui-button");
	await expect(reset).toHaveText("Reset All");
	expect(await reset.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
});

test("a shortcut conflict moves focus to Replace, and Cancel gives it back to the row's keys", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openShortcuts" }));
	await page.evaluate(() => window.__lilo!.receive({
		event: "shortcutsLoaded",
		groups: [{ title: "Tabs", items: [{ id: "tab.new", title: "New Tab", keys: ["⌘T"], custom: false }] }],
		controlTabOrder: "recent",
	}));
	const list = page.locator(".shortcuts-list");
	const keys = list.locator(".shortcut-keys");
	await expect(keys).toHaveAttribute("aria-label", "New Tab, ⌘T");

	await keys.click();
	await page.evaluate(() => window.__lilo!.receive({ event: "shortcutConflict", id: "tab.new", combo: "⌘w", keys: "⌘W", owner: "Close Tab" }));
	await expect(list.getByRole("button", { name: "Replace" })).toBeFocused();
	await expect(page.locator(".live-announcer")).toContainText("Close Tab");

	await list.getByRole("button", { name: "Cancel" }).click();
	await expect(keys).toBeFocused();
});

test("the agent rows style their buttons like the other settings rows", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));
	await page.evaluate(() => window.__lilo!.receive({ event: "settingsLoaded", settings: { agentControlEnabled: "true" } }));
	await page.evaluate(() => window.__lilo!.receive({
		event: "agentClientsLoaded",
		clients: [{ id: "claudeCode", configured: true, icon: null }],
		allowed: [{ name: "claude-code", displayName: "Claude Code", lastSeen: null, client: "claudeCode" }],
		permissions: {},
	}));
	await page.locator(".section-nav-button").filter({ hasText: "Agents" }).click();

	await expect(page.locator(".ui-shell-frame .agent-row")).toHaveCount(1);
	await expect(page.locator(".ui-shell-frame [data-setting-id='agentOther'] .ui-list-row-title")).toHaveCount(1);
	const backgrounds = await page.locator(".ui-shell-frame .ui-button:not(.primary)").evaluateAll((els) => [...new Set(els.map((el) => getComputedStyle(el).backgroundColor))]);
	expect(backgrounds).toHaveLength(1);
});

test("search engines and link rules share their row actions, and engine fields line up", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));
	await page.evaluate(() => window.__lilo!.receive({
		event: "settingsLoaded",
		settings: { externalLinkRules: JSON.stringify([{ match: "host", pattern: "github.com", destination: "little" }]) },
	}));
	const look = (selector: string) => page.locator(selector).first().evaluate((el) => {
		const style = getComputedStyle(el);
		const svg = el.querySelector("svg")?.getBoundingClientRect();
		return [style.width, style.height, style.borderRadius, style.borderTopWidth, style.backgroundColor, Math.round(svg?.width ?? 0)];
	});
	const fieldRadius = (selector: string) => page.locator(selector).first().evaluate((el) => getComputedStyle(el).borderRadius);
	const ruleAction = await look('[data-rule-index="0"] .rule-actions > .ui-button:last-child');
	const ruleFieldRadius = await fieldRadius('[data-rule-index="0"] input');

	await page.locator(".ui-link-row").filter({ hasText: "Search engines" }).click();
	await expect(page.locator(".engine-row").first()).toBeVisible();
	expect(await look(".engine-row .engine-actions > .ui-button:last-child")).toEqual(ruleAction);
	expect(await fieldRadius(".engine-row input")).toBe(ruleFieldRadius);

	const rights = await page.locator(".engine-row .engine-fields").evaluateAll((els) => els.map((el) => el.getBoundingClientRect().right));
	expect(new Set(rights).size).toBe(1);
});

test("the feature flags' warning sits in a row and the debug flags fold behind a row", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));
	await page.locator(".section-nav-button").filter({ hasText: "Advanced" }).click();
	await page.evaluate(() => window.__lilo!.receive({
		event: "featureFlagsLoaded",
		flags: [{ key: "DebugThing", name: "Debug thing", details: "", kind: "debug", enabled: false, modified: true }],
	}));

	const frame = page.locator(".ui-shell-frame");
	await expect(frame.locator(".ui-list-row").filter({ hasText: "can break sites" }).getByRole("button", { name: "Reset all (1)" })).toBeVisible();
	await expect(frame.locator("details, summary")).toHaveCount(0);
	const disclosure = frame.locator(".ui-link-row").filter({ hasText: "Internal Debug: 1" });
	await expect(disclosure).toHaveAttribute("aria-expanded", "false");
	await expect(frame.getByText("Debug thing")).toHaveCount(0);

	await disclosure.click();
	await expect(disclosure).toHaveAttribute("aria-expanded", "true");
	await expect(frame.getByText("Debug thing")).toBeVisible();
});

test("an extension's page is built from the settings lists and names the extension once", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));
	await page.evaluate(() => window.__lilo!.receive({
		event: "extensionsChanged",
		ids: ["ext-a"],
		extensions: [{
			id: "ext-a", name: "Dark Reader: dark mode for every website", version: "4.9", description: "Dark mode for every website.", isEnabled: true,
			hasPopup: true, hasBackground: true, hasContentScripts: true, siteAccess: ["github.com"],
		}],
	}));
	await page.locator(".section-nav-button").filter({ hasText: "Extensions" }).click();
	await page.getByRole("button", { name: "Show details for Dark Reader: dark mode for every website" }).click();

	const frame = page.locator(".ui-shell-frame");
	const title = frame.locator(".ui-shell-frame-title");
	await expect(title).toHaveText("Dark Reader: dark mode for every website");
	await expect(frame.locator(".ui-shell-frame-main").getByText("Dark Reader: dark mode for every website", { exact: true })).toHaveCount(0);
	// The header is the only place naming it: a narrow window wraps the name rather than cutting it.
	await page.setViewportSize({ width: 600, height: 400 });
	expect(await title.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
	await expect(frame.locator(".detail-description")).toHaveText("Dark mode for every website.");
	await expect(frame.locator(".detail-head .detail-chip")).toHaveText(["Action popup", "Background page", "Content scripts"]);
	await expect(frame.locator(".ui-inset-list-title")).toContainText(["Site access"]);
	await expect(frame.locator(".ui-list-row").filter({ hasText: "Enabled" }).getByRole("checkbox")).toBeChecked();
	await expect(frame.getByRole("textbox", { name: "Site access" })).toHaveClass(/ui-text-field/);
	await expect(frame.getByRole("button", { name: "Add" })).toHaveClass(/ui-button/);
	await expect(frame.getByRole("button", { name: "Remove Extension..." })).toBeVisible();

	await frame.getByRole("textbox", { name: "Site access" }).fill("docs.example.com");
	await frame.getByRole("button", { name: "Add" }).click();
	const sent = (await sentCommands(page)).filter((command) => command.action === "setExtensionSiteAccess");
	expect(sent.at(-1)?.payload).toMatchObject({ id: "ext-a", hosts: ["github.com", "docs.example.com"] });
});

test("a Space whose tabs the chrome has not loaded yet shows no tab count", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));
	await page.locator(".section-nav-button").filter({ hasText: "Tabs and spaces" }).click();

	const row = (name: string) => page.locator(".ui-list-row").filter({ has: page.locator(".ui-list-row-title", { hasText: name }) });
	await expect(row("Work")).toContainText("Tabs: 5");
	// Play holds a tab, but only the active Space's tabs come with the initial state.
	await expect(row("Play")).not.toContainText("Tabs:");
});

test.describe("in French at the window's minimum size", () => {
	test.use({ locale: "fr-FR", viewport: { width: 600, height: 400 } });

	test("a row's control never covers its label", async ({ page }) => {
		await bootChrome(page, initialWorld());
		await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));
		await page.evaluate(() => window.__lilo!.receive({
			event: "settingsLoaded",
			settings: {
				downloadsFolder: "/Users/me/Documents/Téléchargements très importants du projet",
				agentControlEnabled: "true",
				agentAlwaysAllowedSites: JSON.stringify(["github.com", "docs.google.com"]),
				terminalLidClosed: "true",
			},
		}));

		for (const section of ["Général", "Onglets et Espaces", "Confidentialité", "Terminal", "Agents", "Avancé"]) {
			await page.locator(".section-nav-button").filter({ hasText: section }).click();
			const rows = page.locator(".ui-shell-frame .ui-list-row:has(.ui-list-row-action)");
			await expect(rows.first()).toBeVisible();
			for (const row of await rows.all()) {
				const title = row.locator(".ui-list-row-title");
				const copy = (await row.locator(".ui-list-row-copy").boundingBox())!;
				const action = (await row.locator(".ui-list-row-action").boundingBox())!;
				const controls = await row.locator(".ui-list-row-action > *").evaluateAll((els) => Math.max(...els.map((el) => el.getBoundingClientRect().right)));
				const box = (await row.boundingBox())!;
				const label = await title.textContent();
				const overlaps = copy.x + copy.width > action.x && action.y < copy.y + copy.height && copy.y < action.y + action.height;
				expect(overlaps, `${section}: "${label}"`).toBe(false);
				expect(controls, `${section}: "${label}"`).toBeLessThanOrEqual(box.x + box.width + 1);
				expect(await title.evaluate((el) => el.scrollWidth <= el.clientWidth), `${section}: "${label}"`).toBe(true);
			}
		}
	});

	test("a link rule shows its whole match, pattern and destination", async ({ page }) => {
		await bootChrome(page, initialWorld());
		await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));
		await page.evaluate(() => window.__lilo!.receive({
			event: "settingsLoaded",
			settings: { externalLinkRules: JSON.stringify([{ match: "contains", pattern: "github.com", destination: "space-1" }]) },
		}));

		const rule = page.locator('[data-rule-index="0"]');
		await expect(rule).toBeVisible();
		await expectFieldsShowTheirText(rule.locator("select, input"));
	});

	test("a search engine's fields show their whole value", async ({ page }) => {
		await bootChrome(page, initialWorld());
		await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));
		await page.locator(".ui-link-row").filter({ hasText: "Moteurs de recherche" }).click();

		const fields = page.locator(".engine-row").nth(1).locator("input");
		await expect(fields.first()).toBeVisible();
		await expectFieldsShowTheirText(fields.first());
	});
});

test("a feature flag known only by its key keeps the key inside its row", async ({ page }) => {
	await page.setViewportSize({ width: 600, height: 400 });
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));
	const key = "ExperimentalSiteIsolationForCrossOriginFramesEnabled";
	await page.evaluate((flagKey) => window.__lilo!.receive({
		event: "featureFlagsLoaded",
		flags: [{ key: flagKey, name: "", details: "", kind: "experimental", enabled: false, modified: false }],
	}), key);
	await page.locator(".section-nav-button").filter({ hasText: "Advanced" }).click();

	const title = page.locator(".ui-list-row-title").filter({ hasText: key });
	await expect(title).toBeVisible();
	expect(await title.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
});

test.describe("in Spanish", () => {
	test.use({ locale: "es-MX", viewport: { width: 600, height: 400 } });

	test("a regional system language selects Spanish and the selector persists a new choice", async ({ page }) => {
		await bootChrome(page, initialWorld());
		await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));

		const language = page.getByRole("combobox", { name: "Idioma", exact: true });
		await expect(language).toHaveValue("es");
		await expect(language.locator("option:checked")).toHaveText("Español");
		await expect(page.getByRole("button", { name: "Pestañas y Espacios", exact: true })).toBeVisible();

		await language.selectOption("en");
		await expect(page.getByRole("combobox", { name: "Language", exact: true })).toHaveValue("en");
		expect((await sentCommands(page)).some((command) => command.action === "setSetting" && command.payload.key === "locale" && command.payload.value === "en")).toBe(true);

		await page.getByRole("combobox", { name: "Language", exact: true }).selectOption("es");
		await expect(page.getByRole("combobox", { name: "Idioma", exact: true })).toHaveValue("es");
		expect((await sentCommands(page)).some((command) => command.action === "setSetting" && command.payload.key === "locale" && command.payload.value === "es")).toBe(true);
	});
});

test.describe("in Simplified Chinese", () => {
	test.use({ locale: "zh-CN", viewport: { width: 600, height: 400 } });

	test("the regional system language selects Chinese and the selector persists changes", async ({ page }) => {
		await bootChrome(page, initialWorld());
		await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));

		const language = page.getByRole("combobox", { name: "语言", exact: true });
		await expect(language).toHaveValue("zh-Hans");
		await expect(language.locator("option:checked")).toHaveText("简体中文");
		await expectFieldsShowTheirText(language);
		await expect(page.getByRole("button", { name: "标签页与空间", exact: true })).toBeVisible();

		await language.selectOption("en");
		await expect(page.getByRole("combobox", { name: "Language", exact: true })).toHaveValue("en");
		expect((await sentCommands(page)).some((command) => command.action === "setSetting" && command.payload.key === "locale" && command.payload.value === "en")).toBe(true);

		await page.getByRole("combobox", { name: "Language", exact: true }).selectOption("zh-Hans");
		await expect(page.getByRole("combobox", { name: "语言", exact: true })).toHaveValue("zh-Hans");
		expect((await sentCommands(page)).some((command) => command.action === "setSetting" && command.payload.key === "locale" && command.payload.value === "zh-Hans")).toBe(true);
	});

	test("controls fit beside Chinese labels at the minimum window size", async ({ page }) => {
		await bootChrome(page, initialWorld());
		await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));
		for (const section of ["通用", "外观", "标签页与空间", "隐私", "终端", "智能体", "高级"]) {
			await page.getByRole("button", { name: section, exact: true }).click();
			const rows = page.locator(".ui-shell-frame .ui-list-row:has(.ui-list-row-action)");
			await expect(rows.first()).toBeVisible();
			for (const row of await rows.all()) {
				const title = row.locator(".ui-list-row-title");
				const copy = (await row.locator(".ui-list-row-copy").boundingBox())!;
				const action = (await row.locator(".ui-list-row-action").boundingBox())!;
				const label = await title.textContent();
				const overlaps = copy.x + copy.width > action.x && action.y < copy.y + copy.height && copy.y < action.y + action.height;
				expect(overlaps, `${section}: "${label}"`).toBe(false);
				expect(await title.evaluate((el) => el.scrollWidth <= el.clientWidth), `${section}: "${label}"`).toBe(true);
			}
		}
	});
});

test("a saved Chinese choice overrides the system language when settings load", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => {
		window.__lilo!.receive({ event: "settingsLoaded", settings: { locale: "zh-Hans" } });
		window.__lilo!.receive({ event: "openSettings" });
	});
	await expect(page.getByRole("combobox", { name: "语言", exact: true })).toHaveValue("zh-Hans");
});

test.describe("in Russian", () => {
	test.use({ locale: "ru-RU", viewport: { width: 600, height: 400 } });

	test("the regional system language selects Russian and language changes persist", async ({ page }) => {
		await bootChrome(page, initialWorld());
		await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));

		const language = page.getByRole("combobox", { name: "Язык", exact: true });
		await expect(language).toHaveValue("ru");
		await expect(language.locator("option:checked")).toHaveText("Русский");
		await expectFieldsShowTheirText(language);

		await language.selectOption("en");
		await expect(page.getByRole("combobox", { name: "Language", exact: true })).toHaveValue("en");
		expect((await sentCommands(page)).some((command) => command.action === "setSetting" && command.payload.key === "locale" && command.payload.value === "en")).toBe(true);

		await page.getByRole("combobox", { name: "Language", exact: true }).selectOption("ru");
		await expect(page.getByRole("combobox", { name: "Язык", exact: true })).toHaveValue("ru");
		expect((await sentCommands(page)).some((command) => command.action === "setSetting" && command.payload.key === "locale" && command.payload.value === "ru")).toBe(true);
	});

	test("controls fit beside Russian labels at the minimum window size", async ({ page }) => {
		await bootChrome(page, initialWorld());
		await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));
		for (const section of ["Основные", "Оформление", "Вкладки и пространства", "Аудио и видео", "Конфиденциальность", "Терминал", "Агенты", "Дополнительно"]) {
			await page.getByRole("button", { name: section, exact: true }).click();
			const rows = page.locator(".ui-shell-frame .ui-list-row:has(.ui-list-row-action)");
			await expect(rows.first()).toBeVisible();
			for (const row of await rows.all()) {
				const title = row.locator(".ui-list-row-title");
				const copy = (await row.locator(".ui-list-row-copy").boundingBox())!;
				const action = (await row.locator(".ui-list-row-action").boundingBox())!;
				const box = (await row.boundingBox())!;
				const controls = await row.locator(".ui-list-row-action > *").evaluateAll((els) => Math.max(...els.map((el) => el.getBoundingClientRect().right)));
				const label = await title.textContent();
				const overlaps = copy.x + copy.width > action.x && action.y < copy.y + copy.height && copy.y < action.y + action.height;
				expect(overlaps, `${section}: "${label}"`).toBe(false);
				expect(controls, `${section}: "${label}"`).toBeLessThanOrEqual(box.x + box.width + 1);
				expect(await title.evaluate((el) => el.scrollWidth <= el.clientWidth), `${section}: "${label}"`).toBe(true);
			}
		}
	});
});

test("a saved Russian choice overrides the system language when settings load", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => {
		window.__lilo!.receive({ event: "settingsLoaded", settings: { locale: "ru" } });
		window.__lilo!.receive({ event: "openSettings" });
	});
	await expect(page.getByRole("combobox", { name: "Язык", exact: true })).toHaveValue("ru");
});

test.describe("in French", () => {
	test.use({ locale: "fr-FR" });

	test("an extension update check agrees in number", async ({ page }) => {
		await bootChrome(page, initialWorld());
		await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));
		await page.locator(".section-nav-button").filter({ hasText: "Extensions" }).click();
		await page.evaluate(() => window.__lilo!.receive({
			event: "extensionsChanged",
			ids: [],
			extensions: [],
			updateCheck: { lastCheck: 1760000000, available: 1, failed: 2 },
		}));

		const row = page.locator('[data-setting-id="checkExtensionUpdates"]');
		await expect(row).toContainText("1 mise à jour disponible ·");
		await expect(row).toContainText("2 non vérifiées");
	});
});

for (const [locale, megabytes, percent, terminal] of [["en-US", "10 MB", "20%", "Terminal"], ["fr-FR", "10 Mo", "20 %", "Terminal"], ["ru-RU", "10 МБ", "20 %", "Терминал"]]) {
	test.describe(locale, () => {
		test.use({ locale });

		test(`the terminal's sizes read ${megabytes} and ${percent}`, async ({ page }) => {
			await bootChrome(page, initialWorld());
			await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));
			await page.evaluate(() => window.__lilo!.receive({ event: "settingsLoaded", settings: { terminalLidClosed: "true" } }));
			await page.locator(".section-nav-button").filter({ hasText: terminal }).click();

			const texts = await page.locator(".ui-shell-frame select option").allTextContents();
			expect(texts.map((text) => text.replace(/\s/g, " ").trim())).toContain(megabytes);
			expect(texts.map((text) => text.replace(/\s/g, " ").trim())).toContain(percent);
		});
	});
}

/** Each field is wide enough for the text it shows, padding included. */
async function expectFieldsShowTheirText(fields: Locator): Promise<void> {
	for (const field of await fields.all()) {
		const [needed, width] = await field.evaluate((el) => {
			const control = el as HTMLInputElement | HTMLSelectElement;
			const text = control instanceof HTMLSelectElement ? control.selectedOptions[0].text : control.value;
			const style = getComputedStyle(control);
			const context = document.createElement("canvas").getContext("2d")!;
			context.font = `${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
			const padding = parseFloat(style.paddingLeft) + parseFloat(style.paddingRight) + parseFloat(style.borderLeftWidth) * 2;
			return [context.measureText(text).width + padding, control.getBoundingClientRect().width];
		});
		// Canvas and native controls round fractional glyph widths differently.
		expect(needed, await field.getAttribute("aria-label") ?? "").toBeLessThanOrEqual(Math.ceil(width));
	}
}

test("a search result's highlight clears with Reduce motion on", async ({ page }) => {
	await page.emulateMedia({ reducedMotion: "reduce" });
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));
	await page.locator(".section-nav-toolbar input").fill("Theme");

	await page.locator(".search-hit").filter({ hasText: "Theme" }).first().click();

	const row = page.locator('[data-setting-id="theme"]');
	await expect(row).toHaveClass(/setting-flash/);
	await expect(row).not.toHaveClass(/setting-flash/, { timeout: 4000 });
});

const PREVIEW = {
	event: "agentClientPreview",
	client: "claudeCode",
	remove: false,
	path: "~/.cursor/mcp.json",
	command: null,
	snippet: "{}",
	blocked: null,
	lines: [
		{ number: 3, removed: true, text: "    }" },
		{ number: 3, removed: false, text: "    }," },
		{ number: 4, removed: false, text: '    "lilo": {' },
		{ number: 5, removed: false, text: '      "command" : "/Applications/Lilo.app/Contents/MacOS/lilo-mcp"' },
		{ number: 6, removed: false, text: "    }" },
	],
};

async function openAgentsSettings(page: Page, clients: unknown[]) {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));
	await page.evaluate(() => window.__lilo!.receive({ event: "settingsLoaded", settings: { agentControlEnabled: "true" } }));
	await page.evaluate((clients) => window.__lilo!.receive({ event: "agentClientsLoaded", clients, allowed: [], permissions: {} }), clients);
	await page.locator(".section-nav-button").filter({ hasText: "Agents" }).click();
}

test("Connect shows what it will write, and writes only when confirmed", async ({ page }) => {
	await openAgentsSettings(page, [{ id: "claudeCode", configured: false, icon: null }]);

	await page.locator(".agent-row").getByRole("button", { name: "Connect…" }).click();
	expect((await sentCommands(page)).filter((command) => command.action === "previewAgentClient").map((command) => command.payload))
		.toEqual([{ client: "claudeCode", remove: false }]);
	await expect(page.locator('[data-modal="agent-config"]')).toHaveCount(0);
	expect((await sentCommands(page)).filter((command) => command.action === "connectAgentClient")).toHaveLength(0);

	await page.evaluate((preview) => window.__lilo!.receive(preview), PREVIEW);
	const sheet = page.locator('[data-modal="agent-config"]');
	await expect(sheet.getByRole("heading")).toHaveText("Add Lilo to Claude Code");
	await expect(sheet).toContainText("~/.cursor/mcp.json");
	await expect(sheet.locator(".diff-line.removed")).toHaveCount(1);
	await expect(sheet.locator(".diff-line:not(.removed)")).toHaveCount(4);
	await expect(sheet.locator(".diff-line").nth(3)).toContainText('"command" : "/Applications/Lilo.app/Contents/MacOS/lilo-mcp"');

	// Cancel (and Esc) write nothing.
	await page.keyboard.press("Escape");
	await expect(sheet).toHaveCount(0);
	expect((await sentCommands(page)).filter((command) => command.action === "connectAgentClient")).toHaveLength(0);

	await page.locator(".agent-row").getByRole("button", { name: "Connect…" }).click();
	await page.evaluate((preview) => window.__lilo!.receive(preview), PREVIEW);
	const write = sheet.getByRole("button", { name: /Add Lilo/ });
	await write.click();
	await expect(write).toHaveAttribute("aria-busy", "true");
	await expect(write).toBeDisabled();
	await write.click({ force: true });
	expect((await sentCommands(page)).filter((command) => command.action === "connectAgentClient")).toHaveLength(1);

	await page.evaluate(() => window.__lilo!.receive({ event: "settingsActionCompleted", action: "connectAgentClient", message: "Connected", level: "info" }));
	await expect(sheet).toHaveCount(0);
});

test("the apps on this Mac are one list: Connect, Copy Entry for a file with comments, and a menu once connected", async ({ page }) => {
	await openAgentsSettings(page, [
		{ id: "opencode", configured: false, icon: null },
		{ id: "vscode", configured: false, copyOnly: true, icon: null },
		{ id: "zed", configured: true, icon: null },
	]);
	const tile = (name: string) => page.locator(".agent-row").filter({ has: page.locator(".ui-list-row-title", { hasText: name }) });
	await expect(tile("OpenCode")).toContainText("On this Mac");
	await expect(tile("Zed")).toContainText("Connected");
	await expect(page.locator(".agent-row .ui-button.primary")).toHaveCount(0);
	await expect(page.getByText("Apps not on this Mac are not listed.")).toBeVisible();

	await tile("VS Code").getByRole("button", { name: "Copy Entry" }).click();
	expect((await sentCommands(page)).filter((command) => command.action === "copyAgentClientEntry").map((command) => command.payload)).toEqual([{ client: "vscode" }]);

	await tile("Zed").getByRole("button", { name: "More actions for Zed" }).click();
	await expect(page.getByRole("menuitem")).toHaveText(["Show What Lilo Added…", "Reveal Settings File", "Remove Lilo from Zed…"]);
	await page.getByRole("menuitem", { name: "Reveal Settings File" }).click();
	expect((await sentCommands(page)).filter((command) => command.action === "revealAgentClientConfig").map((command) => command.payload)).toEqual([{ client: "zed" }]);

	await tile("Zed").getByRole("button", { name: "More actions for Zed" }).click();
	await page.getByRole("menuitem", { name: "Show What Lilo Added…" }).click();
	expect((await sentCommands(page)).filter((command) => command.action === "previewAgentClient").map((command) => command.payload).at(-1)).toEqual({ client: "zed", remove: true });
	await page.evaluate((preview) => window.__lilo!.receive({ ...preview, client: "zed", remove: true, lines: [
		{ number: 3, removed: true, text: "    }," }, { number: 4, removed: true, text: '    "lilo": {' }, { number: 3, removed: false, text: "    }" },
	] }), PREVIEW);
	const sheet = page.locator('[data-modal="agent-config"]');
	await expect(sheet.getByRole("heading")).toHaveText("What Lilo Added to Zed");
	await expect(sheet.locator(".diff-line")).toHaveCount(2);
	await expect(sheet.getByRole("button")).toHaveText(["Done"]);
	await sheet.getByRole("button", { name: "Done" }).click();
	await expect(sheet).toHaveCount(0);
	expect((await sentCommands(page)).filter((command) => command.action === "removeAgentClient")).toHaveLength(0);
});

test("Claude Code's preview is the command, and a file Lilo cannot read blocks the write", async ({ page }) => {
	await openAgentsSettings(page, [{ id: "claudeCode", configured: false, icon: null }]);
	await page.locator(".agent-row").getByRole("button", { name: "Connect…" }).click();
	await page.evaluate((preview) => window.__lilo!.receive({ ...preview, command: "claude mcp add --scope user lilo -- /Applications/Lilo.app/Contents/MacOS/lilo-mcp", lines: [], path: "~/.claude.json" }), PREVIEW);
	const sheet = page.locator('[data-modal="agent-config"]');
	await expect(sheet.locator(".sheet-code")).toContainText("claude mcp add --scope user lilo --");
	await expect(sheet.getByRole("button", { name: /Add Lilo/ })).toBeEnabled();
	await page.keyboard.press("Escape");

	await page.locator(".agent-row").getByRole("button", { name: "Connect…" }).click();
	await page.evaluate((preview) => window.__lilo!.receive({ ...preview, lines: [], blocked: "Lilo could not read ~/.cursor/mcp.json" }), PREVIEW);
	await expect(sheet.getByRole("alert")).toContainText("could not read");
	await expect(sheet.getByRole("button", { name: /Add Lilo/ })).toBeDisabled();
	await expect(sheet.getByRole("button", { name: "Copy" })).toBeVisible();
});

test("a configured app can be repaired or removed through the same sheet", async ({ page }) => {
	await openAgentsSettings(page, [
		{ id: "claudeCode", configured: true, stale: false, icon: null },
		{ id: "codex", configured: true, stale: true, icon: null },
	]);
	const tile = (name: string) => page.locator(".agent-row").filter({ has: page.locator(".ui-list-row-title", { hasText: name }) });

	await expect(tile("Claude Code").locator("button:not(.ui-more-button)")).toHaveCount(0);
	await tile("Codex").getByRole("button", { name: "Repair" }).click();
	await page.evaluate((preview) => window.__lilo!.receive({ ...preview, client: "codex" }), PREVIEW);
	const sheet = page.locator('[data-modal="agent-config"]');
	await expect(sheet.getByRole("heading")).toHaveText("Repair Lilo in Codex");
	await page.keyboard.press("Escape");

	await tile("Claude Code").getByRole("button", { name: "More actions for Claude Code" }).click();
	await page.getByRole("menuitem", { name: "Remove Lilo from Claude Code…" }).click();
	expect((await sentCommands(page)).filter((command) => command.action === "previewAgentClient").map((command) => command.payload).at(-1))
		.toEqual({ client: "claudeCode", remove: true });
	await page.evaluate((preview) => window.__lilo!.receive({ ...preview, remove: true, lines: preview.lines.slice(2).map((line) => ({ ...line, removed: true })) }), PREVIEW);
	await expect(sheet.getByRole("heading")).toHaveText("Remove Lilo from Claude Code");
	await expect(sheet.locator(".diff-line:not(.removed)")).toHaveCount(0);
	await expect(sheet.getByRole("button", { name: "Copy" })).toHaveCount(0);

	await sheet.getByRole("button", { name: /Remove Lilo/ }).click();
	expect((await sentCommands(page)).filter((command) => command.action === "removeAgentClient").map((command) => command.payload))
		.toEqual([{ client: "claudeCode" }]);
	await page.evaluate(() => window.__lilo!.receive({ event: "settingsActionCompleted", action: "connectAgentClient", message: "Removed Lilo", level: "info" }));
	await expect(sheet).toHaveCount(0);
});

test("a settings group's heading is its small caps title alone and keeps its height in search results", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));

	const browser = page.locator(".ui-shell-frame").getByRole("region", { name: "Browser", exact: true });
	const heading = browser.getByRole("heading", { name: "Browser", exact: true });
	await expect(heading).toBeVisible();
	await expect(heading).toHaveCSS("text-transform", "uppercase");
	await expect(page.locator(".ui-shell-frame .ui-inset-list-icon")).toHaveCount(0);
	const titleHeight = () => page.locator(".ui-shell-frame .ui-inset-list-title").first().evaluate((el) => getComputedStyle(el).height);
	const inSection = await titleHeight();

	await page.getByRole("searchbox", { name: "Search settings" }).fill("download");
	await expect(page.locator(".ui-shell-frame .search-hit").first()).toBeVisible();
	expect(await titleHeight()).toBe(inSection);
});

test("the sleep modes write the switches' settings keys", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));
	await page.locator(".section-nav-button").filter({ hasText: "Terminal" }).click();

	const modes = page.getByRole("radiogroup", { name: "Keep the Mac awake during commands" });
	const lidGroup = page.getByRole("region", { name: "Lid closed", exact: true });
	const lastSettings = async (count: number) =>
		(await sentCommands(page)).filter((command) => command.action === "setSetting").slice(-count).map((command) => command.payload);
	await expect(modes.getByRole("radio", { name: "On" })).toBeChecked();
	await expect(lidGroup).toHaveCount(0);

	await modes.getByRole("radio", { name: "Lid closed too" }).click();
	expect(await lastSettings(2)).toEqual([{ key: "terminalPreventSleep", value: "true" }, { key: "terminalLidClosed", value: "true" }]);
	await expect(lidGroup).toBeVisible();
	await expect(lidGroup.locator(".ui-badge")).toHaveText("Not installed");

	// Off leaves the lid choice for next time, as turning the first switch off did.
	await modes.getByRole("radio", { name: "Off" }).click();
	expect(await lastSettings(1)).toEqual([{ key: "terminalPreventSleep", value: "false" }]);
	await expect(lidGroup).toHaveCount(0);
	await modes.getByRole("radio", { name: "Lid closed too" }).click();
	await expect(lidGroup).toBeVisible();

	await modes.getByRole("radio", { name: "On" }).click();
	expect(await lastSettings(2)).toEqual([{ key: "terminalPreventSleep", value: "true" }, { key: "terminalLidClosed", value: "false" }]);
	await expect(lidGroup).toHaveCount(0);
});

test("a build that cannot run the sleep helper offers no lid mode", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));
	await page.evaluate(() => window.__lilo!.receive({ event: "settingsLoaded", settings: { terminalLidClosed: "true" } }));
	await page.evaluate(() => window.__lilo!.receive({
		event: "keepAwakeChanged", helperStatus: "unsigned",
	}));
	await page.locator(".section-nav-button").filter({ hasText: "Terminal" }).click();

	const modes = page.getByRole("radiogroup", { name: "Keep the Mac awake during commands" });
	await expect(modes.getByRole("radio")).toHaveText(["Off", "On"]);
	await expect(modes.getByRole("radio", { name: "On" })).toBeChecked();
	await expect(page.getByRole("region", { name: "Lid closed", exact: true })).toHaveCount(0);
});

test("an always-allowed site's chip removes that site only", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));
	await page.evaluate(() => window.__lilo!.receive({
		event: "settingsLoaded",
		settings: { agentControlEnabled: "true", agentAlwaysAllowedSites: JSON.stringify(["github.com", "docs.google.com"]) },
	}));
	await page.locator(".section-nav-button").filter({ hasText: "Agents" }).click();

	const row = page.locator('[data-setting-id="agentAlwaysAllowed"]');
	await expect(row.locator(".ui-chip")).toHaveText(["github.com", "docs.google.com"]);
	await row.getByRole("button", { name: "Remove github.com" }).click();

	await expect(row.locator(".ui-chip")).toHaveText(["docs.google.com"]);
	const sent = (await sentCommands(page)).filter((command) => command.action === "setSetting");
	expect(sent.at(-1)?.payload).toEqual({ key: "agentAlwaysAllowedSites", value: JSON.stringify(["docs.google.com"]) });
});

test("each agent app shows its status line and at most one action", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));
	await page.evaluate(() => window.__lilo!.receive({ event: "settingsLoaded", settings: { agentControlEnabled: "true" } }));
	const icon = "data:image/gif;base64,R0lGODlhAQABAAAAACw=";
	await page.evaluate((icon) => window.__lilo!.receive({
		event: "agentClientsLoaded",
		clients: [
			{ id: "claudeCode", configured: true, icon },
			{ id: "codex", configured: false, icon },
			{ id: "claudeDesktop", configured: true, icon },
		],
		allowed: [
			{ name: "claude-code", displayName: "Claude Code", lastSeen: null, client: "claudeCode" },
			{ name: "my-agent", displayName: "My Agent", lastSeen: null, client: null },
		],
		permissions: {},
	}), icon);
	await page.evaluate(() => window.__lilo!.receive({
		event: "agentActivity", moods: {}, clients: [{ name: "claude-code", busy: false, actingTabIds: [], spaceIds: [] }], agentsSpaceIds: [], agentsProfileId: "", hiddenAgentsSpaceIds: [],
	}));
	await page.locator(".section-nav-button").filter({ hasText: "Agents" }).click();

	const row = (name: string) => page.locator(".agent-row, [data-setting-id='agentOther']").filter({ has: page.locator(".ui-list-row-title", { hasText: name }) });
	const expectRow = async (name: string, status: string | null, buttons: string[]) => {
		if (status) await expect(row(name).locator(".detail")).toHaveText(status);
		await expect(row(name).locator("button:not(.ui-more-button)")).toHaveText(buttons);
	};
	await expectRow("Claude Code", "Connected", []);
	await expectRow("Codex", "On this Mac", ["Connect…"]);
	await expectRow("Claude Desktop", "Connected", []);
	await expectRow("My Agent", "Allowed", []);
	await expectRow("Other agents", null, ["Copy Configuration"]);
	await expect(row("Claude Code")).toHaveAttribute("data-agent-status", "connected");

	await page.evaluate(() => window.__lilo!.receive({
		event: "agentActivity", moods: {}, clients: [{ name: "claude-code", busy: true, actingTabIds: [], spaceIds: [] }], agentsSpaceIds: [], agentsProfileId: "", hiddenAgentsSpaceIds: [],
	}));
	await expectRow("Claude Code", "Acting now", []);

	await row("My Agent").getByRole("button", { name: "More actions for My Agent" }).click();
	await page.getByRole("menuitem", { name: "Remove" }).click();
	const revoked = (await sentCommands(page)).filter((command) => command.action === "revokeAgentClient");
	expect(revoked.map((command) => command.payload)).toEqual([{ name: "my-agent" }]);
});

test("a connected app's Acts on pages row asks first, or acts on chosen sites or everywhere", async ({ page }) => {
	await openAgentsSettings(page, [
		{ id: "claudeCode", configured: true, icon: null },
		{ id: "codex", configured: false, icon: null },
	]);
	const permissionCommands = async () => (await sentCommands(page)).filter((command) => command.action === "setAgentClientPermission").map((command) => command.payload);
	const loaded = (permissions: Record<string, unknown>) => page.evaluate((permissions) => window.__lilo!.receive({
		event: "agentClientsLoaded", clients: [{ id: "claudeCode", configured: true, icon: null }, { id: "codex", configured: false, icon: null }], allowed: [], permissions,
	}), permissions);
	const acts = page.locator("[data-agent-permission]");
	await expect(acts).toHaveCount(1);
	await expect(acts).toHaveAttribute("data-agent-permission", "claudeCode");
	await expect(acts).toContainText("Asks first, as every agent does by default.");
	await expect(page.getByText("Signing in, paying, buying, deleting, publishing and sending data to another site always ask, for every agent.")).toBeVisible();
	await expect(page.locator(".agent-nested:not([data-agent-permission])")).toHaveCount(0);

	await acts.getByRole("combobox", { name: "How Claude Code acts on pages" }).selectOption("sites");
	expect((await permissionCommands()).at(-1)).toEqual({ key: "claudeCode", act: "sites", sites: [] });
	await loaded({ claudeCode: { act: "sites", sites: ["docs.example.org"] } });
	const sites = page.locator(".agent-nested:not([data-agent-permission])");
	await expect(sites.locator(".ui-chip")).toHaveText(["docs.example.org"]);

	await sites.getByRole("button", { name: "Add Site…" }).click();
	const field = sites.getByRole("textbox", { name: "Add a site Claude Code may act on without asking" });
	await expect(field).toBeFocused();
	await field.fill("not a site");
	await field.press("Enter");
	expect(await permissionCommands()).toHaveLength(1);
	await sites.getByRole("button", { name: "Add Site…" }).click();
	await field.fill("https://Shop.Example.com/cart");
	await field.press("Enter");
	expect((await permissionCommands()).at(-1)).toEqual({ key: "claudeCode", act: "sites", sites: ["docs.example.org", "shop.example.com"] });

	await sites.getByRole("button", { name: "Remove docs.example.org" }).click();
	expect((await permissionCommands()).at(-1)).toEqual({ key: "claudeCode", act: "sites", sites: [] });

	await loaded({ claudeCode: { act: "always", sites: [] } });
	await expect(acts).toContainText("Without asking, except for the actions listed under this list.");
	await expect(sites).toHaveCount(0);

	await page.evaluate(() => window.__lilo!.receive({ event: "settingsLoaded", settings: { agentControlEnabled: "true", agentAskBeforeActions: "false" } }));
	await expect(acts).toContainText("Questions are turned off for every agent");
	await expect(acts.getByRole("combobox", { name: "How Claude Code acts on pages" })).toBeDisabled();
	await expect(page.getByText("Questions are off: agents act without asking, sensitive actions included.")).toBeVisible();
	await expect(page.getByText("Signing in, paying, buying, deleting, publishing and sending data to another site always ask, for every agent.")).toHaveCount(0);
});

test("an agent Lilo has no app for gets its own Acts on pages row, by its name", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));
	await page.evaluate(() => window.__lilo!.receive({ event: "settingsLoaded", settings: { agentControlEnabled: "true" } }));
	await page.evaluate(() => window.__lilo!.receive({
		event: "agentClientsLoaded", clients: [], allowed: [{ name: "my-agent", displayName: "My Agent", lastSeen: null, client: null }], permissions: {},
	}));
	await page.locator(".section-nav-button").filter({ hasText: "Agents" }).click();

	await page.getByRole("combobox", { name: "How My Agent acts on pages" }).selectOption("always");
	const sent = (await sentCommands(page)).filter((command) => command.action === "setAgentClientPermission");
	expect(sent.map((command) => command.payload)).toEqual([{ key: "my-agent", act: "always", sites: [] }]);
});

test("content blocking nests what it blocks under its switch, then its lists", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));
	await page.evaluate(() => window.__lilo!.receive({
		event: "settingsLoaded", settings: { contentBlockerAllowlist: JSON.stringify(["lemonde.fr", "bbc.co.uk"]) },
	}));
	await page.locator(".section-nav-button").filter({ hasText: "Privacy" }).click();

	const frame = page.locator(".ui-shell-frame");
	const titles = frame.locator(".ui-inset-list-title");
	await expect(titles).toContainText(["Content blocking", "Lists and exceptions", "Site permissions"]);
	await expect(frame.getByRole("region", { name: "Content blocking" }).locator('[data-setting-id="blockerTrackers"]')).toBeVisible();
	const sites = frame.locator('[data-setting-id="blockerSites"] .ui-link-row');
	await expect(sites.locator(".ui-link-row-count")).toHaveText("2");
	await expect(sites).not.toContainText("lemonde.fr");

	await frame.locator('[data-setting-id="contentBlocker"]').locator(".ui-toggle").click();
	await expect(frame.locator('[data-setting-id="blockerTrackers"]')).toHaveCount(0);
	await expect(frame.locator('[data-setting-id="blockerSites"]')).toHaveCount(0);
});

test("seven clicks on the version row unlock Lilo's developer tools, once", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));
	const row = page.locator(".ui-list-row").filter({ has: page.getByRole("button", { name: "Check now" }) }).first();

	for (let click = 0; click < 6; click++) await row.locator(".ui-list-row-title").click();
	expect((await sentCommands(page)).filter((c) => c.action === "unlockDeveloperTools")).toHaveLength(0);
	await row.locator(".ui-list-row-title").click();
	await row.locator(".ui-list-row-title").click();

	expect((await sentCommands(page)).filter((c) => c.action === "unlockDeveloperTools")).toHaveLength(1);
	await expect(row).toContainText("developer tools are now in the Develop menu");
	const button = (await row.getByRole("button", { name: "Check now" }).boundingBox())!;
	expect(button.x, "the button sits beside the text, as on every row").toBeGreaterThan((await row.locator(".ui-list-row-title").boundingBox())!.x + 100);
});

const ACTIVITY_LOG = {
	event: "agentActionLog",
	clients: [
		{
			name: "Claude Code",
			calls: [
				{ time: "2026-01-02T03:04:09.000Z", tool: "form_input", host: "example.com", ok: false, code: "no_such_ref" },
				{ time: "2026-01-02T03:04:05.000Z", tool: "navigate", host: "example.org", ok: true, code: null },
			],
		},
		{ name: "Codex", calls: [{ time: "2026-01-02T03:03:00.000Z", tool: "tabs_context_mcp", host: null, ok: true, code: null }] },
	],
};

async function openAgentsActivity(page: Page, settings: Record<string, string>) {
	await bootChrome(page, initialWorld());
	await page.evaluate(() => window.__lilo!.receive({ event: "openSettings" }));
	await page.evaluate((settings) => window.__lilo!.receive({ event: "settingsLoaded", settings: { agentControlEnabled: "true", ...settings } }), settings);
	await page.locator(".section-nav-button").filter({ hasText: "Agents" }).click();
}

test("the activity list asks for the log once when it opens, shows each agent's calls, and Refresh asks again", async ({ page }) => {
	await openAgentsActivity(page, {});
	const asked = async () => (await sentCommands(page)).filter((command) => command.action === "getAgentActionLog").length;
	await expect.poll(asked).toBe(1);

	await page.evaluate((log) => window.__lilo!.receive(log), ACTIVITY_LOG);
	const activity = page.getByRole("region", { name: "Activity" });
	const claude = activity.getByRole("group", { name: "Claude Code" });
	await expect(claude.locator("li")).toHaveCount(2);
	await expect(claude.locator("li").first()).toContainText("form_input");
	await expect(claude.locator("li").first()).toContainText("example.com");
	await expect(claude.locator("li").first().locator(".badge")).toHaveText("Failed");
	await expect(claude.locator("li").last().locator(".badge")).toHaveCount(0);
	await expect(activity.getByRole("group", { name: "Codex" }).locator("li")).toHaveCount(1);
	expect(await asked()).toBe(1);

	await activity.getByRole("button", { name: "Refresh" }).click();
	await expect.poll(asked).toBe(2);
	await activity.getByRole("button", { name: "Open Action Log" }).click();
	expect((await sentCommands(page)).some((command) => command.action === "openAgentActionLog")).toBe(true);
});

test("an empty log says so, and a log that is off says so without reading anything", async ({ page }) => {
	await openAgentsActivity(page, {});
	await page.evaluate(() => window.__lilo!.receive({ event: "agentActionLog", clients: [] }));
	const activity = page.getByRole("region", { name: "Activity" });
	await expect(activity).toContainText("No calls recorded yet.");

	await page.evaluate(() => window.__lilo!.receive({ event: "settingsLoaded", settings: { agentControlEnabled: "true", agentActionLog: "false" } }));
	await expect(activity).toContainText("The action log is off");
	await expect(activity.getByRole("button", { name: "Refresh" })).toHaveCount(0);
	await expect(activity.getByRole("button", { name: "Open Action Log" })).toBeVisible();
	const before = (await sentCommands(page)).filter((command) => command.action === "getAgentActionLog").length;

	await expect(activity.getByRole("button")).toHaveCount(1);
	await page.evaluate(() => window.__lilo!.receive({ event: "settingsLoaded", settings: { agentControlEnabled: "true", agentActionLog: "true" } }));
	await expect.poll(async () => (await sentCommands(page)).filter((command) => command.action === "getAgentActionLog").length).toBe(before + 1);
});
