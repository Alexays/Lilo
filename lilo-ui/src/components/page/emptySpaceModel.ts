export interface EmptySpaceVisibilityInput {
	hydrated: boolean;
	hasSpace: boolean;
	hasActiveTab: boolean;
	splitPaneCount: number;
	hasContentPlaceholder: boolean;
	onboardingCovering: boolean;
	pageShellOpen: boolean;
}

/** Whether the content region has no page to show and should present the calm empty Space state. */
export function shouldShowEmptySpace(input: EmptySpaceVisibilityInput): boolean {
	return (
		input.hydrated &&
		input.hasSpace &&
		!input.hasActiveTab &&
		input.splitPaneCount === 0 &&
		!input.hasContentPlaceholder &&
		!input.onboardingCovering &&
		!input.pageShellOpen
	);
}

export interface ClosedSavedTabLike {
	isClosed?: boolean;
	isPinned?: boolean;
	isBookmarked?: boolean;
}

/** True when the Space holds closed pinned or bookmarked tabs the user can reopen from its list. */
export function hasClosedSavedTabs(tabs: readonly ClosedSavedTabLike[]): boolean {
	return tabs.some((tab) => Boolean(tab.isClosed && (tab.isPinned || tab.isBookmarked)));
}

export type EmptySpaceHintKey = "emptySpace.hint" | "emptySpace.hintWithSaved";

export function emptySpaceHintKey(hasSavedTabs: boolean): EmptySpaceHintKey {
	return hasSavedTabs ? "emptySpace.hintWithSaved" : "emptySpace.hint";
}
