import { expect, test, type Page } from "@playwright/test";
import { bootChrome, sentCommands } from "./fakeHost";
import { initialWorld } from "./fixtures";
import { tab, treeItem } from "../src/stores/testFixtures";

const agents = [
	{ id: "claude-acp", name: "Claude Agent", description: "" },
	{ id: "codex-acp", name: "Codex", description: "" },
];

function receive(page: Page, messages: Record<string, unknown>[]) {
	return page.evaluate((list) => {
		for (const message of list) window.__lilo!.receive(message as never);
	}, messages);
}

async function openAskBar(page: Page, settings: Record<string, string> = {}) {
	await bootChrome(page, initialWorld());
	await receive(page, [
		{ event: "settingsLoaded", settings: { agentsEnabled: "true", ...settings } },
		{ event: "openAskBar", selection: "" },
		{ event: "agentCatalog", agents, projects: ["/Users/example/Code/acme"], home: "/Users/example" },
	]);
	return page.locator(".ask-bar");
}

test("picking an agent from the ask bar's menu selects it and keeps the bar open", async ({ page }) => {
	const bar = await openAskBar(page);
	const picker = bar.getByRole("button", { name: "Agent", exact: true });
	await picker.click();
	await page.getByRole("menuitemradio", { name: "Codex" }).click();

	await expect(bar).toBeVisible();
	await expect(picker).toContainText("Codex");
});

test("a conversation starts without a folder, the agent working in one of its own", async ({ page }) => {
	const bar = await openAskBar(page);
	await expect(bar.getByRole("button", { name: "Project", exact: true })).toHaveCount(0);
	await bar.getByRole("combobox").fill("Summarize this page");
	await bar.getByRole("button", { name: "Start" }).click();

	const start = (await sentCommands(page)).find((command) => command.action === "startConversation");
	expect(start?.payload).toMatchObject({ agentId: "claude-acp", cwd: "", text: "Summarize this page", background: false });
	expect(start?.payload).not.toHaveProperty("ownCopy");
});

test("a conversation starts in the project of the last one once projects are on", async ({ page }) => {
	const bar = await openAskBar(page, { agentsProjectFolders: "true", agentsLastProject: "/Users/example/Code/acme" });
	const picker = bar.getByRole("button", { name: "Project", exact: true });
	await expect(picker).toContainText("acme");
	await bar.getByRole("combobox").fill("Fix the build");
	await bar.getByRole("button", { name: "Start" }).click();

	const sent = await sentCommands(page);
	expect(sent.find((c) => c.action === "startConversation")?.payload).toMatchObject({ cwd: "/Users/example/Code/acme" });
	expect(sent.find((c) => c.action === "setSetting" && c.payload.key === "agentsLastProject")?.payload.value).toBe("/Users/example/Code/acme");
});

test("a sign-in shows as the reply under the prompt, which waits for it instead of failing", async ({ page }) => {
	const world = initialWorld();
	const space = world.activeSpaceId;
	world.tabsBySpace[space].push(tab("tab-agent", space, { title: "Summarize", kind: "agent" } as never));
	world.activeTabBySpace[space] = "tab-agent";
	await bootChrome(page, world);
	await receive(page, [
		{ event: "settingsLoaded", settings: { agentsEnabled: "true" } },
		{ event: "agentCatalog", agents, projects: [], home: "/Users/example" },
		{
			event: "conversationsChanged",
			conversations: [{ tabId: "tab-agent", agentId: "codex-acp", title: "Summarize", state: "busy", unread: false, spaceId: space, spaceName: "Work", running: true }],
		},
		{
			event: "conversationOpened", tabId: "tab-agent", agentId: "codex-acp", cwd: "/Users/example/Code/acme", state: "busy", checkpoints: [],
			updates: [
				{ sessionUpdate: "lilo_user", text: "Summarize this page", context: [] },
				{ sessionUpdate: "lilo_signing_in", terminal: true },
			],
		},
	]);
	const activity = page.locator(".activity");
	await expect(activity).toContainText("Signing in to Codex");
	await expect(activity).toContainText("terminal tab Lilo opened");
	await expect(page.getByRole("alert")).toHaveCount(0);

	await receive(page, [{ event: "conversationUpdate", tabId: "tab-agent", updates: [{ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "Here is the summary." } }] }]);
	await expect(page.getByText("Here is the summary.")).toBeVisible();
	await expect(activity).not.toContainText("Signing in");
	await expect(activity).toContainText("Working");
});

test("a terminal sign-in shows its screen as a card in the thread, which answers it", async ({ page }) => {
	const world = initialWorld();
	const space = world.activeSpaceId;
	world.tabsBySpace[space].push(tab("tab-agent", space, { title: "Summarize", kind: "agent" } as never));
	world.activeTabBySpace[space] = "tab-agent";
	await bootChrome(page, world);
	await receive(page, [
		{ event: "settingsLoaded", settings: { agentsEnabled: "true" } },
		{ event: "agentCatalog", agents, projects: [], home: "/Users/example" },
		{
			event: "conversationsChanged",
			conversations: [{ tabId: "tab-agent", agentId: "codex-acp", title: "Summarize", state: "busy", unread: false, spaceId: space, spaceName: "Work", running: true }],
		},
		{
			event: "conversationOpened", tabId: "tab-agent", agentId: "codex-acp", cwd: "/Users/example/Code/acme", state: "busy", checkpoints: [],
			updates: [
				{ sessionUpdate: "lilo_user", text: "Summarize this page", context: [] },
				{ sessionUpdate: "lilo_signing_in", terminal: true },
				{ sessionUpdate: "lilo_sign_in_screen", lines: [], question: "Select a login method:", choices: [{ key: "1", label: "Subscription" }, { key: "2", label: "API key" }] },
			],
		},
	]);
	const card = page.getByRole("group", { name: "Signing in to Codex" });
	await expect(card).toContainText("Select a login method:");
	await card.getByRole("button", { name: "API key" }).click();

	await receive(page, [{
		event: "conversationUpdate", tabId: "tab-agent",
		updates: [{ sessionUpdate: "lilo_sign_in_screen", lines: ["Paste code here if prompted >"], question: "", choices: [] }],
	}]);
	await card.getByRole("textbox", { name: "Answer to the sign-in" }).fill("code-123");
	await card.getByRole("button", { name: "Send" }).click();
	await card.getByRole("button", { name: "Open in Terminal" }).click();

	const answers = (await sentCommands(page)).filter((command) => command.action === "answerConversationSignIn").map((command) => command.payload);
	expect(answers).toEqual([{ tabId: "tab-agent", text: "2" }, { tabId: "tab-agent", text: "code-123\r" }]);
	expect((await sentCommands(page)).some((command) => command.action === "openConversationSignInTerminal")).toBe(true);

	await receive(page, [{ event: "conversationUpdate", tabId: "tab-agent", updates: [{ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "Here is the summary." } }] }]);
	await expect(card).toHaveCount(0);
});

test("a message typed and not sent is still there after switching tabs and back", async ({ page }) => {
	const world = initialWorld();
	const space = world.activeSpaceId;
	world.tabsBySpace[space].push(
		tab("tab-agent", space, { title: "Summarize", url: "", kind: "agent", agentId: "codex-acp" } as never),
		tab("tab-notes", space, { title: "Release notes", url: "https://notes.example.org/" }),
	);
	world.treeItemsBySpace[space].push(treeItem("tab-agent", space, 5), treeItem("tab-notes", space, 6));
	world.activeTabBySpace[space] = "tab-agent";
	await bootChrome(page, world);
	await receive(page, [
		{ event: "settingsLoaded", settings: { agentsEnabled: "true" } },
		{ event: "agentCatalog", agents, projects: [], home: "/Users/example" },
		{
			event: "conversationsChanged",
			conversations: [{ tabId: "tab-agent", agentId: "codex-acp", title: "Summarize", state: "idle", unread: false, spaceId: space, spaceName: "Work", running: false }],
		},
		{ event: "conversationOpened", tabId: "tab-agent", agentId: "codex-acp", cwd: "/Users/example/Code/acme", state: "idle", checkpoints: [], updates: [] },
	]);
	const composer = page.getByRole("combobox", { name: "Message the agent" });
	await composer.fill("Half a thought");

	await page.getByText("Release notes").first().click();
	await expect(composer).toHaveCount(0);
	await page.getByText("Summarize").first().click();

	await expect(composer).toHaveValue("Half a thought");
});

test("a slash typed before the agent listed its commands starts it, and the commands open as they come", async ({ page }) => {
	const world = initialWorld();
	const space = world.activeSpaceId;
	world.tabsBySpace[space].push(tab("tab-agent", space, { title: "Summarize", url: "", kind: "agent", agentId: "codex-acp" } as never));
	world.treeItemsBySpace[space].push(treeItem("tab-agent", space, 5));
	world.activeTabBySpace[space] = "tab-agent";
	await bootChrome(page, world);
	await receive(page, [
		{ event: "settingsLoaded", settings: { agentsEnabled: "true" } },
		{ event: "agentCatalog", agents, projects: [], home: "/Users/example" },
		{
			event: "conversationsChanged",
			conversations: [{ tabId: "tab-agent", agentId: "codex-acp", title: "Summarize", state: "idle", unread: false, spaceId: space, spaceName: "Work", running: false }],
		},
		{ event: "conversationOpened", tabId: "tab-agent", agentId: "codex-acp", cwd: "/Users/example/Code/acme", state: "idle", checkpoints: [], updates: [] },
	]);
	await page.getByRole("combobox", { name: "Message the agent" }).pressSequentially("/re");

	const asked = (await sentCommands(page)).filter((command) => command.action === "loadConversationCommands");
	expect(asked).toEqual([expect.objectContaining({ payload: { tabId: "tab-agent" } })]);

	await receive(page, [{
		event: "conversationUpdate", tabId: "tab-agent",
		updates: [{ sessionUpdate: "available_commands_update", availableCommands: [{ name: "review", description: "Review the changes" }] }],
	}]);
	await expect(page.getByRole("option", { name: /review/ })).toBeVisible();
});

test("a conversation without a project shows no modes, while one in a project does", async ({ page }) => {
	const world = initialWorld();
	const space = world.activeSpaceId;
	world.tabsBySpace[space].push(tab("tab-agent", space, { title: "Sleep and memory", kind: "agent" } as never));
	world.activeTabBySpace[space] = "tab-agent";
	await bootChrome(page, world);
	const session = {
		sessionUpdate: "lilo_session",
		modes: { currentModeId: "default", availableModes: [{ id: "default", name: "Ask before edits" }, { id: "plan", name: "Plan" }] },
	};
	const open = (cwd: string) => receive(page, [
		{ event: "conversationOpened", tabId: "tab-agent", agentId: "claude-acp", cwd, state: "idle", checkpoints: [], updates: [session] },
	]);
	await receive(page, [
		{ event: "settingsLoaded", settings: { agentsEnabled: "true" } },
		{ event: "agentCatalog", agents, projects: [], home: "/Users/example" },
		{
			event: "conversationsChanged",
			conversations: [{ tabId: "tab-agent", agentId: "claude-acp", title: "Sleep and memory", state: "idle", unread: false, spaceId: space, spaceName: "Work", running: true }],
		},
	]);
	const composer = page.getByRole("combobox", { name: "Message the agent" });
	const mode = page.getByRole("button", { name: "Mode", exact: true });

	await open("/Users/example/Library/Application Support/Lilo/Agents/Folders/ab12cd34");
	await expect(composer).toHaveAttribute("placeholder", "Ask a follow-up, @ to add a tab");
	await expect(mode).toHaveCount(0);

	await open("/Users/example/Code/acme");
	await expect(mode).toContainText("Ask before edits");
	await expect(composer).toHaveAttribute("placeholder", "Reply, @ to add something, / for commands");
});
