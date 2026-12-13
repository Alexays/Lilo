import { on } from "../lib/bridge";
import { historyActions, tabActions } from "../lib/bridge/actions";
import type {
	BridgeHistoryDayRow,
	BridgeHistoryFilter,
	BridgeHistoryPeriod,
	BridgeHistorySidebar,
} from "../lib/bridge/protocol";
import { keysBetween, rowKey } from "../components/history/historyPageModel";
import { closeHistoryShell, openHistoryShell } from "./panels.svelte";

const EMPTY_FILTER: BridgeHistoryFilter = { query: "", period: "all" };
/** Typing pauses this long before a search reaches the database. */
const QUERY_DELAY_MS = 150;

let _filter = $state.raw<BridgeHistoryFilter>(EMPTY_FILTER);
// The filter of the rows on screen: the list keeps its grouping and title until the results of a new filter arrive.
let _shownFilter = $state.raw<BridgeHistoryFilter>(EMPTY_FILTER);
let _requestedFilter = EMPTY_FILTER;
let _rows = $state.raw<BridgeHistoryDayRow[]>([]);
let _nextBefore = $state<number | undefined>(undefined);
let _loading = false;
let _loaded = $state(false);
let _sidebar = $state.raw<BridgeHistorySidebar | null>(null);
let _favicons = $state.raw<Record<string, string>>({});
let _selection = $state.raw<ReadonlySet<string>>(new Set());
let _anchor: string | null = null;
let _requestId = 0;
let _appending = false;
/** The `seq` of the last message applied, and the newest heard: a diff not applied makes the page reload. */
let _seq = 0;
let _heard = 0;
let _queryTimer: ReturnType<typeof setTimeout> | null = null;
let _listening = false;

export const getHistoryFilter = (): BridgeHistoryFilter => _filter;
export const getShownHistoryFilter = (): BridgeHistoryFilter => _shownFilter;
export const getHistoryRows = (): BridgeHistoryDayRow[] => _rows;
export const hasMoreHistory = (): boolean => _nextBefore !== undefined;
export const isHistoryLoaded = (): boolean => _loaded;
export const getHistorySidebar = (): BridgeHistorySidebar | null => _sidebar;
export const getHistoryFavicon = (host: string): string | undefined => _favicons[host];
export const getHistorySelection = (): ReadonlySet<string> => _selection;

function request(before?: number): void {
	_requestId += 1;
	_appending = before !== undefined;
	_loading = true;
	if (before === undefined) _heard = 0;
	// A next batch continues the rows on screen, whatever search is still being typed.
	_requestedFilter = before === undefined ? _filter : _shownFilter;
	historyActions.loadPage({ ..._requestedFilter, requestId: _requestId, before });
}

function reload(): void {
	if (_queryTimer) clearTimeout(_queryTimer);
	_queryTimer = null;
	request();
}

function setFilter(filter: BridgeHistoryFilter): void {
	_filter = filter;
	setSelection(new Set());
	reload();
}

function setSelection(selection: ReadonlySet<string>): void {
	_selection = selection;
	if (selection.size === 0) _anchor = null;
}

function keepShownSelection(): void {
	if (!_selection.size) return;
	const keys = new Set(_rows.map(rowKey));
	setSelection(new Set([..._selection].filter((key) => keys.has(key))));
}

export function openHistory(filter: Partial<BridgeHistoryFilter> = {}): void {
	initHistoryStore();
	_filter = { ...EMPTY_FILTER, ...filter };
	setSelection(new Set());
	openHistoryShell();
	reload();
}

export function closeHistory(): void {
	closeHistoryShell();
	setSelection(new Set());
}

export function loadMoreHistory(): void {
	if (!_loading && _nextBefore !== undefined) request(_nextBefore);
}

export function setHistoryQuery(query: string): void {
	_filter = { ..._filter, query };
	setSelection(new Set());
	if (_queryTimer) clearTimeout(_queryTimer);
	_queryTimer = setTimeout(reload, QUERY_DELAY_MS);
}

/** A period, a site or a terminal: one at a time, the search stays. */
export function showHistoryPeriod(period: BridgeHistoryPeriod): void {
	setFilter({ query: _filter.query, period });
}

export function showHistorySite(host: string): void {
	setFilter({ query: _filter.query, period: "all", host });
}

export function showHistoryTerminal(openedFrom: string): void {
	setFilter({ query: _filter.query, period: "all", openedFrom });
}

/** Escape unwinds one level: the search, then a site or terminal, then the page. */
export function unwindHistory(): void {
	if (_filter.query) setFilter({ ..._filter, query: "" });
	else if (_filter.host !== undefined || _filter.openedFrom !== undefined || _filter.period !== "all") setFilter(EMPTY_FILTER);
	else closeHistory();
}

export function toggleHistoryRow(key: string): void {
	const next = new Set(_selection);
	if (next.has(key)) next.delete(key);
	else next.add(key);
	_anchor = key;
	setSelection(next);
}

export function extendHistorySelection(key: string): void {
	const next = new Set(_selection);
	for (const k of keysBetween(_rows, _anchor ?? key, key)) next.add(k);
	_anchor ??= key;
	setSelection(next);
}

/** Selects `keys` (a site's cluster) unless all are selected already, then clears them. */
export function toggleHistoryRows(keys: string[]): void {
	const next = new Set(_selection);
	const allSelected = keys.every((key) => next.has(key));
	for (const key of keys) {
		if (allSelected) next.delete(key);
		else next.add(key);
	}
	_anchor = keys[keys.length - 1] ?? null;
	setSelection(next);
}

export function selectAllHistory(): void {
	setSelection(new Set(_rows.map(rowKey)));
}

export function clearHistorySelection(): void {
	setSelection(new Set());
}

/** The current tab shows it (a terminal hands it a new tab), or a background tab when `background`. */
export function openHistoryRow(row: BridgeHistoryDayRow, background: boolean): void {
	if (background) {
		tabActions.create(row.url, false, true);
		return;
	}
	tabActions.navigate(row.url);
	closeHistory();
}

export function openHistoryRowInNewTab(row: BridgeHistoryDayRow): void {
	tabActions.create(row.url);
	closeHistory();
}

/** The selected rows in list order: the first in front, the others behind it. */
export function openSelectedHistory(): void {
	const urls = _rows.filter((row) => _selection.has(rowKey(row))).map((row) => row.url);
	urls.forEach((url, index) => tabActions.create(url, false, index > 0));
	if (urls.length) closeHistory();
}

/** Deletes `keys`' visits; the rows go with the next `historyDiff`. */
export function deleteHistoryRows(keys: ReadonlySet<string>): void {
	const rows = _rows.filter((row) => keys.has(rowKey(row)));
	if (!rows.length) return;
	historyActions.deleteRows({
		rows: rows.map((row) => ({ pageId: row.pageId, dayStart: row.dayStart })),
		openedFrom: _shownFilter.openedFrom,
	});
}

export function deleteHistorySite(host: string): void {
	historyActions.deleteSite(host);
}

/** Listens once, on the first open: the page asks before any of its replies can arrive. */
function initHistoryStore(): void {
	if (_listening) return;
	_listening = true;

	on("historyPage", (data) => {
		// The native side sends each favicon once, so a stale reply's icons are still kept.
		if (Object.keys(data.favicons).length) _favicons = { ..._favicons, ...data.favicons };
		const missed = data.seq !== _seq + 1;
		_seq = data.seq;
		if (data.requestId !== _requestId) return;
		_shownFilter = _requestedFilter;
		_rows = _appending ? [..._rows, ...data.rows] : data.rows;
		if (data.sidebar) _sidebar = data.sidebar;
		_nextBefore = data.nextBefore;
		_loading = false;
		_loaded = true;
		if (!_appending) keepShownSelection();
		// A diff came before this reply, or between the rows on screen and an appended batch.
		if (_heard > _seq || (_appending && missed)) reload();
	});

	on("historyChanged", historyActions.loadDiff);

	// Rows apply in `seq` order: one out of order reloads the page.
	on("historyDiff", (data) => {
		if (Object.keys(data.favicons).length) _favicons = { ..._favicons, ...data.favicons };
		_heard = Math.max(_heard, data.seq);
		if (data.seq !== _seq + 1) {
			if (data.seq > _seq + 1 && !_loading) reload();
			return;
		}
		_seq = data.seq;
		if (data.sidebar) _sidebar = data.sidebar;
		const removed = new Set(data.removed.map(rowKey));
		const rows = _rows.filter((row) => !removed.has(rowKey(row)));
		for (const row of data.rows) {
			const at = rows.findIndex((shown) => shown.lastVisitAt < row.lastVisitAt);
			rows.splice(at === -1 ? rows.length : at, 0, row);
		}
		_rows = rows;
		keepShownSelection();
	});
}
