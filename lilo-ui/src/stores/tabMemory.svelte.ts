import { on } from "../lib/bridge";
import { formatByteSize } from "../lib/format";
import { getLocale, t } from "../lib/i18n/state.svelte";
import { onSidebarApplied } from "./sidebar.svelte";

// Raw: each update swaps the whole record, so deep proxying would only add overhead.
let tabMemoryBytes = $state.raw<Record<string, number>>({});
let tabCPUPercent = $state.raw<Record<string, number>>({});

export function initTabMemoryStore(): void {
	on("processSnapshotUpdated", (snapshot) => {
		const next: Record<string, number> = {};
		for (const process of snapshot.processes) {
			const resident = process.metrics?.residentSizeBytes;
			const tabs = process.tabs;
			if (!resident || resident <= 0 || tabs.length === 0) continue;
			// A shared process reports a single resident size for all its tabs.
			const perTab = resident / tabs.length;
			for (const tab of tabs) {
				next[tab.id] = (next[tab.id] ?? 0) + perTab;
			}
		}
		tabMemoryBytes = next;
	});

	on("tabMemoryUpdated", ({ tabId, bytes, cpuPercent }) => {
		tabMemoryBytes = { ...tabMemoryBytes, [tabId]: bytes };
		if (cpuPercent !== undefined) tabCPUPercent = { ...tabCPUPercent, [tabId]: cpuPercent };
	});

	onSidebarApplied(({ closedTabIds }) => {
		const closed = closedTabIds.filter((id) => id in tabMemoryBytes || id in tabCPUPercent);
		if (closed.length === 0) return;
		const bytes = { ...tabMemoryBytes };
		const cpu = { ...tabCPUPercent };
		for (const id of closed) {
			delete bytes[id];
			delete cpu[id];
		}
		tabMemoryBytes = bytes;
		tabCPUPercent = cpu;
	});
}

/** A tab's memory ("120 MB") and CPU percent ("3", "<1"); null while nothing is known. */
export function tabUsage(tabId: string): { memory: string; cpu?: string } | null {
	const bytes = tabMemoryBytes[tabId];
	if (!bytes || bytes <= 0) return null;
	const cpu = tabCPUPercent[tabId];
	return { memory: formatByteSize(bytes, getLocale()), cpu: cpu === undefined ? undefined : cpu < 1 ? "<1" : String(Math.round(cpu)) };
}

/** "Memory ≈ 120 MB · CPU 3 %" for a tab's hover popup; empty while nothing is known. */
export function tabUsageLabel(tabId: string): string {
	const usage = tabUsage(tabId);
	if (!usage) return "";
	if (usage.cpu === undefined) return t("tabItem.memory", { value: usage.memory });
	return t("tabItem.usage", { memory: usage.memory, cpu: usage.cpu });
}
