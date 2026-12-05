<script lang="ts">
  import { fade } from "svelte/transition";
  import { conversationActions } from "./conversationActions";
  import { prefersReducedMotion } from "../../lib/motion/reducedMotion";
  import { MOTION } from "../../lib/motion/timings";
  import { t } from "../../lib/i18n/state.svelte";
  import type { FileDiff } from "./conversationModel";
  import { lineDiff, type DiffLine } from "./threadView";

  interface Props {
    tabId: string;
    /** Every edit of one file in this block, in order. */
    diffs: FileDiff[];
    /** The prompt these edits answered: Undo puts the file back as it was before it. */
    checkpoint: number;
    undone: boolean;
    /** The project folder: paths inside it show relative. */
    cwd: string;
  }

  let { tabId, diffs, checkpoint, undone, cwd }: Props = $props();

  const MAX_LINES = 400;
  let expanded = $state(false);
  // Only an opened diff pays for its lines; they stay once drawn, so closing can animate.
  let opened = $state(false);
  const path = $derived(diffs[0].path);
  const added = $derived(diffs.reduce((sum, diff) => sum + diff.added, 0));
  const removed = $derived(diffs.reduce((sum, diff) => sum + diff.removed, 0));
  // `null` separates one edit's lines from the next.
  const lines = $derived<(DiffLine | null)[]>(
    opened ? diffs.flatMap((diff, index) => (index ? [null, ...lineDiff(diff.oldText, diff.newText)] : lineDiff(diff.oldText, diff.newText))) : [],
  );
  const relative = $derived(cwd && path.startsWith(`${cwd}/`) ? path.slice(cwd.length + 1) : path);
  const slash = $derived(relative.lastIndexOf("/"));
</script>

<div class="diff-card">
  <div class="diff-head">
    <span class="diff-path" title={path}><span class="dir">{relative.slice(0, slash + 1)}</span><span class="name">{relative.slice(slash + 1)}</span></span>
    <span class="counts"><span class="count-added">+{added}</span> <span class="count-removed">-{removed}</span></span>
    <span class="spacer"></span>
    {#if undone}
      <span class="diff-state" in:fade={{ duration: prefersReducedMotion() ? 0 : MOTION.itemEnterMs }}>{t("agents.conversation.undone")}</span>
    {:else}
      <button type="button" class="diff-button undo" onclick={() => conversationActions.undoFile(tabId, path, checkpoint)}>
        {t("agents.conversation.undo")}
      </button>
    {/if}
    <button
      type="button"
      class="diff-button"
      aria-expanded={expanded}
      onclick={() => {
        expanded = !expanded;
        opened = true;
      }}
    >
      {expanded ? t("agents.conversation.hideChanges") : t("agents.conversation.showChanges")}
    </button>
  </div>
  <div class="diff-body" class:open={expanded} inert={!expanded}>
    <div class="diff-clip">
      {#if opened}
        <pre class="diff-lines">{#each lines.slice(0, MAX_LINES) as line, index (index)}{#if line}<span class="line {line.type}"><span class="line-number">{line.line}</span>{line.type === "added" ? "+" : line.type === "removed" ? "-" : " "} {line.text}
</span>{:else}<span class="hunk-gap"></span>{/if}{/each}</pre>
        {#if lines.length > MAX_LINES}
          <div class="diff-more">{t("agents.conversation.moreLines", { count: lines.length - MAX_LINES })}</div>
        {/if}
      {/if}
    </div>
  </div>
</div>

<style>
  .diff-card {
    min-width: 0;
    border-radius: var(--radius-md);
    background: var(--bg-secondary);
    box-shadow: inset 0 0 0 1px var(--border);
    overflow: hidden;
  }

  .diff-head {
    display: flex;
    align-items: center;
    gap: var(--space-8);
    height: 36px;
    padding: 0 var(--space-8) 0 var(--space-12);
  }

  .diff-path {
    display: flex;
    min-width: 0;
    white-space: nowrap;
    color: var(--text-primary);
    font: var(--font-size-sm) ui-monospace, "SF Mono", Menlo, monospace;
  }

  /* The folders give way first, so a long path keeps its filename. */
  .dir,
  .name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .dir {
    flex-shrink: 1;
    color: var(--text-secondary);
  }

  .name {
    flex-shrink: 0.01;
  }

  .counts {
    flex: none;
    font: var(--font-size-xs) ui-monospace, "SF Mono", Menlo, monospace;
    font-variant-numeric: tabular-nums;
    white-space: pre;
  }

  .count-added {
    color: var(--success-text);
  }

  .count-removed {
    color: var(--danger-text);
  }

  .spacer {
    flex: 1;
  }

  .diff-button {
    flex: none;
    height: 22px;
    padding: 0 var(--space-8);
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--text-secondary);
    font: inherit;
    font-size: var(--font-size-xs);
    font-weight: var(--font-weight-medium);
    cursor: pointer;
    transition:
      background var(--motion-duration-fast),
      color var(--motion-duration-fast),
      opacity var(--motion-duration-fast);
  }

  .diff-button:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .diff-button:active {
    background: var(--bg-pressed);
  }

  .diff-button:focus-visible {
    outline: var(--focus-outline);
    outline-offset: -2px;
  }

  /* Out of the way until the card is pointed at or focused, but still reachable by Tab. */
  .diff-button.undo {
    opacity: 0;
  }

  .diff-head:hover .undo,
  .undo:focus-visible {
    opacity: 1;
  }

  .diff-state {
    flex: none;
    color: var(--text-muted);
    font-size: var(--font-size-xs);
  }

  /* Closed, it takes no room: the card is its header alone. */
  .diff-body {
    display: grid;
    grid-template-rows: 0fr;
    opacity: 0;
    transition:
      grid-template-rows var(--motion-duration-fast) var(--motion-ease-standard),
      opacity var(--motion-duration-fast) ease;
  }

  .diff-body.open {
    border-top: 1px solid var(--separator);
    grid-template-rows: 1fr;
    opacity: 1;
    transition:
      grid-template-rows var(--motion-duration-normal) var(--motion-ease-spring),
      opacity var(--motion-duration-normal) ease;
  }

  .diff-clip {
    min-height: 0;
    overflow: hidden;
  }

  .diff-lines {
    margin: 0;
    padding: var(--space-6) 0;
    max-height: 420px;
    overflow: auto;
    font: var(--font-size-sm) / 20px ui-monospace, "SF Mono", Menlo, monospace;
    user-select: text;
  }

  .hunk-gap {
    display: block;
    margin: var(--space-4) 0;
    border-top: 1px dashed var(--separator);
  }

  .line {
    display: block;
    padding: 0 var(--space-12) 0 0;
    color: var(--text-muted);
    white-space: pre;
  }

  .line.added {
    background: color-mix(in srgb, var(--success-text) 8%, transparent);
    color: var(--success-text);
  }

  .line.removed {
    background: color-mix(in srgb, var(--danger-text) 8%, transparent);
    color: var(--danger-text);
  }

  .line-number {
    display: inline-block;
    width: 36px;
    padding-right: var(--space-10);
    box-sizing: border-box;
    text-align: right;
    color: var(--text-muted);
    opacity: 0.7;
    user-select: none;
  }

  .diff-more {
    padding: var(--space-4) var(--space-12) var(--space-6);
    color: var(--text-muted);
    font-size: var(--font-size-xs);
  }
</style>
