import {
	on,
	type BridgeBrowserStateChangedPayload,
	type BridgeTabSnapshot,
} from "../lib/bridge";
import { tabActions } from "../lib/bridge/actions";
import { DEFAULT_TAB_TITLE } from "../lib/bridge/defaults";
import { t } from "../lib/i18n/state.svelte";
import { getActiveSpaceId } from "./spaces.svelte";
import { openCommandBar, closeCommandBar, isCommandBarDocked, isCommandBarOpen, refocusCommandBar } from "./commandBar.svelte";
import { dragExcludedTabId } from "./folders.svelte";
import { getSpaceSidebar, initSidebarStore, optimisticallyActivateTab } from "./sidebar.svelte";
import { clearTabPreview, getTabPreviewTabId } from "./tabPreview.svelte";
import { selectTabOnly } from "./tabSelection.svelte";

// Façade over the unified sidebar store (stores/sidebar.svelte.ts), which owns the state and
// the bridge listeners. This module keeps the public tab-getter surface, the drag-context
// read-time filtering, and the tab-related UI side effects.

export type TabState = BridgeTabSnapshot;

export function activateTab(id: string): void {
	// Hiding a closed favorite first would destroy the view Stitch can transfer to the page.
	clearTabPreview(getTabPreviewTabId() !== id, id);
	if (optimisticallyActivateTab(getActiveSpaceId(), id)) tabActions.switchTo(id);
}

let pressedTabId = "";

/** Switches an inactive tab on primary mousedown so clicks feel immediate without breaking DnD or modifiers. */
export function activateTabOnMouseDown(event: MouseEvent, id: string, active: boolean): boolean {
	pressedTabId = "";
	if (active || event.button || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return false;
	const hit = event.target instanceof Element ? event.target.closest("button,input,.returns-home") : null;
	if (hit && hit !== event.currentTarget) return false;
	pressedTabId = id;
	selectTabOnly(id);
	activateTab(id);
	return true;
}

export function consumeMouseDownActivation(id: string): boolean {
	if (pressedTabId !== id) return false;
	pressedTabId = "";
	return true;
}

function resolveSpaceId(spaceId?: string): string {
	return spaceId || getActiveSpaceId() || "";
}

export function getTabs(spaceId?: string): TabState[] {
	const targetSpaceId = resolveSpaceId(spaceId);
	const tabs = getSpaceSidebar(targetSpaceId).tabs;
	const excludedTabId = dragExcludedTabId(targetSpaceId);
	return excludedTabId ? tabs.filter((tab) => tab.id !== excludedTabId) : tabs;
}

export function getOpenTabs(spaceId?: string): TabState[] {
	return getTabs(spaceId).filter((tab) => !tab.isClosed);
}

/**
 * Same tab set as getTabs (including the transient drag exclusion) as a Map. The common
 * no-drag path returns the view's precomputed Map so components don't rebuild one per patch.
 */
export function getTabsById(spaceId?: string): Map<string, TabState> {
	const targetSpaceId = resolveSpaceId(spaceId);
	const tabsById = getSpaceSidebar(targetSpaceId).view.tabsById;
	const excludedTabId = dragExcludedTabId(targetSpaceId);
	if (!excludedTabId || !tabsById.has(excludedTabId)) return tabsById;
	const filtered = new Map(tabsById);
	filtered.delete(excludedTabId);
	return filtered;
}

/** Precomputed per store write; the array identity only changes when a bookmark changes. */
export function getBookmarkedTabs(spaceId?: string): TabState[] {
	const targetSpaceId = resolveSpaceId(spaceId);
	const bookmarked = getSpaceSidebar(targetSpaceId).view.bookmarked;
	const excludedTabId = dragExcludedTabId(targetSpaceId);
	if (!excludedTabId || !bookmarked.some((tab) => tab.id === excludedTabId)) return bookmarked;
	return bookmarked.filter((tab) => tab.id !== excludedTabId);
}

export function getActiveTabId(spaceId?: string): string {
	return getActiveTab(spaceId)?.id ?? "";
}

/** A new tab still waiting for a page. Terminal, Changes and agent tabs have no URL either, but are never blank. */
export function isBlankTab(tab: TabState | undefined): tab is TabState {
	return tab != null && !tab.url && (tab.kind ?? "web") === "web";
}

/** A tab title as shown: native's blank-tab placeholder (`Tab.placeholderTitle`) reads in the app's language. */
export function tabDisplayTitle(title: string): string {
	return title === DEFAULT_TAB_TITLE ? t("tabItem.newTab") : title;
}

/** Map lookup, not a scan: this runs in several always-mounted components per tab patch. */
export function getActiveTab(spaceId?: string): TabState | undefined {
	const state = getSpaceSidebar(resolveSpaceId(spaceId));
	const tab = state.view.tabsById.get(state.activeTabId);
	return tab && !tab.isClosed ? tab : undefined;
}

export function isSpaceHydrated(spaceId?: string): boolean {
	return getSpaceSidebar(resolveSpaceId(spaceId)).hydrated;
}

export function initTabStore(): void {
	initSidebarStore();

	// Registered after the sidebar store's listener, so the state is applied, and before the spaces store's, which
	// still holds the previous active space id.
	on("browserStateChanged", handleStateChangedSideEffects);

	on("toggleNewTab", () => {
		const active = getActiveTab();
		// The bar in place on a blank tab already is the new tab.
		if (isCommandBarDocked()) {
			refocusCommandBar();
		} else if (isBlankTab(active) && isCommandBarOpen()) {
			tabActions.close(active.id);
			closeCommandBar();
		} else {
			openCommandBar("", true);
		}
	});
}

function handleStateChangedSideEffects(
	data: BridgeBrowserStateChangedPayload,
): void {
	const previousActiveSpaceId = getActiveSpaceId();
	// Only a switch carries a transition or a profile: a neighbour's state sent ahead is no switch.
	if ((!data.transitionId && !data.profileId) || !data.changedSpaceId || data.changedSpaceId === previousActiveSpaceId) {
		return;
	}

	if (isBlankTab(getActiveTab(data.changedSpaceId))) {
		openCommandBar("", true);
	}
}
