function createDropConfirmation<T>() {
	let pending = $state.raw<T | null>(null);
	let timeout: ReturnType<typeof setTimeout> | undefined;

	function clearPending(): void {
		clearTimeout(timeout);
		pending = null;
	}

	function queuePending(item: T): void {
		clearTimeout(timeout);
		pending = item;
		// Safety fallback if the host never confirms the drop.
		timeout = setTimeout(clearPending, 1500);
	}

	return { queuePending, clearPending, getPending: () => pending };
}

// --- Tab drop confirmation ---

export type TabSpaceMove = {
	sourceSpaceId: string;
	tabIds: ReadonlySet<string>;
};

// Keep the same snapshot hidden while the host applies the moves one by one.
const tabDrop = createDropConfirmation<TabSpaceMove>();
export const queuePendingTabDrop = tabDrop.queuePending;

let preview = $state.raw<TabSpaceMove | null>(null);

export function setPreviewTabMoveToSpace(move: TabSpaceMove | null): void {
	preview = move;
}

export function getPreviewTabMoveToSpace(): TabSpaceMove | null {
	return preview;
}

export function dragExcludedTabIds(spaceId: string): ReadonlySet<string> | undefined {
	const move = preview ?? tabDrop.getPending();
	return move?.sourceSpaceId === spaceId ? move.tabIds : undefined;
}

// --- Space drop confirmation ---

type ReorderableSpaceLike = {
	id: string;
	isPrivate?: boolean;
};

type SpaceDropItem = {
	spaceId: string;
	orderSignature: string;
};

function reorderSignature(spaces: ReorderableSpaceLike[]): string {
	return spaces
		.filter((space) => !space.isPrivate)
		.map((space) => space.id)
		.join("|");
}

const spaceDrop = createDropConfirmation<SpaceDropItem>();

let recentlyDroppedSpaceId = $state<string | null>(null);
let recentDropTimeout: ReturnType<typeof setTimeout> | null = null;

export function isSpaceRecentlyDropped(spaceId: string): boolean {
	return recentlyDroppedSpaceId === spaceId;
}

function markSpaceRecentDrop(spaceId: string): void {
	recentlyDroppedSpaceId = spaceId;
	if (recentDropTimeout !== null) clearTimeout(recentDropTimeout);
	recentDropTimeout = setTimeout(() => {
		recentlyDroppedSpaceId = null;
		recentDropTimeout = null;
	}, 900);
}

export function queuePendingSpaceDrop(
	spaceId: string,
	spaces: ReorderableSpaceLike[],
): void {
	spaceDrop.queuePending({
		spaceId,
		orderSignature: reorderSignature(spaces),
	});
}

export function resolvePendingSpaceDrop(
	spaces: ReorderableSpaceLike[],
): boolean {
	const pending = spaceDrop.getPending();
	if (!pending) {
		return false;
	}

	const nextSignature = reorderSignature(spaces);
	if (nextSignature === pending.orderSignature) {
		return false;
	}

	if (!spaces.some((space) => !space.isPrivate && space.id === pending.spaceId)) {
		spaceDrop.clearPending();
		return false;
	}

	spaceDrop.clearPending();
	markSpaceRecentDrop(pending.spaceId);
	return true;
}
