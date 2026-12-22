<script lang="ts">
  import { fade } from "svelte/transition";
  import { prefersReducedMotion } from "../../lib/motion/reducedMotion";
  import { on } from "../../lib/bridge";
  import { getActiveTabId } from "../../stores/tabs.svelte";
  import { getActiveSpaceId } from "../../stores/spaces.svelte";
  import { t } from "../../lib/i18n/state.svelte";

  let href = $state("");
  let cmdDown = $state(false);

  // The host pushes the hovered content link (empty string when none). Non-interactive pill.
  $effect(() =>
    on("hoveredLinkChanged", (data) => {
      href = data.href ?? "";
    }),
  );
  // The native hover event only fires over web content, so a tab/space switch clears the link. Read through $derived:
  // a direct read would also clear it on every tab patch, and the host never resends an unchanged link.
  const activeTabId = $derived(getActiveTabId());
  const activeSpaceId = $derived(getActiveSpaceId());
  $effect(() => {
    void activeTabId;
    void activeSpaceId;
    href = "";
  });
  // Command-key state (from the native NSEvent monitor) flags "open in background tab".
  $effect(() =>
    on("commandKeyChanged", (data) => {
      cmdDown = data.down ?? false;
    }),
  );

  // Strip the scheme + www and split host from the rest so the domain reads crisp
  // while the path stays muted.
  const parts = $derived.by<{ host: string; rest: string } | null>(() => {
    if (!href) return null;
    try {
      const url = new URL(href);
      if (url.protocol === "http:" || url.protocol === "https:") {
        const host = url.host.replace(/^www\./, "");
        const path = url.pathname === "/" ? "" : url.pathname;
        return { host, rest: path + url.search + url.hash };
      }
    } catch {
      // fall through for non-URL hrefs (mailto:, tel:, ...)
    }
    return { host: href, rest: "" };
  });
</script>

{#if parts}
  <div class="hover-link-bar float-surface" transition:fade={{ duration: prefersReducedMotion() ? 150 : 120 }}>
    <span class="address"><span class="host">{parts.host}</span>{parts.rest}</span>
    {#if cmdDown}
      <span class="hint">
        <svg width="12" height="12" viewBox="0 0 16 16" fill="none" aria-hidden="true">
          <path d="M5.5 3.5h7v7M12.5 3.5l-9 9" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" />
        </svg>
        {t("hoverLinkBar.backgroundTab")}
      </span>
    {/if}
  </div>
{/if}

<style>
  .hover-link-bar {
    position: fixed;
    bottom: calc(var(--chrome-content-bottom) + 12px);
    left: calc(var(--chrome-content-left-visible) + 12px);
    max-width: 60vw;
    display: flex;
    align-items: center;
    gap: 6px;
    height: 24px;
    padding: 0 10px;
    border-radius: var(--radius-chip);
    box-shadow: var(--elev-2);
    color: var(--text-muted);
    font-size: var(--font-size-xs);
    white-space: nowrap;
    pointer-events: none;
    z-index: 800;
  }

  .address {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .host {
    color: var(--text-primary);
    font-weight: var(--font-weight-medium);
  }

  .hint {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: 4px;
    color: var(--accent-ink);
    font-weight: var(--font-weight-medium);
  }
</style>
