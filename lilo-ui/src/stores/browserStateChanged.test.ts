import assert from "node:assert/strict";
import test from "node:test";
import type {
	BridgeBrowserStateChangedPayload,
	BridgeInitialStatePayload,
	BridgeTabFolderSnapshot,
} from "../lib/bridge/protocol";
import { tab, treeItem } from "./testFixtures";
import { freshStores, stubBridgeWindow } from "./testHarness";

function folder(id: string, spaceId: string): BridgeTabFolderSnapshot {
	return {
		id,
		spaceId,
		name: id,
		color: "#5865f2",
		isCollapsed: false,
	};
}

test("browserStateChanged applies tabs folders active ids and treeItems atomically", async () => {
	stubBridgeWindow();
	const loadStore = await freshStores();

	const { applySpaceInitialState } = await loadStore("/src/stores/spaces.svelte.ts");
	const { getActiveTabId, getTabs, initTabStore } =
		await loadStore("/src/stores/tabs.svelte.ts");
	const { getRootItems } = await loadStore("/src/stores/folders.svelte.ts");
	const { applySidebarFolderInitialState, applySidebarTabInitialState } =
		await loadStore("/src/stores/sidebar.svelte.ts");

	const sourceSpaceId = "source-space";
	const targetSpaceId = "target-space";
	const initialState = {
		activeSpaceId: sourceSpaceId,
		activeTabId: "source-tab",
		sidebarWidth: 0,
		sidebarVisible: true,
		spaces: [
			{
				id: sourceSpaceId,
				name: "Source",
				icon: "S",
				color: "#5865f2",
				profileId: "profile",
				isPrivate: false,
				sortOrder: 0,
			},
			{
				id: targetSpaceId,
				name: "Target",
				icon: "T",
				color: "#5865f2",
				profileId: "profile",
				isPrivate: false,
				sortOrder: 1,
			},
		],
		tabs: [tab("source-tab", sourceSpaceId)],
		folders: [],
		treeItems: [treeItem("source-tab", sourceSpaceId, 0)],
	} satisfies BridgeInitialStatePayload;
	applySpaceInitialState(initialState);
	applySidebarTabInitialState(initialState);
	applySidebarFolderInitialState(initialState);
	initTabStore();

	const payload = {
		event: "browserStateChanged",
		changedSpaceId: targetSpaceId,
		states: [
			{
				spaceId: sourceSpaceId,
				activeTabId: "source-tab",
				tabs: [tab("source-tab", sourceSpaceId)],
				folders: [],
				treeItems: [treeItem("source-tab", sourceSpaceId, 0)],
			},
			{
				spaceId: targetSpaceId,
				activeTabId: "moving-tab",
				tabs: [
					tab("moving-tab", targetSpaceId, { groupId: "target-folder" }),
					tab("other-tab", targetSpaceId),
				],
				folders: [folder("target-folder", targetSpaceId)],
				treeItems: [
					treeItem("target-folder", targetSpaceId, 0, "unpinned", "folder"),
					treeItem("moving-tab", targetSpaceId, 0, "unpinned", "tab", "target-folder"),
					treeItem("other-tab", targetSpaceId, 1),
				],
			},
		],
	} satisfies BridgeBrowserStateChangedPayload & { event: "browserStateChanged" };

	(
		globalThis as {
			window: {
				__lilo?: {
					receive(msg: Record<string, unknown>): void;
				};
			};
		}
	).window.__lilo?.receive(payload);

	assert.deepEqual(
		getTabs(sourceSpaceId).map((item: { id: string }) => item.id),
		["source-tab"],
	);
	assert.deepEqual(
		getTabs(targetSpaceId).map((item: { id: string }) => item.id),
		["moving-tab", "other-tab"],
	);
	assert.equal(getActiveTabId(targetSpaceId), "moving-tab");
	assert.deepEqual(getRootItems(targetSpaceId, false), [
		{ kind: "folder", id: "target-folder" },
		{ kind: "tab", id: "other-tab" },
	]);
});

test("switching to a space whose active tab is blank opens the command bar", async () => {
	stubBridgeWindow();
	(globalThis as { document?: unknown }).document ??= {
		addEventListener() {},
		removeEventListener() {},
		hidden: false,
	};

	const loadStore = await freshStores();

	const { applySpaceInitialState, initSpaceStore } =
		await loadStore("/src/stores/spaces.svelte.ts");
	const { initTabStore } = await loadStore("/src/stores/tabs.svelte.ts");
	const { applySidebarTabInitialState } = await loadStore("/src/stores/sidebar.svelte.ts");
	const { initCommandBarStore, isCommandBarOpen } =
		await loadStore("/src/stores/commandBar.svelte.ts");

	const sourceSpaceId = "source-space";
	const targetSpaceId = "target-space";
	const initialState = {
		activeSpaceId: sourceSpaceId,
		activeTabId: "source-tab",
		sidebarWidth: 0,
		sidebarVisible: true,
		spaces: [
			{
				id: sourceSpaceId,
				name: "Source",
				icon: "S",
				color: "#5865f2",
				profileId: "profile",
				isPrivate: false,
				sortOrder: 0,
			},
			{
				id: targetSpaceId,
				name: "Target",
				icon: "T",
				color: "#5865f2",
				profileId: "profile",
				isPrivate: false,
				sortOrder: 1,
			},
		],
		tabs: [tab("source-tab", sourceSpaceId)],
		folders: [],
		treeItems: [],
	} satisfies BridgeInitialStatePayload;
	applySpaceInitialState(initialState);
	applySidebarTabInitialState(initialState);
	initTabStore();
	initSpaceStore();
	initCommandBarStore();

	const blankTab = {
		...tab("blank-tab", targetSpaceId),
		url: "",
		title: "New Tab",
	};
	const payload = {
		event: "browserStateChanged",
		changedSpaceId: targetSpaceId,
		transitionId: "transition",
		states: [
			{
				spaceId: targetSpaceId,
				activeTabId: blankTab.id,
				tabs: [blankTab],
				folders: [],
				treeItems: [],
			},
		],
	} satisfies BridgeBrowserStateChangedPayload & { event: "browserStateChanged" };

	(
		globalThis as {
			window: {
				__lilo?: {
					receive(msg: Record<string, unknown>): void;
				};
			};
		}
	).window.__lilo?.receive(payload);

	assert.equal(isCommandBarOpen(), true);
});

test("native browserStateChanged without a pending transition activates the changed space", async () => {
	stubBridgeWindow();
	const loadStore = await freshStores();

	const { applySpaceInitialState, getActiveSpaceId, initSpaceStore } =
		await loadStore("/src/stores/spaces.svelte.ts");

	const sourceSpaceId = "source-space";
	const targetSpaceId = "private-space";
	applySpaceInitialState({
		activeSpaceId: sourceSpaceId,
		activeTabId: "source-tab",
		sidebarWidth: 0,
		sidebarVisible: true,
		spaces: [
			{
				id: sourceSpaceId,
				name: "Source",
				icon: "S",
				color: "#5865f2",
				profileId: "profile",
				isPrivate: false,
				sortOrder: 0,
			},
			{
				id: targetSpaceId,
				name: "Private",
				icon: "🔒",
				color: "#3f4656",
				profileId: "profile",
				isPrivate: true,
				sortOrder: 1,
			},
		],
		tabs: [tab("source-tab", sourceSpaceId)],
		folders: [],
		treeItems: [],
	} satisfies BridgeInitialStatePayload);
	initSpaceStore();

	const payload = {
		event: "browserStateChanged",
		changedSpaceId: targetSpaceId,
		profileId: "profile",
		states: [
			{
				spaceId: targetSpaceId,
				activeTabId: "",
				tabs: [],
				folders: [],
				treeItems: [],
			},
		],
	} satisfies BridgeBrowserStateChangedPayload & { event: "browserStateChanged" };

	(
		globalThis as {
			window: {
				__lilo?: {
					receive(msg: Record<string, unknown>): void;
				};
			};
		}
	).window.__lilo?.receive(payload);

	assert.equal(getActiveSpaceId(), targetSpaceId);
});

test("native browserStateChanged without a pending transition aligns the pager", async () => {
	stubBridgeWindow();
	(globalThis as { requestAnimationFrame?: unknown }).requestAnimationFrame = (
		callback: FrameRequestCallback,
	) => {
		callback(0);
		return 1;
	};
	(globalThis as { cancelAnimationFrame?: unknown }).cancelAnimationFrame = () => {};
	(globalThis as { ResizeObserver?: unknown }).ResizeObserver = class {
		observe() {}
		disconnect() {}
	};

	const loadStore = await freshStores();

	const { applySpaceInitialState, initSpaceStore } =
		await loadStore("/src/stores/spaces.svelte.ts");
	const { initPagerStore, setSpacePagerElement } =
		await loadStore("/src/stores/pager.svelte.ts");

	const sourceSpaceId = "source-space";
	const targetSpaceId = "private-space";
	applySpaceInitialState({
		activeSpaceId: sourceSpaceId,
		activeTabId: "source-tab",
		sidebarWidth: 0,
		sidebarVisible: true,
		spaces: [
			{
				id: sourceSpaceId,
				name: "Source",
				icon: "S",
				color: "#5865f2",
				profileId: "profile",
				isPrivate: false,
				sortOrder: 0,
			},
			{
				id: targetSpaceId,
				name: "Private",
				icon: "🔒",
				color: "#3f4656",
				profileId: "profile",
				isPrivate: true,
				sortOrder: 1,
			},
		],
		tabs: [tab("source-tab", sourceSpaceId)],
		folders: [],
		treeItems: [],
	} satisfies BridgeInitialStatePayload);
	initSpaceStore();
	initPagerStore();

	const pagerElement = {
		clientWidth: 320,
		scrollLeft: 0,
		addEventListener() {},
		removeEventListener() {},
		scrollTo({ left }: { left: number }) {
			this.scrollLeft = left;
		},
	};
	setSpacePagerElement(pagerElement as unknown as HTMLDivElement);

	const payload = {
		event: "browserStateChanged",
		changedSpaceId: targetSpaceId,
		profileId: "profile",
		states: [
			{
				spaceId: targetSpaceId,
				activeTabId: "",
				tabs: [],
				folders: [],
				treeItems: [],
			},
		],
	} satisfies BridgeBrowserStateChangedPayload & { event: "browserStateChanged" };

	(
		globalThis as {
			window: {
				__lilo?: {
					receive(msg: Record<string, unknown>): void;
				};
			};
		}
	).window.__lilo?.receive(payload);

	assert.equal(pagerElement.scrollLeft, 320);
});

test("a space created and shown in one frame gets the pager once its page is laid out", async () => {
	stubBridgeWindow();
	const frames: FrameRequestCallback[] = [];
	(globalThis as { requestAnimationFrame?: unknown }).requestAnimationFrame = (
		callback: FrameRequestCallback,
	) => frames.push(callback);
	(globalThis as { cancelAnimationFrame?: unknown }).cancelAnimationFrame = () => {};
	const resized: (() => void)[] = [];
	(globalThis as { ResizeObserver?: unknown }).ResizeObserver = class {
		constructor(callback: () => void) {
			resized.push(callback);
		}
		observe() {}
		disconnect() {}
	};

	const loadStore = await freshStores();
	const { applySpaceInitialState, initSpaceStore } =
		await loadStore("/src/stores/spaces.svelte.ts");
	const { initPagerStore, setSpacePagerElement } =
		await loadStore("/src/stores/pager.svelte.ts");

	const space = (id: string, sortOrder: number, isPrivate = false) => ({
		id,
		name: id,
		icon: "S",
		color: "#5865f2",
		profileId: "profile",
		isPrivate,
		sortOrder,
	});
	applySpaceInitialState({
		activeSpaceId: "home",
		activeTabId: "",
		sidebarWidth: 0,
		sidebarVisible: true,
		spaces: [space("home", 0), space("work", 1)],
		tabs: [],
		folders: [],
		treeItems: [],
	} satisfies BridgeInitialStatePayload);
	initSpaceStore();
	initPagerStore();

	// A scroll track clamps to the pages it has laid out, and the new space's page only comes
	// with the next render.
	let laidOutPages = 2;
	let left = 0;
	const pagerElement = {
		clientWidth: 320,
		get scrollLeft() {
			return left;
		},
		set scrollLeft(value: number) {
			left = Math.min(value, (laidOutPages - 1) * 320);
		},
		firstElementChild: {},
		addEventListener() {},
		removeEventListener() {},
		scrollTo({ left }: { left: number }) {
			this.scrollLeft = left;
		},
	};
	setSpacePagerElement(pagerElement as unknown as HTMLDivElement);
	frames.splice(0);

	const { receive } = (globalThis as { window: { __lilo: { receive(msg: unknown): void } } }).window.__lilo;
	receive({ event: "spaceCreated", ...space("private", 2, true) });
	receive({
		event: "browserStateChanged",
		changedSpaceId: "private",
		profileId: "profile",
		states: [{ spaceId: "private", activeTabId: "", tabs: [], folders: [], treeItems: [] }],
	});
	// The page laid out widens the slider.
	laidOutPages = 3;
	for (const callback of resized) callback();

	assert.equal(pagerElement.scrollLeft, 640);
});

test("native browserStateChanged during a user swipe does not snap the pager early", async () => {
	const postedMessages: Array<{ action: string; payload: Record<string, unknown> }> = [];
	(globalThis as { window?: unknown }).window = {
		__liloBootstrapEvents: [],
		webkit: {
			messageHandlers: {
				lilo: {
					postMessage(message: { action: string; payload: Record<string, unknown> }) {
						postedMessages.push(message);
					},
				},
			},
		},
	};
	(globalThis as { requestAnimationFrame?: unknown }).requestAnimationFrame = (
		callback: FrameRequestCallback,
	) => {
		callback(0);
		return 1;
	};
	(globalThis as { cancelAnimationFrame?: unknown }).cancelAnimationFrame = () => {};
	(globalThis as { ResizeObserver?: unknown }).ResizeObserver = class {
		observe() {}
		disconnect() {}
	};
	(globalThis as { document?: unknown }).document = {
		documentElement: {
			classList: {
				contains() {
					return false;
				},
			},
		},
	};

	const loadStore = await freshStores();

	const { applySpaceInitialState, getPendingSpaceTransition, initSpaceStore } =
		await loadStore("/src/stores/spaces.svelte.ts");
	const { getSpacePagerVirtualIndex, initPagerStore, setSpacePagerElement } =
		await loadStore("/src/stores/pager.svelte.ts");

	const sourceSpaceId = "source-space";
	const targetSpaceId = "target-space";
	applySpaceInitialState({
		activeSpaceId: sourceSpaceId,
		activeTabId: "source-tab",
		sidebarWidth: 0,
		sidebarVisible: true,
		spaces: [
			{
				id: sourceSpaceId,
				name: "Source",
				icon: "S",
				color: "#5865f2",
				profileId: "profile",
				isPrivate: false,
				sortOrder: 0,
			},
			{
				id: targetSpaceId,
				name: "Target",
				icon: "T",
				color: "#3f4656",
				profileId: "profile",
				isPrivate: false,
				sortOrder: 1,
			},
		],
		tabs: [tab("source-tab", sourceSpaceId)],
		folders: [],
		treeItems: [],
	} satisfies BridgeInitialStatePayload);
	initSpaceStore();
	initPagerStore();

	const listeners = new Map<string, EventListener>();
	const pagerElement = {
		clientWidth: 320,
		scrollLeft: 0,
		onscrollend: null,
		addEventListener(type: string, listener: EventListener) {
			listeners.set(type, listener);
		},
		removeEventListener() {},
		scrollTo({ left }: { left: number }) {
			this.scrollLeft = left;
		},
	};
	setSpacePagerElement(pagerElement as unknown as HTMLDivElement);

	pagerElement.scrollLeft = 170;
	listeners.get("scroll")?.(new Event("scroll"));

	// The neighbour the swipe moves towards readies its tab; past the middle the host switches to it.
	assert.deepEqual(
		postedMessages.map((message) => `${message.action}:${String(message.payload?.id ?? "")}`),
		[`prepareSpaceSwitch:${targetSpaceId}`, `switchSpace:${targetSpaceId}`],
	);
	assert.equal(getPendingSpaceTransition()?.targetId, targetSpaceId);
	const transitionId = String(getPendingSpaceTransition()?.transitionId ?? "");
	assert.equal(postedMessages.at(-1)?.payload.transitionId, transitionId);

	const payload = {
		event: "browserStateChanged",
		changedSpaceId: targetSpaceId,
		transitionId,
		states: [
			{
				spaceId: targetSpaceId,
				activeTabId: "",
				tabs: [],
				folders: [],
				treeItems: [],
			},
		],
	} satisfies BridgeBrowserStateChangedPayload & { event: "browserStateChanged" };

	(
		globalThis as {
			window: {
				__lilo?: {
					receive(msg: Record<string, unknown>): void;
				};
			};
		}
	).window.__lilo?.receive(payload);

	assert.equal(pagerElement.scrollLeft, 170);
	assert.equal(getSpacePagerVirtualIndex().toFixed(3), "0.531");
});

// One space holding tab "a", and the bridge's receive.
async function bootOneSpace() {
	stubBridgeWindow();
	const loadStore = await freshStores();
	const { applySpaceInitialState } = await loadStore("/src/stores/spaces.svelte.ts");
	const { getTabs, initTabStore } = await loadStore("/src/stores/tabs.svelte.ts");
	const { applySidebarTabInitialState, faviconOf } = await loadStore("/src/stores/sidebar.svelte.ts");
	const spaceId = "space";
	const initialState = {
		activeSpaceId: spaceId,
		activeTabId: "a",
		sidebarWidth: 0,
		sidebarVisible: true,
		spaces: [
			{ id: spaceId, name: "Space", icon: "S", color: "#5865f2", profileId: "profile", isPrivate: false, sortOrder: 0 },
		],
		tabs: [tab("a", spaceId)],
		treeItems: [treeItem("a", spaceId, 0)],
	} satisfies BridgeInitialStatePayload;
	applySpaceInitialState(initialState);
	applySidebarTabInitialState(initialState);
	initTabStore();
	const receive = (msg: Record<string, unknown>) =>
		(globalThis as { window: { __lilo?: { receive(msg: Record<string, unknown>): void } } }).window.__lilo?.receive(msg);
	// What lilo-core sends of a tab: its durable fields only.
	const fullState = (fields: Record<string, unknown> = {}, favicons?: Record<string, string>) =>
		receive({
			event: "browserStateChanged",
			changedSpaceId: spaceId,
			states: [
				{
					spaceId,
					activeTabId: "a",
					tabs: [{ id: "a", spaceId, url: "https://www.example.com/a", title: "A", ...fields }],
					folders: [],
					treeItems: [treeItem("a", spaceId, 0)],
				},
			],
			favicons,
		});
	const update = (fields: Record<string, unknown>) =>
		receive({ event: "browserStatePatch", operations: [{ kind: "tabUpdated", spaceId, tab: { id: "a", ...fields } }] });
	const tabA = () => getTabs(spaceId).find((t: { id: string }) => t.id === "a");
	return { receive, fullState, update, tabA, faviconOf };
}

test("a full state keeps the app's runtime fields and takes the page's from lilo-core", async () => {
	const { fullState, update, tabA } = await bootOneSpace();
	update({ isLoading: true, progress: 0.3, isAudioPlaying: true });
	fullState({ title: "Renamed" });
	assert.equal(tabA().title, "Renamed");
	assert.equal(tabA().isAudioPlaying, true);
	assert.equal(tabA().isLoading, false, "lilo-core's state carries the page's loading, here none");
});

test("a closed tab loses its runtime fields", async () => {
	const { fullState, update, tabA } = await bootOneSpace();
	update({ isLoading: true, isAudioPlaying: true });
	update({ isClosed: true });
	assert.equal(tabA().isLoading, false);
	assert.equal(tabA().isAudioPlaying, false);
	fullState();
	assert.equal(tabA().isLoading, false, "a reopened tab starts without the closed page's state");
});

test("the initial state's icons show at once", async () => {
	stubBridgeWindow();
	const loadStore = await freshStores();
	const { applySidebarTabInitialState, faviconOf } = await loadStore("/src/stores/sidebar.svelte.ts");
	applySidebarTabInitialState({
		activeSpaceId: "space",
		activeTabId: "a",
		spaces: [{ id: "space", name: "Space", icon: "S", color: "#5865f2", profileId: "profile", isPrivate: false, sortOrder: 0 }],
		tabs: [tab("a", "space")],
		favicons: { "example.com": "data:image/png;base64,QQ==" },
	});
	assert.equal(faviconOf({ url: "https://www.example.com/a" }), "data:image/png;base64,QQ==");
});

test("a tab's icon comes from the window's icons by site", async () => {
	const { receive, fullState, tabA, faviconOf } = await bootOneSpace();
	fullState({}, { "example.com": "data:image/png;base64,QQ==" });
	assert.equal(faviconOf(tabA()), "data:image/png;base64,QQ==");
	fullState();
	assert.equal(faviconOf(tabA()), "data:image/png;base64,QQ==", "a state without the icon keeps the one held");
	// A changed icon alone comes as a patch of no operation, held even when the patch is out of order.
	receive({ event: "browserStatePatch", stateSeq: 9, operations: [], favicons: { "example.com": "data:image/png;base64,Qg==" } });
	assert.equal(faviconOf(tabA()), "data:image/png;base64,Qg==");
});

// Two Spaces, "home" shown, under a pager whose smooth scrollTo only records its target: the test moves it.
async function bootClickedPager({ reducedMotion = false } = {}) {
	const posted = stubBridgeWindow();
	(globalThis as { document?: unknown }).document = {
		documentElement: { classList: { contains: () => false } },
	};
	(globalThis as { window: { matchMedia?: unknown } }).window.matchMedia = () => ({ matches: reducedMotion });
	const frames: FrameRequestCallback[] = [];
	(globalThis as { requestAnimationFrame?: unknown }).requestAnimationFrame = (
		callback: FrameRequestCallback,
	) => frames.push(callback);
	(globalThis as { cancelAnimationFrame?: unknown }).cancelAnimationFrame = () => {};
	(globalThis as { ResizeObserver?: unknown }).ResizeObserver = class {
		observe() {}
		disconnect() {}
	};
	const runFrames = () => {
		for (let frame = 0; frame < 10 && frames.length > 0; frame++) {
			for (const callback of frames.splice(0)) callback(0);
		}
	};

	const loadStore = await freshStores();
	const { applySpaceInitialState, initSpaceStore } =
		await loadStore("/src/stores/spaces.svelte.ts");
	const { initPagerStore, setSpacePagerElement, switchSpaceAnimated } =
		await loadStore("/src/stores/pager.svelte.ts");

	const space = (id: string, sortOrder: number) => ({
		id,
		name: id,
		icon: "S",
		color: "#5865f2",
		profileId: "profile",
		isPrivate: false,
		sortOrder,
	});
	applySpaceInitialState({
		activeSpaceId: "home",
		activeTabId: "",
		sidebarWidth: 0,
		sidebarVisible: true,
		spaces: [space("home", 0), space("work", 1)],
		tabs: [],
		folders: [],
		treeItems: [],
	} satisfies BridgeInitialStatePayload);
	initSpaceStore();
	initPagerStore();

	// A smooth scrollTo starts the scroll; the frames below move it.
	const listeners = new Map<string, EventListener>();
	const smoothScrolls: number[] = [];
	const pagerElement = {
		clientWidth: 320,
		scrollLeft: 0,
		onscrollend: null,
		addEventListener(type: string, listener: EventListener) {
			listeners.set(type, listener);
		},
		removeEventListener() {},
		scrollTo({ left, behavior }: ScrollToOptions) {
			if (behavior === "smooth") smoothScrolls.push(left ?? 0);
			else this.scrollLeft = left ?? 0;
		},
	};
	setSpacePagerElement(pagerElement as unknown as HTMLDivElement);
	runFrames();

	const scroll = (left: number) => {
		pagerElement.scrollLeft = left;
		listeners.get("scroll")?.(new Event("scroll"));
		runFrames();
	};
	const settle = (left: number) => {
		pagerElement.scrollLeft = left;
		listeners.get("scrollend")?.(new Event("scrollend"));
		runFrames();
	};
	return { posted, pagerElement, smoothScrolls, scroll, settle, runFrames, switchSpaceAnimated };
}

test("the host's answer to a clicked space lets the pager's smooth scroll finish", async () => {
	const { posted, pagerElement, smoothScrolls, scroll, settle, runFrames, switchSpaceAnimated } = await bootClickedPager();
	switchSpaceAnimated("work");
	assert.deepEqual(smoothScrolls, [320]);
	scroll(200);
	const switchMessage = posted.find((message) => message.action === "switchSpace");
	assert.equal(switchMessage?.payload.id, "work");

	const receive = (globalThis as { window: { __lilo: { receive(msg: unknown): void } } })
		.window.__lilo.receive;
	receive({
		event: "browserStateChanged",
		changedSpaceId: "work",
		transitionId: String(switchMessage?.payload.transitionId),
		states: [{ spaceId: "work", activeTabId: "", tabs: [], folders: [], treeItems: [] }],
	});
	runFrames();
	assert.equal(pagerElement.scrollLeft, 200, "the answer cut the smooth scroll short");

	// Once the scroll ends a few pixels short, the pager is set on the page exactly.
	settle(318);
	assert.equal(pagerElement.scrollLeft, 320);
});

test("a clicked space readies its tab as the slide starts and switches halfway", async () => {
	const { posted, scroll, switchSpaceAnimated } = await bootClickedPager();
	const sent = () => posted.map((message) => `${message.action}:${String(message.payload?.id ?? "")}`);
	switchSpaceAnimated("work");
	assert.deepEqual(sent(), ["prepareSpaceSwitch:work"]);
	scroll(159);
	assert.deepEqual(sent(), ["prepareSpaceSwitch:work"]);
	scroll(160);
	assert.deepEqual(sent(), ["prepareSpaceSwitch:work", "switchSpace:work"]);
});

test("a clicked space's slide coming back lets its readied tab go", async () => {
	const { posted, scroll, settle, switchSpaceAnimated } = await bootClickedPager();
	switchSpaceAnimated("work");
	scroll(100);
	settle(0);
	assert.deepEqual(
		posted.map((message) => `${message.action}:${String(message.payload?.id ?? "")}`),
		["prepareSpaceSwitch:work", "prepareSpaceSwitch:"],
	);
});

test("with reduced motion a clicked space switches at once, nothing readied", async () => {
	const { posted, switchSpaceAnimated } = await bootClickedPager({ reducedMotion: true });
	switchSpaceAnimated("work");
	assert.deepEqual(posted.map((message) => message.action), ["switchSpace"]);
});
