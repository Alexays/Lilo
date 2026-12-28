import assert from "node:assert/strict";
import test from "node:test";
import { freshStores, stubBridgeWindow } from "./testHarness";

type LiloWindow = {
	window: { __lilo?: { receive(msg: Record<string, unknown>): void } };
};

function receive(msg: Record<string, unknown>): void {
	(globalThis as unknown as LiloWindow).window.__lilo?.receive(msg);
}

async function loadDrawerStore() {
	const posted = stubBridgeWindow();
	const loadStore = await freshStores();
	const tabs = await loadStore("/src/stores/tabs.svelte.ts");
	const drawer = await loadStore("/src/stores/urlBarDrawer.svelte.ts");
	drawer.initUrlBarDrawerStore();
	return { posted, drawer, activeTabId: tabs.getActiveTabId() as string };
}

test("a site request outranks the Site drawer, which outranks the invite", async () => {
	const { drawer, activeTabId } = await loadDrawerStore();

	receive({ event: "defaultBrowserStatusLoaded", isDefault: false, shouldInvite: true });
	assert.equal(drawer.getActiveUrlBarDrawer()?.kind, "defaultBrowser");

	drawer.setSiteDrawerOpen(true);
	assert.equal(drawer.getActiveUrlBarDrawer()?.kind, "site");

	receive({ event: "permissionRequest", requestId: "r1", tabId: activeTabId, type: "camera", origin: "meet.example.com" });
	assert.equal(drawer.getActiveUrlBarDrawer()?.kind, "sitePermission");
});

test("a request for another tab waits until that tab is active", async () => {
	const { drawer } = await loadDrawerStore();

	receive({ event: "permissionRequest", requestId: "r1", tabId: "some-other-tab", type: "camera", origin: "a.example" });
	assert.equal(drawer.getActiveUrlBarDrawer(), null);
});

test("answering a request replies to the host and does not reopen the Site drawer", async () => {
	const { posted, drawer, activeTabId } = await loadDrawerStore();

	drawer.setSiteDrawerOpen(true);
	receive({ event: "permissionRequest", requestId: "r1", tabId: activeTabId, type: "microphone", origin: "a.example" });
	drawer.respondToPermissionRequest(drawer.getActiveUrlBarDrawer(), true);

	assert.deepEqual(posted.at(-1), { action: "permissionResponse", payload: { requestId: "r1", granted: true } });
	assert.equal(drawer.getActiveUrlBarDrawer(), null);
	assert.equal(drawer.isSiteDrawerOpen(), false);
});

test("a request the host closed leaves the queue", async () => {
	const { drawer, activeTabId } = await loadDrawerStore();

	receive({ event: "permissionRequest", requestId: "r1", tabId: activeTabId, type: "camera", origin: "a.example" });
	receive({ event: "permissionRequestClosed", requestId: "r1" });
	assert.equal(drawer.getActiveUrlBarDrawer(), null);
});

test("a stored allowlist that is not a list allows no site", async () => {
	const { drawer } = await loadDrawerStore();

	receive({ event: "settingsLoaded", settings: { contentBlockerAllowlist: "{}" } });

	assert.equal(drawer.isBlockerAllowlisted("example.com"), false);
});

test("the blocked pop-up drawer gives way to a site request and to the Site drawer", async () => {
	const { drawer, activeTabId } = await loadDrawerStore();

	drawer.setPopupBlockedDrawerOpen(true);
	assert.equal(drawer.getActiveUrlBarDrawer()?.kind, "popupBlocked");

	receive({ event: "permissionRequest", requestId: "r1", tabId: activeTabId, type: "camera", origin: "a.example" });
	assert.equal(drawer.getActiveUrlBarDrawer()?.kind, "sitePermission");
	receive({ event: "permissionRequestClosed", requestId: "r1" });
	assert.equal(drawer.getActiveUrlBarDrawer()?.kind, "popupBlocked");

	drawer.setSiteDrawerOpen(true);
	assert.equal(drawer.getActiveUrlBarDrawer()?.kind, "site");
	assert.equal(drawer.isPopupBlockedDrawerOpen(), false);
});

test("an agent's action question shows ahead of an extension's prompt, which waits for its answer", async () => {
	const { drawer } = await loadDrawerStore();

	receive({
		event: "extensionPermissionRequested", requestId: "e1", extensionId: "ext", extensionName: "Ext", permissions: ["tabs"], origins: [], type: "permissions",
	});
	receive({
		event: "agentControlRequested", requestId: "a1", clientName: "Agent", executable: "", profileName: "",
		action: { kind: "click", label: "Place order", site: "shop.example.com", tab: "Shop" },
	});
	const asked = drawer.getActiveUrlBarDrawer();
	assert.equal(asked?.kind, "agentControl");

	drawer.respondToPermissionRequest(asked, false);
	assert.equal(drawer.getActiveUrlBarDrawer()?.kind, "extensionPermission", "the extension's prompt is next, not lost");
});

test("open url surface tracking stays balanced across overlapping surfaces and idempotent cleanup", async () => {
	const { drawer } = await loadDrawerStore();
	assert.equal(drawer.hasOpenUrlSurface(), false);

	const releaseDetails = drawer.trackOpenUrlSurface();
	assert.equal(drawer.hasOpenUrlSurface(), true);
	const releaseDrawer = drawer.trackOpenUrlSurface();
	assert.equal(drawer.hasOpenUrlSurface(), true);

	releaseDetails();
	releaseDetails();
	assert.equal(drawer.hasOpenUrlSurface(), true, "duplicate cleanup must not decrement the other surface");

	releaseDrawer();
	assert.equal(drawer.hasOpenUrlSurface(), false);
});
