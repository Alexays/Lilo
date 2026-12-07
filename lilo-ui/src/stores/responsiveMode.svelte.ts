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
	width: 0,
	height: 0,
	deviceScaleFactor: 0,
	mobileUserAgent: false,
});

export function initResponsiveModeStore(): void {
	on("responsiveModeChanged", (data) => {
		_mode = {
			active: data.active,
			width: data.width ?? 0,
			height: data.height ?? 0,
			deviceScaleFactor: data.deviceScaleFactor ?? 0,
			mobileUserAgent: data.mobileUserAgent ?? false,
		};
	});
}

export function getResponsiveMode(): ResponsiveModeState {
	return _mode;
}

export function setResponsiveMode(change: Partial<Omit<ResponsiveModeState, "active">>): void {
	const { width, height, deviceScaleFactor, mobileUserAgent } = { ..._mode, ...change };
	tabActions.setResponsiveMode({ width, height, deviceScaleFactor, mobileUserAgent });
}

export function clearResponsiveMode(): void {
	tabActions.setResponsiveMode();
}
