<script lang="ts">
  import { untrack } from "svelte";
  import { fade } from "svelte/transition";
  import OnboardingIntro from "./OnboardingIntro.svelte";
  import OnboardingImport from "./OnboardingImport.svelte";
  import OnboardingMigration from "./OnboardingMigration.svelte";
  import OnboardingYourLilo from "./OnboardingYourLilo.svelte";
  import OnboardingUsage from "./OnboardingUsage.svelte";
  import OnboardingAgents from "./OnboardingAgents.svelte";
  import { onboardingSteps } from "./onboardingModel";
  import { announce } from "../../lib/announce";
  import { chromeActions } from "../../lib/bridge/actions";
  import { t } from "../../lib/i18n/state.svelte";
  import { getSetting } from "../../stores/settings.svelte";
  import { getActiveTab } from "../../stores/tabs.svelte";
  import { prefersReducedMotion } from "../../lib/motion/reducedMotion";
  import {
    collapseOnboarding, expandOnboarding, finishOnboarding, getOnboarding, noteExternalNavigation,
  } from "../../stores/onboarding.svelte";
  import { getMigrationState, skipWebkitMigration } from "../../stores/webkitMigration.svelte";

  const onboarding = getOnboarding();
  const migration = getMigrationState();
  const isMigration = $derived(onboarding.mode === "migration");
  const steps = $derived(onboardingSteps(onboarding.usage));
  const step = $derived(steps[onboarding.step]);
  // One dot per question on the sheet: the welcome is the window, the arrival a toast.
  const screens = $derived(steps.slice(1, -1));
  const agentsWelcome = $derived(onboarding.usage !== "browse" && getSetting("agentControlEnabled", "false") === "true");
  const arrivalText = $derived([t("onboarding.arrival.title"), agentsWelcome ? t("onboarding.arrival.agents") : ""].filter(Boolean).join(" "));
  const title = $derived(isMigration ? t("onboarding.migration.title")
    : step === "intro" ? t("onboarding.intro.headline")
    : onboarding.mode === "passwords" ? t("onboarding.passwords.title") : t(`onboarding.${step}.title`));

  // A tab gaining a new real URL during the intro means a link came from another app. Only URL
  // changes count: a replay starts with a page already open.
  let lastUrl = untrack(() => getActiveTab()?.url);
  $effect(() => {
    const url = getActiveTab()?.url;
    if (url === lastUrl) return;
    lastUrl = url;
    if (url && /^https?:/.test(url)) untrack(noteExternalNavigation);
  });

  // Startup metric: the frame that first paints the onboarding. A first run's chrome waits for it.
  let markedVisible = false;
  $effect(() => {
    if (!onboarding.visible || markedVisible) return;
    markedVisible = true;
    document.documentElement.removeAttribute("data-booting");
    requestAnimationFrame(() => chromeActions.startupMark("onboardingVisible"));
  });

  function later(): void {
    if (isMigration) {
      if (!migration.running) skipWebkitMigration();
    } else if (onboarding.mode === "full") collapseOnboarding();
    else finishOnboarding();
  }

  // Escape does what the close button does, unless a surface above (the command bar) took the key. Return runs the
  // primary button from anywhere but a control that answers it itself.
  function handleWindowKeydown(event: KeyboardEvent): void {
    if (event.defaultPrevented || !onboarding.visible || onboarding.collapsed || (!isMigration && (step === "intro" || step === "arrival"))) return;
    if (event.key === "Escape") {
      event.preventDefault();
      later();
    } else if (event.key === "Enter" && !event.ctrlKey && !event.altKey && !event.shiftKey && (!event.metaKey || isMigration)) {
      const target = event.target as Element | null;
      if (!event.metaKey && (!target?.closest(".onb") || target.closest("button:not([role=radio]), input, textarea, select, a, label"))) return;
      const primary = document.querySelector<HTMLButtonElement>(".onb .ob-foot .ob-btn.primary:not([disabled])");
      if (!primary) return;
      event.preventDefault();
      primary.click();
    }
  }

  // A step change destroys the button that had the focus: the next screen's main button takes it, so the keyboard
  // and VoiceOver carry on in the flow, and Return goes on rather than installing or toggling what comes first.
  function keepFocusInScreen(screen: HTMLElement): void {
    queueMicrotask(() => {
      if (document.activeElement !== document.body) return;
      (screen.querySelector<HTMLElement>(".ob-foot .ob-btn.primary:not([disabled])")
        ?? screen.querySelector<HTMLElement>("button:not([disabled]), input:not([disabled]), a[href], [tabindex='0']"))?.focus({ preventScroll: true });
    });
  }

  // The second click of a double click lands on the next screen's button, in the same place: it would skip a step.
  function ignoreRepeatClick(event: MouseEvent): void {
    if (event.detail > 1) event.stopPropagation();
  }

  // The arrival shows a toast and a tip, which nothing focuses: it is spoken, and closes on its own.
  $effect(() => {
    if (isMigration || step !== "arrival") return;
    announce(untrack(() => arrivalText));
    const timer = setTimeout(finishOnboarding, 6000);
    return () => clearTimeout(timer);
  });
</script>

<svelte:window onkeydown={handleWindowKeydown} />

{#if onboarding.visible}
  {#if isMigration}
    <div class="onb backdrop" role="dialog" aria-modal="true" aria-label={title} onclickcapture={ignoreRepeatClick}>
      <div class="sheet">
        <div class="top"></div>
        <div class="screen" in:fade={{ duration: prefersReducedMotion() ? 150 : 200 }} {@attach keepFocusInScreen}>
          <OnboardingMigration />
        </div>
      </div>
    </div>
  {:else if step === "arrival"}
    <div class="tip" role="note">
      <span class="tip-dot" aria-hidden="true"></span>
      <span>{t("onboarding.tips.search")}</span>
      <button class="tip-close" aria-label={t("common.close")} onclick={finishOnboarding}>
        <svg width="10" height="10" viewBox="0 0 10 10" fill="none" aria-hidden="true"><path d="M2 2l6 6M8 2l-6 6" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" /></svg>
      </button>
    </div>
    <div class="toast" aria-hidden="true">{arrivalText}</div>
  {:else if onboarding.collapsed}
    <button class="pill" onclick={expandOnboarding}>{t("onboarding.resume")}</button>
  {:else if step === "intro"}
    <div class="onb welcome" role="dialog" aria-modal="true" aria-label={title}>
      <OnboardingIntro />
    </div>
  {:else}
    <div class="onb backdrop" role="dialog" aria-modal="true" aria-label={title} onclickcapture={ignoreRepeatClick}>
      <div class="sheet" class:wide={step === "yourLilo"}>
        <div class="top">
          {#if onboarding.mode === "full"}
            <div class="dots" aria-hidden="true">
              {#each screens as screen (screen)}
                <b class:on={screen === step} class:done={steps.indexOf(screen) < onboarding.step}></b>
              {/each}
            </div>
          {/if}
          <button class="close" aria-label={t("onboarding.later")} onclick={later}>
            <svg width="16" height="16" viewBox="0 0 16 16" fill="none" aria-hidden="true"><path d="M4.5 4.5l7 7M11.5 4.5l-7 7" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" /></svg>
          </button>
        </div>
        {#key step}
          <div class="screen" in:fade={{ duration: prefersReducedMotion() ? 150 : 200 }} {@attach keepFocusInScreen}>
            {#if step === "usage"}<OnboardingUsage />
            {:else if step === "import"}<OnboardingImport />
            {:else if step === "yourLilo"}<OnboardingYourLilo />
            {:else if step === "agents"}<OnboardingAgents />{/if}
          </div>
        {/key}
      </div>
    </div>
  {/if}
{/if}

<style>
  .onb { position: fixed; inset: 0; z-index: 10050; pointer-events: auto; }
  /* The welcome is the whole window, lit from behind the mark. */
  .onb.welcome { background: radial-gradient(ellipse 60% 55% at 50% 42%, color-mix(in srgb, var(--accent) 16%, transparent), transparent) var(--bg-primary); }
  @media (prefers-color-scheme: dark) {
    .onb.welcome { background: radial-gradient(ellipse 60% 55% at 50% 42%, color-mix(in srgb, var(--accent) 22%, transparent), transparent) var(--bg-primary); }
  }
  .onb.backdrop { background: var(--backdrop-dim); animation: fade-in var(--motion-duration-overlay) var(--motion-ease-spring) both; }

  /* The sheet keeps its top edge and center across steps: it only grows downward, and widens for Your Lilo. */
  .sheet { --top: max(24px, calc(50% - 340px)); position: absolute; top: var(--top); left: 50%; translate: -50% 0;
    display: flex; flex-direction: column; width: min(600px, calc(100% - 48px)); max-height: min(720px, calc(100% - var(--top) - 24px));
    border-radius: var(--radius-xl); background: var(--bg-elevated); box-shadow: var(--elev-3); overflow: hidden;
    transition: width var(--motion-duration-overlay) var(--motion-ease-spring);
    animation: sheet-in var(--motion-duration-overlay) var(--motion-ease-spring) both; }
  .sheet.wide { width: min(720px, calc(100% - 48px)); }
  .top { flex: none; display: flex; align-items: center; height: 48px; padding: 0 12px 0 24px; }
  .dots { display: flex; gap: 6px; }
  .dots b { width: 6px; height: 6px; border-radius: var(--radius-chip); background: var(--border);
    transition: width var(--motion-duration-normal) var(--motion-ease-spring), background-color var(--motion-duration-normal); }
  .dots b.done { background: var(--text-muted); }
  .dots b.on { width: 18px; background: var(--accent-ring); }
  .close { width: 28px; height: 28px; margin-left: auto; display: grid; place-items: center; border: 0; border-radius: var(--radius-sm);
    background: transparent; color: var(--text-muted); cursor: pointer; transition: background-color var(--motion-duration-fast), color var(--motion-duration-fast); }
  .close:hover { background: var(--bg-hover); color: var(--text-primary); }
  .close:active { background: var(--bg-pressed); }
  .close:focus-visible { outline: var(--focus-outline); outline-offset: 1px; }
  .screen { display: flex; flex-direction: column; min-height: 0; }
  @keyframes fade-in { from { opacity: 0; } }
  @keyframes sheet-in { from { opacity: 0; transform: translateY(-6px) scale(.98); } }

  /* What every step shares: a body that scrolls on a short window, then the buttons. */
  :where(.onb) :global(.ob-head) { flex: none; padding: 8px 40px 0; }
  :where(.onb) :global(.ob-body) { flex: 1; min-height: 0; overflow-y: auto; overscroll-behavior: contain; padding: 0 40px 8px; }
  :where(.onb) :global(.ob-head h2) { margin: 0; font-size: var(--font-size-3xl); font-weight: var(--font-weight-semibold); letter-spacing: -0.02em; line-height: 1.2; color: var(--text-primary); }
  :where(.onb) :global(.ob-sub) { max-width: 470px; margin: 8px 0 0; font-size: var(--font-size-md); line-height: 1.5; color: var(--text-muted); }
  :where(.onb) :global(.ob-foot) { flex: none; display: flex; align-items: center; gap: 8px; padding: 16px 20px 20px 24px; }
  :where(.onb) :global(.ob-foot > :first-child) { margin-right: auto; }

  /* Section headers and grouped boxes, as in Settings. */
  :where(.onb) :global(.ob-section) { margin: 24px 4px 8px; font-size: var(--font-size-sm); font-weight: var(--font-weight-medium); color: var(--text-muted); }
  :where(.onb) :global(.ob-group) { border-radius: var(--radius-box); background: var(--group-box-bg); box-shadow: inset 0 0 0 1px var(--separator); overflow: hidden; }
  :where(.onb) :global(.ob-row) { display: flex; align-items: center; gap: 14px; min-height: 28px; padding: 11px 14px; color: var(--text-primary); }
  :where(.onb) :global(.ob-row + .ob-row) { box-shadow: inset 0 1px 0 var(--separator); }
  :where(.onb) :global(.ob-text) { flex: 1; min-width: 0; font-size: var(--font-size-md); line-height: 1.35; }
  :where(.onb) :global(.ob-text small) { display: block; margin-top: 2px; font-size: var(--font-size-sm); line-height: 1.4; color: var(--text-secondary); }
  :where(.onb) :global(.ob-tile) { width: 28px; height: 28px; flex: none; display: grid; place-items: center; border-radius: var(--radius-sm);
    background: var(--bg-hover); box-shadow: inset 0 0 0 1px var(--separator); color: var(--text-secondary); }
  :where(.onb) :global(.ob-tile img) { width: 100%; height: 100%; border-radius: inherit; }

  /* An option row: a choice card with a radio or check at its end. */
  :where(.onb) :global(.ob-option) { display: flex; align-items: center; gap: 14px; width: 100%; padding: 14px 16px; border: 0; border-radius: var(--radius-box);
    background: transparent; box-shadow: inset 0 0 0 1px var(--border); color: var(--text-primary); font: inherit; text-align: left; cursor: pointer;
    transition: background-color var(--motion-duration-fast), box-shadow var(--motion-duration-fast); }
  :where(.onb) :global(.ob-option:hover:not(:disabled)) { background: var(--bg-hover); }
  :where(.onb) :global(.ob-option.on) { background: var(--accent-tint-14); box-shadow: inset 0 0 0 1.5px var(--accent-ring); }
  :where(.onb) :global(.ob-option:disabled) { cursor: default; }
  :where(.onb) :global(.ob-option:focus-visible) { outline: var(--focus-outline); outline-offset: 1px; }
  :where(.onb) :global(.ob-option .ob-text) { font-weight: var(--font-weight-semibold); }
  :where(.onb) :global(.ob-option .ob-text small) { font-weight: var(--font-weight-regular); }
  /* The radio (or check) an option row ends with. */
  :where(.onb) :global(.ob-mark) { width: 14px; height: 14px; flex: none; display: grid; place-items: center; border-radius: var(--radius-chip);
    background: var(--bg-hover); box-shadow: inset 0 0 0 1px var(--border); }
  :where(.onb) :global(.ob-mark.square) { border-radius: var(--radius-xs); }
  :where(.onb) :global(.on > .ob-mark) { background: var(--accent); box-shadow: none; }
  :where(.onb) :global(.on > .ob-mark:not(.square)::after) { content: ""; width: 6px; height: 6px; border-radius: var(--radius-chip); background: var(--on-color); }
  :where(.onb) :global(.on > .ob-mark.square::after) { content: ""; width: 10px; height: 10px; background: var(--on-color);
    mask: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 10 10'%3E%3Cpath d='M2 5.2l2 2L8 3' fill='none' stroke='black' stroke-width='2' stroke-linecap='round' stroke-linejoin='round'/%3E%3C/svg%3E") center / contain no-repeat; }

  /* Buttons at the md size of sheets: primary, secondary (the default), ghost. */
  :where(.onb, .welcome) :global(.ob-btn) { display: inline-flex; align-items: center; justify-content: center; gap: 6px; height: var(--control-height-md); padding: 0 12px;
    border: 0; border-radius: var(--radius-sm); white-space: nowrap; font: inherit; font-size: var(--font-size-md); font-weight: var(--font-weight-medium); cursor: pointer;
    background: var(--bg-hover); box-shadow: inset 0 0 0 1px var(--border); color: var(--text-primary);
    transition: background-color var(--motion-duration-fast), color var(--motion-duration-fast), filter var(--motion-duration-fast); }
  :where(.onb) :global(.ob-btn.sm) { height: var(--control-height-sm); padding: 0 10px; font-size: var(--font-size-sm); }
  :where(.onb) :global(.ob-btn:hover:not(:disabled)) { background: var(--bg-pressed); }
  :where(.onb) :global(.ob-btn:disabled) { opacity: var(--disabled-opacity); cursor: default; }
  :where(.onb) :global(.ob-btn.primary) { background: var(--accent); color: var(--accent-text);
    box-shadow: inset 0 1px 0 color-mix(in srgb, white 18%, transparent), var(--elev-1); }
  :where(.onb) :global(.ob-btn.primary:hover:not(:disabled)) { background: var(--accent); filter: brightness(1.08); }
  :where(.onb) :global(.ob-btn.primary:active:not(:disabled)) { filter: brightness(.92); }
  :where(.onb) :global(.ob-btn.ghost) { background: transparent; box-shadow: none; color: var(--text-secondary); }
  :where(.onb) :global(.ob-btn.ghost:hover:not(:disabled)) { background: var(--bg-hover); color: var(--text-primary); }
  :where(.onb) :global(.ob-btn.ghost:active:not(:disabled)) { background: var(--bg-pressed); }
  :where(.onb) :global(.ob-btn:focus-visible) { outline: var(--focus-outline); outline-offset: 1px; }

  .pill, .toast, .tip { position: fixed; z-index: 55; pointer-events: auto; background: var(--bg-elevated); box-shadow: var(--elev-2); color: var(--text-primary); }
  .pill { bottom: 20px; right: 20px; height: 32px; padding: 0 14px; border: 0; border-radius: var(--radius-chip); font: inherit; font-size: var(--font-size-md);
    font-weight: var(--font-weight-medium); cursor: pointer; animation: rise var(--motion-duration-normal) var(--motion-ease-spring) both; }
  .pill:hover { background: color-mix(in srgb, var(--text-primary) 4%, var(--bg-elevated)); }
  .pill:focus-visible { outline: var(--focus-outline); outline-offset: 1px; }
  /* Centered by its insets, not a translate: a left edge at the center would leave it half the width to wrap in. */
  .toast { bottom: calc(var(--chrome-content-bottom) + 20px); left: calc(var(--chrome-content-left-visible) + 16px); right: calc(var(--chrome-content-right) + 16px);
    width: fit-content; max-width: 480px; margin-inline: auto; display: flex; align-items: center; height: 36px; padding: 0 14px; border-radius: var(--radius-chip);
    font-size: var(--font-size-md); font-weight: var(--font-weight-medium); white-space: nowrap; overflow: hidden; text-overflow: ellipsis;
    pointer-events: none; animation: rise var(--motion-duration-normal) var(--motion-ease-spring) both; }
  /* Beside the address field, where the command bar opens. */
  .tip { top: calc(var(--chrome-content-top) + 12px); left: calc(var(--chrome-content-left-visible) + 12px); max-width: 320px; display: flex; align-items: center; gap: 8px;
    padding: 10px 8px 10px 12px; border-radius: var(--radius-box); font-size: var(--font-size-sm); line-height: 1.4;
    animation: rise var(--motion-duration-normal) var(--motion-ease-spring) both; }
  .tip-dot { flex: none; width: 6px; height: 6px; border-radius: var(--radius-chip); background: var(--accent-ring); }
  .tip-close { flex: none; width: 20px; height: 20px; display: grid; place-items: center; padding: 0; border: 0; border-radius: var(--radius-sm);
    background: transparent; color: var(--text-muted); cursor: pointer; }
  .tip-close:hover { background: var(--bg-hover); color: var(--text-primary); }
  .tip-close:focus-visible { outline: var(--focus-outline); outline-offset: 1px; }
  @keyframes rise { from { opacity: 0; transform: translateY(8px); } }
  @media (prefers-reduced-motion: reduce) {
    .onb.backdrop, .sheet, .pill, .toast, .tip { animation: fade-in var(--motion-duration-reduced) linear both !important; }
    .sheet, .dots b { transition: none; }
  }
</style>
