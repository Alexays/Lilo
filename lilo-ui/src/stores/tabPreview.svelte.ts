// At most one requestTabPreview is in flight. A cached reply with an empty image records "no preview", so a
// discarded tab isn't re-requested on every sweep.

import { on } from "../lib/bridge";
import { tabActions } from "../lib/bridge/actions";
import type { BridgeTerminalPrompt } from "../lib/bridge/protocol";
import { getSetting } from "./settings.svelte";

const TAB_PREVIEW_HOVER_DELAY_MS = 520;
const TAB_PREPARE_HOVER_DELAY_MS = 70;
const TAB_PREVIEW_CACHE_TTL_MS = 30_000;
// A new hover can reuse an old image immediately and refresh it once.
const TAB_PREVIEW_REFRESH_MS = 1_000;
// Entries pin full base64 JPEG strings in the JS heap; without a cap, one hover over each of N
// rows retains N images (including closed tabs') for the rest of the session.
const TAB_PREVIEW_CACHE_MAX_ENTRIES = 8;
// Time to cross the gap between a row and a card offering answers.
const TAB_PREVIEW_LEAVE_GRACE_MS = 250;
// A request with no reply by then counts as lost, so one dropped reply can't stall previews.
const TAB_PREVIEW_IN_FLIGHT_TIMEOUT_MS = 3_000;

interface TabPreviewTarget {
	id: string;
	title: string;
	url: string;
	favicon?: string;
	/** A pinned tab or a favorite: the card embeds its live page. */
	glance?: boolean;
	active?: boolean;
}

interface ShownTabPreview {
	tabId: string;
	title: string;
	url: string;
	favicon: string;
	image: string;
	terminal: BridgeTerminalPrompt | null;
	anchor: DOMRectReadOnly;
	glance: boolean;
}

interface CacheEntry {
	image: string;
	terminal: BridgeTerminalPrompt | null;
	url: string;
	at: number;
}

const cache = new Map<string, CacheEntry>();

// Raw: always replaced whole, so the base64 image and terminal lines are never proxied.
let _preview = $state.raw<ShownTabPreview | null>(null);
// Rows subscribe to the identity only, never the refreshed image.
const previewTabId = $derived(_preview?.tabId ?? null);
let hovered: { target: TabPreviewTarget; source: HTMLElement; delayElapsed: boolean } | null = null;
let hoverTimer: ReturnType<typeof setTimeout> | null = null;
let warmTimer: ReturnType<typeof setTimeout> | null = null;
let warmedTabId: string | null = null;
let inFlight: { tabId: string; url: string; at: number } | null = null;

on("tabPreviewReady", (data) => {
	if (!inFlight || inFlight.tabId !== data.tabId) return;
	// Delete-then-set so a re-previewed tab counts as most recently inserted.
	cache.delete(data.tabId);
	const terminal = data.lines?.length
		? { lines: data.lines, question: data.question ?? "", choices: data.choices ?? [] }
		: null;
	cache.set(data.tabId, {
		image: data.image ?? "",
		terminal,
		url: inFlight.url,
		at: Date.now(),
	});
	// Map iterates in insertion order: sweep expired entries, then trim oldest past the cap.
	const now = Date.now();
	for (const [id, entry] of cache) {
		if (now - entry.at > TAB_PREVIEW_CACHE_TTL_MS) cache.delete(id);
	}
	while (cache.size > TAB_PREVIEW_CACHE_MAX_ENTRIES) {
		const oldest = cache.keys().next().value;
		if (oldest === undefined) break;
		cache.delete(oldest);
	}
	inFlight = null;
	presentOrRequest();
});

function validCacheEntry(target: TabPreviewTarget): CacheEntry | undefined {
	const entry = cache.get(target.id);
	if (!entry) return undefined;
	if (entry.url !== target.url || Date.now() - entry.at > TAB_PREVIEW_CACHE_TTL_MS) {
		cache.delete(target.id);
		return undefined;
	}
	return entry;
}

function presentOrRequest(): void {
	if (!hovered?.delayElapsed) return;
	if (hoverTimer !== null) clearTimeout(hoverTimer);
	hoverTimer = null;
	const { target, source } = hovered;
	const glance = !!target.glance && getSetting("tabGlance", "true") === "true";
	if (glance && _preview?.glance) return;
	const entry = glance ? undefined : validCacheEntry(target);
	if (glance || entry?.image || entry?.terminal) {
		const anchor = _preview?.anchor ?? source.getBoundingClientRect();
		_preview = { tabId: target.id, title: target.title, url: target.url, favicon: target.favicon ?? "", image: entry?.image ?? "", terminal: entry?.terminal ?? null, anchor, glance };
		if (glance) return tabActions.showGlance(target.id);
	}
	if (entry && ((!entry.image && !entry.terminal) || Date.now() - entry.at < TAB_PREVIEW_REFRESH_MS)) return;
	if (inFlight) {
		const remaining = inFlight.at + TAB_PREVIEW_IN_FLIGHT_TIMEOUT_MS - Date.now();
		if (remaining > 0) {
			// Only a different waiting request needs a timeout. The reply normally cancels it.
			if (inFlight.tabId !== target.id || inFlight.url !== target.url) {
				hoverTimer = setTimeout(presentOrRequest, remaining);
			}
			return;
		}
	}
	inFlight = { tabId: target.id, url: target.url, at: Date.now() };
	tabActions.requestPreview(target.id);
}

// Removing a trigger can skip mouseleave. A later trigger may already own the card.
export function previewSource(node: HTMLElement) {
	return () => { if (hovered?.source === node) clearTabPreview(); };
}

export function hoverTabPreview(target: TabPreviewTarget, source: HTMLElement): void {
	if (hovered?.target.id === target.id && hovered.target.url === target.url && hovered.target.glance === target.glance) {
		if (_preview && hovered.source !== source) _preview = { ..._preview, anchor: source.getBoundingClientRect() };
		hovered.source = source;
		return holdTabPreview();
	}
	clearTabPreview();
	hovered = { target, source, delayElapsed: false };
	if (!target.active && target.url) {
		warmTimer = setTimeout(() => {
			warmTimer = null;
			if (hovered?.target.id !== target.id) return;
			warmedTabId = target.id;
			tabActions.prepare(target.id);
		}, TAB_PREPARE_HOVER_DELAY_MS);
	}
	hoverTimer = setTimeout(() => {
		hoverTimer = null;
		if (hovered) hovered.delayElapsed = true;
		presentOrRequest();
	}, TAB_PREVIEW_HOVER_DELAY_MS);
}

let leaveTimer: ReturnType<typeof setTimeout> | null = null;
const presence = { pointer: true, focus: false };

function setPresence(source: keyof typeof presence, value: boolean): void {
	presence[source] = value;
	if (presence.pointer || presence.focus) {
		if (leaveTimer !== null) clearTimeout(leaveTimer);
		leaveTimer = null;
	} else if (!_preview?.terminal?.choices.length && !_preview?.glance) clearTabPreview();
	else leaveTimer ??= setTimeout(clearTabPreview, TAB_PREVIEW_LEAVE_GRACE_MS);
}

export const focusTabPreview = (focused: boolean) => setPresence("focus", focused);
export function leaveTabPreview(event?: MouseEvent): void {
	if (!event || event.currentTarget === hovered?.source) setPresence("pointer", false);
}
export const holdTabPreview = () => setPresence("pointer", true);

on("tabGlancePointer", ({ inside }) => setPresence("pointer", inside));
on("tabGlanceEnded", () => {
	if (_preview?.glance) clearTabPreview(false);
});

/** Hide the card and cancel any pending hover. An in-flight request just fills the cache. */
export function clearTabPreview(hideGlance = true, keepPreparedId?: string): void {
	if (hideGlance && _preview?.glance) tabActions.hideGlance();
	if (warmTimer !== null) clearTimeout(warmTimer);
	warmTimer = null;
	if (warmedTabId !== null) {
		if (warmedTabId !== keepPreparedId) tabActions.prepare("");
		warmedTabId = null;
	}
	presence.focus = false;
	holdTabPreview();
	if (hoverTimer !== null) clearTimeout(hoverTimer);
	hoverTimer = null;
	hovered = null;
	_preview = null;
}

export function getTabPreview(): ShownTabPreview | null {
	return _preview;
}

/** Tab the preview card is currently showing, if any. Stable across image refreshes. */
export function getTabPreviewTabId(): string | null {
	return previewTabId;
}
