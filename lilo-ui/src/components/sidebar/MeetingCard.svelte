<!-- A calendar event about to start: join it from the link the event carries, or dismiss it. Above the call card. -->
<script lang="ts">
  import { fade, slide } from "svelte/transition";
  import { meetingActions } from "../../lib/bridge/actions";
  import { getFormatLocale, t } from "../../lib/i18n/state.svelte";
  import { prefersReducedMotion } from "../../lib/motion/reducedMotion";
  import { tooltip } from "../../lib/tooltip";
  import { getMeeting } from "../../stores/meeting.svelte";

  const meeting = $derived(getMeeting());
  let now = $state(Date.now());
  const minutes = $derived(meeting ? Math.ceil((meeting.start - now) / 60_000) : 0);
  const format = $derived(new Intl.RelativeTimeFormat(getFormatLocale(), { numeric: "auto", style: "long" }));
  const when = $derived(minutes === 0 ? t("meetingCard.now") : format.format(minutes, "minute"));

  // Wakes only when the shown minute changes, and only while a card is up.
  $effect(() => {
    if (!meeting) return;
    const start = meeting.start;
    let timer: ReturnType<typeof setTimeout>;
    const tick = () => {
      now = Date.now();
      timer = setTimeout(tick, ((start - now) % 60_000 + 60_000) % 60_000 || 60_000);
    };
    tick();
    return () => clearTimeout(timer);
  });

  function reveal(node: Element) {
    return prefersReducedMotion() ? fade(node, { duration: 150 }) : slide(node, { duration: 240 });
  }
</script>

{#if meeting}
  <div class="meeting-dock" transition:reveal>
    <div class="meeting-card">
      <svg class="meeting-icon" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" aria-hidden="true">
        <rect x="2" y="3" width="12" height="11" rx="2.5" />
        <path d="M2 6.5h12M5.5 1.8v2.4M10.5 1.8v2.4" />
      </svg>
      <span class="meeting-text">
        <span class="meeting-title">{meeting.title || t("meetingCard.untitled")}</span>
        <span class="meeting-when">{when}</span>
      </span>
      {#if meeting.url}
        <button
          class="meeting-join"
          aria-label={t("meetingCard.joinLabel", { title: meeting.title || t("meetingCard.untitled") })}
          onclick={() => meetingActions.join(meeting.id)}
        >
          {t("meetingCard.join")}
        </button>
      {/if}
      <button
        class="meeting-close"
        aria-label={t("meetingCard.dismiss")}
        use:tooltip={t("meetingCard.dismiss")}
        onclick={() => meetingActions.dismiss(meeting.id)}
      >
        <svg width="8" height="8" viewBox="0 0 8 8" aria-hidden="true">
          <path d="M1 1l6 6M7 1L1 7" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" />
        </svg>
      </button>
    </div>
  </div>
{/if}

<style>
  .meeting-dock {
    flex-shrink: 0;
  }

  /* A tab strip opens it in a popover, whose padding keeps room for the close button. */
  :global(.strip-popover) .meeting-dock {
    margin: 0;
  }

  .meeting-card {
    position: relative;
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 48px;
    box-sizing: border-box;
    padding: 8px 8px 8px 10px;
    color: var(--text-primary);
    animation: live-card-rise var(--motion-duration-normal) var(--motion-ease-spring);
  }

  @keyframes live-card-rise {
    from {
      opacity: 0;
      transform: translateY(8px);
    }
  }

  .meeting-icon {
    flex-shrink: 0;
    color: var(--text-secondary);
  }

  .meeting-text {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-width: 0;
  }

  .meeting-title {
    overflow: hidden;
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-medium);
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  .meeting-when {
    overflow: hidden;
    color: var(--text-muted);
    font-size: var(--font-size-xs);
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  .meeting-join {
    flex-shrink: 0;
    height: var(--control-height-sm);
    padding: 0 10px;
    border: none;
    border-radius: var(--radius-sm);
    background: var(--bg-hover);
    box-shadow: inset 0 0 0 1px var(--border);
    color: var(--text-primary);
    font-family: inherit;
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-medium);
    cursor: pointer;
    transition: background var(--transition-fast);
  }

  .meeting-join:hover {
    background: var(--bg-pressed);
  }

  .meeting-join:focus-visible {
    outline: var(--focus-outline);
    outline-offset: 1px;
  }

  .meeting-close {
    position: absolute;
    top: 4px;
    right: 4px;
    display: grid;
    place-items: center;
    width: 18px;
    height: 18px;
    padding: 0;
    border: none;
    border-radius: 50%;
    background: var(--bg-tertiary);
    box-shadow: var(--elev-1);
    color: var(--text-secondary);
    opacity: 0;
    cursor: pointer;
    transition: opacity var(--transition-fast);
  }

  .meeting-card:hover .meeting-close,
  .meeting-close:focus-visible {
    opacity: 1;
  }

  .meeting-close:hover {
    color: var(--text-primary);
  }

  .meeting-close:focus-visible {
    outline: var(--focus-outline);
  }
</style>
