import { on } from "../lib/bridge";
import { agentActions, settingsActions } from "../lib/bridge/actions";
import type { BridgeAgentClient, BridgeAgentMood } from "../lib/bridge/protocol";
import { getAgentClientsSnapshot } from "./settings.svelte";

let _clients = $state.raw<BridgeAgentClient[]>([]);
let _agentsSpaceIds = $state.raw<string[]>([]);
let _agentsProfileId = $state("");
let _hiddenAgentsSpaceIds = $state.raw<string[]>([]);
let _isolatedSpaceIds = $state.raw<string[]>([]);
let _moods = $state.raw<Record<string, BridgeAgentMood>>({});
let _actingTabIds = $state.raw(new Set<string>());
let _drivers = $state.raw<Record<string, string>>({});
// Names whose app icon was asked for once, so a name with no known app does not reload on every event.
const _iconRequested = new Set<string>();

export function initAgentsStore(): void {
	on("agentActivity", (data) => {
		_clients = data.clients;
		// Every row reads these: kept as they are while unchanged, a call starting or ending redraws none.
		if (data.agentsSpaceIds.join() !== _agentsSpaceIds.join()) _agentsSpaceIds = data.agentsSpaceIds;
		_agentsProfileId = data.agentsProfileId ?? "";
		if (data.hiddenAgentsSpaceIds.join() !== _hiddenAgentsSpaceIds.join()) _hiddenAgentsSpaceIds = data.hiddenAgentsSpaceIds;
		const isolated = data.isolatedSpaceIds ?? [];
		if (isolated.join() !== _isolatedSpaceIds.join()) _isolatedSpaceIds = isolated;
		const acting = new Set(data.clients.flatMap((client) => client.actingTabIds));
		if (acting.size !== _actingTabIds.size || [...acting].some((id) => !_actingTabIds.has(id))) _actingTabIds = acting;
		_drivers = data.drivers ?? {};
		// Between two calls a space keeps its mood while its agents still act, like the cursor.
		const moods = data.moods;
		for (const [spaceId, mood] of Object.entries(_moods)) {
			if (!moods[spaceId] && data.clients.some((client) => client.actingTabIds.length && client.spaceIds.includes(spaceId)))
				moods[spaceId] = mood;
		}
		_moods = moods;
		const allowed = getAgentClientsSnapshot().allowed;
		const fresh = data.clients.filter(
			(client) => !_iconRequested.has(client.name) && !allowed.some((agent) => agent.name === client.name),
		);
		for (const client of fresh) _iconRequested.add(client.name);
		if (fresh.length) settingsActions.loadAgentClients();
	});
	agentActions.load();
}

/** Agents connected to Lilo, and whether each is acting now. */
export const getAgentClients = (): BridgeAgentClient[] => _clients;

/** Tabs an agent acts on now, or did a moment ago. */
export const getActingAgentTabIds = (): Set<string> => _actingTabIds;

/** The name of the agent that controls the tab, acting or not. */
export const getTabDriver = (tabId: string | undefined): string | undefined => (tabId ? _drivers[tabId] : undefined);

/** The spaces agents work in, one per profile, empty before the first one connects. */
export const getAgentsSpaceIds = (): string[] => _agentsSpaceIds;

export const isAgentsSpace = (spaceId: string): boolean => _agentsSpaceIds.includes(spaceId);

/** The agents' throwaway profile, empty before the first agent: never one of the user's profiles. */
export const getAgentsProfileId = (): string => _agentsProfileId;

/** An Agents space no agent works in and holding no tab. */
export const isHiddenAgentsSpace = (spaceId: string): boolean => _hiddenAgentsSpaceIds.includes(spaceId);

/** A private space an agent opened for its isolated tabs. */
export const isIsolatedAgentSpace = (spaceId: string): boolean => _isolatedSpaceIds.includes(spaceId);

/** What the agents in the space act out now, none while they are idle. */
export const getAgentMood = (spaceId: string): BridgeAgentMood | undefined => _moods[spaceId];
