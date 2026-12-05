<script lang="ts">
  import { cubicOut } from "svelte/easing";
  import { t } from "../../lib/i18n/state.svelte";
  import { prefersReducedMotion } from "../../lib/motion/reducedMotion";
  import { restingFly } from "../../lib/motion/restingTransitions";
  import { MOTION } from "../../lib/motion/timings";
  import Icon from "../ui/Icon.svelte";
  import type { PlanEntry } from "./conversationModel";

  interface Props {
    entries: PlanEntry[];
    /** Over the composer, joined to it; in the thread, a box of its own. */
    docked?: boolean;
  }

  let { entries, docked = true }: Props = $props();

  let expanded = $state(false);
  const done = $derived(entries.filter((entry) => entry.status === "completed").length);
  // The step under way, else the next one: what the collapsed tray says the agent is on.
  const current = $derived(entries.find((entry) => entry.status === "in_progress") ?? entries.find((entry) => entry.status === "pending"));
</script>

<div class="plan-tray" class:docked in:restingFly={{ duration: prefersReducedMotion() ? 0 : MOTION.itemEnterMs, easing: cubicOut, x: 0, y: 8 }}>
  <button type="button" class="plan-summary" aria-expanded={expanded} onclick={() => (expanded = !expanded)}>
    <span class="chevron" class:open={expanded}><Icon name="chevronRight" size={11} /></span>
    <span class="plan-title">{t("agents.conversation.plan")}</span>
    <span class="count">{t("agents.conversation.planProgress", { done, total: entries.length })}</span>
    <span class="current">{current?.content ?? t("agents.conversation.planDone", { count: done })}</span>
    <span class="progress" aria-hidden="true"><span class="progress-fill" style:width="{(done / entries.length) * 100}%"></span></span>
  </button>
  <div class="expand" class:open={expanded} inert={!expanded}>
    <div class="expand-clip">
      <ul class="entries">
        {#each entries as entry, index (index)}
          <li class="entry {entry.status}">
            {#if entry.status === "completed"}
              <span class="mark done" aria-hidden="true"><Icon name="check" size={8} /></span>
            {:else if entry.status === "in_progress"}
              <span class="mark spinner" aria-hidden="true"></span>
            {:else}
              <span class="mark todo" aria-hidden="true"></span>
            {/if}
            <span class="entry-text">{entry.content}</span>
            <span class="visually-hidden">{t(`agents.conversation.planStatus.${entry.status}`)}</span>
          </li>
        {/each}
      </ul>
    </div>
  </div>
</div>

<style>
  .plan-tray {
    box-sizing: border-box;
    color: var(--text-secondary);
    font-size: var(--font-size-sm);
  }

  /* Docked, a tab over the composer's top edge: the composer, drawn after it, covers its bottom 4. */
  .plan-tray.docked {
    width: calc(100% - var(--space-24));
    margin-bottom: calc(-1 * var(--space-4));
    padding: 0 var(--space-6) var(--space-4);
    border-radius: var(--radius-box) var(--radius-box) 0 0;
    background: var(--bg-hover);
    box-shadow: inset 0 0 0 1px var(--separator);
  }

  /* In the thread, a row like the work around it: the same height, hover and inset. */
  .plan-tray:not(.docked) {
    align-self: flex-start;
    width: min(100%, 420px);
  }

  .plan-tray:not(.docked) .plan-summary {
    margin-left: calc(-1 * var(--space-8));
    border-radius: var(--radius-sm);
  }

  .plan-tray:not(.docked) .plan-summary:hover {
    background: var(--bg-hover);
  }

  .plan-summary {
    display: flex;
    align-items: center;
    gap: var(--space-8);
    width: 100%;
    min-width: 0;
    height: 32px;
    padding: 0 var(--space-8);
    border: 0;
    background: none;
    color: inherit;
    font: inherit;
    text-align: start;
    cursor: pointer;
  }

  .plan-summary:focus-visible {
    outline: var(--focus-outline);
    outline-offset: -2px;
    border-radius: var(--radius-sm);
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

  .plan-title {
    flex: none;
    color: var(--text-primary);
    font-weight: var(--font-weight-semibold);
  }

  .count {
    flex: none;
    color: var(--text-muted);
    font-variant-numeric: tabular-nums;
  }

  .current {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    color: var(--text-muted);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .progress {
    flex: none;
    width: 64px;
    height: 4px;
    border-radius: var(--radius-2xs);
    background: var(--bg-pressed);
    overflow: hidden;
  }

  .progress-fill {
    display: block;
    height: 100%;
    border-radius: var(--radius-2xs);
    background: var(--accent-ring);
    transition: width var(--motion-duration-overlay) var(--motion-ease-spring);
  }

  .expand {
    display: grid;
    grid-template-rows: 0fr;
    opacity: 0;
    transition:
      grid-template-rows var(--motion-duration-fast) var(--motion-ease-standard),
      opacity var(--motion-duration-fast) ease;
  }

  .expand.open {
    grid-template-rows: 1fr;
    opacity: 1;
    transition:
      grid-template-rows var(--motion-duration-normal) var(--motion-ease-spring),
      opacity var(--motion-duration-normal) ease;
  }

  .expand-clip {
    min-height: 0;
    overflow: hidden;
  }

  .entries {
    display: flex;
    flex-direction: column;
    gap: var(--space-8);
    max-height: 180px;
    margin: 0;
    padding: var(--space-2) var(--space-8) var(--space-12) 28px;
    overflow-y: auto;
    list-style: none;
  }

  .entry {
    display: flex;
    align-items: center;
    gap: var(--space-8);
    transition: color var(--motion-duration-normal);
  }

  .entry.in_progress {
    color: var(--text-primary);
    font-weight: var(--font-weight-medium);
  }

  .entry.completed {
    color: var(--text-muted);
  }

  .entry.completed .entry-text {
    text-decoration: line-through;
  }

  .mark {
    flex: none;
    display: grid;
    place-items: center;
    width: 12px;
    height: 12px;
    box-sizing: border-box;
    border-radius: 50%;
  }

  .mark.todo {
    box-shadow: inset 0 0 0 1.5px var(--border);
  }

  .mark.done {
    background: var(--accent);
    color: var(--accent-text);
    animation: plan-check-in var(--motion-duration-normal) var(--motion-ease-spring);
  }

  .mark.spinner {
    border: 1.5px solid var(--border);
    border-top-color: var(--accent-ring);
    animation: plan-spin 0.9s linear infinite;
  }

  @keyframes plan-check-in {
    from {
      opacity: 0;
      transform: scale(0.4);
    }
  }

  @keyframes plan-spin {
    to {
      transform: rotate(360deg);
    }
  }

  /* A spinner keeps turning under Reduce motion: it is the only sign that work goes on. */
  @media (prefers-reduced-motion: reduce) {
    .mark.spinner {
      animation-duration: 0.9s !important;
      animation-iteration-count: infinite !important;
    }
  }

  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
</style>
