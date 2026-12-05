<script lang="ts" module>
  import { getFormatLocale, t } from "../../lib/i18n/state.svelte";
  import type { FileDiff, ToolCallItem, ToolKind } from "./conversationModel";
  import type { IconName } from "../ui/icons";

  const KIND_ICONS: Record<ToolKind, IconName> = {
    read: "eye",
    edit: "pen",
    delete: "trash",
    move: "move",
    search: "search",
    execute: "terminal",
    think: "brain",
    fetch: "globe",
    switch_mode: "switch",
    other: "wrench",
  };
  const FILE_KINDS = new Set<ToolKind>(["read", "edit", "delete", "move"]);
  const SUMMARY_KINDS = new Set<ToolKind>(["read", "execute", "search", "fetch", "think"]);
  // Lilo's own browser tools, reached through its MCP server.
  const BROWSER_TOOL = /\blilo\b|mcp__lilo|tabs_|navigate|computer/i;
  const OUTPUT_TAIL = 12;
  const MAX_OUTPUT = 20000;
  // Shared by every block of a conversation: a formatter is costly to build.
  const listFormat = $derived(new Intl.ListFormat(getFormatLocale(), { type: "conjunction" }));

  interface CallView {
    call: ToolCallItem;
    browser: boolean;
    /** The verb's i18n key; null when the title is shown as is. */
    verb: string | null;
    target: string;
    path: boolean;
    command: boolean;
    subagent: boolean;
    /** The sub-agent's kind, when the agent names it. */
    role: string;
    /** The JavaScript a browser call ran, shown above its result. */
    script: string;
    /** The host a browser call opened, which names the site in the block's summary. */
    site: string;
  }

  // Agents describe calls differently: the raw input names the file, command or query when there is one.
  export function describe(call: ToolCallItem, cwd: string): CallView {
    const input = (call.rawInput !== null && typeof call.rawInput === "object" ? call.rawInput : {}) as Record<string, unknown>;
    // A step still running reads in the present: "Editing", "Opening".
    const active = call.status === "in_progress" || call.status === "pending";
    // A file, command or search step is never one: its title holds a path or command that can say "lilo" too.
    const browser =
      !FILE_KINDS.has(call.toolKind) &&
      call.toolKind !== "execute" &&
      call.toolKind !== "search" &&
      (BROWSER_TOOL.test(call.title) ||
        ["server", "tool", "name"].some((key) => typeof input[key] === "string" && BROWSER_TOOL.test(input[key] as string)));
    const view = { call: { ...call }, browser, verb: null, target: call.title, path: false, command: false, subagent: false, role: "", script: "", site: "" };
    // claude-agent-acp names the sub-agent's kind in `subagent_type`, before its first call arrives.
    if (call.children.length || typeof input.subagent_type === "string") {
      const role = typeof input.subagent_type === "string" ? input.subagent_type : "";
      return { ...view, subagent: true, role, target: typeof input.description === "string" && input.description ? input.description : call.title };
    }
    if (call.toolKind === "execute") {
      const command = input.command;
      // Codex sends argv, usually ["bash", "-lc", script].
      const line = Array.isArray(command)
        ? command.length === 3 && command[1] === "-lc" ? String(command[2]) : command.join(" ")
        : typeof command === "string" ? command : call.title.replace(/^`(.*)`$/, "$1");
      return { ...view, target: line, command: true };
    }
    const path = FILE_KINDS.has(call.toolKind);
    const target = path
      ? input.file_path ?? input.path ?? input.notebook_path ?? call.locations[0]?.path
      : call.toolKind === "search" ? input.pattern ?? input.query
      : call.toolKind === "fetch" ? input.url ?? input.query
      : null;
    if (browser) {
      // Codex wraps an MCP call as { server, tool, arguments }; Claude names it mcp__lilo__<tool>.
      const name = typeof input.tool === "string" ? input.tool : call.title.replace(/^(mcp__lilo__|.*?\blilo\b\W*)/i, "");
      const args = (typeof input.tool === "string" && input.arguments !== null && typeof input.arguments === "object" ? input.arguments : input) as Record<string, unknown>;
      const code = name === "javascript_tool" ? args.text : name === "run" ? args.code : "";
      const script = typeof code === "string" ? code : "";
      const url = name === "navigate" && typeof args.url === "string" ? args.url : "";
      const site = /^(back|forward|reload|file:.*)$/.test(url) ? "" : url.replace(/^https?:\/\//, "").split(/[/?#]/)[0];
      return { ...view, target: browserStep(name, args, call.output, active), script, site };
    }
    if (typeof target !== "string" || !target) return { ...view, target: call.title };
    const shown = path && cwd && target.startsWith(`${cwd}/`) ? target.slice(cwd.length + 1) : target;
    return { ...view, verb: `agents.work.${active ? "verbActive" : "verb"}.${call.toolKind}`, target: shown, path };
  }

  // What a Lilo browser call did, in words: its arguments stream in, so a partial call says it in general terms.
  function browserStep(name: string, args: Record<string, unknown>, output: string, active: boolean): string {
    const text = (key: string) => (typeof args[key] === "string" ? (args[key] as string) : "");
    const step = (key: string, values?: Record<string, string>) => t(`agents.work.${active ? "browserActive" : "browser"}.${key}`, values);
    // A local file reads by its name: its absolute path is mostly folders the user knows already.
    const url = text("url").replace(/^https?:\/\//, "").replace(/^file:\/\/.*\//, "").replace(/\/$/, "");
    switch (name) {
      case "tabs_close_mcp": return step("closeTab");
      case "navigate":
        if (url === "back" || url === "forward" || url === "reload") return step(url);
        return url ? step("open", { url }) : step("openPage");
      case "read_page": case "get_page_text": return step("read");
      case "find": return text("query") ? step("find", { query: text("query") }) : step("search");
      case "form_input": return step("form");
      case "javascript_tool": return step("script");
      case "browser_batch": case "run": return step("batch");
      case "wait_for": return step("waitFor");
      case "fetch": return url ? step("request", { url }) : step("requestAny");
      case "computer":
        switch (text("action")) {
          case "": return step("interact");
          case "screenshot": return step("screenshot");
          case "left_click": case "right_click": case "double_click": case "triple_click": {
            // Lilo's reply names the element hit, as `Clicked button "Add" at (x, y)`.
            const hit = /^(?:Right-)?[Cc]licked [^"\n]*"([^"\n]+)"/.exec(output);
            return hit ? step("clickOn", { name: hit[1] }) : step("click");
          }
          case "type": case "insert_text": return step("type", { text: text("text") });
          case "key": return step("key", { keys: text("text") });
          case "scroll": case "scroll_to": return step("scroll");
          case "wait": return step("waitFor");
          default: return step("interact");
        }
      default: return name;
    }
  }
</script>

<script lang="ts">
  import { untrack } from "svelte";
  import { cubicOut } from "svelte/easing";
  import { SvelteSet } from "svelte/reactivity";
  import { fade } from "svelte/transition";
  import { prefersReducedMotion } from "../../lib/motion/reducedMotion";
  import { restingFly } from "../../lib/motion/restingTransitions";
  import { MOTION } from "../../lib/motion/timings";
  import DiffCard from "./DiffCard.svelte";
  import Icon from "../ui/Icon.svelte";
  import Markdown from "./Markdown.svelte";
  import MascotGlyph from "./MascotGlyph.svelte";
  import ThreadImage from "./ThreadImage.svelte";
  import { formatDuration } from "./threadView";

  interface Props {
    tabId: string;
    /** Consecutive tool calls of one turn, mutated in place: `sig` changes when any of them does. */
    calls: ToolCallItem[];
    sig: string;
    /** The turn ended: the block folds to its summary unless opened by hand. */
    done: boolean;
    /** Calls arriving now rise in; replayed ones draw still. */
    live: boolean;
    cwd: string;
    promptIndex: number;
    undone: Set<string>;
  }

  let { tabId, calls, sig, done, live, cwd, promptIndex, undone }: Props = $props();

  let userOpen = $state<boolean | null>(null);
  // `calls` is a new array on every frame of the thread: only `sig` says the calls changed.
  const views = $derived.by(() => {
    void sig;
    return untrack(() => calls).map((call) => describe(call, cwd));
  });
  // A block where something failed stays open when the turn ends: that is what to read first.
  const failed = $derived(views.some((view) => view.call.status === "failed" && !view.call.stopped));
  const open = $derived(userOpen ?? (!done || failed));
  // A folded block from the replay builds its rows on first open.
  let opened = $state(untrack(() => !done || failed));
  const toggled = new SvelteSet<string>();
  const fullOutput = new SvelteSet<string>();

  const summary = $derived.by(() => {
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local to one run
    const counts = new Map<string, number>();
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local to one run
    const files = new Set<string>();
    let added = 0;
    let removed = 0;
    let images = 0;
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local to one run
    const sites = new Set<string>();
    for (const view of views) {
      images += view.call.images.length;
      if (view.site) sites.add(view.site);
      if (view.subagent) {
        counts.set("agent", (counts.get("agent") ?? 0) + 1);
        for (const child of view.call.children) {
          for (const diff of child.diffs) {
            files.add(diff.path);
            added += diff.added;
            removed += diff.removed;
          }
        }
        continue;
      }
      const kind = view.call.toolKind;
      const category = view.browser ? "browser" : FILE_KINDS.has(kind) && kind !== "read" ? "edit" : SUMMARY_KINDS.has(kind) ? kind : "tool";
      if (category !== "edit") {
        counts.set(category, (counts.get(category) ?? 0) + 1);
        continue;
      }
      // Holds the place of edits in the summary; the count is the files touched.
      counts.set("edit", 0);
      if (!view.call.diffs.length) files.add(view.call.toolCallId);
      for (const diff of view.call.diffs) {
        files.add(diff.path);
        added += diff.added;
        removed += diff.removed;
      }
    }
    if (files.size) counts.set("edit", files.size);
    // Browser actions on a single site name it, as the steps on files name the file.
    const site = sites.size === 1 ? [...sites][0] : "";
    const text = listFormat.format(
      [...counts].map(([category, count]) =>
        category === "browser" && site ? t("agents.work.summary.browserOn", { count, site }) : t(`agents.work.summary.${category}`, { count }),
      ),
    );
    return { text: text.charAt(0).toUpperCase() + text.slice(1), added, removed, images };
  });

  // One row per file, at its first edit in the list: Undo puts back the whole file, not one edit.
  const edits = $derived.by(() => {
    void sig;
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- rebuilt on each change
    const rows = new Map<string, FileDiff[][]>();
    const group = (list: ToolCallItem[]) => {
      // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local to one run
      const byPath = new Map<string, FileDiff[]>();
      for (const call of list) {
        group(call.children);
        for (const diff of call.diffs) {
          const diffs = byPath.get(diff.path);
          if (diffs) {
            diffs.push(diff);
            continue;
          }
          const fresh = [diff];
          byPath.set(diff.path, fresh);
          let own = rows.get(call.toolCallId);
          if (!own) rows.set(call.toolCallId, (own = []));
          own.push(fresh);
        }
      }
    };
    group(untrack(() => calls));
    return rows;
  });

  const running = $derived(views.some((view) => view.call.status === "in_progress" || view.call.status === "pending"));
  const enter = $derived(live && !done && !prefersReducedMotion() ? MOTION.itemEnterMs : 0);

  // A running command's clock: written in place once a second, never a re-render.
  function elapsed(since: number) {
    return (el: HTMLElement) => {
      const tick = () => (el.textContent = formatDuration(Date.now() - since));
      tick();
      const timer = setInterval(tick, 1000);
      return () => clearInterval(timer);
    };
  }

  // What a folded sub-agent row says: its latest step while it works, then the first line of its report.
  function subagentLine(call: ToolCallItem): string {
    if (call.status !== "in_progress" && call.status !== "pending") {
      return call.output.split("\n").find((line) => line.trim())?.replace(/[#*_`>]/g, "").trim() ?? "";
    }
    const last = call.children.at(-1);
    if (!last) return "";
    const step = describe(last, cwd);
    return step.command ? `$ ${step.target}` : step.verb ? `${t(step.verb)} ${step.target}` : step.target;
  }
</script>

{#snippet status(call: ToolCallItem)}
  <span class="status" class:worded={call.stopped}>
    {#if call.status === "in_progress"}
      <span class="spinner" role="img" aria-label={t("agents.tool.status.in_progress")} out:fade={{ duration: enter && MOTION.itemExitMs }}></span>
    {:else if call.status === "pending"}
      <span class="spinner pending" role="img" aria-label={t("agents.tool.status.pending")} out:fade={{ duration: enter && MOTION.itemExitMs }}></span>
    {:else if call.stopped}
      <span class="stopped">{t("agents.turn.stopped")}</span>
    {:else if call.status === "failed"}
      <span class="failed" role="img" aria-label={t("agents.tool.status.failed")} in:fade={{ duration: enter }}><Icon name="alert" size={13} /></span>
    {:else}
      <span class="done-check" class:fresh={enter > 0} in:fade={{ duration: enter }}><Icon name="check" size={12} /></span>
    {/if}
  </span>
{/snippet}

{#snippet icon(view: CallView)}
  <span class="call-icon" class:command={view.command}>
    {#if view.browser}<MascotGlyph />{:else}<Icon name={KIND_ICONS[view.call.toolKind] ?? "wrench"} size={14} />{/if}
  </span>
{/snippet}

{#snippet callBlock(view: CallView)}
  {@const call = view.call}
  {@const duration = call.startedAt !== null && call.endedAt !== null && call.endedAt - call.startedAt >= 1000
    ? formatDuration(call.endedAt - call.startedAt)
    : ""}
  <!-- An edit to files that already have their row draws nothing. -->
  {#if !call.diffs.length || view.subagent || edits.has(call.toolCallId) || call.images.length}
  {@const runningCommand = view.command && call.status === "in_progress"}
  <div class="call" class:running-command={runningCommand} in:restingFly={{ duration: enter, easing: cubicOut, x: 0, y: 4 }}>
    {#if view.subagent}
      {@const shown = toggled.has(call.toolCallId)}
      {@const line = subagentLine(call)}
      <button
        type="button"
        class="call-row expandable subagent"
        aria-expanded={shown}
        onclick={() => {
          if (!toggled.delete(call.toolCallId)) toggled.add(call.toolCallId);
        }}
      >
        <span class="call-icon"><Icon name="bot" size={14} /></span>
        <span class="subagent-text">
          <span class="call-label">
            {#if view.role}<span class="role">{view.role}</span>{/if}
            <span class="target">{view.target || t("agents.tool.untitled")}</span>
          </span>
          {#if line}<span class="subagent-line" class:error={call.status === "failed"}>{line}</span>{/if}
        </span>
        {#if duration}<span class="duration">{duration}</span>{/if}
        {@render status(call)}
      </button>
      {#if shown}
        <div class="subagent-body" in:restingFly={{ duration: prefersReducedMotion() ? 0 : MOTION.itemEnterMs, easing: cubicOut, x: 0, y: -4 }}>
          {#if call.children.length}
            <!-- Fresh views each time: the calls are mutated in place, so the same objects would not redraw. -->
            <div class="calls">
              {#each call.children.map((child) => describe(child, cwd)) as child (child.call.toolCallId)}
                {@render callBlock(child)}
              {/each}
            </div>
          {/if}
          {#if line && call.status !== "in_progress" && call.status !== "pending"}
            <div class="report"><Markdown text={call.output} {tabId} {cwd} /></div>
          {/if}
        </div>
      {/if}
    {:else if call.diffs.length}
      {#each edits.get(call.toolCallId) ?? [] as diffs (diffs[0].path)}
        <DiffCard {tabId} {diffs} {cwd} checkpoint={Math.max(promptIndex, 0)} undone={undone.has(diffs[0].path)} />
      {/each}
    {:else}
      <!-- Claude's adapter wraps a command's output in a Markdown fence, and a refused call in a tool_use_error tag; the block below is already code. -->
      {@const fenced = call.output.startsWith("```") ? call.output.replace(/^```[^\n]*\n?/, "").replace(/\n?```\s*$/, "") : call.output}
      {@const text = fenced.replace(/^<tool_use_error>([\s\S]*?)<\/tool_use_error>\s*$/, "$1")}
      {@const output = text.length > 0}
      <!-- A command too long or tall for its row opens to show it whole, output or not. -->
      {@const longCommand = view.command && (view.target.length > 48 || view.target.includes("\n"))}
      {@const expandable = output || longCommand || view.script !== "" || (!view.command && call.locations.length > 0)}
      <!-- A running or failed command opens on its output; a click flips whichever way it starts. -->
      {@const showOutput = expandable && toggled.has(call.toolCallId) !== (runningCommand || (view.command && call.status === "failed" && !call.stopped))}
      <button
        type="button"
        class="call-row"
        class:expandable
        class:whole={view.command && showOutput}
        aria-expanded={expandable ? showOutput : undefined}
        disabled={!expandable}
        onclick={() => {
          if (!toggled.delete(call.toolCallId)) toggled.add(call.toolCallId);
        }}
      >
        {@render icon(view)}
        {#if view.command}
          <span class="call-label mono"><span class="prompt" aria-hidden="true">$</span> {view.target}</span>
        {:else if view.verb}
          <span class="call-label">
            <span class="verb">{t(view.verb)}</span>
            {#if view.path}
              {@const slash = view.target.lastIndexOf("/")}
              <span class="target path"><span class="dir">{view.target.slice(0, slash + 1)}</span><span class="name">{view.target.slice(slash + 1)}</span></span>
            {:else}
              <span class="target">{view.target}</span>
            {/if}
          </span>
        {:else}
          <span class="call-label">{view.target || t("agents.tool.untitled")}</span>
        {/if}
        {#if view.command && call.exitCode !== null && call.exitCode !== 0}
          <span class="exit">{t("agents.work.exit", { code: call.exitCode })}</span>
        {/if}
        {#if runningCommand && call.startedAt !== null}
          <span class="duration" {@attach elapsed(call.startedAt)}></span>
          <span class="stop-hint">{t("agents.status.stopHint")}</span>
        {:else if duration}<span class="duration">{duration}</span>{/if}
        {@render status(call)}
      </button>
      {#if showOutput && (output || !view.command)}
        {@const lines = text.split("\n")}
        {@const all = fullOutput.has(call.toolCallId)}
        <div class="detail" in:restingFly={{ duration: prefersReducedMotion() ? 0 : MOTION.itemEnterMs, easing: cubicOut, x: 0, y: -4 }}>
          {#if !view.command}
            {#each call.locations as location, index (index)}
              <div class="location">{location.path}{location.line ? `:${location.line}` : ""}</div>
            {/each}
          {/if}
          {#if view.script}<pre class="output script">{view.script}</pre>{/if}
          {#if output}
            <!-- Blank lines at the top of what shows say nothing: the box starts on the first line of text. -->
            {#if runningCommand}
              <!-- Keyed by line number: only a line that arrives rises in. -->
              {@const first = Math.max(0, lines.length - OUTPUT_TAIL)}
              <pre class="output">{#each lines.slice(first) as line, index (first + index)}<span class="output-line" class:live={enter > 0}>{line}</span>{/each}</pre>
            {:else}
              <pre class="output" class:failed={call.status === "failed" && !call.stopped}>{(all
                  ? text.slice(0, MAX_OUTPUT)
                  : lines.slice(-OUTPUT_TAIL).join("\n")
                ).replace(/^\s*\n/, "")}</pre>
            {/if}
            {#if lines.length > OUTPUT_TAIL}
              <button
                type="button"
                class="show-all"
                onclick={() => {
                  if (!fullOutput.delete(call.toolCallId)) fullOutput.add(call.toolCallId);
                }}
              >{all ? t("agents.work.showLess") : t("agents.work.showAll", { count: lines.length })}</button>
            {/if}
          {/if}
        </div>
      {/if}
    {/if}
    {#if call.images.length}
      <div class="call-images">
        {#each call.images as image, index (index)}
          <ThreadImage src={image.src} alt={image.alt} small />
        {/each}
      </div>
    {/if}
  </div>
  {/if}
{/snippet}

<div class="work">
  <button
    type="button"
    class="work-head"
    aria-expanded={open}
    onclick={() => {
      userOpen = !open;
      opened = true;
    }}
  >
    <span class="chevron" class:open><Icon name="chevronRight" size={11} /></span>
    <span class="work-summary">{summary.text}</span>
    {#if summary.added || summary.removed}
      <span class="count-added">+{summary.added}</span>
      <span class="count-removed">-{summary.removed}</span>
    {/if}
    {#if summary.images}
      <span class="image-count" role="img" aria-label={t("agents.work.images", { count: summary.images })}>
        <Icon name="image" size={12} />{summary.images}
      </span>
    {/if}
    {#if failed}
      <span class="failed" role="img" aria-label={t("agents.tool.status.failed")}><Icon name="alert" size={12} /></span>
    {/if}
    {#if running && !open}
      <span class="spinner" aria-hidden="true"></span>
    {/if}
  </button>
  <div class="expand" class:open inert={!open}>
    <div class="expand-clip">
      {#if opened}
        <div class="calls">
          {#each views as view (view.call.toolCallId)}
            {@render callBlock(view)}
          {/each}
        </div>
      {/if}
    </div>
  </div>
</div>

<style>
  .work {
    display: flex;
    flex-direction: column;
  }

  .work-head,
  .call-row,
  .show-all {
    display: flex;
    align-items: center;
    gap: var(--space-8);
    border: 0;
    background: none;
    font: inherit;
    text-align: left;
  }

  .work-head {
    align-self: flex-start;
    max-width: 100%;
    height: var(--control-height-md);
    padding: 0 var(--space-8);
    margin-left: calc(-1 * var(--space-8));
    border-radius: var(--radius-sm);
    color: var(--text-muted);
    font-size: var(--font-size-sm);
    cursor: pointer;
    transition:
      background var(--motion-duration-fast),
      color var(--motion-duration-fast);
  }

  .work-head:hover {
    background: var(--bg-hover);
    color: var(--text-secondary);
  }

  .work-summary {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .chevron {
    flex: none;
    display: inline-flex;
    color: var(--text-muted);
    transition: transform var(--motion-duration-normal) var(--motion-ease-spring);
  }

  .chevron.open {
    transform: rotate(90deg);
  }

  .count-added,
  .count-removed {
    flex: none;
    font-variant-numeric: tabular-nums;
  }

  .count-added {
    color: var(--success-text);
  }

  .image-count {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    color: var(--text-muted);
    font-size: var(--font-size-xs);
    font-variant-numeric: tabular-nums;
  }

  .call-images {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-6);
    padding: 0 0 var(--space-4) var(--space-20);
  }

  .count-removed {
    color: var(--danger-text);
  }

  .expand {
    display: grid;
    grid-template-rows: 0fr;
    opacity: 0;
    transition:
      grid-template-rows var(--motion-duration-fast) var(--motion-ease-spring),
      opacity var(--motion-duration-fast) ease;
  }

  .expand.open {
    grid-template-rows: 1fr;
    opacity: 1;
    transition-duration: var(--motion-duration-overlay), var(--motion-duration-normal);
  }

  .expand-clip {
    min-height: 0;
    overflow: hidden;
  }

  .calls {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin: var(--space-2) 0 0 var(--space-4);
    padding-left: var(--space-10);
    border-left: 1px solid var(--separator);
  }

  .call {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    min-width: 0;
  }

  .call-row {
    width: 100%;
    min-height: 26px;
    padding: 0 var(--space-6);
    margin-left: calc(-1 * var(--space-6));
    border-radius: var(--radius-sm);
    color: var(--text-secondary);
    font-size: var(--font-size-sm);
  }

  .call-row:disabled {
    cursor: default;
  }

  .call-row.expandable {
    cursor: pointer;
  }

  .call-row.expandable:hover {
    background: var(--bg-hover);
  }

  .call-row.whole {
    align-items: flex-start;
    padding-block: var(--space-4);
  }

  /* Wrapped lines hang under the command, clear of its "$ ". */
  .call-row.whole .mono {
    padding-left: 2ch;
    text-indent: -2ch;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .call-row.subagent {
    padding-block: var(--space-2);
  }

  .subagent-text {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .role {
    flex: none;
    padding: 0 var(--space-4);
    border-radius: var(--radius-sm);
    background: var(--bg-secondary);
    color: var(--text-primary);
    font-size: var(--font-size-xs);
  }

  .subagent-line {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-muted);
    font-size: var(--font-size-xs);
  }

  .subagent-line.error {
    color: var(--danger-text);
  }

  .subagent-body {
    display: flex;
    flex-direction: column;
    gap: var(--space-6);
    padding-bottom: var(--space-4);
  }

  .report {
    max-height: 320px;
    overflow: auto;
    margin-left: var(--space-20);
    padding: var(--space-8) var(--space-10);
    border-radius: var(--radius-md);
    border: 1px solid var(--separator);
    background: var(--bg-secondary);
    font-size: var(--font-size-sm);
    user-select: text;
  }

  .call-icon {
    flex: none;
    display: inline-flex;
    color: var(--text-muted);
  }

  .call-icon :global(.mascot-glyph) {
    width: 14px;
    height: 14px;
  }

  .call-label {
    display: flex;
    gap: var(--space-4);
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  .verb {
    flex: none;
  }

  .target {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    color: var(--text-primary);
  }

  .target.path {
    display: flex;
  }

  /* The folders give way first, so a long path keeps its filename. */
  .dir,
  .name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .dir {
    color: var(--text-secondary);
  }

  .name {
    flex-shrink: 0.01;
    font-weight: var(--font-weight-medium);
  }

  .mono {
    display: block;
    color: var(--text-primary);
    font: var(--font-size-xs) ui-monospace, "SF Mono", Menlo, monospace;
  }

  .prompt {
    color: var(--text-muted);
  }

  .exit {
    flex: none;
    color: var(--danger-text);
    font-size: var(--font-size-xs);
  }

  .duration {
    flex: none;
    margin-left: auto;
    color: var(--text-muted);
    font-size: var(--font-size-xs);
    font-variant-numeric: tabular-nums;
  }

  .status {
    flex: none;
    display: grid;
    width: 14px;
    height: 14px;
    margin-left: auto;
  }

  .status.worded {
    width: auto;
  }

  .duration + .status {
    margin-left: 0;
  }

  .status > * {
    grid-area: 1 / 1;
    place-self: center;
  }

  .failed {
    display: inline-flex;
    color: var(--danger-text);
  }

  .stopped {
    color: var(--text-muted);
    font-size: var(--font-size-xs);
  }

  .done-check {
    display: inline-flex;
    color: var(--text-muted);
    opacity: 0.6;
  }

  /* A call finishing now flashes its check, then settles to the quiet one. */
  .done-check.fresh {
    color: var(--success-text);
    animation: check-settle 1.2s var(--motion-ease-standard) forwards;
  }

  @keyframes check-settle {
    0%,
    40% {
      opacity: 1;
    }

    100% {
      opacity: 0.45;
    }
  }

  .spinner {
    flex: none;
    width: 12px;
    height: 12px;
    box-sizing: border-box;
    border-radius: var(--radius-chip);
    border: 1.5px solid var(--border);
    border-top-color: var(--accent-ring);
    animation: spin 0.9s linear infinite;
  }

  .spinner.pending {
    animation: none;
    border-color: var(--border);
  }

  /* A spinner keeps turning under Reduce motion: it is the only sign that work goes on. */
  @media (prefers-reduced-motion: reduce) {
    .spinner:not(.pending) {
      animation-duration: 0.9s !important;
      animation-iteration-count: infinite !important;
    }
  }

  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }

  .stop-hint {
    flex: none;
    color: var(--text-muted);
    font-size: var(--font-size-xs);
  }

  .running-command {
    gap: 0;
    border-radius: var(--radius-md);
    background: var(--bg-secondary);
    box-shadow: inset 0 0 0 1px var(--border);
    overflow: hidden;
  }

  .running-command .call-row {
    align-items: center;
    min-height: 34px;
    margin: 0;
    padding: 0 var(--space-10) 0 var(--space-12);
    padding-block: 0;
    border-radius: 0;
    border-bottom: 1px solid var(--separator);
  }

  .running-command .detail {
    padding: 0;
  }

  .running-command .output {
    max-height: none;
    padding: var(--space-8) var(--space-12);
    border: 0;
    border-radius: 0;
    background: none;
    line-height: 1.7;
  }

  .output-line {
    display: block;
    min-height: 1lh;
  }

  .output-line.live {
    animation: output-line-in var(--motion-duration-normal) var(--motion-ease-spring);
  }

  @keyframes output-line-in {
    from {
      opacity: 0;
      transform: translateY(3px);
    }
  }

  .detail {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    padding: 0 0 var(--space-4) var(--space-20);
  }

  .location {
    color: var(--text-muted);
    font: var(--font-size-xs) ui-monospace, "SF Mono", Menlo, monospace;
  }

  .output {
    margin: 0;
    max-height: 320px;
    overflow: auto;
    padding: var(--space-8) var(--space-10);
    border-radius: var(--radius-md);
    border: 1px solid var(--separator);
    /* The code blocks' neutral, never the Space's tint: output reads the same in every Space. */
    background: color-mix(in srgb, var(--text-primary) 4%, var(--bg-primary));
    color: var(--text-secondary);
    font: var(--font-size-xs)/1.5 ui-monospace, "SF Mono", Menlo, monospace;
    white-space: pre;
    user-select: text;
  }

  .output.script {
    color: var(--text-primary);
  }

  .output.failed {
    border-color: color-mix(in srgb, var(--danger) 35%, transparent);
  }

  .show-all {
    align-self: flex-start;
    height: 20px;
    padding: 0 var(--space-6);
    margin-left: calc(-1 * var(--space-6));
    border-radius: var(--radius-sm);
    color: var(--text-secondary);
    font-size: var(--font-size-xs);
    cursor: pointer;
  }

  .show-all:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  button:focus-visible {
    outline: var(--focus-outline);
    outline-offset: -2px;
  }
</style>
