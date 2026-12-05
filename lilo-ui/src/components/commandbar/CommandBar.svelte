<script lang="ts">
  import { untrack } from "svelte";
  import { prefersReducedMotion } from "../../lib/motion/reducedMotion";
  import { createFrameScheduler } from "../../lib/motion/frameScheduler";
  import { t } from "../../lib/i18n/state.svelte";
  import { formatShortcut, setTopLevelDomains } from "../../lib/inputParser";
  import { TOP_LEVEL_DOMAINS } from "../../lib/topLevelDomains.gen";
  import { fade } from "svelte/transition";
  import {
    autocompleteSelected,
    closeCommandBar,
    dismissAutofill,
    consumeSelectAllOnOpen,
    executeRawQuery,
    executeRawQueryInNewTab,
    executeResult,
    executeSelected,
    executeSelectedInNewTab,
    getActiveScope,
    getAutocompleteSuggestion,
    getCommandBarOpenRequestId,
    getQuery,
    getResults,
    getSections,
    getSelectedIndex,
    getStoredFavicons,
    cancelMoveTab,
    isCommandBarDocked,
    isCommandBarOpen,
    isMovingTab,
    runSelectedResultKey,
    selectNext,
    selectPrev,
    setQuery,
    setSelectedIndex,
  } from "../../stores/commandBar.svelte";
  import { getAgentMood, isAgentsSpace } from "../../stores/agents.svelte";
  import { postMessage } from "../../lib/bridge";
  import { isSidebarVisible } from "../../stores/ui.svelte";
  import { isDesignSystemShellOpen, isHistoryShellOpen, isSettingsShellOpen } from "../../stores/panels.svelte";
  import { getOnboarding } from "../../stores/onboarding.svelte";
  import { getTabs } from "../../stores/tabs.svelte";
  import type { CommandResult } from "../../stores/commandBarSearch.svelte";
  import { buildTabFaviconLookup, LINE_ICONS, resolveResultIcon } from "./commandBarIcons";

  setTopLevelDomains(TOP_LEVEL_DOMAINS);

  interface Props {
    /** Escape on a bar in place (docked), once there is no level left to leave: a window that is only the bar closes with it. */
    onEscape?: () => void;
    /** What the field and the empty list say, for a bar that does not search tabs and actions. */
    copy?: { placeholder: string; empty: string };
  }
  let { onEscape, copy }: Props = $props();

  type Segment = { text: string; highlighted: boolean };

  function segments(text: string, highlights?: number[]): Segment[] {
    if (!highlights?.length) return [{ text, highlighted: false }];
    const set = new Set(highlights);
    const out: Segment[] = [];
    let buf = "";
    let wasHl = false;
    for (let i = 0; i < text.length; i++) {
      const hl = set.has(i);
      if (hl !== wasHl) {
        if (buf) out.push({ text: buf, highlighted: wasHl });
        buf = text[i]!;
        wasHl = hl;
      } else {
        buf += text[i];
      }
    }
    if (buf) out.push({ text: buf, highlighted: wasHl });
    return out;
  }

  const commandBarOpen = $derived(isCommandBarOpen());
  const docked = $derived(isCommandBarDocked());
  // In place on a blank tab, the bar steps aside for a screen that covers the page.
  const shown = $derived(
    commandBarOpen &&
      !(docked && (isSettingsShellOpen() || isHistoryShellOpen() || isDesignSystemShellOpen() || getOnboarding().visible)),
  );
  const query = $derived(getQuery());
  const results = $derived(getResults());
  const sections = $derived(getSections());
  const selectedIndex = $derived(getSelectedIndex());
  const movingTab = $derived(isMovingTab());
  const tileSection = $derived(sections.find((section) => section.tiles));
  const firstTile = $derived(tileSection?.items[0]?.index ?? -1);
  const lastTile = $derived(tileSection?.items.at(-1)?.index ?? -1);
  const inTiles = (index: number) => firstTile >= 0 && index >= firstTile && index <= lastTile;
  const autocompleteSuggestion = $derived(getAutocompleteSuggestion());
  const autocompleteSuffix = $derived(
    autocompleteSuggestion &&
      autocompleteSuggestion
        .toLowerCase()
        .startsWith(query.trim().toLowerCase())
      ? autocompleteSuggestion.slice(query.trim().length)
      : "",
  );
  // The completion continues the text at its end: with the caret anywhere else it is neither shown nor taken.
  let caretAtEnd = $state(true);
  function trackCaret() {
    if (!inputEl) return;
    caretAtEnd = inputEl.selectionStart === inputEl.value.length && inputEl.selectionStart === inputEl.selectionEnd;
  }
  // Nothing to list before typing says nothing; a query, a level or a shell command that finds nothing says so.
  const emptyMessage = $derived.by(() => {
    if (getActiveScope() === "terminal") return t("commandBar.emptySubtitleTerminal");
    if (query.trim() || movingTab) return t("commandBar.emptyTitleNoMatches");
    return copy?.empty ?? "";
  });
  // Built once per open: tracking the tabs would rebuild it on every favicon or title update.
  const tabFavicons = $derived.by(() => {
    void shown;
    return untrack(() => buildTabFaviconLookup(getTabs()));
  });

  let commandBarEl: HTMLDivElement | undefined = $state();
  let commandBarContentEl: HTMLDivElement | undefined = $state();
  let inputEl: HTMLInputElement | undefined = $state();
  const heightAnimationFrame = createFrameScheduler();
  let panelHadResults = false;
  let disposeHeightTransition: (() => void) | undefined;

  function finishHeightAnimation() {
    if (!commandBarEl) {
      return;
    }

    disposeHeightTransition?.();
    disposeHeightTransition = undefined;
    commandBarEl.style.height = "";
  }

  function measureCommandBarHeight(): number | undefined {
    if (!commandBarEl || !commandBarContentEl) {
      return undefined;
    }

    // With no inline height the panel already sits at its natural size, so the content's
    // rendered height is the target; only a mid-animation panel needs the auto toggle.
    if (!commandBarEl.style.height) {
      const height = commandBarContentEl.offsetHeight;
      return height > 0 ? height : undefined;
    }

    const previousHeight = commandBarEl.style.height;
    const previousTransition = commandBarEl.style.transition;
    commandBarEl.style.height = "auto";
    commandBarEl.style.transition = "none";
    const nextHeight = Math.ceil(
      commandBarContentEl.getBoundingClientRect().height,
    );
    commandBarEl.style.height = previousHeight;
    void commandBarEl.offsetHeight; // flush layout
    commandBarEl.style.transition = previousTransition;

    return nextHeight > 0 ? nextHeight : undefined;
  }

  function animateCommandBarHeight() {
    heightAnimationFrame.cancel();

    const panel = commandBarEl;
    const nextHeight = measureCommandBarHeight();
    if (!panel || !nextHeight) {
      return;
    }

    const startHeight = Math.ceil(panel.getBoundingClientRect().height);
    const hasResults = results.length > 0;
    const crossesEmpty = hasResults !== panelHadResults;
    panelHadResults = hasResults;
    const delta = Math.abs(startHeight - nextHeight);

    // A height transition relayouts the panel under the backdrop blur every frame: only the
    // empty/non-empty switch and large jumps animate, smaller changes snap to the natural height.
    if (delta < 1 || (!crossesEmpty && delta <= 40)) {
      finishHeightAnimation();
      return;
    }

    disposeHeightTransition?.();
    panel.style.height = `${startHeight}px`;
    void panel.offsetHeight; // flush layout
    panel.style.height = `${nextHeight}px`;

    const handleTransitionEnd = (event: TransitionEvent) => {
      if (event.propertyName !== "height") {
        return;
      }

      finishHeightAnimation();
    };

    panel.addEventListener("transitionend", handleTransitionEnd);
    disposeHeightTransition = () => {
      panel.removeEventListener("transitionend", handleTransitionEnd);
    };
  }

  function scheduleCommandBarHeightAnimation() {
    heightAnimationFrame.schedule(animateCommandBarHeight);
  }

  function focusCommandBarInput(selectAll: boolean, attempts = 0) {
    inputEl?.focus();
    if (!inputEl) return;

    if (selectAll) {
      inputEl.select();
    } else {
      const end = inputEl.value.length;
      inputEl.setSelectionRange(end, end);
    }
    trackCaret();

    if (document.activeElement !== inputEl && attempts < 3) {
      requestAnimationFrame(() => focusCommandBarInput(selectAll, attempts + 1));
    }
  }

  $effect(() => {
    void getCommandBarOpenRequestId();
    if (shown && inputEl) {
      const selectAll = consumeSelectAllOnOpen();
      requestAnimationFrame(() => focusCommandBarInput(selectAll));
    }
  });

  $effect(() => {
    if (!commandBarOpen) {
      heightAnimationFrame.cancel();
      finishHeightAnimation();
      panelHadResults = false;
    }
  });

  $effect(() => {
    if (!commandBarOpen || !commandBarContentEl) {
      return;
    }

    void query.length;
    void sections.length;
    for (const section of sections) void section.items.length;

    scheduleCommandBarHeightAnimation();
  });

  $effect(() => {
    const idx = selectedIndex;
    if (!commandBarOpen) return;
    commandBarContentEl
      ?.querySelector<HTMLElement>(`#cb-result-${idx}`)
      ?.scrollIntoView({ block: "nearest" });
  });

  $effect(() => {
    if (!commandBarOpen) {
      return;
    }

    window.addEventListener("resize", scheduleCommandBarHeightAnimation);
    return () => window.removeEventListener("resize", scheduleCommandBarHeightAnimation);
  });

  // The backdrop leaves the sidebar uncovered, so clicks there never reach it: dismiss on any
  // pointerdown outside the panel (the sidebar click itself still goes through, no preventDefault).
  $effect(() => {
    if (!commandBarOpen || docked) {
      return;
    }

    const handleWindowPointerDown = (event: PointerEvent) => {
      const target = event.target as Element | null;
      // Portaled menus and help still belong to the bar's interaction surface.
      if (target?.closest("[data-command-bar-popover]")) return;
      if (commandBarEl && target && !commandBarEl.contains(target)) {
        closeCommandBar();
        // The backdrop catches page clicks; sidebar controls keep their native click focus.
        if (target.classList.contains("command-bar-backdrop")) postMessage("focusPage");
      }
    };

    window.addEventListener("pointerdown", handleWindowPointerDown, true);

    return () => {
      window.removeEventListener("pointerdown", handleWindowPointerDown, true);
    };
  });

  // A row scrolled under a still pointer gets a replayed mouse event: only a pointer that moved picks
  // a row, so the arrow keys keep the selection.
  let lastPointer = "";
  function selectUnderPointer(event: MouseEvent, index: number) {
    const at = `${event.clientX},${event.clientY}`;
    if (at === lastPointer) return;
    lastPointer = at;
    setSelectedIndex(index);
  }

  // A click takes Return's modifiers: Command (or the middle button) opens a new tab, Option a split, Shift a peek.
  function runClickedRow(event: MouseEvent, index: number, result: CommandResult) {
    if (event.button !== 0 && event.button !== 1) return;
    event.preventDefault();
    setSelectedIndex(index);
    if ((event.altKey && runSelectedResultKey("split")) || (event.shiftKey && runSelectedResultKey("peek"))) return;
    if (event.metaKey || event.button === 1) executeSelectedInNewTab();
    else executeResult(result);
  }

  function handleKeydown(e: KeyboardEvent) {
    // IME confirmation can report keyCode 229 even after composition ends.
    if (e.isComposing || e.keyCode === 229) return;
    // Buttons keep their native keyboard activation and focus navigation.
    if (e.target !== inputEl && e.key !== "Escape") return;
    // The grey inline completion counts as typed while it shows.
    const completionShown = autocompleteSuffix !== "" && caretAtEnd;
    switch (e.key) {
      case "Escape":
        e.preventDefault();
        if (movingTab) {
          cancelMoveTab();
        } else if (!docked) {
          closeCommandBar();
          postMessage("focusPage");
        } else {
          onEscape?.();
        }
        break;
      // The strip of tiles counts as one row for the up and down arrows; the side arrows walk it.
      case "ArrowDown":
        e.preventDefault();
        if (inTiles(selectedIndex)) setSelectedIndex(lastTile);
        selectNext();
        break;
      case "ArrowUp":
        e.preventDefault();
        if (inTiles(selectedIndex)) setSelectedIndex(firstTile);
        selectPrev();
        if (inTiles(getSelectedIndex())) setSelectedIndex(firstTile);
        break;
      case "ArrowLeft":
        if (inTiles(selectedIndex)) {
          e.preventDefault();
          setSelectedIndex(Math.max(firstTile, selectedIndex - 1));
        }
        break;
      case "ArrowRight":
        if (inTiles(selectedIndex)) {
          e.preventDefault();
          setSelectedIndex(Math.min(lastTile, selectedIndex + 1));
        } else if (completionShown) {
          // Accept the inline completion; otherwise the arrow moves the caret.
          e.preventDefault();
          setQuery(autocompleteSuggestion);
        }
        break;
      case "Enter": {
        e.preventDefault();
        if ((e.altKey && runSelectedResultKey("split")) || (e.shiftKey && runSelectedResultKey("peek"))) break;
        if (results.length === 0) {
          if (e.metaKey) executeRawQueryInNewTab();
          else executeRawQuery();
        } else if (e.metaKey) {
          executeSelectedInNewTab();
        } else {
          executeSelected();
        }
        break;
      }
      case "Tab":
        e.preventDefault();
        if (!caretAtEnd) break;
        if (autocompleteSuggestion) {
          setQuery(autocompleteSuggestion);
        } else {
          autocompleteSelected();
        }
        break;
      case "Backspace":
      case "Delete":
        // Backspace in an empty field goes up a level, as Escape does.
        if (e.key === "Backspace" && movingTab && !query && !e.metaKey) {
          e.preventDefault();
          cancelMoveTab();
          break;
        }
        if (!e.metaKey && completionShown) {
          e.preventDefault();
          dismissAutofill();
          break;
        }
        // Cmd+Delete closes the selected tab, or removes a history entry or a deletable omnibox suggestion.
        if (e.metaKey && (runSelectedResultKey("close") || runSelectedResultKey("remove"))) e.preventDefault();
        break;
      case "m":
        // Taken only on a tab row: elsewhere Cmd+M keeps minimizing the window.
        if (e.metaKey && !e.shiftKey && !e.altKey && !e.ctrlKey && runSelectedResultKey("move")) e.preventDefault();
        break;
      case "c":
        // Selected input text copies as usual.
        if (
          e.metaKey && !e.shiftKey && !e.altKey && !e.ctrlKey &&
          inputEl?.selectionStart === inputEl?.selectionEnd &&
          runSelectedResultKey("copy")
        ) {
          e.preventDefault();
        }
        break;
    }
  }

  // An address reads without its scheme.
  function detail(result: CommandResult): string {
    const text = result.subtitle ?? "";
    return result.url && text === result.url ? text.replace(/^https?:\/\//i, "") : text;
  }
</script>

<!-- Single line: whitespace inside would render between the highlight segments. -->
{#snippet highlightedText(text: string, highlights?: number[])}{#each segments(text, highlights) as seg, segIndex (`${seg.text}-${seg.highlighted ? '1' : '0'}-${segIndex}`)}{#if seg.highlighted}<mark class="result-hl">{seg.text}</mark>{:else}{seg.text}{/if}{/each}{/snippet}

{#snippet resultIcon(result: CommandResult)}
  {@const iconSpec = resolveResultIcon(result, tabFavicons, getStoredFavicons())}
  {#if result.kind === "space" && isAgentsSpace(String(result.payload.spaceId))}
    <span class="result-icon">
      {#await import("../sidebar/AgentMascot.svelte") then { default: AgentMascot }}
        <AgentMascot mood={getAgentMood(String(result.payload.spaceId))} />
      {/await}
    </span>
  {:else if result.kind === "tab" && result.payload.agentId !== undefined}
    <span class="result-icon">
      {#await import("../agents/AgentTile.svelte") then { default: AgentTile }}
        <AgentTile agentId={String(result.payload.agentId)} />
      {/await}
      {#if result.payload.waiting}<span class="result-icon-dot" aria-hidden="true"></span>{/if}
    </span>
  {:else if iconSpec.type === "favicon"}
    <span class="result-icon result-icon-site" style:--site-hue={iconSpec.hue}>
      <span class="result-favicon-fallback" aria-hidden="true">{iconSpec.fallback}</span>
      <img
        class="result-favicon-image"
        src={iconSpec.src}
        alt=""
        draggable="false"
        onerror={(event) => {
          (event.currentTarget as HTMLImageElement).hidden = true;
        }}
      />
    </span>
  {:else if iconSpec.type === "line"}
    {@const terminal = result.kind === "terminal" || result.kind === "terminalTab" || result.kind === "closedTerminal"}
    <span class="result-icon" class:result-icon-terminal={terminal}>
      <svg width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
        <path d={terminal ? LINE_ICONS.prompt : iconSpec.path} stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" />
      </svg>
      {#if result.payload.waiting}<span class="result-icon-dot" aria-hidden="true"></span>{/if}
    </span>
  {:else if iconSpec.type === "glyph"}
    <span class="result-icon result-icon-glyph">{iconSpec.glyph}</span>
  {:else}
    <span class="result-icon result-icon-site result-icon-letter" style:--site-hue={iconSpec.hue}>{iconSpec.letter}</span>
  {/if}
{/snippet}

{#if shown}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="command-bar-backdrop chrome-content-overlay-root"
    class:sidebar-hidden={!isSidebarVisible()}
    class:docked
    out:fade={{ duration: prefersReducedMotion() ? 0 : 120 }}
    onkeydown={handleKeydown}
  >
    <div
      bind:this={commandBarEl}
      class="command-bar float-surface"
    >
      <div bind:this={commandBarContentEl} class="command-bar-content">
        <div class="command-bar-input-row">
          {#if movingTab}
            <button
              type="button"
              class="command-bar-crumb"
              onmousedown={(e) => e.preventDefault()}
              onclick={cancelMoveTab}
            >
              <svg width="10" height="10" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                <path d="M10 3.5 5.5 8l4.5 4.5" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" />
              </svg>
              {t("commandBar.moveTab")}
            </button>
          {:else}
            <svg class="command-bar-icon" width="16" height="16" viewBox="0 0 16 16" fill="none" aria-hidden="true">
              <circle cx="7" cy="7" r="4.75" stroke="currentColor" stroke-width="1.5" />
              <path d="M10.5 10.5 14 14" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" />
            </svg>
          {/if}
          <div class="command-bar-input-wrap">
            {#if autocompleteSuffix && caretAtEnd}
              <div class="command-bar-autocomplete" aria-hidden="true">
                <span class="command-bar-autocomplete-query">{query}</span
                ><span>{autocompleteSuffix}</span>
              </div>
            {/if}
            <input
              bind:this={inputEl}
              class="command-bar-input"
              type="text"
              placeholder={movingTab ? t("commandBar.placeholderMove") : (copy?.placeholder ?? t("commandBar.placeholderAll"))}
              spellcheck="false"
              autocomplete="off"
              role="combobox"
              aria-label={movingTab ? t("commandBar.placeholderMove") : t("commandBar.inputLabel")}
              aria-expanded={sections.length > 0}
              aria-autocomplete="list"
              aria-controls="cb-results"
              aria-activedescendant={results.length > 0 ? `cb-result-${selectedIndex}` : undefined}
              value={query}
              oninput={(e) => {
                setQuery((e.target as HTMLInputElement).value, !(e instanceof InputEvent && e.inputType.startsWith("delete")));
                trackCaret();
              }}
              onkeyup={trackCaret}
              onpointerup={trackCaret}
              onselect={trackCaret}
            />
          </div>
        </div>

        {#if sections.length > 0}
          <div class="command-bar-results" id="cb-results" role="listbox" aria-label={t("commandBar.resultsLabel")}>
            {#each sections as section (section.id)}
              <div class="command-bar-section" role="group" aria-label={section.title || undefined}>
                {#if section.title}
                  <div class="command-bar-section-header" aria-hidden="true">{section.title}</div>
                {/if}

                <div class:command-bar-tiles={section.tiles}>
                  {#each section.items as entry (entry.result.id)}
                    {@const result = entry.result}
                    {@const selected = entry.index === selectedIndex}
                    <div
                      id={`cb-result-${entry.index}`}
                      class={section.tiles ? "command-bar-tile" : "command-bar-result"}
                      class:selected
                      role="option"
                      tabindex="-1"
                      aria-selected={selected}
                      onmousedown={(e) => runClickedRow(e, entry.index, result)}
                      onmousemove={(e) => selectUnderPointer(e, entry.index)}
                    >
                      {@render resultIcon(result)}
                      {#if section.tiles}
                        <span class="tile-title">{result.title}</span>
                      {:else}
                        {@const subtitle = detail(result)}
                        <span class="result-main">
                          <span class="result-title" class:matched={!!result.titleHighlights?.length} title={result.title}>{@render highlightedText(result.title, result.titleHighlights)}</span>
                          {#if subtitle}<span class="result-detail" title={subtitle}>{subtitle}</span>{/if}
                        </span>
                        <!-- An action keeps its shortcut when chosen; any other row says what Enter does there. -->
                        {#if selected && result.kind !== "action" && result.hint}
                          <span class="result-enter">{result.hint}<kbd class="keycap sm">{formatShortcut("Enter")}</kbd></span>
                        {:else if result.payload.action === "moveActiveTab"}
                          <svg class="result-chevron" width="10" height="10" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                            <path d="M6 3.5 10.5 8 6 12.5" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" />
                          </svg>
                        {:else if result.helper}
                          <span class="result-helper">{result.helper}</span>
                        {/if}
                      {/if}
                    </div>
                  {/each}
                </div>
              </div>
            {/each}
          </div>
        {:else if emptyMessage}
          <p class="command-bar-empty">{emptyMessage}</p>
        {/if}
      </div>
    </div>
  </div>
{/if}

<style>
  .command-bar-backdrop {
    position: fixed;
    display: flex;
    align-items: flex-start;
    justify-content: center;
    padding: 88px 16px 16px;
    z-index: 60;
    pointer-events: auto;
  }

  .command-bar-backdrop:not(.docked) {
    background: var(--backdrop-dim);
    animation: command-bar-scrim-in var(--motion-duration-fast) var(--motion-ease-standard);
  }

  .command-bar-backdrop.docked {
    padding-top: clamp(40px, 22vh, 180px);
  }

  .command-bar {
    width: min(640px, 100%);
    max-height: 100%;
    border-radius: var(--radius-box);
    box-shadow: var(--elev-3);
    overflow: hidden;
    display: flex;
    flex-direction: column;
    transform-origin: 50% 0;
    animation: command-bar-in var(--motion-duration-overlay) var(--motion-ease-spring);
    transition: height var(--motion-duration-normal) var(--motion-ease-spring);
    contain: layout style;
  }

  /* Part of the page rather than over it: a quiet edge, no shadow to lift it. */
  .docked .command-bar {
    max-height: calc(100% - 40px);
    box-shadow: inset 0 0 0 1px var(--border);
    animation: none;
  }

  .command-bar-content {
    container: command-bar / inline-size;
    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    min-height: 0;
  }

  .command-bar-input-row {
    display: flex;
    flex: none;
    align-items: center;
    gap: 10px;
    height: 52px;
    padding: 0 16px;
  }

  .command-bar-icon {
    flex: none;
    color: var(--text-muted);
  }

  .command-bar-crumb {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: 4px;
    height: 22px;
    padding: 0 8px 0 6px;
    border: none;
    border-radius: var(--radius-sm);
    background: var(--bg-hover);
    box-shadow: inset 0 0 0 1px var(--border);
    color: var(--text-secondary);
    font: inherit;
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-medium);
    white-space: nowrap;
    cursor: pointer;
    transition: color var(--motion-duration-fast) var(--motion-ease-standard);
  }

  .command-bar-crumb:hover {
    color: var(--text-primary);
  }

  .command-bar-crumb:focus-visible {
    outline: var(--focus-outline);
    outline-offset: 1px;
  }

  .command-bar-input,
  .command-bar-autocomplete {
    font: inherit;
    font-size: var(--font-size-xl);
    letter-spacing: 0;
    line-height: 24px;
  }

  .command-bar-input {
    position: relative;
    z-index: 1;
    width: 100%;
    padding: 0;
    border: none;
    background: transparent;
    color: var(--text-primary);
    caret-color: var(--accent-ring);
    outline: none;
  }

  .command-bar-input::placeholder {
    color: var(--text-muted);
  }

  .command-bar-input-wrap {
    position: relative;
    flex: 1;
    min-width: 0;
  }

  .command-bar-autocomplete {
    position: absolute;
    inset: 0;
    overflow: hidden;
    color: var(--text-muted);
    pointer-events: none;
    text-overflow: ellipsis;
    white-space: pre;
  }

  .command-bar-autocomplete-query {
    color: transparent;
  }

  .command-bar-results {
    flex: 1 1 auto;
    min-height: 0;
    max-height: 344px;
    overflow-x: hidden;
    overflow-y: auto;
    overscroll-behavior: contain;
    padding: 4px 6px 6px;
    border-top: 1px solid var(--border);
  }

  .docked .command-bar-results {
    max-height: none;
  }

  .command-bar-section-header {
    padding: 10px 10px 4px;
    color: var(--text-muted);
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-medium);
  }

  .command-bar-result {
    display: flex;
    align-items: center;
    gap: 10px;
    height: 36px;
    padding: 0 10px;
    border-radius: var(--radius-sm);
    font-size: var(--font-size-md);
    cursor: pointer;
  }

  .command-bar-result.selected,
  .command-bar-tile.selected {
    background: var(--bg-hover);
  }

  .result-icon {
    position: relative;
    display: grid;
    flex: none;
    place-items: center;
    width: 20px;
    height: 20px;
    border-radius: var(--radius-xs);
    background: var(--bg-hover);
    color: var(--text-secondary);
  }

  .result-icon-glyph {
    font-size: var(--font-size-sm);
  }

  .result-icon-terminal {
    background: var(--terminal-tile-bg);
    box-shadow: inset 0 0 0 1px var(--terminal-tile-border);
    color: var(--terminal-tile-text);
  }

  /* A site without a favicon: its domain's letter on the domain's own hue. */
  .result-icon-site {
    background: hsl(var(--site-hue) 62% 90%);
    color: hsl(var(--site-hue) 45% 28%);
    font-size: var(--font-size-2xs);
    font-weight: var(--font-weight-bold);
  }

  .result-icon-site:has(> img:not([hidden])) {
    background: transparent;
  }

  /* The letter waits for a failed load: a favicon with transparent parts would show it through. */
  .result-icon-site:has(> img:not([hidden])) .result-favicon-fallback {
    visibility: hidden;
  }

  .result-favicon-fallback {
    grid-area: 1 / 1;
  }

  .result-favicon-image {
    grid-area: 1 / 1;
    width: 16px;
    height: 16px;
    object-fit: contain;
    border-radius: var(--radius-xs);
  }

  /* Your answer is awaited: the amber dot on the icon, as on its tab row. */
  .result-icon-dot {
    position: absolute;
    top: -2px;
    right: -2px;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--attention);
    box-shadow: 0 0 0 2px var(--float-surface);
  }

  /* The helper gives way first, down to nothing, before the title narrows past 160. */
  .result-main {
    flex: 1;
    min-width: min(160px, 50%);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .result-title {
    color: var(--text-primary);
  }

  .result-title.matched {
    color: var(--text-secondary);
  }

  .result-hl {
    background: transparent;
    color: var(--text-primary);
    font-weight: var(--font-weight-semibold);
  }

  .result-detail {
    margin-left: 8px;
    color: var(--text-muted);
  }

  .command-bar-result.selected .result-detail {
    color: var(--text-primary);
  }

  .result-helper,
  .result-enter {
    flex: none;
    overflow: hidden;
    color: var(--text-muted);
    font-size: var(--font-size-sm);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .result-helper {
    flex-shrink: 1;
    min-width: 0;
  }

  .result-enter {
    max-width: 40%;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    animation: command-bar-fade-in var(--motion-duration-fast) var(--motion-ease-standard);
  }

  .result-chevron {
    flex: none;
    color: var(--text-muted);
  }

  /* A bar in place opens on the sites gone back to most, as a grid of tiles. */
  .command-bar-tiles {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 12px;
    padding: 4px 4px 8px;
  }

  .command-bar-tile {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
    min-width: 0;
    height: 76px;
    padding: 0 8px;
    border-radius: var(--radius-md);
    cursor: pointer;
  }

  .command-bar-tile .result-icon {
    width: 24px;
    height: 24px;
    border-radius: var(--radius-xs);
    font-size: var(--font-size-xs);
  }

  .tile-title {
    max-width: 100%;
    overflow: hidden;
    color: var(--text-secondary);
    font-size: var(--font-size-sm);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .command-bar-empty {
    margin: 0;
    padding: 20px 16px;
    border-top: 1px solid var(--border);
    color: var(--text-muted);
    font-size: var(--font-size-md);
  }

  @container command-bar (max-width: 440px) {
    .result-detail,
    .result-helper {
      display: none;
    }
  }

  @keyframes command-bar-in {
    from {
      opacity: 0;
      transform: translateY(-6px) scale(0.98);
    }
  }

  @keyframes command-bar-scrim-in {
    from {
      opacity: 0;
    }
  }

  @keyframes command-bar-fade-in {
    from {
      opacity: 0;
    }
  }

  @media (prefers-color-scheme: dark) {
    .result-icon-site {
      background: hsl(var(--site-hue) 40% 30%);
      color: hsl(var(--site-hue) 70% 92%);
    }
  }

  @media (max-width: 640px) {
    .command-bar-backdrop {
      padding: 12px 8px 8px;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .command-bar {
      animation: command-bar-fade-in var(--motion-duration-reduced) ease !important;
      transition: none;
    }
  }
</style>
