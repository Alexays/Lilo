<script lang="ts">
  import { tabActions } from "../../lib/bridge/actions";
  import { postMessage } from "../../lib/bridge";
  import { getActiveTab } from "../../stores/tabs.svelte";
  import { isSidebarVisible } from "../../stores/ui.svelte";
  import { t } from "../../lib/i18n/state.svelte";
  import UiButton from "../ui/UiButton.svelte";

  type Action = "back" | "retry" | "savedCopy";

  interface ErrorCase {
    title: string;
    body: string;
    icon: string;
    tone: "neutral" | "attention" | "danger";
    /** Left to right; the last one is the default, run by Return. */
    actions: Action[];
  }

  const ICONS = {
    search: "M10.5 4a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13zM15.5 15.5 20 20",
    wifi: "M2 8.5a15 15 0 0 1 20 0M5.5 12a10 10 0 0 1 13 0M9 15.5a5 5 0 0 1 6 0M12 19h.01M3 3l18 18",
    clock: "M12 7v5l3 2M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z",
    lock: "M7 11h10a1 1 0 0 1 1 1v7a1 1 0 0 1-1 1H7a1 1 0 0 1-1-1v-7a1 1 0 0 1 1-1zM8.5 11V8a3.5 3.5 0 0 1 7 0v3",
    plug: "M9 3v4M15 3v4M7 7h10v4a5 5 0 0 1-10 0zM12 16v5",
    box: "M3.5 7.5 12 3l8.5 4.5v9L12 21l-8.5-4.5zM3.5 7.5 12 12l8.5-4.5M12 12v9",
    shield: "M12 3l7.5 3v5.5c0 4.6-3.2 8.3-7.5 9.5-4.3-1.2-7.5-4.9-7.5-9.5V6z",
    warning: "M12 9v4M12 17h.01M10.3 3.9 2.4 18a2 2 0 0 0 1.7 3h15.8a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0z",
  };
  const LABELS: Record<Action, string> = { back: "errorPage.back", retry: "errorPage.tryAgain", savedCopy: "errorPage.showSavedCopy" };

  // TLS and certificate failures.
  const CERT_ERROR_CODES = new Set([-1200, -1201, -1202, -1203, -1204]);

  const activeTab = $derived(getActiveTab());
  const error = $derived.by(() => {
    if (!activeTab?.hasNavigationError) return null;
    return {
      code: activeTab.navigationErrorCode,
      domain: activeTab.navigationErrorDomain,
      description: activeTab.navigationErrorDescription || t("errorPage.genericDescription"),
      url: activeTab.navigationErrorURL || activeTab.url || "",
    };
  });
  const isCertError = $derived(error != null && CERT_ERROR_CODES.has(error.code));
  // A TLS handshake that failed before any certificate: there is nothing to make an exception for.
  const isHandshakeFailure = $derived(isCertError && !!activeTab?.navigationErrorNoCertificate);
  // WebKitErrorFrameLoadBlockedByContentBlocker: trying again only gets blocked again.
  const isBlocked = $derived(error?.code === 104);
  const host = $derived.by(() => {
    try {
      return error?.url ? new URL(error.url).hostname : "";
    } catch {
      return "";
    }
  });
  // As in Chrome, a host that requires HTTPS (HSTS) gets no way past its certificate error.
  const canVisitAnyway = $derived(isCertError && !isHandshakeFailure && !activeTab?.navigationErrorUsesHSTS && !!host);

  const errorCase = $derived.by((): ErrorCase | null => {
    if (!error || error.code === -999) return null;
    const code = error.code;
    const plain = (title: string, body: string, icon: string, actions: Action[]): ErrorCase => ({ title, body, icon, tone: "neutral", actions });
    if (code === -1003 || code === -1006) return plain(t("errorPage.serverNotFound"), t("errorPage.hintServerNotFound"), ICONS.search, ["back", "retry"]);
    if (code === -1009) return plain(t("errorPage.noInternet"), t("errorPage.hintNoInternet"), ICONS.wifi, ["retry", "savedCopy"]);
    if (code === -1001) return plain(t("errorPage.timedOut"), t("errorPage.hintTimedOut"), ICONS.clock, ["savedCopy", "retry"]);
    if (isHandshakeFailure) return { title: t("errorPage.secureConnectionFailed"), body: t("errorPage.hintSecureConnectionFailed"), icon: ICONS.lock, tone: "attention", actions: ["back"] };
    if (isCertError) return { title: t("errorPage.notSecure"), body: t("errorPage.hintNotSecure"), icon: ICONS.lock, tone: "attention", actions: ["back"] };
    if (code === -1004 || code === -1005) return plain(t("errorPage.connectionFailed"), error.description, ICONS.plug, ["savedCopy", "retry"]);
    if (code === -1008) return plain(t("errorPage.noSavedCopy"), t("errorPage.hintNoSavedCopy"), ICONS.box, ["back"]);
    if (isBlocked) return { title: t("errorPage.couldNotLoad"), body: error.description, icon: ICONS.shield, tone: "danger", actions: ["back"] };
    return plain(t("errorPage.couldNotLoad"), error.description, ICONS.warning, ["back", "retry"]);
  });

  // With no page to go back to, the page can still be tried again.
  const actions = $derived.by((): Action[] => {
    const list = (errorCase?.actions ?? []).filter((action) => action !== "back" || activeTab?.canGoBack);
    return list.length ? list : ["retry"];
  });

  function run(action: Action): void {
    if (action === "back") tabActions.goBack();
    else if (action === "retry") tabActions.reload();
    else tabActions.showCachedCopy();
  }

  function proceed(): void {
    if (isBlocked) postMessage("loadBypassingContentBlocker", {});
    // The host adds the per-host trust exception for this session and reloads.
    else postMessage("allowCertificateException", { host });
  }

  let detailsOpen = $state(false);
  $effect(() => {
    void error;
    detailsOpen = false;
  });

  // Return runs the default unless a control has the key.
  function handleKeydown(event: KeyboardEvent): void {
    if (event.key !== "Enter" || event.defaultPrevented || event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;
    const target = event.target as Element | null;
    if (target && target !== document.body && !target.closest(".error-page")) return;
    if (target?.closest("button, input, textarea, select, a")) return;
    event.preventDefault();
    run(actions[actions.length - 1]);
  }
</script>

<svelte:window onkeydown={errorCase ? handleKeydown : undefined} />

{#if error && errorCase}
  <div class="error-page chrome-content-overlay-root" class:sidebar-hidden={!isSidebarVisible()}>
    <div class="error-column" role="alert">
      <div class="error-icon {errorCase.tone}" aria-hidden="true">
        <svg width="26" height="26" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><path d={errorCase.icon} /></svg>
      </div>
      <h1 class="error-title">{errorCase.title}</h1>
      <p class="body">{errorCase.body}</p>
      {#if host}
        <p class="host">
          {#if isCertError}
            <svg class="host-lock" width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d={ICONS.lock} /></svg>
          {/if}{host}
        </p>
      {/if}
      {#if activeTab?.navigationErrorRedirectedFrom}
        <p class="host">{t("errorPage.redirectedFrom", { url: activeTab.navigationErrorRedirectedFrom })}</p>
      {/if}
      <div class="actions">
        {#each actions as action, i (action)}
          <UiButton size="md" variant={i === actions.length - 1 ? "primary" : "secondary"} onclick={() => run(action)}>{t(LABELS[action])}</UiButton>
        {/each}
      </div>
      <div class="footer">
        {#if canVisitAnyway || isBlocked}
          <span>
            {#if canVisitAnyway}{t("errorPage.riskPrompt")}{/if}
            <!-- Understated on purpose: going on is the unsafe choice. -->
            <button class="risk" type="button" onclick={proceed}>{t("errorPage.visitAnyway")}</button>
          </span>
        {/if}
        <button class="disclosure" type="button" aria-expanded={detailsOpen} aria-controls="error-details" onclick={() => (detailsOpen = !detailsOpen)}>
          <svg class="chevron" class:open={detailsOpen} width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
            <path d="M3.5 2l3 3-3 3" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" />
          </svg>
          {t("errorPage.details")}
        </button>
      </div>
      {#if detailsOpen}
        <div class="details" id="error-details">
          {#if isCertError}<p>{error.description}</p>{/if}
          {#if error.url}<p>{error.url}</p>{/if}
          <p>{error.domain} {error.code}</p>
        </div>
      {/if}
    </div>
  </div>
{/if}

<style>
  .error-page {
    display: flex;
    align-items: center;
    justify-content: center;
    pointer-events: auto;
    background: var(--bg-primary);
    overflow-y: auto;
  }

  .error-column {
    display: flex;
    flex-direction: column;
    align-items: center;
    max-width: 420px;
    padding: var(--space-24);
    text-align: center;
  }

  .error-icon {
    display: grid;
    place-items: center;
    width: 52px;
    height: 52px;
    margin-bottom: var(--space-16);
    border-radius: var(--radius-lg);
    background: var(--bg-hover);
    box-shadow: inset 0 0 0 1px var(--separator);
    color: var(--text-secondary);
  }

  .error-icon.attention {
    background: color-mix(in srgb, var(--attention) 12%, transparent);
    box-shadow: none;
    color: var(--attention);
  }

  .error-icon.danger {
    background: color-mix(in srgb, var(--danger) 12%, transparent);
    box-shadow: none;
    color: var(--danger-text);
  }

  .error-title {
    margin: 0;
    font-size: var(--font-size-2xl);
    font-weight: var(--font-weight-semibold);
    letter-spacing: -0.01em;
    color: var(--text-primary);
  }

  .body {
    margin: var(--space-6) 0 0;
    font-size: var(--font-size-md);
    line-height: 1.45;
    color: var(--text-muted);
  }

  .host {
    display: inline-flex;
    align-items: center;
    gap: var(--space-4);
    margin: var(--space-12) 0 0;
    font-family: ui-monospace, monospace;
    font-size: var(--font-size-xs);
    color: var(--text-muted);
    word-break: break-all;
  }

  .host-lock {
    flex: none;
    color: var(--attention);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: var(--space-8);
    margin-top: var(--space-20);
  }

  .footer {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: var(--space-4) var(--space-16);
    margin-top: var(--space-16);
    font-size: var(--font-size-sm);
    color: var(--text-muted);
  }

  .risk,
  .disclosure {
    padding: 0;
    border: 0;
    background: none;
    font: inherit;
    cursor: pointer;
  }

  .risk {
    margin-left: var(--space-4);
    color: var(--text-secondary);
    text-decoration: underline;
    text-underline-offset: 3px;
  }

  .risk:hover {
    color: var(--text-primary);
  }

  .disclosure {
    display: inline-flex;
    align-items: center;
    gap: var(--space-4);
    color: var(--text-muted);
  }

  .disclosure:hover {
    color: var(--text-secondary);
  }

  .risk:focus-visible,
  .disclosure:focus-visible {
    outline: var(--focus-outline);
    outline-offset: 2px;
    border-radius: var(--radius-xs);
  }

  .chevron {
    transition: transform var(--motion-duration-fast) var(--motion-ease-standard);
  }

  .chevron.open {
    transform: rotate(90deg);
  }

  .details {
    margin-top: var(--space-8);
    font-family: ui-monospace, monospace;
    font-size: var(--font-size-xs);
    color: var(--text-muted);
    opacity: 0.8;
    overflow-wrap: anywhere;
  }

  .details p {
    margin: var(--space-2) 0 0;
  }

  .error-title,
  .body,
  .host,
  .details {
    -webkit-user-select: text;
    user-select: text;
  }

  @media (prefers-reduced-motion: reduce) {
    .chevron {
      transition: none;
    }
  }
</style>
