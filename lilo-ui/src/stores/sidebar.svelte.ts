import {
	on,
	postMessage,
	type BridgeBrowserStatePatchPayload,
	type BridgeBrowserStateChangedPayload,
	type BridgeInitialStatePayload,
	type BridgeTabUpdatedPayload,
} from "../lib/bridge";
import type {
	BridgeSidebarChangedPayload,
	BridgeSidebarTreeItemSnapshot,
	BridgeSpaceBrowserStatePayload,
	BridgeTabFolderSnapshot,
	BridgeTabSnapshot,
} from "../lib/bridge/protocol";
import { coerceTabFolderSnapshot } from "../lib/bridge/coerce";
import { coerceTabPatch, coerceTabSnapshot, PAGE_TAB_KEYS, RUNTIME_TAB_KEYS } from "../lib/bridge/tabProtocol.gen";
import { SvelteMap } from "svelte/reactivity";
import { siteOf } from "../lib/url";
import { removeTabsFromState, resolveActiveTabId } from "./tabState";
import {
	computeSidebarView,
	viewWithUpdatedTabs,
	type SidebarView,
} from "./sidebarView";

// Tabs, folders and treeItems of a space live in one record written by one set of bridge listeners, so they never
// disagree; `tabs.svelte.ts` and `folders.svelte.ts` are facades over it.

interface SpaceSidebarState {
	tabs: BridgeTabSnapshot[];
	activeTabId: string;
	hydrated: boolean;
	folders: BridgeTabFolderSnapshot[];
	treeItems: BridgeSidebarTreeItemSnapshot[];
	view: SidebarView;
}

const EMPTY_SPACE_STATE: SpaceSidebarState = {
	tabs: [],
	activeTabId: "",
	hydrated: false,
	folders: [],
	treeItems: [],
	view: computeSidebarView([], [], []),
};

// Each space has its own signal. Keep the snapshots and indexes inside it unproxied.
const bySpace = new SvelteMap<string, SpaceSidebarState>();

export function getSpaceSidebar(spaceId?: string): SpaceSidebarState {
	return spaceId ? (bySpace.get(spaceId) ?? EMPTY_SPACE_STATE) : EMPTY_SPACE_STATE;
}

export function getSidebarsBySpace(): ReadonlyMap<string, SpaceSidebarState> {
	return bySpace;
}

// --- runtime fields and favicons ---

// The app's runtime fields by tab id. lilo-core's states never carry them, so a state that rebuilds a tab merges them
// back: a tab loading before a full state is still loading after it.
const runtimeById = new Map<string, Partial<BridgeTabSnapshot>>();
const TAB_DEFAULTS = coerceTabSnapshot({ id: "" });

function withRuntime(tab: BridgeTabSnapshot): BridgeTabSnapshot {
	const runtime = runtimeById.get(tab.id);
	return runtime ? Object.assign(tab, runtime) : tab;
}

function keepRuntime(id: string, fields: Partial<BridgeTabSnapshot>): void {
	for (const key of Object.keys(fields) as (keyof BridgeTabSnapshot)[]) {
		if (!RUNTIME_TAB_KEYS.has(key) || PAGE_TAB_KEYS.has(key)) continue;
		const held = runtimeById.get(id) ?? {};
		(held as Record<string, unknown>)[key] = fields[key];
		runtimeById.set(id, held);
	}
}

/** A closed tab has no page: its runtime fields go back to their defaults. */
function dropRuntime(tab: BridgeTabSnapshot): BridgeTabSnapshot {
	runtimeById.delete(tab.id);
	const reset: Record<string, unknown> = { ...tab };
	for (const key of RUNTIME_TAB_KEYS) reset[key] = TAB_DEFAULTS[key];
	return reset as unknown as BridgeTabSnapshot;
}

// The icons this window holds, by site: each crosses the bridge once, beside the first state or patch showing it.
const faviconsBySite = new SvelteMap<string, string>();

function holdFavicons(favicons: Record<string, string> | undefined): void {
	for (const site in favicons) faviconsBySite.set(site, favicons[site]);
}

export const faviconForSite = (site: string): string | undefined => faviconsBySite.get(site);

/** The icon of a tab's site, when the window holds one. */
export function faviconOf(tab: { url?: string } | undefined): string | undefined {
	return tab?.url ? faviconForSite(siteOf(tab.url)) : undefined;
}

// --- post-apply notification ---

export interface SidebarAppliedEvent {
	spaceId: string;
	activeTabId: string;
	activeTab?: BridgeTabSnapshot;
	closedTabIds: string[];
	isFullReplace: boolean;
}

type SidebarAppliedListener = (event: SidebarAppliedEvent) => void;
const appliedListeners = new Set<SidebarAppliedListener>();

export function onSidebarApplied(listener: SidebarAppliedListener): () => void {
	appliedListeners.add(listener);
	return () => appliedListeners.delete(listener);
}

function notifyApplied(
	spaceId: string,
	options: { closedTabIds?: string[]; isFullReplace?: boolean } = {},
): void {
	if (!spaceId || appliedListeners.size === 0) return;
	const state = getSpaceSidebar(spaceId);
	const event: SidebarAppliedEvent = {
		spaceId,
		activeTabId: state.activeTabId,
		activeTab: openTab(state.view, state.activeTabId),
		closedTabIds: options.closedTabIds ?? [],
		isFullReplace: options.isFullReplace ?? false,
	};
	for (const listener of appliedListeners) listener(event);
}

// --- writers ---

const sameViewFlags = (a: BridgeTabSnapshot, b: BridgeTabSnapshot): boolean =>
	a.isPinned === b.isPinned &&
	a.isBookmarked === b.isBookmarked &&
	a.isClosed === b.isClosed;

const sameValue = (a: unknown, b: unknown): boolean =>
	Object.is(a, b) ||
	(typeof a === "object" && a !== null && typeof b === "object" && b !== null && JSON.stringify(a) === JSON.stringify(b));

const sameRecord = (a: object, b: object): boolean => {
	const keys = Object.keys(b);
	return keys.length === Object.keys(a).length && keys.every((k) => sameValue((a as Record<string, unknown>)[k], (b as Record<string, unknown>)[k]));
};

function openTab(view: SidebarView, id: string): BridgeTabSnapshot | undefined {
	const tab = view.tabsById.get(id);
	return id && !tab?.isClosed ? tab : undefined;
}

// sidebarChanged patches the host sent before a click reached it still name the old tab: the
// click's target holds until a patch confirms it or this passes, then the host's latest wins.
const OPTIMISTIC_ACTIVATION_HOLD_MS = 500;

let heldActivation: {
	spaceId: string;
	tabId: string;
	hostActiveTabId: string | null;
	timer: ReturnType<typeof setTimeout>;
} | null = null;

function releaseHeldActivation(): void {
	const held = heldActivation;
	heldActivation = null;
	if (!held || held.hostActiveTabId === null) return;
	const current = getSpaceSidebar(held.spaceId);
	const activeTabId = openTab(current.view, held.hostActiveTabId)?.id ?? "";
	if (activeTabId === current.activeTabId) return;
	bySpace.set(held.spaceId, { ...current, activeTabId });
	notifyApplied(held.spaceId);
}

// Closed favorites need the host to reopen them before the highlight moves.
export function optimisticallyActivateTab(spaceId: string, tabId: string): boolean {
	const current = getSpaceSidebar(spaceId);
	const tab = current.view.tabsById.get(tabId);
	if (!tab || current.activeTabId === tabId) return false;
	if (tab.isClosed) return true;
	bySpace.set(spaceId, { ...current, activeTabId: tabId });
	if (heldActivation) clearTimeout(heldActivation.timer);
	heldActivation = {
		spaceId, tabId, hostActiveTabId: null,
		timer: setTimeout(releaseHeldActivation, OPTIMISTIC_ACTIVATION_HOLD_MS),
	};
	notifyApplied(spaceId);
	return true;
}

// The tab the host names active, unless a click's activation still holds: the host's pick is kept
// for its release, and a confirmation (or the held tab going) ends the hold.
function holdActivation(spaceId: string, view: SidebarView, id: string, fallback = ""): string {
	const hostActiveTabId = openTab(view, id)?.id ?? openTab(view, fallback)?.id ?? "";
	const held = heldActivation?.spaceId === spaceId ? heldActivation : null;
	if (!held) return hostActiveTabId;
	if (hostActiveTabId === held.tabId || !openTab(view, held.tabId)) {
		clearTimeout(held.timer);
		heldActivation = null;
		return hostActiveTabId;
	}
	held.hostActiveTabId = hostActiveTabId;
	return held.tabId;
}

function ensureSpaceSidebar(spaceId?: string): void {
	if (spaceId && !bySpace.has(spaceId)) bySpace.set(spaceId, EMPTY_SPACE_STATE);
}

// --- initial-state appliers (split mirrors init.ts's applier ordering: tabs first, folders second) ---

type TabInitialStatePayload = Pick<
	BridgeInitialStatePayload,
	"activeSpaceId" | "activeTabId" | "spaces" | "tabs" | "favicons"
>;

/** Applies tabs, folders and treeItems of initialState in one pass, building SidebarView once. */
export function applySidebarInitialState(
	data: TabInitialStatePayload & Partial<Pick<BridgeInitialStatePayload, "folders" | "treeItems">>,
): void {
	const activeSpaceId = data.activeSpaceId || "";
	holdFavicons(data.favicons);
	bySpace.clear();
	for (const space of data.spaces || []) ensureSpaceSidebar(space.id);

	if (activeSpaceId) {
		const tabs = data.tabs.map(coerceTabSnapshot);
		const folders = (data.folders || []).map(coerceTabFolderSnapshot);
		const treeItems = data.treeItems || [];
		bySpace.set(activeSpaceId, {
			tabs,
			activeTabId: resolveActiveTabId(tabs, data.activeTabId || ""),
			hydrated: true,
			folders,
			treeItems,
			view: computeSidebarView(tabs, folders, treeItems),
		});
	}
}

export const applySidebarTabInitialState = (data: TabInitialStatePayload): void =>
	applySidebarInitialState({ ...data, folders: [], treeItems: [] });

export function applySidebarFolderInitialState(
	data: BridgeInitialStatePayload,
): void {
	const activeSpaceId = data.activeSpaceId || "";
	for (const space of data.spaces || []) {
		if (!space.id) continue;
		const current = getSpaceSidebar(space.id);
		const folders =
			space.id === activeSpaceId
				? (data.folders || []).map(coerceTabFolderSnapshot)
				: [];
		const treeItems = space.id === activeSpaceId ? data.treeItems || [] : [];
		if (
			folders.length === 0 &&
			treeItems.length === 0 &&
			current.folders.length === 0 &&
			current.treeItems.length === 0
		) {
			ensureSpaceSidebar(space.id);
			continue;
		}
		bySpace.set(space.id, {
			...current,
			folders,
			treeItems,
			view: computeSidebarView(current.tabs, folders, treeItems),
		});
	}
}

// --- state-seq gap detection and resync ---

// `null` until a stamped message arrives. `resyncPending` and RESYNC_THROTTLE_MS keep a burst of out-of-order
// patches after one lost message to a single requestBrowserStateSync.
const RESYNC_THROTTLE_MS = 250;
let lastStateSeq: number | null = null;
let resyncPending = false;
let lastResyncRequestAt = 0;

/** Latches `resyncPending` so a burst posts once; a call after RESYNC_THROTTLE_MS re-posts, self-healing when the
 *  full-state response itself was lost.
 */
function requestResync(): void {
	const t = Date.now();
	if (resyncPending && t - lastResyncRequestAt < RESYNC_THROTTLE_MS) return;
	resyncPending = true;
	lastResyncRequestAt = t;
	postMessage("requestBrowserStateSync", {});
}

// Per-space hydration-pending set: decoupled from the global gap-recovery latch so that a
// non-hydrated-space resync does not discard valid contiguous patches for other (hydrated) spaces.
const pendingHydrationSpaces = new Set<string>();

/** Asks the host, once, for the full state of a Space the chrome does not hold yet. */
export function requestSpaceState(spaceId: string): void {
	if (getSpaceSidebar(spaceId).hydrated || pendingHydrationSpaces.has(spaceId)) return;
	pendingHydrationSpaces.add(spaceId);
	postMessage("requestBrowserStateSync", { spaceId });
}

// --- bridge event application ---

function applyBrowserStateChanged(data: BridgeBrowserStateChangedPayload): void {
	// Full state is always authoritative: accept regardless of seq, then reset tracking so
	// the next contiguous patch after this full state applies normally.
	lastStateSeq = data.stateSeq ?? null;
	resyncPending = false;
	lastResyncRequestAt = 0;
	holdFavicons(data.favicons);
	for (const state of data.states || []) {
		if (state.spaceId) replaceSpaceFromFullState(state);
	}
	if (data.changedSpaceId) {
		notifyApplied(data.changedSpaceId, { isFullReplace: true });
	}
}

function replaceSpaceFromFullState(state: BridgeSpaceBrowserStatePayload): void {
	const spaceId = state.spaceId;
	pendingHydrationSpaces.delete(spaceId);
	const previousById = bySpace.get(spaceId)?.view.tabsById;
	const tabs = state.tabs.map((raw) => {
		const tab = withRuntime(coerceTabSnapshot(raw));
		// A space switch resends every tab: keeping the unchanged ones' identity spares their rows.
		const previous = previousById?.get(tab.id);
		return previous && sameRecord(previous, tab) ? previous : tab;
	});
	const tabIds = new Set(tabs.map((tab) => tab.id));

	// Tabs adopted by this space leave their previous space (cross-space moves). Only spaces
	// that actually lose a tab are rewritten, so unrelated spaces' readers stay untouched.
	for (const [currentSpaceId, current] of bySpace) {
		if (currentSpaceId === spaceId) continue;
		const removed = removeTabsFromState(current, tabIds);
		if (removed === current) continue;
		bySpace.set(currentSpaceId, {
			...current,
			tabs: removed.tabs,
			activeTabId: removed.activeTabId,
			view: computeSidebarView(
				removed.tabs,
				current.folders,
				current.treeItems,
			),
		});
	}

	const existing = bySpace.get(spaceId);
	const folders = (state.folders || []).map(coerceTabFolderSnapshot);
	const treeItems = state.treeItems || [];
	// A space switch resends a state the store usually holds already: keeping the record (or its
	// view when only the selection moved) spares every sidebar reader.
	const unchanged = existing?.hydrated &&
		tabs.length === existing.tabs.length &&
		tabs.every((tab, index) => tab === existing.tabs[index]) &&
		treeItems.length === existing.treeItems.length &&
		treeItems.every((item, index) => {
			const held = existing.treeItems[index];
			return (
				item.itemId === held.itemId &&
				item.kind === held.kind &&
				item.section === held.section &&
				item.sortOrder === held.sortOrder &&
				(item.parentFolderId ?? null) === (held.parentFolderId ?? null)
			);
		}) &&
		folders.length === existing.folders.length &&
		folders.every((folder, index) => sameRecord(folder, existing.folders[index]));
	const view = unchanged ? existing.view : computeSidebarView(tabs, folders, treeItems);
	const activeTabId = holdActivation(spaceId, view, state.activeTabId, existing?.activeTabId);
	if (!unchanged) bySpace.set(spaceId, { tabs, activeTabId, hydrated: true, folders, treeItems, view });
	else if (activeTabId !== existing.activeTabId) bySpace.set(spaceId, { ...existing, activeTabId });
}

function applyBrowserStatePatch(data: BridgeBrowserStatePatchPayload): void {
	const { stateSeq } = data;
	// The core counts these icons as held whether or not the patch applies.
	holdFavicons(data.favicons);

	// A seq that is not the immediate successor means a lost delivery: discard the patch and request a resync.
	if (stateSeq !== undefined) {
		if (resyncPending || (lastStateSeq !== null && stateSeq !== lastStateSeq + 1)) {
			requestResync();
			return;
		}
		lastStateSeq = stateSeq;
	}

	// The host's activeTabId names the tab as the whole patch leaves it, a closed bookmark it reopens included: the
	// tabs' fields land before it is resolved. The host sends no fields for a tab the patch upserts.
	const operations = data.operations || [];
	let pending: PendingTabUpdates | undefined;
	for (const operation of operations) {
		if (operation.kind === "tabUpdated") applyTabUpdated(operation, pending ??= new Map());
	}
	if (pending) flushTabUpdates(pending);
	for (const operation of operations) if (operation.kind === "sidebarChanged") applySidebarChanged(operation, pending);
}

// Consume each replacement at its old position, then append new IDs in patch order.
function applyUpserts<T>(
	existing: T[],
	removed: string[] | undefined,
	upserts: Map<string, T> | undefined,
	key: (item: T) => string,
): T[] {
	if (!removed?.length && !upserts?.size) return existing;
	const removedIds = new Set(removed);
	const next: T[] = [];
	for (const item of existing) {
		const id = key(item);
		if (!removedIds.has(id)) next.push(upserts?.get(id) ?? item);
		upserts?.delete(id);
	}
	if (upserts) for (const item of upserts.values()) next.push(item);
	return next;
}

function applySidebarChanged(data: BridgeSidebarChangedPayload, updates?: PendingTabUpdates): void {
	const { spaceId } = data;
	if (!spaceId) return;
	const current = getSpaceSidebar(spaceId);
	// A diff against a non-hydrated space omits tabs missing here: resync this space only, so other spaces'
	// contiguous patches still apply and the global gap-recovery latch stays untouched.
	if (!current.hydrated) {
		requestSpaceState(spaceId);
		return;
	}

	const closedTabIds = data.removedTabIds ? [...new Set(data.removedTabIds)] : [];
	for (const id of closedTabIds) runtimeById.delete(id);
	let upserts: Map<string, BridgeTabSnapshot> | undefined;
	if (data.upsertTabs?.length) {
		upserts = new Map();
		for (const raw of data.upsertTabs) {
			const tab = coerceTabSnapshot(raw);
			upserts.set(tab.id, tab.isClosed ? dropRuntime(tab) : withRuntime(tab));
		}
		for (const [id, tab] of upserts) if (tab.isClosed && openTab(current.view, id)) closedTabIds.push(id);
	}
	const tabs = applyUpserts(current.tabs, data.removedTabIds, upserts, (tab) => tab.id);
	const folders = applyUpserts(
		current.folders, data.removedFolderIds,
		data.upsertFolders?.length ? new Map(data.upsertFolders.map((f) => [f.id, coerceTabFolderSnapshot(f)])) : undefined,
		(folder) => folder.id,
	);
	const treeItems = data.treeItems ?? applyUpserts(
		current.treeItems, data.removedTreeItemIds,
		data.upsertTreeItems?.length ? new Map(data.upsertTreeItems.map((item) => [item.itemId, item])) : undefined,
		(item) => item.itemId,
	);
	const view = tabs === current.tabs && folders === current.folders && treeItems === current.treeItems
		? current.view
		: computeSidebarView(tabs, folders, treeItems);
	const activeTabId = holdActivation(spaceId, view, data.activeTabId);
	if (view !== current.view || activeTabId !== current.activeTabId) {
		bySpace.set(spaceId, { ...current, tabs, folders, treeItems, activeTabId, view });
	} else if (!updates?.has(spaceId)) return;
	notifyApplied(spaceId, { closedTabIds });
}

// Consecutive tabUpdated operations of one patch accumulate per space and land in one write.
type PendingTabUpdates = Map<
	string,
	{ tabs: BridgeTabSnapshot[]; updated: Map<string, BridgeTabSnapshot>; structural: boolean }
>;

function flushTabUpdates(pending: PendingTabUpdates): void {
	for (const [spaceId, { tabs, updated, structural }] of pending) {
		const current = getSpaceSidebar(spaceId);
		const view = structural ? computeSidebarView(tabs, current.folders, current.treeItems) : viewWithUpdatedTabs(current.view, updated);
		const activeTabId = openTab(view, current.activeTabId)?.id ?? "";
		bySpace.set(spaceId, { ...current, tabs, activeTabId, view });
		// An active blank tab getting its page counts as an activation: the command bar it showed goes.
		const active = updated.get(current.activeTabId);
		if (active?.url && !current.view.tabsById.get(active.id)!.url) notifyApplied(spaceId);
	}
}

function applyTabUpdated(data: BridgeTabUpdatedPayload, pending: PendingTabUpdates): void {
	const spaceId = data.spaceId || "";
	const patch = data.tab;
	if (!spaceId || !patch?.id) return;

	// A patch carries the fields that changed: merge them onto the existing tab.
	const entry = pending.get(spaceId);
	const current = getSpaceSidebar(spaceId);
	// The view's map holds every tab of the record, so a progress tick resolves without scanning the list.
	const previous = entry?.updated.get(patch.id) ?? current.view.tabsById.get(patch.id);
	if (!previous) return;

	// A patch that changes nothing must not rewrite the record: every sidebar reader re-runs on
	// each write.
	const fields = coerceTabPatch(patch);
	const keys = Object.keys(fields) as (keyof BridgeTabSnapshot)[];
	if (keys.every((key) => Object.is(fields[key], previous[key]))) return;
	const tabs = entry?.tabs ?? current.tabs;
	const index = tabs.indexOf(previous);
	if (index < 0) return;

	const tab = fields.isClosed ? dropRuntime({ ...previous, ...fields }) : { ...previous, ...fields };
	if (!tab.isClosed) keepRuntime(tab.id, fields);
	const structural = !sameViewFlags(previous, tab);
	if (entry) {
		entry.tabs[index] = tab;
		entry.updated.set(tab.id, tab);
		entry.structural ||= structural;
		return;
	}
	const nextTabs = tabs.slice();
	nextTabs[index] = tab;
	pending.set(spaceId, { tabs: nextTabs, updated: new Map([[tab.id, tab]]), structural });
}

// --- init ---

let initialized = false;

export function initSidebarStore(): void {
	if (initialized) return;
	initialized = true;

	on("spaceCreated", ({ id }) => ensureSpaceSidebar(id));
	on("spaceDeleted", ({ id }) => {
		pendingHydrationSpaces.delete(id);
		bySpace.delete(id);
	});
	on("browserStateChanged", applyBrowserStateChanged);
	on("browserStatePatch", applyBrowserStatePatch);
}
