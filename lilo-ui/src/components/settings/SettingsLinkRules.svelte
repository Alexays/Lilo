<script lang="ts">
  import { t } from "../../lib/i18n/state.svelte";
  import { tooltip } from "../../lib/tooltip";
  import { isAgentsSpace } from "../../stores/agents.svelte";
  import { getSetting, setSetting } from "../../stores/settings.svelte";
  import { getSpaces } from "../../stores/spaces.svelte";
  import { type LinkRule, parseLinkRules } from "./settingsPanelModel";
  import SiteFavicon from "../ui/SiteFavicon.svelte";
  import UiButton from "../ui/UiButton.svelte";
  import UiSelect from "../ui/UiSelect.svelte";
  import UiTextField from "../ui/UiTextField.svelte";

  const rules = $derived(parseLinkRules(getSetting("externalLinkRules", "")));
  const matchOptions = $derived([
    { value: "host", label: t("settings.linkRules.hostIs") },
    { value: "contains", label: t("settings.linkRules.urlContains") },
  ]);
  const destinations = $derived([
    { value: "little", label: t("settings.linkRules.littleWindow") },
    ...getSpaces()
      .filter((space) => !space.isPrivate && !isAgentsSpace(space.id))
      .map((space) => ({ value: space.id, label: `${space.icon} ${space.name}` })),
  ]);

  // The rule being added, saved once it has a pattern.
  let draft = $state<LinkRule | null>(null);
  let draftEmpty = $state(false);

  function save(next: LinkRule[]): void {
    setSetting("externalLinkRules", JSON.stringify(next));
  }

  function move(index: number, offset: number): void {
    const next = [...rules];
    const [rule] = next.splice(index, 1);
    next.splice(index + offset, 0, rule);
    save(next);
  }

  function addDraft(): void {
    if (!draft) return;
    const pattern = draft.pattern.trim();
    draftEmpty = !pattern;
    if (!pattern) return;
    save([...rules, { ...draft, pattern }]);
    draft = null;
  }
</script>

{#snippet iconButton(label: string, path: string, onclick: () => void, disabled = false)}
  <button class="icon-button" type="button" aria-label={label} use:tooltip={label} {disabled} {onclick}>
    <svg width="10" height="10" viewBox="0 0 10 10" fill="none" aria-hidden="true">
      <path d={path} stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" />
    </svg>
  </button>
{/snippet}

{#each rules as rule, index (index)}
  <div class="rule" data-rule-index={index}>
    <SiteFavicon url={rule.match === "host" ? `https://${rule.pattern}` : ""} title={rule.pattern} size={20} tile />
    <span class="rule-copy">
      <span class="rule-match">{t(rule.match === "host" ? "settings.linkRules.hostIs" : "settings.linkRules.urlContains")}</span>
      <span class="rule-pattern">{rule.pattern}</span>
    </span>
    <span class="rule-order">
      {@render iconButton(t("settings.linkRules.moveUp"), "m2.5 6 2.5-2.5L7.5 6", () => move(index, -1), index === 0)}
      {@render iconButton(t("settings.linkRules.moveDown"), "m2.5 4 2.5 2.5L7.5 4", () => move(index, 1), index === rules.length - 1)}
    </span>
    <UiSelect
      value={rule.destination}
      options={destinations.some((option) => option.value === rule.destination)
        ? destinations
        : [{ value: rule.destination, label: t("settings.linkRules.deletedSpace") }, ...destinations]}
      ariaLabel={t("settings.linkRules.destination")}
      onchange={(value) => save(rules.map((existing, position) => (position === index ? { ...existing, destination: value } : existing)))}
    />
    {@render iconButton(t("settings.linkRules.delete"), "m2.5 2.5 5 5m0-5-5 5", () => save(rules.filter((_, position) => position !== index)))}
  </div>
{/each}

{#if draft}
  <div class="add-form">
    <label class="field">
      <span>{t("settings.linkRules.match")}</span>
      <UiSelect value={draft.match} options={matchOptions} onchange={(value) => draft && (draft.match = value as LinkRule["match"])} />
    </label>
    <label class="field grow">
      <span>{t("settings.linkRules.pattern")}</span>
      <UiTextField
        value={draft.pattern}
        placeholder={t(draft.match === "host" ? "settings.linkRules.hostPlaceholder" : "settings.linkRules.containsPlaceholder")}
        onchange={(value) => draft && (draft.pattern = value)}
      />
    </label>
    <label class="field">
      <span>{t("settings.linkRules.destination")}</span>
      <UiSelect value={draft.destination} options={destinations} onchange={(value) => draft && (draft.destination = value)} />
    </label>
    {#if draftEmpty}<p class="form-error">{t("settings.linkRules.emptyPattern")}</p>{/if}
    <div class="form-actions">
      <UiButton variant="ghost" onclick={() => (draft = null)}>{t("settings.linkRules.cancel")}</UiButton>
      <UiButton variant="primary" onclick={addDraft}>{t("settings.linkRules.save")}</UiButton>
    </div>
  </div>
{:else}
  <div class="add-row">
    <UiButton
      variant="ghost"
      onclick={() => {
        draftEmpty = false;
        draft = { match: "host", pattern: "", destination: destinations[0]?.value ?? "little" };
      }}
    >
      <svg width="12" height="12" viewBox="0 0 12 12" fill="none" aria-hidden="true"><path d="M6 2v8M2 6h8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" /></svg>
      {t("settings.linkRules.add")}
    </UiButton>
  </div>
{/if}

<style>
  .rule {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 9px 10px 9px 14px;
  }

  .rule-copy {
    flex: 1;
    display: flex;
    gap: 6px;
    min-width: 0;
    margin-left: 6px;
    font-size: var(--font-size-md);
    white-space: nowrap;
  }

  .rule-match {
    color: var(--text-muted);
  }

  .rule-pattern {
    overflow: hidden;
    text-overflow: ellipsis;
    color: var(--text-primary);
  }

  /* Order matters (the first match decides) but is rarely changed: the arrows show on hover. */
  .rule-order {
    display: flex;
    opacity: 0;
    transition: opacity var(--motion-duration-fast);
  }

  .rule:hover .rule-order,
  .rule:focus-within .rule-order {
    opacity: 1;
  }

  .icon-button {
    display: grid;
    place-items: center;
    width: 22px;
    height: 22px;
    padding: 0;
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-muted);
    cursor: pointer;
    transition: background var(--motion-duration-fast), color var(--motion-duration-fast);
  }

  .icon-button:hover:not(:disabled) {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .icon-button:disabled {
    opacity: var(--disabled-opacity);
    cursor: default;
  }

  .icon-button:focus-visible {
    outline: var(--focus-outline);
    outline-offset: 1px;
  }

  .add-row {
    display: flex;
    padding: 6px 8px;
  }

  .add-row :global(.ui-button-label) {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }

  .add-form {
    display: flex;
    flex-wrap: wrap;
    align-items: end;
    gap: 10px;
    padding: 14px;
    background: var(--bg-hover);
  }

  .field {
    display: grid;
    gap: 4px;
    color: var(--text-muted);
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-medium);
  }

  .field.grow {
    flex: 1 1 180px;
  }

  .form-error {
    flex-basis: 100%;
    margin: 0;
    color: var(--danger-text);
    font-size: var(--font-size-sm);
  }

  .form-actions {
    display: flex;
    flex-basis: 100%;
    justify-content: flex-end;
    gap: 8px;
  }
</style>
