import assert from "node:assert/strict";
import test from "node:test";
import type { BridgeInitialStatePayload } from "../lib/bridge/protocol";
import { tab } from "./testFixtures";
import { freshStores, stubBridgeWindow } from "./testHarness";

class FakeElement {
	constructor(private readonly match: FakeElement | null = null) {}
	closest(): FakeElement | null {
		return this.match;
	}
}

async function setup() {
	const sent = stubBridgeWindow();
	const loadStore = await freshStores();
	const spaces = await loadStore("/src/stores/spaces.svelte.ts");
	const sidebar = await loadStore("/src/stores/sidebar.svelte.ts");
	const tabs = await loadStore("/src/stores/tabs.svelte.ts");
	const selection = await loadStore("/src/stores/tabSelection.svelte.ts");
	const initial = {
		activeSpaceId: "s1",
		activeTabId: "t1",
		sidebarWidth: 0,
		sidebarVisible: true,
		spaces: [{ id: "s1", name: "Home", icon: "🏠", color: "#5865f2", profileId: "p1", isPrivate: false, sortOrder: 0 }],
		profiles: [{ id: "p1", name: "Personal", isDefault: true }],
		tabs: [tab("t1", "s1", { title: "One", url: "https://one.example/" }), tab("t2", "s1", { title: "Two", url: "https://two.example/" })],
		treeItems: [],
	} as unknown as BridgeInitialStatePayload;
	spaces.applySpaceInitialState(initial);
	sidebar.applySidebarInitialState(initial);
	const switches = () => sent.filter((m) => m.action === "switchTab").map((m) => m.payload.id);
	return { tabs, selection, switches };
}

test("activateTabOnMouseDown switches inactive tabs on primary press and collapses multi-selection", async () => {
	const { tabs, selection, switches } = await setup();
	const origElement = globalThis.Element;
	(globalThis as unknown as { Element: typeof FakeElement }).Element = FakeElement;
	try {
		selection.toggleTabSelection("t1");
		assert.equal(selection.isTabSelected("t1"), true);

		const row = new FakeElement(null);
		const activated = tabs.activateTabOnMouseDown(
			{ button: 0, metaKey: false, ctrlKey: false, shiftKey: false, altKey: false, target: row, currentTarget: row } as unknown as MouseEvent,
			"t2",
			false,
		);
		assert.equal(activated, true);
		assert.deepEqual(switches(), ["t2"]);
		assert.equal(selection.isTabSelected("t1"), false);
		assert.equal(tabs.consumeMouseDownActivation("t1"), false);
		assert.equal(tabs.consumeMouseDownActivation("t2"), true);
		assert.equal(tabs.consumeMouseDownActivation("t2"), false);
	} finally {
		(globalThis as unknown as { Element: typeof Element }).Element = origElement;
	}
});

test("activateTabOnMouseDown ignores active tabs, modifiers, non-primary buttons, and nested controls", async () => {
	const { tabs, switches } = await setup();
	const origElement = globalThis.Element;
	(globalThis as unknown as { Element: typeof FakeElement }).Element = FakeElement;
	try {
		const row = new FakeElement(null);
		const nestedButton = new FakeElement(null);
		const childHit = new FakeElement(nestedButton);
		const makeEvent = (overrides: Record<string, unknown> = {}) =>
			({ button: 0, metaKey: false, ctrlKey: false, shiftKey: false, altKey: false, target: row, currentTarget: row, ...overrides }) as unknown as MouseEvent;

		assert.equal(tabs.activateTabOnMouseDown(makeEvent(), "t2", true), false);
		assert.equal(tabs.activateTabOnMouseDown(makeEvent({ button: 1 }), "t2", false), false);
		assert.equal(tabs.activateTabOnMouseDown(makeEvent({ button: 2 }), "t2", false), false);
		assert.equal(tabs.activateTabOnMouseDown(makeEvent({ metaKey: true }), "t2", false), false);
		assert.equal(tabs.activateTabOnMouseDown(makeEvent({ shiftKey: true }), "t2", false), false);
		assert.equal(tabs.activateTabOnMouseDown(makeEvent({ ctrlKey: true }), "t2", false), false);
		assert.equal(tabs.activateTabOnMouseDown(makeEvent({ altKey: true }), "t2", false), false);
		assert.equal(tabs.activateTabOnMouseDown(makeEvent({ target: childHit, currentTarget: row }), "t2", false), false);
		assert.deepEqual(switches(), []);

		// When currentTarget itself is the button (e.g. StripTab's main button), activation proceeds.
		const selfButton = new FakeElement(null);
		const selfHit = new FakeElement(selfButton);
		assert.equal(tabs.activateTabOnMouseDown(makeEvent({ target: selfHit, currentTarget: selfButton }), "t2", false), true);
		assert.deepEqual(switches(), ["t2"]);
	} finally {
		(globalThis as unknown as { Element: typeof Element }).Element = origElement;
	}
});
