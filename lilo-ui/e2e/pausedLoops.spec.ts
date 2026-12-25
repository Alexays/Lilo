import { expect, test, type Page } from "@playwright/test";
import { bootChrome } from "./fakeHost";
import { initialWorld, SPACE_1, SPACE_2 } from "./fixtures";
import { tab, treeItem } from "../src/stores/testFixtures";

function receive(page: Page, ...messages: Record<string, unknown>[]): Promise<void> {
	return page.evaluate((list) => {
		for (const message of list) window.__lilo!.receive(message as never);
	}, messages);
}

// Svelte scopes each keyframe name with a hash; the first segment goes.
function runningLoops(page: Page): Promise<string[]> {
	return page.evaluate(() => document.getAnimations()
		.filter((animation) => animation.playState === "running" && animation.effect?.getComputedTiming().iterations === Infinity)
		.map((animation) => (animation as CSSAnimation).animationName.replace(/^\w+-/, ""))
		.sort());
}

const busyAgentElsewhere = {
	event: "agentActivity", moods: {},
	clients: [{ name: "agent", busy: true, actingTabIds: [], spaceIds: [SPACE_2] }],
	agentsSpaceIds: [], agentsProfileId: "", hiddenAgentsSpaceIds: [],
};

test("every loop of an agent's turn pauses while the window is unfocused", async ({ page }) => {
	const world = initialWorld();
	world.tabsBySpace[SPACE_1].push(tab("tab-agent", SPACE_1, { title: "Summarize this page", url: "", kind: "agent", agentId: "codex-acp" } as never));
	world.treeItemsBySpace[SPACE_1].push(treeItem("tab-agent", SPACE_1, 9));
	await bootChrome(page, world);
	await receive(page,
		{ event: "settingsLoaded", settings: { agentsEnabled: "true" } },
		{ event: "agentCatalog", agents: [{ id: "codex-acp", name: "Codex", description: "" }], projects: [], home: "/Users/example" },
		busyAgentElsewhere,
		{ event: "conversationsChanged", conversations: [{
			tabId: "tab-agent", agentId: "codex-acp", title: "Summarize this page", state: "busy", unread: false, spaceId: SPACE_1, spaceName: "Work", running: true,
		}] },
		{ event: "openConversationCard", tabId: "tab-agent", sourceTabId: "tab-alpha" },
		{
			event: "conversationOpened", tabId: "tab-agent", agentId: "codex-acp", cwd: "/Users/example/Code/acme", state: "busy", checkpoints: [],
			updates: [
				{ sessionUpdate: "lilo_user", text: "Summarize this page" },
				{ sessionUpdate: "tool_call", toolCallId: "read", title: "Read notes.md", kind: "read", status: "in_progress" },
			],
		});
	await expect.poll(() => runningLoops(page)).toEqual(expect.arrayContaining(["space-halo-breathe", "step-sweep", "thinking"]));

	await receive(page, { event: "windowFocusChanged", focused: false });
	expect(await runningLoops(page)).toEqual([]);

	await receive(page,
		{ event: "windowFocusChanged", focused: true },
		{ event: "conversationUpdate", tabId: "tab-agent", updates: [
			{ sessionUpdate: "tool_call_update", toolCallId: "read", status: "completed" },
			{ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "The page describes" } },
		] });
	await expect.poll(() => runningLoops(page)).toContain("answer-caret");

	await receive(page, { event: "windowFocusChanged", focused: false });
	expect(await runningLoops(page)).toEqual([]);
});

test("the glow of a busy Space pauses while the sidebar is hidden", async ({ page }) => {
	await bootChrome(page, initialWorld());
	await receive(page, busyAgentElsewhere);
	await expect.poll(() => runningLoops(page)).toEqual(["space-halo-breathe"]);

	// Off the left edge, whose hover zone would bring the hidden sidebar back.
	await page.mouse.move(600, 400);
	await receive(page, { event: "sidebarVisibilityChanged", visible: false, width: 260 });
	await expect.poll(() => runningLoops(page)).toEqual([]);
});
