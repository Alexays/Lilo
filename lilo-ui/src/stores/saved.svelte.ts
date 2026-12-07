import { on } from "../lib/bridge";

// Whether Lilo's changes reach the disk: native says so when a write fails and again once every write is done.
let _saved = $state(true);

export function initSavedStore(): void {
	on("storesSaved", (data) => { _saved = data.saved; });
}

export const isSaved = (): boolean => _saved;
