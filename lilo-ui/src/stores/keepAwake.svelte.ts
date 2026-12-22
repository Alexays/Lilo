import { on } from "../lib/bridge";
import { keepAwakeActions } from "../lib/bridge/actions";
import type { BridgeKeepAwakeState, BridgeTerminalSummary } from "../lib/bridge/protocol";

let _state = $state.raw<BridgeKeepAwakeState>({ helperStatus: "notRegistered" });
let _terminals = $state.raw<BridgeTerminalSummary[]>([]);

export function initKeepAwakeStore(): void {
	on("keepAwakeChanged", (data) => { _state = data; });
	on("terminalActivity", (data) => { _terminals = data.terminals; });
	keepAwakeActions.load();
}

export const getKeepAwakeState = (): BridgeKeepAwakeState => _state;
export const getTerminals = (): BridgeTerminalSummary[] => _terminals;
