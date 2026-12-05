<script module lang="ts">
  import type { ReleaseEditorialCopy, ReleaseKind, ReleaseNotes } from "./releaseNotes";
  import sheetCatalog from "../../lib/i18n/locales/en.json?raw";
  import { catalogs } from "../../lib/i18n/translate";

  catalogs.en = { ...catalogs.en, whatsNew: JSON.parse(sheetCatalog).whatsNew };

  const releaseResource: Promise<ReleaseNotes | null> = fetch("/release-notes.json")
    .then(async (response) => response.ok ? await response.json() as ReleaseNotes : null)
    .catch(() => null);
</script>

<script lang="ts">
  import { getFormatLocale, getLocale, t } from "../../lib/i18n/state.svelte";
  import { acknowledgeWhatsNew, type WhatsNewRequest } from "../../stores/whatsNew.svelte";
  import UiButton from "../ui/UiButton.svelte";
  import UiModal from "../ui/UiModal.svelte";
  import ReleaseMedia from "./ReleaseMedia.svelte";
  import WhatsNewArt from "./WhatsNewArt.svelte";

  const KIND_ICONS: Record<ReleaseKind, string> = {
    Breaking: "M6 2.5v4.5M6 9.2v.3",
    Added: "M6 2.5v7M2.5 6h7",
    Changed: "M6 1.5v2M6 8.5v2M1.5 6h2M8.5 6h2M2.8 2.8l1.4 1.4M7.8 7.8l1.4 1.4M9.2 2.8 7.8 4.2M4.2 7.8 2.8 9.2",
    Fixed: "m2.5 6.2 2.4 2.4 4.6-5",
  };

  let { request, onclose }: { request: WhatsNewRequest; onclose: () => void } = $props();
  let release = $state.raw<ReleaseNotes | null | undefined>(undefined);
  const groups = $derived(request.version === release?.version ? release.groups : []);
  const count = $derived(groups.reduce((sum, group) => sum + group.entries.length, 0));
  const editorial = $derived(count ? release?.editorial?.[getLocale()] ?? release?.editorial?.en : null);
  const date = $derived(request.version === release?.version && release.date
    ? new Intl.DateTimeFormat(getFormatLocale(), { dateStyle: "long", timeZone: "UTC" }).format(new Date(`${release.date}T00:00:00Z`)) : "");
  const shown = $derived(release !== undefined && !(request.automatic && count === 0));

  $effect(() => {
    let cancelled = false;
    void releaseResource.then((loaded) => { if (!cancelled) release = loaded; });
    return () => { cancelled = true; };
  });

  $effect(() => {
    if (release === undefined) return;
    if (shown) acknowledgeWhatsNew(request.version);
    else onclose();
  });
</script>

{#snippet visual(highlight: ReleaseEditorialCopy["highlights"][number])}
  {#if highlight.media}
    <div class="release-visual film"><ReleaseMedia media={highlight.media} label={highlight.title} /></div>
  {:else if highlight.illustration}
    <div class="release-visual"><WhatsNewArt kind={highlight.illustration} /></div>
  {/if}
{/snippet}

{#if shown}
  <UiModal zone="whats-new" width={680} oncancel={onclose} ondefault={onclose} onbackdrop={onclose}>
    {#snippet children(titleId)}
      <div class="release">
        {#if editorial && (editorial.highlights[0].media || editorial.highlights[0].illustration)}
          <div class="release-hero">{@render visual(editorial.highlights[0])}</div>
        {/if}
        <div class="release-body">
          <p class="release-meta">
            <span class="release-version">{t("whatsNew.version", { version: request.version })}</span>{#if date}<span class="release-dot" aria-hidden="true">·</span>{date}{/if}
          </p>
          <h2 id={titleId}>{editorial?.headline ?? t("whatsNew.title")}</h2>
          <p class="release-intro">{editorial?.description ?? t("whatsNew.description")}</p>

          {#if editorial}
            <div class="release-highlights">
              {#each editorial.highlights as highlight, index (index)}
                <article class="release-highlight">
                  <h3>{highlight.title}</h3>
                  <p>{highlight.description}</p>
                </article>
              {/each}
            </div>
          {/if}

          {#if count}
            <details class="release-notes" open={!editorial}>
              <summary>
                <svg class="release-chevron" viewBox="0 0 10 10" aria-hidden="true"><path d="M3.5 2 6.5 5l-3 3" /></svg>
                {t("whatsNew.allChanges")} <span class="release-count">{t("whatsNew.changes", { count })}</span>
              </summary>
              <p class="release-source">{t("whatsNew.originalNotes")}</p>
              {#each groups as group, index (index)}
                <section class="release-group">
                  <h3>
                    <span class="release-badge {group.kind}" aria-hidden="true">
                      <svg viewBox="0 0 12 12"><path d={KIND_ICONS[group.kind]} /></svg>
                    </span>
                    {t(`whatsNew.kinds.${group.kind}`)}
                  </h3>
                  <ul>{#each group.entries as entry, entryIndex (entryIndex)}<li>{entry}</li>{/each}</ul>
                </section>
              {/each}
            </details>
          {:else}
            <p class="release-unavailable">{t("whatsNew.unavailable")}</p>
          {/if}
        </div>
      </div>
    {/snippet}
    {#snippet leading()}<span class="release-reopen">{t("whatsNew.reopen")}</span>{/snippet}
    {#snippet actions()}<UiButton variant="primary" size="md" onclick={onclose}>{t("whatsNew.continue")}</UiButton>{/snippet}
  </UiModal>
{/if}

<style>
  /* Full bleed inside the modal body, whose own padding it cancels. */
  .release { margin: calc(-1 * var(--space-20)) calc(-1 * var(--space-20)) 0; }
  .release-hero { display: grid; place-items: center; height: 200px; padding: var(--space-16); background: var(--bg-secondary); box-shadow: inset 0 -1px 0 var(--separator); }
  .release-visual { position: relative; height: 100%; aspect-ratio: 128 / 90; overflow: hidden; border-radius: var(--radius-md); }
  .release-visual.film { aspect-ratio: 16 / 9; background: var(--bg-hover); }
  .release-visual.film::after { content: ""; position: absolute; inset: 0; border-radius: inherit; box-shadow: inset 0 0 0 1px var(--separator); pointer-events: none; }
  .release-body { padding: var(--space-24) 28px var(--space-8); }
  .release-meta { margin: 0; color: var(--text-muted); font-size: var(--font-size-sm); font-variant-numeric: tabular-nums; }
  .release-version { color: var(--accent-ink); font-weight: var(--font-weight-medium); }
  .release-dot { margin: 0 var(--space-6); }
  h2 { margin: var(--space-6) 0 var(--space-6); font-size: var(--font-size-3xl); line-height: 1.2; font-weight: var(--font-weight-semibold); letter-spacing: -0.02em; overflow-wrap: anywhere; text-wrap: balance; }
  .release-intro { margin: 0; color: var(--text-muted); font-size: var(--font-size-md); line-height: 1.5; text-wrap: pretty; }

  .release-highlights { display: grid; grid-template-columns: repeat(auto-fit, minmax(180px, 1fr)); gap: var(--space-12); margin-top: var(--space-16); }
  .release-highlight { padding: 14px; border-radius: var(--radius-box); background: var(--bg-hover); box-shadow: inset 0 0 0 1px var(--separator); }
  .release-highlight h3 { margin: 0 0 var(--space-4); }
  .release-highlight p { margin: 0; color: var(--text-muted); font-size: var(--font-size-sm); line-height: 1.45; }
  h3 { margin: 0; font-size: var(--font-size-md); font-weight: var(--font-weight-semibold); line-height: 1.3; }

  .release-notes { margin-top: var(--space-16); }
  summary { display: inline-flex; align-items: center; gap: var(--space-6); padding: var(--space-4) 0; color: var(--text-secondary); font-size: var(--font-size-sm); font-weight: var(--font-weight-medium); cursor: pointer; list-style: none; border-radius: var(--radius-xs); }
  summary:hover { color: var(--text-primary); }
  summary::-webkit-details-marker { display: none; }
  summary:focus-visible { outline: var(--focus-outline); outline-offset: 2px; }
  .release-count { color: var(--text-muted); font-weight: var(--font-weight-regular); font-variant-numeric: tabular-nums; }
  .release-chevron { width: 10px; height: 10px; fill: none; stroke: currentColor; stroke-width: 1.6; stroke-linecap: round; stroke-linejoin: round; transition: transform var(--motion-duration-normal) var(--motion-ease-spring); }
  .release-notes[open] .release-chevron { transform: rotate(90deg); }
  .release-source { margin: var(--space-4) 0; color: var(--text-muted); font-size: var(--font-size-sm); }
  .release-group h3 { display: flex; align-items: center; gap: var(--space-8); margin: var(--space-16) 0 var(--space-8); color: var(--text-secondary); font-size: var(--font-size-sm); }
  .release-badge { display: grid; place-items: center; width: 20px; height: 20px; border-radius: var(--radius-sm); background: var(--bg-hover); color: var(--text-secondary); }
  .release-badge.Breaking { color: var(--danger-text); }
  .release-badge svg { width: 12px; height: 12px; fill: none; stroke: currentColor; stroke-width: 1.5; stroke-linecap: round; stroke-linejoin: round; }
  ul { margin: 0; padding: 0; list-style: none; border-radius: var(--radius-box); background: var(--group-box-bg); box-shadow: inset 0 0 0 1px var(--separator); }
  li { padding: 11px 14px; line-height: 1.45; white-space: pre-line; overflow-wrap: anywhere; }
  li + li { border-top: 1px solid var(--separator); }
  .release-unavailable { margin: var(--space-16) 0 0; color: var(--text-muted); }
  .release-reopen { flex: 1; min-width: 120px; padding-left: var(--space-8); color: var(--text-muted); font-size: var(--font-size-sm); line-height: 1.4; }

  @media (prefers-reduced-motion: reduce) { .release-chevron { transition: none; } }
</style>
