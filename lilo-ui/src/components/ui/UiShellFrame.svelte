<script lang="ts">
  import { cubicOut } from "svelte/easing";
  import { springEase } from "../../lib/motion/spring";
  import { prefersReducedMotion } from "../../lib/motion/reducedMotion";
  import { t } from "../../lib/i18n/state.svelte";
  import UiIconButton from "./UiIconButton.svelte";
  import type { Snippet } from "svelte";
  import { MediaQuery } from "svelte/reactivity";

  interface Props {
    active: boolean;
    ariaLabel: string;
    title: string;
    /** A short line under the title: a count, how changes apply. */
    note?: string;
    /** The screen's commands, at the header's end. */
    actions?: Snippet;
    /** Shows a back control before the title (drill-in pages). */
    onback?: () => void;
    /** A navigation column on the card's left, told whether it is narrowed to icons; the content centers beside it. */
    nav?: Snippet<[boolean]>;
    children: Snippet;
  }

  let {
    active,
    ariaLabel,
    title,
    note,
    actions,
    onback,
    nav,
    children,
  }: Props = $props();

  const narrow = new MediaQuery("max-width: 720px");

  function shellTransition(
    _node: Element,
    _params: undefined,
    options: { direction: "in" | "out" | "both" },
  ) {
    return {
      duration: prefersReducedMotion() ? 1 : options.direction === "in" ? 220 : 120,
      // Settles in on the spring; leaves without one, an exit should not bounce.
      easing: options.direction === "in" ? springEase : cubicOut,
      css: (t: number, u: number) => `
        opacity: ${t};
        transform: translate3d(${u * 10}px, 0, 0) scale(${1 - u * 0.008});
      `,
    };
  }
</script>

{#if active}
  <section
    class="ui-shell-frame"
    class:with-nav={!!nav}
    class:nav-compact={narrow.current}
    aria-label={ariaLabel}
    transition:shellTransition|global
  >
    {#if nav}
      <div class="ui-shell-frame-nav">{@render nav(narrow.current)}</div>
    {/if}
    <div class="ui-shell-frame-scroll">
      <header class="ui-shell-frame-header">
        {#if onback}
          <span class="ui-shell-frame-back"><UiIconButton label={t("common.back")} icon="chevronLeft" onclick={onback} /></span>
        {/if}
        <div class="ui-shell-frame-copy">
          <h2 class="ui-shell-frame-title">{title}</h2>
          {#if note}<p class="ui-shell-frame-note">{note}</p>{/if}
        </div>
        {#if actions}<div class="ui-shell-frame-actions">{@render actions()}</div>{/if}
      </header>

      <main class="ui-shell-frame-main">
        {@render children()}
      </main>
    </div>
  </section>
{/if}

<style>
  .ui-shell-frame {
    position: fixed;
    top: var(--chrome-content-top);
    left: var(--chrome-content-left-visible);
    right: var(--chrome-content-right);
    bottom: var(--chrome-content-bottom);
    z-index: 62;
    pointer-events: auto;
    overflow: hidden;
    border-radius: var(--chrome-overlay-boundary-radius);
    background: var(--shell-bg);
    color: var(--text-primary);
  }

  /* The card clips the column at its own corners: one shape, a hairline between nav and content. */
  .ui-shell-frame.with-nav {
    display: grid;
    grid-template-columns: 256px minmax(0, 1fr);
  }

  .ui-shell-frame.with-nav.nav-compact {
    grid-template-columns: 52px minmax(0, 1fr);
  }

  .ui-shell-frame-nav {
    display: flex;
    flex-direction: column;
    min-height: 0;
    /* Its first control lines up with the page title. */
    padding-top: 28px;
    background: color-mix(in srgb, var(--bg-secondary) 35%, transparent);
    box-shadow: inset -1px 0 var(--separator);
  }

  /* The strip's pill already names and closes the page. */
  .ui-shell-frame-nav :global(.panel-header) {
    display: none;
  }

  .ui-shell-frame-scroll {
    height: 100%;
    overflow-y: auto;
    padding: 0 40px 56px;
  }

  .ui-shell-frame-header,
  .ui-shell-frame-main {
    width: 100%;
    max-width: 760px;
    margin-inline: auto;
  }

  .ui-shell-frame-header {
    position: sticky;
    top: 0;
    z-index: 2;
    display: flex;
    align-items: flex-start;
    gap: var(--space-10);
    min-height: 28px;
    margin-bottom: var(--space-16);
    padding: 28px 0 0;
    background: var(--shell-bg);
  }

  /* Content fades out under the title instead of being cut at its edge; at rest it covers only the header's margin. */
  .ui-shell-frame-header::after {
    content: "";
    position: absolute;
    inset: 100% 0 auto;
    height: var(--space-16);
    background: linear-gradient(var(--shell-bg), transparent);
    pointer-events: none;
  }

  .ui-shell-frame-back {
    margin-left: -6px;
  }

  .ui-shell-frame-copy {
    flex: 1;
    display: grid;
    gap: var(--space-4);
    min-width: 0;
    min-height: 28px;
    align-content: center;
  }

  .ui-shell-frame-title {
    margin: 0;
    min-width: 0;
    overflow-wrap: anywhere;
    color: var(--text-primary);
    font-size: var(--font-size-2xl);
    font-weight: var(--font-weight-semibold);
    letter-spacing: -0.015em;
    line-height: 1.2;
  }

  .ui-shell-frame-note {
    margin: 0;
    color: var(--text-muted);
    font-size: var(--font-size-sm);
  }

  .ui-shell-frame-actions {
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--space-8);
    min-height: 28px;
  }

  @media (max-width: 720px) {
    .ui-shell-frame-scroll {
      padding: 0 var(--space-20) var(--space-32);
    }

    .ui-shell-frame-header {
      padding-top: var(--space-20);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .ui-shell-frame {
      transform: none;
    }
  }
</style>
