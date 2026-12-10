import { on } from "../lib/bridge";
import { tabActions } from "../lib/bridge/actions";

export interface ResponsiveModeState {
	active: boolean;
	width: number;
	height: number;
	deviceScaleFactor: number;
	mobileUserAgent: boolean;
}

let _mode = $state<ResponsiveModeState>({
	active: false,
	width: 393,
	height: 852,
	deviceScaleFactor: 0,
	mobileUserAgent: false,
});

export function initResponsiveModeStore(): void {
	on("responsiveModeChanged", (data) => {
		_mode = {
			active: data.active,
			width: data.width ?? _mode.width,
			height: data.height ?? _mode.height,
			deviceScaleFactor: data.deviceScaleFactor ?? 0,
			mobileUserAgent: data.mobileUserAgent ?? false,
		};
	});
}

export function getResponsiveMode(): ResponsiveModeState {
	return _mode;
}

export function setResponsiveMode(mode: Partial<Omit<ResponsiveModeState, "active">>): void {
	const next = { ..._mode, ...mode, active: true };
	tabActions.setResponsiveMode({
		width: next.width,
		height: next.height,
		deviceScaleFactor: next.deviceScaleFactor,
		mobileUserAgent: next.mobileUserAgent,
	});
}

export function clearResponsiveMode(): void {
	tabActions.setResponsiveMode();
}
