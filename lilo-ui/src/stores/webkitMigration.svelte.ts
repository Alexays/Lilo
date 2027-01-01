// Loaded with the onboarding shell, out of the first frame: a result only follows a click in its sheet.

import { on } from "../lib/bridge";
import { onboardingActions } from "../lib/bridge/actions";
import { isCommandBarOpen, openCommandBar } from "./commandBar.svelte";
import { getOnboarding } from "./onboarding.svelte";
import { getActiveTab, isBlankTab } from "./tabs.svelte";

const state = $state({
	running: false,
	error: null as "denied" | "error" | null,
});

on("webkitMigrationResult", (data) => {
	state.running = false;
	if (data.status !== "done") {
		state.error = data.status;
		return;
	}
	const onboarding = getOnboarding();
	if (onboarding.mode !== "migration") return;
	onboarding.visible = false;
	if (isBlankTab(getActiveTab()) && !isCommandBarOpen()) openCommandBar("", true);
});

export function getMigrationState() {
	return state;
}

function start(send: () => void): void {
	if (state.running) return;
	state.running = true;
	state.error = null;
	send();
}

export const runWebkitMigration = () => start(onboardingActions.runWebkitMigration);
export const skipWebkitMigration = () => start(onboardingActions.skipWebkitMigration);
