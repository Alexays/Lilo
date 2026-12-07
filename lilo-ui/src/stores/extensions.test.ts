import assert from "node:assert/strict";
import test from "node:test";
import { freshStores, stubBridgeWindow } from "./testHarness";

test("a private space shows only the extensions allowed there", async () => {
	stubBridgeWindow();
	const loadStore = await freshStores();
	const spaces = await loadStore("/src/stores/spaces.svelte.ts");
	const extensions = await loadStore("/src/stores/extensions.svelte.ts");
	extensions.initExtensionStore();
	const space = (id: string, isPrivate: boolean) => ({
		id, name: id, icon: "S", color: "#5865f2", profileId: "profile", isPrivate, sortOrder: isPrivate ? 1 : 0,
	});
	spaces.applySpaceInitialState({
		activeSpaceId: "home", activeTabId: "", sidebarWidth: 0, sidebarVisible: true,
		spaces: [space("home", false), space("private", true)], tabs: [], treeItems: [],
	});
	(globalThis as unknown as { window: { __lilo: { receive(msg: Record<string, unknown>): void } } }).window.__lilo.receive({
		event: "extensionsChanged",
		ids: ["blocked", "allowed"],
		extensions: [{ id: "blocked", isEnabled: true }, { id: "allowed", isEnabled: true, allowsPrivateAccess: true }],
	});
	const shown = () => extensions.getEnabledExtensions().map((e: { id: string }) => e.id);

	assert.deepEqual(shown(), ["blocked", "allowed"]);
	spaces.applySpaceInitialState({
		activeSpaceId: "private", activeTabId: "", sidebarWidth: 0, sidebarVisible: true,
		spaces: [space("home", false), space("private", true)], tabs: [], treeItems: [],
	});
	assert.deepEqual(shown(), ["allowed"]);

	// Rows built for a space keep that space's filter until the rows of the space shown arrive.
	const receive = (globalThis as unknown as { window: { __lilo: { receive(msg: Record<string, unknown>): void } } }).window.__lilo.receive;
	receive({ event: "extensionsChanged", ids: ["blocked", "allowed"], extensions: [], spaceId: "home" });
	assert.deepEqual(shown(), ["blocked", "allowed"]);
	receive({ event: "extensionsChanged", ids: ["blocked", "allowed"], extensions: [], spaceId: "private" });
	assert.deepEqual(shown(), ["allowed"]);

	// A space's state brings its rows: they take its filter with it.
	receive({
		event: "browserStateChanged", changedSpaceId: "home", states: [],
		extensions: { ids: ["blocked", "allowed"], extensions: [], spaceId: "home" },
	});
	assert.deepEqual(shown(), ["blocked", "allowed"]);
});

test("a refused shortcut names what holds its keys until the next try", async () => {
	stubBridgeWindow();
	const loadStore = await freshStores();
	const extensions = await loadStore("/src/stores/extensions.svelte.ts");
	extensions.initExtensionStore();
	const receive = (msg: Record<string, unknown>) =>
		(globalThis as unknown as { window: { __lilo: { receive(msg: Record<string, unknown>): void } } }).window.__lilo.receive(msg);

	extensions.setCommandShortcut("ext", "run", "y", 1 << 20);
	receive({ event: "extensionActionCompleted", id: "ext", action: "shortcut", success: false, error: "Other" });
	assert.equal(extensions.getShortcutConflict("ext", "run"), "Other");
	assert.equal(extensions.getShortcutConflict("ext", "open"), "");

	extensions.setCommandShortcut("ext", "run", "u", 1 << 20);
	assert.equal(extensions.getShortcutConflict("ext", "run"), "");
	receive({ event: "extensionActionCompleted", id: "ext", action: "shortcut", success: true });
	assert.equal(extensions.getShortcutConflict("ext", "run"), "");
});

test("a store install keeps how it ended until the next attempt", async () => {
	stubBridgeWindow();
	const loadStore = await freshStores();
	const extensions = await loadStore("/src/stores/extensions.svelte.ts");
	extensions.initExtensionStore();
	const settle = (success: boolean, error?: string) =>
		(globalThis as unknown as { window: { __lilo: { receive(msg: Record<string, unknown>): void } } }).window.__lilo.receive({
			event: "extensionActionCompleted", id: "ext", action: "install", success, ...(error ? { error } : {}),
		});

	extensions.installStoreExtension("ext");
	assert.equal(extensions.isExtensionInstalling("ext"), true);
	assert.equal(extensions.getInstallOutcome("ext"), undefined);
	settle(false);
	assert.equal(extensions.isExtensionInstalling("ext"), false);
	assert.equal(extensions.getInstallOutcome("ext"), "cancelled");

	extensions.installStoreExtension("ext");
	assert.equal(extensions.getInstallOutcome("ext"), undefined);
	settle(false, "Failed to download extension: HTTP 404");
	assert.equal(extensions.getInstallOutcome("ext"), "failed");

	extensions.installStoreExtension("ext");
	settle(true);
	assert.equal(extensions.getInstallOutcome("ext"), "installed");
});
