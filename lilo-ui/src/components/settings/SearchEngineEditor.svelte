<script lang="ts">
  import { t } from "../../lib/i18n/state.svelte";
  import { moveSearchEngine, parseSearchEngines, type SearchEngine } from "../../lib/searchEngineModel";
  import { getSetting, setSetting } from "../../stores/settings.svelte";
  import SettingRow from "./SettingRow.svelte";
  import SiteFavicon from "../ui/SiteFavicon.svelte";
  import UiBadge from "../ui/UiBadge.svelte";
  import UiButton from "../ui/UiButton.svelte";
  import UiInsetList from "../ui/UiInsetList.svelte";
  import UiMoreMenu from "../ui/UiMoreMenu.svelte";
  import UiTextField from "../ui/UiTextField.svelte";

  const engines = $derived(parseSearchEngines(getSetting("searchEngines", "")));
  const defaultId = $derived(getSetting("searchEngine", "google"));

  // The engine in the form: a new one (not yet in the list) or a copy of the one being edited.
  let draft = $state<SearchEngine | null>(null);
  let tried = $state(false);
  const editing = $derived(draft !== null && engines.some((engine) => engine.id === draft?.id));
  const error = $derived(
    !draft || !tried
      ? ""
      : !draft.name.trim()
        ? t("settings.engineNameRequired")
        : !draft.urlTemplate.includes("%s")
          ? t("settings.engineTemplateInvalid")
          : "",
  );

  function save(next: SearchEngine[]): void {
    setSetting("searchEngines", JSON.stringify(next));
  }

  function remove(id: string): void {
    const next = engines.filter((engine) => engine.id !== id);
    if (defaultId === id && next[0]) setSetting("searchEngine", next[0].id);
    save(next);
  }

  function commit(): void {
    tried = true;
    if (!draft || !draft.name.trim() || !draft.urlTemplate.includes("%s")) return;
    const engine = { ...draft, name: draft.name.trim(), keyword: draft.keyword.trim() };
    save(editing ? engines.map((existing) => (existing.id === engine.id ? engine : existing)) : [...engines, engine]);
    draft = null;
  }

  function open(engine: SearchEngine | null): void {
    tried = false;
    draft = engine
      ? { ...engine }
      : { id: `engine-${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`, name: "", urlTemplate: "https://", keyword: "" };
  }
</script>

{#snippet form()}
  {#if draft}
    <div class="add-form">
      <label class="field grow">
        <span>{t("settings.engineName")}</span>
        <UiTextField value={draft.name} onchange={(value) => draft && (draft.name = value)} />
      </label>
      <label class="field">
        <span>{t("settings.engineKeyword")}</span>
        <UiTextField value={draft.keyword} onchange={(value) => draft && (draft.keyword = value)} />
      </label>
      <label class="field full">
        <span>{t("settings.engineUrlTemplate")}</span>
        <UiTextField value={draft.urlTemplate} type="url" placeholder="https://example.com/search?q=%s" onchange={(value) => draft && (draft.urlTemplate = value)} />
      </label>
      {#if error}<p class="form-error" role="alert">{error}</p>{/if}
      <div class="form-actions">
        <UiButton variant="ghost" onclick={() => (draft = null)}>{t("common.cancel")}</UiButton>
        <UiButton variant="primary" onclick={commit}>{editing ? t("common.save") : t("settings.linkRules.save")}</UiButton>
      </div>
    </div>
  {/if}
{/snippet}

<UiInsetList title={t("settings.groups.search")}>
  {#each engines as engine, index (engine.id)}
    {#if editing && draft?.id === engine.id}
      {@render form()}
    {:else}
      <div class="engine-row">
        <SiteFavicon url={engine.urlTemplate.replace("%s", "")} title={engine.name} size={20} tile />
        <span class="engine-copy">
          <span class="engine-name">
            {engine.name}
            {#if engine.keyword}<kbd class="keycap engine-keyword">{engine.keyword}</kbd>{/if}
          </span>
          <span class="engine-url">{engine.urlTemplate.replace(/^https?:\/\//, "")}</span>
        </span>
        {#if engine.id === defaultId}
          <UiBadge>{t("settings.engineDefault")}</UiBadge>
        {:else}
          <span class="hover-action">
            <UiButton variant="ghost" onclick={() => setSetting("searchEngine", engine.id)}>{t("settings.engineSetDefault")}</UiButton>
          </span>
        {/if}
        <UiMoreMenu
          label={engine.name}
          items={[
            { label: t("settings.spaces.edit"), onclick: () => open(engine) },
            { label: t("settings.engineMoveUp"), disabled: index === 0, onclick: () => save(moveSearchEngine(engines, index, -1)) },
            { label: t("settings.engineMoveDown"), disabled: index === engines.length - 1, onclick: () => save(moveSearchEngine(engines, index, 1)) },
            { label: t("settings.engineRemove"), danger: true, disabled: engines.length <= 1, onclick: () => remove(engine.id) },
          ]}
        />
      </div>
    {/if}
  {/each}
  {#if draft && !editing}{@render form()}{/if}
</UiInsetList>

{#if !draft}
  <div class="add-engine">
    <UiButton variant="ghost" icon="plus" onclick={() => open(null)}>{t("settings.engineAdd")}</UiButton>
  </div>
{/if}

<UiInsetList title={t("settings.items.searchSuggestions.title")}>
  <SettingRow id="searchSuggestions" />
</UiInsetList>

<style>
  .engine-row {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 9px 10px 9px 14px;
  }

  .engine-copy {
    flex: 1;
    display: grid;
    gap: 2px;
    min-width: 0;
    margin-left: 6px;
  }

  .engine-name {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--text-primary);
    font-size: var(--font-size-md);
    font-weight: var(--font-weight-medium);
  }

  .engine-keyword {
    font-family: ui-monospace, "SF Mono", Menlo, monospace;
  }

  .engine-url {
    overflow: hidden;
    color: var(--text-muted);
    font-family: ui-monospace, "SF Mono", Menlo, monospace;
    font-size: var(--font-size-xs);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .hover-action {
    opacity: 0;
    transition: opacity var(--motion-duration-fast);
  }

  .engine-row:hover .hover-action,
  .engine-row:focus-within .hover-action {
    opacity: 1;
  }

  .add-engine {
    margin-top: -18px;
  }

  .add-form {
    display: flex;
    flex-wrap: wrap;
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
    flex: 1 1 200px;
  }

  .field.full {
    flex-basis: 100%;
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
