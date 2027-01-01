import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
	emptySpaceHintKey,
	hasClosedSavedTabs,
	shouldShowEmptySpace,
	type EmptySpaceVisibilityInput,
} from "./emptySpaceModel";

const baseEmpty: EmptySpaceVisibilityInput = {
	hydrated: true,
	hasSpace: true,
	hasActiveTab: false,
	splitPaneCount: 0,
	hasContentPlaceholder: false,
	onboardingCovering: false,
	pageShellOpen: false,
};

describe("shouldShowEmptySpace", () => {
	it("shows when the Space is hydrated and nothing occupies the content region", () => {
		assert.equal(shouldShowEmptySpace(baseEmpty), true);
	});

	it("stays hidden until the Space is hydrated and known", () => {
		assert.equal(shouldShowEmptySpace({ ...baseEmpty, hydrated: false }), false);
		assert.equal(shouldShowEmptySpace({ ...baseEmpty, hasSpace: false }), false);
	});

	it("never overlaps an active tab or split panes", () => {
		assert.equal(shouldShowEmptySpace({ ...baseEmpty, hasActiveTab: true }), false);
		assert.equal(shouldShowEmptySpace({ ...baseEmpty, splitPaneCount: 2 }), false);
	});

	it("stays hidden behind ContentPlaceholder, onboarding, or a system shell", () => {
		assert.equal(shouldShowEmptySpace({ ...baseEmpty, hasContentPlaceholder: true }), false);
		assert.equal(shouldShowEmptySpace({ ...baseEmpty, onboardingCovering: true }), false);
		assert.equal(shouldShowEmptySpace({ ...baseEmpty, pageShellOpen: true }), false);
	});
});

describe("hasClosedSavedTabs and emptySpaceHintKey", () => {
	it("detects closed pinned and bookmarked tabs without matching open or unpinned ones", () => {
		assert.equal(hasClosedSavedTabs([]), false);
		assert.equal(hasClosedSavedTabs([{ isClosed: false, isPinned: true }]), false);
		assert.equal(hasClosedSavedTabs([{ isClosed: true, isPinned: false, isBookmarked: false }]), false);
		assert.equal(hasClosedSavedTabs([{ isClosed: true, isPinned: true }]), true);
		assert.equal(hasClosedSavedTabs([{ isClosed: true, isBookmarked: true }]), true);
	});

	it("picks the matching calm hint key", () => {
		assert.equal(emptySpaceHintKey(false), "emptySpace.hint");
		assert.equal(emptySpaceHintKey(true), "emptySpace.hintWithSaved");
	});
});
