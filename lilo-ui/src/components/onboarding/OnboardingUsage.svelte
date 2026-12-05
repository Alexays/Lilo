<script lang="ts">
  import Icon from "../ui/Icon.svelte";
  import type { IconName } from "../ui/icons";
  import { t } from "../../lib/i18n/state.svelte";
  import { getOnboarding, goBack, goNext, setUsage } from "../../stores/onboarding.svelte";
  import type { OnboardingUsage } from "./onboardingModel";

  const USAGES: OnboardingUsage[] = ["browse", "agents", "develop"];
  const ICONS: Record<OnboardingUsage, IconName> = { browse: "globe", agents: "bot", develop: "terminal" };
  const onboarding = getOnboarding();

  // The preselected row counts as a choice too, so its settings apply without a click on it.
  function choose(): void {
    setUsage(onboarding.usage);
    goNext();
  }

  function handleKeydown(event: KeyboardEvent): void {
    const step = event.key === "ArrowRight" || event.key === "ArrowDown" ? 1 : event.key === "ArrowLeft" || event.key === "ArrowUp" ? -1 : 0;
    if (step === 0) return;
    event.preventDefault();
    const index = (USAGES.indexOf(onboarding.usage) + step + USAGES.length) % USAGES.length;
    setUsage(USAGES[index]);
    (event.currentTarget as HTMLElement).querySelectorAll<HTMLButtonElement>("button")[index]?.focus();
  }
</script>

<div class="ob-body">
  <div class="ob-head">
    <h2>{t("onboarding.usage.title")}</h2>
    <p class="ob-sub">{t("onboarding.usage.subtitle")}</p>
  </div>

  <div class="usages" role="radiogroup" tabindex="-1" aria-label={t("onboarding.usage.title")} onkeydown={handleKeydown}>
    {#each USAGES as usage (usage)}
      <button class="ob-option" class:on={onboarding.usage === usage} role="radio" aria-checked={onboarding.usage === usage}
        tabindex={onboarding.usage === usage ? 0 : -1} onclick={() => setUsage(usage)}>
        <span class="tile" aria-hidden="true"><Icon name={ICONS[usage]} size={16} /></span>
        <span class="ob-text">{t(`onboarding.usage.${usage}`)}<small>{t(`onboarding.usage.${usage}Desc`)}</small></span>
        <span class="ob-mark" aria-hidden="true"></span>
      </button>
    {/each}
  </div>
</div>

<div class="ob-foot">
  <button class="ob-btn ghost" onclick={goBack}>{t("onboarding.back")}</button>
  <button class="ob-btn primary" onclick={choose}>{t("onboarding.continue")}</button>
</div>

<style>
  .usages { display: flex; flex-direction: column; gap: 10px; margin-top: 28px; }
  .tile { width: 36px; height: 36px; flex: none; display: grid; place-items: center; border-radius: var(--radius-md);
    background: var(--bg-hover); box-shadow: inset 0 0 0 1px var(--separator); color: var(--text-secondary); }
  .ob-option.on .tile { color: var(--accent-ink); }
</style>
