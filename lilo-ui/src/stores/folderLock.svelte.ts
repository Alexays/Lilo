import { on } from "../lib/bridge";

type LockPanel = {
	folderId: string;
	kind: "unlock" | "setup";
	failed: boolean;
};

let _panel = $state<LockPanel | null>(null);
let _biometricsAvailable = $state(false);

/** Touch ID can unlock a folder on this Mac: one value for the app, sent with the initial state. */
export function biometricsAvailable(): boolean {
	return _biometricsAvailable;
}

export function setBiometricsAvailable(available: boolean): void {
	_biometricsAvailable = available;
}

export function getLockPanel(): LockPanel | null {
	return _panel;
}

export function openLockPanel(folderId: string, kind: "unlock" | "setup"): void {
	_panel = { folderId, kind, failed: false };
}

export function closeLockPanel(): void {
	_panel = null;
}

export function initFolderLockStore(): void {
	on("beginFolderUnlock", (data) => openLockPanel(data.id, "unlock"));
	on("beginFolderLockSetup", (data) => openLockPanel(data.id, "setup"));
	on("folderUnlockFailed", (data) => {
		if (_panel?.folderId === data.id) _panel = { ..._panel, failed: true };
	});
}
