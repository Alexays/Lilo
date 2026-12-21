import { on, postMessage } from "../lib/bridge";
import type { BridgeEventPayloadMap } from "../lib/bridge/protocol";
import { getLocale, t } from "../lib/i18n/state.svelte";

let pending = $state.raw<BridgeEventPayloadMap["confirmFolderRemoval"] | null>(null);

export function initFolderRemoval(): void {
	on("confirmFolderRemoval", (request) => { pending = request; });
}

export function removalPrompt() {
	if (!pending) return null;
	const { name, count, split } = pending;
	const title = split || !count
		? t("native.Delete %@?")
		: t(`native.Delete %@ and its %d tabs?.${new Intl.PluralRules(getLocale()).select(count)}`).replace("%d", String(count));
	return {
		title: title.replace("%@", () => name),
		message: split ? t("native.Its tabs stay in the sidebar.") : t("native.This cannot be undone."),
	};
}

export function answerRemoval(confirmed: boolean): void {
	if (!pending) return;
	const { id, requestId } = pending;
	pending = null;
	postMessage("deleteTabFolder", { id, requestId, confirmed });
}
