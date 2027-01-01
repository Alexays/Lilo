import assert from "node:assert/strict";
import test from "node:test";
import { flushSync } from "svelte";
import type { BridgeInitialStatePayload } from "../lib/bridge/protocol";
import { tab } from "./testFixtures";
import { freshStores, stubBridgeWindow } from "./testHarness";

const spaceId = "space";

async function setup(activeTab = tab("page-tab", spaceId, { url: "https://example.com/" })) {
	const posted = stubBridgeWindow({ document: true });
	const loadStore = await freshStores();
	const tabsModule = await loadStore("/src/stores/tabs.svelte.ts");
	const sidebarModule = await loadStore("/src/stores/sidebar.svelte.ts");
	const spacesModule = await loadStore("/src/stores/spaces.svelte.ts");
	const commandBar = await loadStore("/src/stores/commandBar.svelte.ts");
	const onboarding = await loadStore("/src/stores/onboarding.svelte.ts");
	const migration = await loadStore("/src/stores/webkitMigration.svelte.ts");
	tabsModule.initTabStore();
	commandBar.initCommandBarStore();
	onboarding.initOnboardingStore();

	const initial = {
		activeSpaceId: spaceId,
		activeTabId: activeTab.id,
		sidebarWidth: 0,
		sidebarVisible: true,
		spaces: [{ id: spaceId, name: "Space", icon: "S", color: "#5865f2", profileId: "profile", isPrivate: false, sortOrder: 0 }],
		tabs: [activeTab],
		treeItems: [],
	} as unknown as BridgeInitialStatePayload;
	spacesModule.applySpaceInitialState(initial);
	sidebarModule.applySidebarTabInitialState(initial);

	const receive = (globalThis as { window: { __lilo?: { receive(msg: Record<string, unknown>): void } } }).window.__lilo!.receive;
	return { posted, onboarding, migration, commandBar, receive };
}

test("fresh install starts full onboarding, not migration", async () => {
	const { onboarding, receive } = await setup();
	receive({ event: "onboardingState", show: true, step: 0, usage: "browse", highRefreshDisplay: true, webkitMigration: false, webkitMigrationProfiles: 0 });
	flushSync();

	assert.equal(onboarding.getOnboarding().visible, true);
	assert.equal(onboarding.getOnboarding().mode, "full");
});

test("already migrated launch stays silent", async () => {
	const { onboarding, receive } = await setup();
	receive({ event: "onboardingState", show: false, step: 0, usage: "browse", highRefreshDisplay: true, webkitMigration: false, webkitMigrationProfiles: 0 });
	flushSync();

	assert.equal(onboarding.getOnboarding().visible, false);
});

test("upgrade from WebKit opens migration sheet, runs once, and closes on done", async () => {
	const { posted, onboarding, migration, receive } = await setup();
	receive({ event: "onboardingState", show: false, step: 0, usage: "browse", highRefreshDisplay: true, webkitMigration: true, webkitMigrationProfiles: 3 });
	flushSync();

	assert.equal(onboarding.getOnboarding().visible, true);
	assert.equal(onboarding.getOnboarding().mode, "migration");
	assert.equal(onboarding.getOnboarding().migrationProfiles, 3);
	assert.equal(migration.getMigrationState().running, false);
	assert.equal(migration.getMigrationState().error, null);

	posted.length = 0;
	migration.runWebkitMigration();
	// Duplicate clicks while running are ignored.
	migration.runWebkitMigration();
	flushSync();

	assert.equal(migration.getMigrationState().running, true);
	assert.deepEqual(posted.map((entry) => entry.action), ["runWebkitMigration"]);

	receive({ event: "webkitMigrationResult", status: "done" });
	flushSync();

	assert.equal(migration.getMigrationState().running, false);
	assert.equal(migration.getMigrationState().error, null);
	assert.equal(onboarding.getOnboarding().visible, false);
});

test("Keychain denial keeps sheet open with inline error, supports retry and continue without cookies", async () => {
	const { posted, onboarding, migration, receive } = await setup();
	receive({ event: "onboardingState", show: false, step: 0, usage: "browse", highRefreshDisplay: true, webkitMigration: true, webkitMigrationProfiles: 2 });
	flushSync();

	posted.length = 0;
	migration.runWebkitMigration();
	receive({ event: "webkitMigrationResult", status: "denied", error: "User canceled" });
	flushSync();

	assert.equal(onboarding.getOnboarding().visible, true);
	assert.equal(migration.getMigrationState().running, false);
	assert.equal(migration.getMigrationState().error, "denied");

	// Retry clears the error and sends runWebkitMigration again.
	migration.runWebkitMigration();
	flushSync();
	assert.equal(migration.getMigrationState().running, true);
	assert.equal(migration.getMigrationState().error, null);

	receive({ event: "webkitMigrationResult", status: "error", error: "io error" });
	flushSync();
	assert.equal(migration.getMigrationState().error, "error");
	assert.equal(onboarding.getOnboarding().visible, true);

	// Continuing without cookies sends skipWebkitMigration and closes when done.
	migration.skipWebkitMigration();
	flushSync();
	assert.deepEqual(posted.map((entry) => entry.action), [
		"runWebkitMigration",
		"runWebkitMigration",
		"skipWebkitMigration",
	]);

	receive({ event: "webkitMigrationResult", status: "done" });
	flushSync();
	assert.equal(onboarding.getOnboarding().visible, false);
});
