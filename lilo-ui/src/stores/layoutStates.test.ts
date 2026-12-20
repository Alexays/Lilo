import assert from "node:assert/strict";
import test from "node:test";
import { freshStores, stubBridgeWindow } from "./testHarness";

const edges = ["left", "right", "top", "bottom"] as const;
const placements = ["page", "tabs", "hidden"] as const;

async function boot() {
	stubBridgeWindow({ document: true });
	const dataset: Record<string, string> = {};
	Object.assign(document, { documentElement: { dataset, classList: { contains: () => false } } });
	const load = await freshStores();
	const ui = await load("/src/stores/ui.svelte.ts");
	const tabs = await load("/src/stores/tabLayout.svelte.ts");
	ui.initUIStore();
	tabs.initTabLayoutStore();
	const receive = (msg: Record<string, unknown>) => window.__lilo!.receive(msg);
	return { dataset, ui, tabs, receive };
}

test("all 192 layout states agree after bootstrap and each single control change", async () => {
	const { dataset, ui, tabs, receive } = await boot();
	const states = edges.flatMap(tabPosition => placements.flatMap(addressPlacement =>
		Array.from({ length: 16 }, (_, bits) => ({
			tabPosition, addressPlacement, sidebarVisible: !!(bits & 1), sidebarRail: !!(bits & 2),
			toolbarVisible: !!(bits & 4), isFullscreen: !!(bits & 8),
		}))));
	type State = (typeof states)[number];
	function check(s: State, trace: string) {
		const fixedRow = ["bottom", "right"].includes(s.tabPosition);
		const address = !fixedRow && !s.toolbarVisible && s.addressPlacement === "page" ? "hidden" : s.addressPlacement;
		assert.deepEqual({
			edge: dataset.tabPosition, address: dataset.address, preference: tabs.getAddressPlacement(),
			toolbar: tabs.isPageToolbarShown(), lights: ui.areTrafficLightsVisible(),
			hidden: "tabsHidden" in dataset, rail: "sidebarRail" in dataset,
		}, {
			edge: s.tabPosition, address, preference: s.addressPlacement,
			toolbar: fixedRow ? s.sidebarVisible : address === "page", lights: !s.isFullscreen,
			hidden: !s.sidebarVisible, rail: s.sidebarRail,
		}, trace);
	}
	for (const source of states) {
		const reset = () => {
			ui.applyUIInitialState(source);
			tabs.applyTabLayoutInitialState(source);
		};
		reset();
		check(source, JSON.stringify(source));
		for (const target of states) {
			const changes = (Object.keys(source) as (keyof State)[]).filter(key => source[key] !== target[key]);
			if (changes.length !== 1) continue;
			reset();
			switch (changes[0]) {
				case "tabPosition":
				case "addressPlacement":
					receive({ event: "tabLayoutChanged", position: target.tabPosition, address: target.addressPlacement });
					break;
				case "sidebarVisible": receive({ event: "sidebarVisibilityChanged", visible: target.sidebarVisible }); break;
				case "toolbarVisible": receive({ event: "toolbarVisibilityChanged", visible: target.toolbarVisible }); break;
				case "isFullscreen": receive({ event: "windowFullscreenChanged", isFullscreen: target.isFullscreen }); break;
				case "sidebarRail": ui.setSidebarRail(target.sidebarRail); break;
			}
			check(target, JSON.stringify({ source, target }));
		}
	}
});

test("a delayed view transition cannot restore an obsolete edge after a newer command", async () => {
	const { dataset, tabs, receive } = await boot();
	const pending: (() => Promise<void>)[] = [];
	Object.assign(document, {
		querySelector: () => null,
		startViewTransition(update: () => Promise<void>) {
			const finished = new Promise<void>(resolve => pending.push(async () => { await update(); resolve(); }));
			return { finished, skipTransition() {} };
		},
	});
	const move = (position: string) => receive({ event: "tabLayoutChanged", position, address: "tabs" });
	for (const start of edges) {
		for (const first of edges) {
			if (first === start) continue;
			for (const last of edges) {
				tabs.applyTabLayoutInitialState({ tabPosition: start });
				await pending.pop()?.();
				move(first);
				move(last);
				while (pending.length) await pending.pop()!();
				assert.equal(dataset.tabPosition, last, JSON.stringify({ start, first, last }));
			}
		}
	}
});

test("a finished morph writes the new edge exactly once, including a skipped callback", async () => {
	const { dataset, tabs, receive } = await boot();
	let writes = 0;
	Object.defineProperty(document.documentElement, "dataset", { value: new Proxy(dataset, {
		set(target, key, value) {
			if (key === "tabPosition") writes++;
			return Reflect.set(target, key, value);
		},
	}) });
	tabs.applyTabLayoutInitialState({ tabPosition: "left" });
	for (const [position, skip] of [["top", false], ["right", true]] as const) {
		Object.assign(document, {
			querySelector: () => null,
			startViewTransition: (update: () => Promise<void>) => ({
				finished: skip ? Promise.resolve() : update(),
				skipTransition() {},
			}),
		});
		writes = 0;
		receive({ event: "tabLayoutChanged", position, address: "tabs" });
		await new Promise(resolve => setTimeout(resolve, 0));
		assert.equal(dataset.tabPosition, position);
		assert.equal(writes, 1, position);
	}
});
