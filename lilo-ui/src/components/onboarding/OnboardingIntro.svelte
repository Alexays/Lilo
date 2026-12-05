<script lang="ts">
  import Fleuron from "./Fleuron.svelte";
  import { t } from "../../lib/i18n/state.svelte";
  import { spaceActions } from "../../lib/bridge/actions";
  import { getActiveSpace } from "../../stores/spaces.svelte";
  import { collapseOnboarding, getOnboarding, goNext } from "../../stores/onboarding.svelte";

  let cta = $state<HTMLButtonElement | null>(null);

  // The welcome is a modal dialog, which VoiceOver keeps to only once the focus is inside it.
  // WebKit would draw a focus ring for a focus no key brought: `focusVisible` is not in the DOM types yet.
  $effect(() => cta?.focus({ preventScroll: true, focusVisible: false } as FocusOptions));

  function start(): void {
    const space = getActiveSpace();
    // Only on a first run, and only an icon nobody chose: the default one, or the house of the Home space it starts with.
    // A replay leaves the user's Spaces as they are.
    if (getOnboarding().firstRun && space && (!space.icon || space.icon === "🌐" || space.icon === "🏠")) {
      spaceActions.update({ id: space.id, icon: "🪻" });
    }
    goNext();
  }

  // Capture phase: the chrome under the intro never sees a key, and Tab cannot leave the CTA.
  function onKeydown(event: KeyboardEvent): void {
    event.stopPropagation();
    if (event.key === "Tab") {
      event.preventDefault();
      cta?.focus();
    } else if (event.key === "Enter") {
      event.preventDefault();
      start();
    } else if (event.key === "Escape") {
      // Skips the welcome: the setup waits in the Resume setup pill.
      event.preventDefault();
      goNext();
      collapseOnboarding();
    }
  }
</script>

<svelte:window onkeydowncapture={onKeydown} />

<div class="intro">
  <div class="mark"><Fleuron size={132} /></div>
  <h1>{t("onboarding.intro.headline")}</h1>
  <p>{t("onboarding.intro.subline")}</p>
  <button class="ob-btn primary cta" bind:this={cta} onclick={start}>{t("onboarding.intro.start")}</button>
  <span class="hint">{t("onboarding.intro.hint")}</span>
</div>

<style>
  .intro { position: absolute; inset: 0; display: flex; flex-direction: column; align-items: center; justify-content: center; text-align: center; }
  /* Shrinks on a short window so the hint under the button stays on screen. */
  .mark :global(.fleuron) { width: min(132px, 22vh); height: auto; }
  .mark { animation: bloom 1.1s var(--motion-ease-spring) both; }
  @keyframes bloom { from { opacity: 0; transform: scale(.85) rotate(-12deg); } }
  h1 { margin: 40px 0 0; font-size: var(--font-size-headline); font-weight: var(--font-weight-semibold); letter-spacing: -0.022em; color: var(--text-primary); }
  p { margin: 10px 0 0; font-size: var(--font-size-modal); color: var(--text-muted); }
  .cta { margin-top: 32px; }
  .hint { margin-top: 16px; font-size: var(--font-size-sm); color: var(--text-muted); }
  /* Each element rises in after the one above it. */
  h1, p, .cta, .hint { animation: rise var(--motion-duration-overlay) var(--motion-ease-spring) both; }
  h1 { animation-delay: 360ms; } p { animation-delay: 480ms; } .cta { animation-delay: 600ms; } .hint { animation-delay: 720ms; }
  @keyframes rise { from { opacity: 0; transform: translateY(8px); } }
  @media (prefers-reduced-motion: reduce) {
    .mark, h1, p, .cta, .hint { animation: fade var(--motion-duration-reduced) both !important; }
    @keyframes fade { from { opacity: 0; } }
  }
</style>
