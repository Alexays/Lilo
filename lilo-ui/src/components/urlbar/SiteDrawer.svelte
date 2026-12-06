<!-- The Site drawer: the page and its address, what the bar has no room for (connection, blocking,
     usage), the engine and its load times while Stitch runs web tabs, then the site's permissions in use or decided
     and its zoom when it is not 100%. -->
<script lang="ts">
  import { faviconOf } from "../../stores/sidebar.svelte";
  // The engine card's commands go from here: the address bar's first frame never loads them.
  import { on, postMessage } from "../../lib/bridge";
  import { settingsActions, tabActions } from "../../lib/bridge/actions";
  import type { BridgePageMetrics } from "../../lib/bridge/protocol";
  import { getFormatLocale, getLocale, t } from "../../lib/i18n/state.svelte";
  import "../../lib/i18n/settingsCatalog";
  import { sitePermissionRows } from "../../lib/sitePermissions";
  import { openSettings, setSettingsQuery } from "../../stores/panels.svelte";
  import { getHiddenElements, getSetting, getSitePermissions, getZoomLevels, setHiddenElements } from "../../stores/settings.svelte";
  import { getActiveTab } from "../../stores/tabs.svelte";
  import { getPageZoom, setSiteDrawerOpen } from "../../stores/urlBarDrawer.svelte";
  import SiteFavicon from "../ui/SiteFavicon.svelte";
  import UiSelect from "../ui/UiSelect.svelte";
  import UiToggle from "../ui/UiToggle.svelte";
  import { formatByteSize } from "../../lib/format";
  import type { DetailLocation, DetailRow } from "./URLDetailsCard.svelte";
  import URLDrawerIcon from "./URLDrawerIcon.svelte";

  interface Props {
    host: string;
    origin: string;
    title: string;
    location: DetailLocation;
    rows: DetailRow[];
  }

  let { host, origin, title, location, rows }: Props = $props();

  $effect(() => {
    settingsActions.loadSitePermissions();
    settingsActions.loadZoomLevels();
  });

  const tab = $derived(getActiveTab());

  // Decided permissions, plus the devices the page is using right now and its refused pop-ups, even if never decided.
  const permissionRows = $derived.by(() => {
    const inUse = new Set([
      ...(tab?.isCameraActive ? ["camera"] : []),
      ...(tab?.isMicrophoneActive ? ["microphone"] : []),
      ...(tab?.hasBlockedPopup ? ["popups"] : []),
    ]);
    return sitePermissionRows(getSitePermissions(), origin)
      .map((row) => ({ ...row, inUse: inUse.has(row.type) }))
      .filter((row) => row.state !== "ask" || row.inUse);
  });

  const storedZoom = $derived(getZoomLevels().find((level) => level.host === host.toLowerCase())?.zoom ?? 1);
  const zoom = $derived(getPageZoom(storedZoom));
  const zoomed = $derived(Math.abs(zoom - 1) > 0.001);
  const percent = $derived(new Intl.NumberFormat(getFormatLocale(), { style: "percent" }));

  // The engine card, while Stitch runs web tabs: which engine shows the page and how fast it loaded there.
  const onStitch = $derived(tab?.isOnStitch ?? false);
  const showsEngine = $derived(onStitch || getSetting("stitchWebTabs", "false") === "true");
  const alwaysWebKit = $derived.by(() => {
    let sites: string[];
    try {
      sites = JSON.parse(getSetting("stitchWebKitSites", "") || "[]");
    } catch {
      return false;
    }
    const name = host.toLowerCase();
    return sites.some((site) => name === site || name.endsWith(`.${site}`));
  });

  // Read when the drawer opens and once more when the page finishes loading: nothing polls.
  const tabId = $derived(tab?.id ?? "");
  const loading = $derived(tab?.isLoading ?? false);
  let metrics = $state.raw<BridgePageMetrics | null>(null);
  $effect(() => on("pageMetricsLoaded", (data) => (metrics = data)));
  $effect(() => {
    if (!showsEngine || !tabId) return;
    void loading;
    postMessage("getPageMetrics");
  });

  const milliseconds = $derived(
    new Intl.NumberFormat(getFormatLocale(), { style: "unit", unit: "millisecond", maximumFractionDigits: 0 }),
  );
  const shown = $derived(metrics?.tabId === tabId ? metrics : null);
  const times = $derived([shown?.firstPaint, shown?.contentfulPaint, shown?.domReady, shown?.load]);
  // The timeline's scale: the latest mark the engine told.
  const span = $derived(Math.max(0, shown?.downloaded ?? 0, ...times.map((time) => time ?? 0)));
  // The first byte splits into the browser's own work, then the redirects, a new connection and the server's answer.
  const firstByte = $derived.by(() => {
    const { firstByte: end, requestStart: request, domainLookupStart: lookup, connectEnd } = shown ?? {};
    if (end === undefined || request === undefined) return null;
    const connected = lookup !== undefined && connectEnd !== undefined && connectEnd > lookup;
    const network = connected ? Math.min(lookup, request) : request;
    const redirects = Math.max(0, (shown?.redirectEnd ?? 0) - (shown?.redirectStart ?? 0));
    return {
      browser: Math.max(0, network - redirects),
      redirects,
      connection: connected ? request - network : null,
      server: Math.max(0, end - request),
    };
  });
  // The bar is the browser's work but for the network's wait up to the first byte.
  const network = $derived(span > 0 && shown?.firstByte !== undefined ? Math.min(shown.firstByte / span, 1) : 0);
  const waited = $derived(span > 0 && firstByte ? Math.min(firstByte.browser / span, network) : 0);
  const loaded = $derived(span > 0 && shown?.load !== undefined ? shown.load / span : 0);
  const bar = $derived(Math.max(network, loaded));
  const metricRows = $derived.by(() => {
    const time = (value: number | undefined) => (value === undefined ? "-" : milliseconds.format(value));
    return [
      { key: "firstByte", value: time(shown?.firstByte) },
      { key: "downloaded", value: time(shown?.downloaded) },
      { key: "browser", value: time(firstByte?.browser) },
      { key: "redirects", value: time(firstByte?.redirects) },
      {
        key: "connection",
        value: firstByte && firstByte.connection === null ? t("siteDrawer.reused") : time(firstByte?.connection ?? undefined),
      },
      { key: "server", value: time(firstByte?.server) },
      { key: "firstPaint", value: time(shown?.firstPaint) },
      { key: "contentfulPaint", value: time(shown?.contentfulPaint) },
      { key: "domReady", value: time(shown?.domReady) },
      { key: "load", value: time(shown?.load) },
      { key: "memory", value: shown?.memoryBytes === undefined ? "-" : formatByteSize(shown.memoryBytes, getLocale()) },
      { key: "cpu", value: time(shown?.cpuMs) },
    ];
  });

  // Kept by host without "www.", as the generic cosmetics script reads them.
  const hiddenHost = $derived(host.toLowerCase().replace(/^www\./, ""));
  const hiddenCount = $derived(getHiddenElements()[hiddenHost]?.length ?? 0);
</script>

<div class="site-head">
  <SiteFavicon src={faviconOf(tab)} title={title} url={tab?.url ?? ""} size={32} radius={10} tile />
  <div class="site-head-text">
    <div class="site-title">{title}</div>
    <div class="site-address">{location.before}<b>{location.strong}</b>{location.after}</div>
  </div>
</div>

{#if rows.length > 0}
  <dl class="box">
    {#each rows as row (row.label)}
      <div class="box-row">
        <div class="row-text">
          <dt class="row-label">{row.label}</dt>
          <dd class="row-detail" class:danger={row.tone === "danger"}>
            {#if row.lock}
              <svg class="lock" width="10" height="11" viewBox="0 0 10 11" fill="none" aria-hidden="true">
                <rect x="1" y="4.5" width="8" height="6" rx="1.6" fill="currentColor"/>
                <path d="M3 4.5V3.2a2 2 0 0 1 4 0v1.3" stroke="currentColor" stroke-width="1.2"/>
              </svg>
            {/if}{row.value}{#if row.extra} · {row.extra}{/if}
          </dd>
        </div>
        {#if row.action}
          <button type="button" class="box-button" onclick={row.action.run}>{row.action.label}</button>
        {/if}
      </div>
    {/each}
  </dl>
{/if}

{#if showsEngine}
  <div class="box">
    <div class="box-row">
      <div class="row-text">
        <div class="row-label">{t("urlBar.details.engine")}</div>
        <div class="row-detail">{onStitch ? t("urlBar.details.stitchPreview") : "WebKit"}</div>
      </div>
      {#if onStitch}
        <button
          type="button"
          class="box-button"
          onclick={() => {
            setSiteDrawerOpen(false);
            tabActions.reloadInWebKit(false);
          }}>{t("urlBar.details.reloadInWebKit")}</button
        >
      {:else}
        <button
          type="button"
          class="box-button"
          disabled={alwaysWebKit}
          onclick={() => {
            setSiteDrawerOpen(false);
            postMessage("reloadInStitch");
          }}>{t("siteDrawer.reloadInStitch")}</button
        >
      {/if}
    </div>
    <div class="metrics">
      <div class="timeline" aria-hidden="true">
        {#if span > 0}
          {#if bar > 0}
            <span class="timeline-bar" style:--at={bar}>
              <span class="timeline-fill" style:--from={0} style:--at={waited / bar}></span>
              <span class="timeline-network" style:--from={waited / bar} style:--at={network / bar}></span>
              <span class="timeline-fill" style:--from={network / bar} style:--at={1}></span>
            </span>
          {/if}
          {#each times as time, index (index)}
            {#if time !== undefined}<span class="timeline-tick" style:--at={time / span}></span>{/if}
          {/each}
        {/if}
      </div>
      <dl class="metric-grid">
        {#each metricRows as row (row.key)}
          <div class="metric">
            <dt>{t(`siteDrawer.${row.key}`)}</dt>
            <dd>{row.value}</dd>
          </div>
        {/each}
      </dl>
    </div>
    <div class="box-row">
      <div class="row-text"><div class="row-label">{t("siteDrawer.alwaysWebKit")}</div></div>
      <UiToggle
        checked={alwaysWebKit}
        ariaLabel={t("siteDrawer.alwaysWebKit")}
        onchange={(always) => {
          if (!onStitch || !always) return postMessage("setAlwaysWebKit", { always });
          setSiteDrawerOpen(false);
          tabActions.reloadInWebKit(true);
        }}
      />
    </div>
  </div>
{/if}

{#if permissionRows.length > 0 || zoomed || hiddenCount > 0}
  <div class="section-title">{t("sitePermissions.manage")}</div>
  <div class="box">
    {#each permissionRows as row (row.type)}
      <div class="box-row">
        <span class="row-icon"><URLDrawerIcon name={row.type} /></span>
        <div class="row-text">
          <div class="row-label">{t(`sitePermissions.${row.type}`)}</div>
          {#if row.inUse}
            <div class="row-detail">{t(row.type === "popups" ? "siteDrawer.popupsBlocked" : "siteDrawer.inUse")}</div>
          {/if}
        </div>
        <!-- Pop-ups never ask: undecided, they open after a click only, as with Chrome's Block. -->
        <UiSelect
          value={row.state}
          options={row.type === "popups"
            ? [
                { value: "ask", label: t("sitePermissions.block") },
                { value: "allowed", label: t("sitePermissions.allow") },
              ]
            : [
                { value: "ask", label: t("sitePermissions.ask") },
                { value: "allowed", label: t("sitePermissions.allow") },
                { value: "blocked", label: t("sitePermissions.block") },
              ]}
          ariaLabel={t(`sitePermissions.${row.type}`)}
          onchange={(value) => {
            if (value !== "ask") settingsActions.setSitePermission(origin, row.type, value === "allowed");
            else if (row.id) settingsActions.revokeSitePermission(row.id);
          }}
        />
      </div>
    {/each}
    {#if zoomed}
      <div class="box-row">
        <span class="row-icon"><URLDrawerIcon name="zoom" /></span>
        <div class="row-text"><div class="row-label">{t("siteDrawer.zoom")}</div></div>
        <div class="zoom-stepper">
          <button type="button" aria-label={t("siteDrawer.zoomOut")} onclick={() => tabActions.zoomOut()}>-</button>
          <button type="button" class="zoom-value" aria-label={t("siteDrawer.zoomReset")} onclick={() => tabActions.zoomReset()}>
            {percent.format(zoom)}
          </button>
          <button type="button" aria-label={t("siteDrawer.zoomIn")} onclick={() => tabActions.zoomIn()}>+</button>
        </div>
      </div>
    {/if}
    {#if hiddenCount > 0}
      <div class="box-row">
        <span class="row-icon"><URLDrawerIcon name="hidden" /></span>
        <div class="row-text">
          <div class="row-label">{t("settings.groups.hiddenElements")}</div>
          <div class="row-detail">{t("settings.sites.hiddenSummary", { count: hiddenCount })}</div>
        </div>
        <button
          type="button"
          class="box-button"
          onclick={() => {
            setHiddenElements(hiddenHost, []);
            tabActions.reload();
          }}
        >
          {t("siteDrawer.showHiddenElements")}
        </button>
      </div>
    {/if}
  </div>
{/if}

<button
  type="button"
  class="all-permissions"
  onclick={() => {
    setSiteDrawerOpen(false);
    openSettings("privacy");
    setSettingsQuery(host.replace(/^www\./, ""));
  }}
>
  {t("siteDrawer.allPermissions")}
  <svg width="7" height="12" viewBox="0 0 7 12" fill="none" aria-hidden="true">
    <path d="m1 1 5 5-5 5" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>
  </svg>
</button>

<style>
  .site-head {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 0 4px 12px;
  }

  .site-head-text {
    min-width: 0;
  }

  .site-title,
  .site-address {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .site-title {
    color: var(--text-primary);
    font-size: var(--font-size-md);
    font-weight: var(--font-weight-medium);
  }

  .site-address {
    color: var(--text-muted);
    font-size: var(--font-size-sm);
  }

  .site-address b {
    color: var(--text-primary);
    font-weight: var(--font-weight-regular, 400);
  }

  .box {
    margin: 0;
    border: 1px solid var(--float-border);
    border-radius: var(--radius-box);
    background: var(--bg-hover);
    overflow: hidden;
  }

  .box + .box {
    margin-top: 12px;
  }

  .box-row {
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 52px;
    padding: 8px 12px 8px 16px;
    box-sizing: border-box;
  }

  .box-row + .box-row {
    border-top: 1px solid var(--float-border);
  }

  .row-icon {
    flex: none;
    display: grid;
    place-items: center;
    width: 20px;
    color: var(--text-secondary);
  }

  .row-text {
    flex: 1;
    min-width: 0;
  }

  .row-label {
    color: var(--text-primary);
    font-size: var(--font-size-md);
    font-weight: var(--font-weight-medium);
  }

  .row-detail {
    margin: 0;
    color: var(--text-muted);
    font-size: var(--font-size-sm);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .row-detail.danger {
    color: var(--danger-text);
  }

  .lock {
    margin-right: 4px;
    vertical-align: -1px;
  }

  .box-button,
  .zoom-stepper {
    flex: none;
    height: var(--control-height-sm);
    border: 1px solid var(--float-border);
    border-radius: var(--radius-sm);
    background: var(--float-surface);
    color: var(--text-primary);
    font-family: inherit;
    font-size: var(--font-size-sm);
  }

  /* Controls sit on the box's tint as the bordered buttons beside them. */
  .box-row :global(.ui-select select) {
    border: 1px solid var(--float-border);
    background-color: var(--float-surface);
  }

  .box-button {
    padding: 0 12px;
    cursor: pointer;
  }

  .zoom-stepper {
    display: flex;
    overflow: hidden;
  }

  .zoom-stepper button {
    min-width: 28px;
    padding: 0 8px;
    border: 0;
    background: transparent;
    color: inherit;
    font: inherit;
    font-variant-numeric: tabular-nums;
    cursor: pointer;
  }

  .zoom-stepper .zoom-value {
    border-inline: 1px solid var(--float-border);
  }

  .box-button:hover,
  .zoom-stepper button:hover {
    background: var(--bg-hover);
  }

  .box-button:focus-visible,
  .zoom-stepper button:focus-visible,
  .all-permissions:focus-visible {
    outline: var(--focus-outline);
    outline-offset: -2px;
  }

  .metrics {
    padding: 0 16px 12px;
  }

  .metrics + .box-row {
    border-top: 1px solid var(--float-border);
  }

  .timeline {
    position: relative;
    height: 12px;
    margin-bottom: 8px;
  }

  .timeline::before,
  .timeline-bar {
    content: "";
    position: absolute;
    inset: 4px auto 4px 0;
    width: 100%;
    overflow: hidden;
    border-radius: var(--radius-2xs);
    background: var(--float-border);
  }

  .timeline-bar {
    width: calc(var(--at) * 100%);
    background: none;
  }

  .timeline-fill,
  .timeline-network {
    position: absolute;
    inset-block: 0;
    left: calc(var(--from) * 100%);
    width: calc((var(--at) - var(--from)) * 100%);
    background: var(--accent);
  }

  .timeline-network {
    background: color-mix(in srgb, var(--accent) 40%, transparent);
  }

  .timeline-tick {
    position: absolute;
    top: 0;
    left: clamp(0px, calc(var(--at) * 100% - 1px), calc(100% - 2px));
    width: 2px;
    height: 12px;
    border-radius: var(--radius-2xs);
    background: var(--text-primary);
  }

  .metric-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 4px 16px;
    margin: 0;
  }

  .metric {
    display: flex;
    justify-content: space-between;
    gap: 8px;
    font-size: var(--font-size-sm);
  }

  .metric dt {
    overflow: hidden;
    color: var(--text-muted);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .metric dd {
    flex: none;
    margin: 0;
    color: var(--text-secondary);
    font-family: ui-monospace, "SF Mono", Menlo, monospace;
    font-variant-numeric: tabular-nums;
  }

  .box-button:disabled {
    cursor: default;
    opacity: 0.5;
  }

  .box-button:disabled:hover {
    background: var(--float-surface);
  }

  .section-title {
    padding: 20px 4px 8px;
    color: var(--text-muted);
    font-size: var(--font-size-xs);
    font-weight: var(--font-weight-semibold);
    letter-spacing: 0.04em;
    text-transform: uppercase;
  }

  .all-permissions {
    display: flex;
    align-items: center;
    justify-content: space-between;
    width: 100%;
    margin-top: 8px;
    padding: 8px 4px;
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--accent-ink);
    font-family: inherit;
    font-size: var(--font-size-md);
    text-align: left;
    cursor: pointer;
  }
</style>
