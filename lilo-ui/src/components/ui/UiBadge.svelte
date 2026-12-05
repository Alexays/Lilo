<!-- A status pill. Neutral by default: only `attention` (Lilo asks you something) is colored. -->
<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon from "./Icon.svelte";
  import UiSpinner from "./UiSpinner.svelte";

  interface Props {
    tone?: "neutral" | "running" | "done" | "attention";
    /** A neutral pill's leading dot: `on` (connected, allowed), `active` (acting), `off` (not installed). */
    dot?: "on" | "active" | "off";
    children?: Snippet;
  }

  let { tone = "neutral", dot, children }: Props = $props();
</script>

<span class="ui-badge" class:attention={tone === "attention"}>
  {#if tone === "running"}
    <UiSpinner size={12} />
  {:else if tone === "done"}
    <Icon name="check" size={10} stroke={2} />
  {:else if tone === "attention" || dot}
    <span class="dot {dot}" aria-hidden="true"></span>
  {/if}
  {@render children?.()}
</span>

<style>
  .ui-badge {
    display: inline-flex;
    align-items: center;
    gap: var(--space-4);
    height: 20px;
    padding: 0 var(--space-8);
    border-radius: var(--radius-chip);
    background: var(--bg-hover);
    color: var(--text-secondary);
    font-size: var(--font-size-xs);
    font-weight: var(--font-weight-medium);
    white-space: nowrap;
  }

  .ui-badge.attention {
    background: color-mix(in srgb, var(--attention) 14%, transparent);
    color: var(--attention-text);
  }

  .dot {
    flex: none;
    width: 6px;
    height: 6px;
    border-radius: var(--radius-chip);
    background: var(--attention);
  }

  .dot.on {
    background: var(--success-text);
  }

  .dot.active {
    background: var(--accent-ring);
  }

  .dot.off {
    background: var(--text-muted);
  }
</style>
