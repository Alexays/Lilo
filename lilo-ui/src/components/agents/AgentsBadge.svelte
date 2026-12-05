<!-- The one entry point to Agents in the chrome: the outline mascot, calm whatever the agents do (a waiting
     agent shows on its own row, and its count in the label). It opens the list of every conversation, across Spaces, starting with New, or New itself when there is none. -->
<script lang="ts">
  import "../../lib/i18n/agentsCatalog";
  import AgentsPopover from "./AgentsPopover.svelte";
  import MascotGlyph from "./MascotGlyph.svelte";
  import { conversationActions } from "./conversationActions";
  import { t } from "../../lib/i18n/state.svelte";
  import { tooltip } from "../../lib/tooltip";
  import { getConversationSummaries, getWaitingCount, openAskBar } from "../../stores/conversations.svelte";
  import { shortcutKeys } from "../../stores/shortcutKeys.svelte";

  $effect(() => {
    conversationActions.loadSummaries();
  });

  const summaries = $derived(getConversationSummaries());
  const waiting = $derived(getWaitingCount());
  const label = $derived(waiting > 0 ? t("agents.badge.waiting", { count: waiting }) : t("agents.badge.title"));

  // The popover's own filter: with nothing it would list, the button starts a conversation instead.
  const listed = $derived(
    summaries.some((s) => s.permission || s.state === "busy" || s.state === "starting" || s.state === "failed" || s.unread || s.title),
  );

  // In the sidebar's New Tab row it takes the New Terminal button's look.
  let { row = false }: { row?: boolean } = $props();

  let open = $state(false);
  let button: HTMLButtonElement | undefined = $state();
</script>

<button
  bind:this={button}
  class="agents-button"
  class:open
  class:row
  aria-label={label}
  aria-expanded={open}
  use:tooltip={{ text: label, shortcut: listed ? undefined : shortcutKeys("agents.ask"), placement: row ? "top" : "bottom", disabled: open }}
  onclick={() => {
    if (!open && !listed) openAskBar();
    else open = !open;
  }}
>
  <MascotGlyph outlined />
</button>

{#if open && button}
  <AgentsPopover anchor={button} {summaries} onclose={() => (open = false)} />
{/if}

<style>
  .agents-button {
    flex: none;
    display: grid;
    place-items: center;
    width: var(--control-height-md);
    height: var(--control-height-md);
    padding: 0;
    border: none;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--text-muted);
    cursor: pointer;
    transition:
      background var(--motion-duration-fast),
      color var(--motion-duration-fast);
  }

  /* The New Tab row's trailing icon buttons are 22, the toolbar's 28. */
  .agents-button.row {
    width: 22px;
    height: 22px;
  }

  .agents-button:is(:hover, .open) {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .agents-button:active {
    background: var(--bg-pressed);
  }

  .agents-button:focus-visible {
    outline: var(--focus-outline);
    outline-offset: 1px;
  }
</style>
