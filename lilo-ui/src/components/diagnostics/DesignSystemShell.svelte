<script lang="ts">
  import UiBadge from "../ui/UiBadge.svelte";
  import UiButton from "../ui/UiButton.svelte";
  import UiInsetList from "../ui/UiInsetList.svelte";
  import UiListRow from "../ui/UiListRow.svelte";
  import UiSearchField from "../ui/UiSearchField.svelte";
  import UiShellFrame from "../ui/UiShellFrame.svelte";
  import UiToggle from "../ui/UiToggle.svelte";
  import UiConfirmModal from "../ui/UiConfirmModal.svelte";
  import UiCheckbox from "../ui/UiCheckbox.svelte";
  import UiChip from "../ui/UiChip.svelte";
  import UiIconButton from "../ui/UiIconButton.svelte";
  import UiLinkRow from "../ui/UiLinkRow.svelte";
  import UiMoreMenu from "../ui/UiMoreMenu.svelte";
  import UiSegmented from "../ui/UiSegmented.svelte";
  import UiSelect from "../ui/UiSelect.svelte";
  import UiSpinner from "../ui/UiSpinner.svelte";
  import UiSplitButton from "../ui/UiSplitButton.svelte";
  import UiTextField from "../ui/UiTextField.svelte";
  import PanelHeader from "../ui/PanelHeader.svelte";
  import TabFolderItem from "../sidebar/TabFolderItem.svelte";
  import TabItem from "../sidebar/TabItem.svelte";
  import {
    getDesignSystemShellSection,
    isDesignSystemShellOpen,
  } from "../../stores/panels.svelte";
  import { getDesignSystemSection } from "./designSystemModel";
  import type { FolderState } from "../../stores/folders.svelte";
  import type { TabState } from "../../stores/tabs.svelte";

  const shellOpen = $derived(isDesignSystemShellOpen());
  const activeSection = $derived(getDesignSystemShellSection());
  const sectionMeta = $derived(getDesignSystemSection(activeSection));

  const colorTokens = [
    ["Primary", "var(--bg-primary)"],
    ["Sidebar", "var(--sidebar-bg)"],
    ["Hover", "var(--bg-hover)"],
    ["Pressed", "var(--bg-pressed)"],
    ["Accent", "var(--accent)"],
    ["Text", "var(--text-primary)"],
  ];

  const demoTabBase = {
    url: "https://lilo.browser/design-system",
    title: "Design System",
    isLoading: false,
    canGoBack: true,
    canGoForward: false,
    progress: 1,
    isPinned: false,
    isBookmarked: false,
    isClosed: false,
    isAudioPlaying: false,
    isMuted: false,
    isMicrophoneActive: false,
    isMicrophoneMuted: false,
    isCameraActive: false,
    isScreenSharing: false,
    spaceId: "design-system",
    hasNavigationError: false,
    navigationErrorCode: 0,
    navigationErrorDomain: "",
    navigationErrorDescription: "",
    navigationErrorURL: "",
  } satisfies Omit<TabState, "id">;

  const demoTabs: TabState[] = [
    {
      ...demoTabBase,
      id: "demo-active-tab",
      faviconDominantColor: "#7c8cff",
    },
    {
      ...demoTabBase,
      id: "demo-loading-tab",
      title: "Loading reference",
      url: "https://lilo.browser/loading",
      isLoading: true,
      progress: 0.42,
    },
    {
      ...demoTabBase,
      id: "demo-audio-tab",
      title: "Audio playing",
      url: "https://lilo.browser/audio",
      isAudioPlaying: true,
    },
    {
      ...demoTabBase,
      id: "demo-muted-tab",
      title: "Muted audio",
      url: "https://lilo.browser/muted",
      isMuted: true,
    },
    {
      ...demoTabBase,
      id: "demo-mic-tab",
      title: "Microphone active",
      url: "https://lilo.browser/microphone",
      isMicrophoneActive: true,
    },
  ];

  let demoFolderCollapsed = $state(false);
  let demoConfirmOpen = $state(false);
  let demoToggle = $state(true);
  let demoSegment = $state("light");
  let demoSelect = $state("week");
  let demoSearch = $state("");

  const demoFolder = $derived({
    id: "demo-folder",
    spaceId: "design-system",
    name: "Research",
    color: "#7c8cff",
    isCollapsed: demoFolderCollapsed,
  } satisfies FolderState);

  const demoFolderChildTabs: TabState[] = [
    {
      ...demoTabBase,
      id: "demo-folder-docs-tab",
      title: "Design notes",
      url: "https://lilo.browser/design-notes",
      faviconDominantColor: "#5fd79a",
      groupId: "demo-folder",
    },
    {
      ...demoTabBase,
      id: "demo-folder-audit-tab",
      title: "Audit checklist",
      url: "https://lilo.browser/audit",
      faviconDominantColor: "#ffcc57",
      groupId: "demo-folder",
    },
  ];

</script>

<UiShellFrame
  active={shellOpen}
  ariaLabel="Design system"
  title={sectionMeta.title}
  note={sectionMeta.description}
>
    <div class="design-system-main">
        {#if activeSection === "foundations"}
          <section class="component-grid" aria-label="Foundation examples">
            <article class="component-card wide">
              <div class="component-card-header">
                <span>Color tokens</span>
                <UiBadge>Foundation</UiBadge>
              </div>
              <div class="token-grid">
                {#each colorTokens as token (token[0])}
                  <div class="token-card">
                    <span class="token-swatch" style:background={token[1]}></span>
                    <span class="token-name">{token[0]}</span>
                    <code>{token[1]}</code>
                  </div>
                {/each}
              </div>
            </article>
          </section>

          <UiInsetList title="Foundation Rules">
            <UiListRow title="Radius" description="Use 8px for controls, 12-14px for grouped surfaces." />
            <UiListRow title="Motion" description="Use 120-220ms transitions with var(--motion-ease-spring) for chrome movement." />
            <UiListRow title="Typography" description="Rows use 12-14px text; panel titles stay compact and centered." />
          </UiInsetList>
        {:else if activeSection === "layout"}
          <section class="component-grid" aria-label="Layout examples">
            <article class="component-card wide">
              <div class="component-card-header">
                <span>Overlay anatomy</span>
                <UiBadge>Layout</UiBadge>
              </div>
              <div class="layout-preview">
                <div class="layout-sidebar">Sidebar panel</div>
                <div class="layout-content">Content overlay</div>
              </div>
            </article>
          </section>

          <UiInsetList title="Layout Rules">
            <UiListRow title="Overlay pairing" description="A sidebar panel should have a matching content shell when the task needs detail." />
            <UiListRow title="Width" description="Content shells can use full content width; constrain inner examples only when readability requires it." />
            <UiListRow title="No backdrop" description="Chrome surfaces should feel native and avoid dimming the browser content unless modal." />
          </UiInsetList>
        {:else if activeSection === "sidebar"}
          <section class="component-grid" aria-label="Sidebar components">
            <article class="component-card">
              <div class="component-card-header">
                <span>Tab rows</span>
                <UiBadge>TabItem</UiBadge>
              </div>
              <div class="sidebar-demo">
                {#each demoTabs as tab, i (tab.id)}
                  <TabItem {tab} isActive={i === 0} interactive={false} disableTooltip />
                {/each}
              </div>
            </article>

            <article class="component-card">
              <div class="component-card-header">
                <span>Folder stack</span>
                <UiBadge>TabFolderItem</UiBadge>
              </div>
              <div class="sidebar-demo">
                <TabFolderItem
                  folder={demoFolder}
                  onCollapse={(collapsed) => {
                    demoFolderCollapsed = collapsed;
                  }}
                />
                {#if !demoFolderCollapsed}
                  <div class="folder-demo-children">
                    {#each demoFolderChildTabs as tab (tab.id)}
                      <TabItem {tab} isActive={false} interactive={false} disableTooltip />
                    {/each}
                  </div>
                {/if}
              </div>
            </article>
          </section>

          <UiInsetList title="Sidebar Rows">
            <UiListRow title="Active Tab" description="Active rows are highlighted by a traveling selection indicator (favicon-tinted glow); close slot stays reserved to avoid shifting." />
            <UiListRow title="Icon slot" description="Favicon, loader, or plus icon. Never start native image drags." />
            <UiListRow title="Action slot" description="Close, audio, and microphone controls reserve space so rows do not jump." />
            <UiListRow title="States" description="Active, hover, loading, closed, dragging, and ghost states are visually distinct." />
            <UiListRow title="Folder" description="Folder rows use the native folder icon and hover-only rename/delete actions." />
            <UiListRow title="New Tab" description="The empty tab row uses a plus icon and the same rhythm as normal rows." />
          </UiInsetList>
        {:else if activeSection === "panels"}
          <section class="component-grid" aria-label="Panel components">
            <article class="component-card wide">
              <div class="panel-demo">
                <PanelHeader title="Downloads" onclose={() => undefined} />
                <div class="panel-demo-body">
                  <div class="download-panel-preview">
                    <div class="download-panel-toolbar">
                      <UiSearchField value="report" ariaLabel="Search downloads" />
                      <UiButton variant="secondary">Clear</UiButton>
                    </div>

                    <div class="download-row active">
                      <div class="download-file-icon">PDF</div>
                      <div class="download-copy">
                        <strong>Quarterly report.pdf</strong>
                        <span>1.8 MB of 4.2 MB</span>
                        <div class="download-progress-track" aria-hidden="true">
                          <div class="download-progress-fill"></div>
                        </div>
                      </div>
                      <UiButton variant="secondary">Cancel</UiButton>
                    </div>

                    <div class="download-row">
                      <div class="download-file-icon muted">ZIP</div>
                      <div class="download-copy">
                        <strong>Extension build.zip</strong>
                        <span>Completed just now</span>
                      </div>
                      <UiButton>Reveal</UiButton>
                    </div>
                  </div>
                </div>
              </div>
            </article>

            <article class="component-card wide">
              <div class="component-card-header">
                <span>Confirmation modal</span>
                <UiBadge>UiConfirmModal</UiBadge>
              </div>
              <div class="control-demo">
                <UiButton onclick={() => (demoConfirmOpen = true)}>Show</UiButton>
                <UiConfirmModal
                  visible={demoConfirmOpen}
                  title="Remove extension?"
                  message="Centered on the page area, which it dims; Esc cancels and Command-Return confirms."
                  confirmLabel="Remove"
                  confirmAction={() => (demoConfirmOpen = false)}
                  cancelAction={() => (demoConfirmOpen = false)}
                />
              </div>
            </article>
          </section>

          <UiInsetList title="Panel Primitives">
            <UiListRow title="PanelHeader" description="52px bar with traffic-light spacer, actions and close control, then a full-width title row." />
            <UiListRow title="Toolbar" description="Panel search and clear actions sit above the working content, not inside row bodies." />
            <UiListRow title="Progress row" description="Long-running work shows file identity, short status, and a compact progress track." />
            <UiListRow title="Modal" description="UiModal: centered on the page area, blocking, closed by its buttons and Esc. The default button is last on the right." />
          </UiInsetList>
        {:else if activeSection === "controls"}
          <section class="component-grid" aria-label="Control examples">
            <article class="component-card wide">
              <div class="component-card-header"><span>Buttons</span><UiBadge>UiButton</UiBadge></div>
              <div class="control-demo">
                <UiButton variant="primary">Primary</UiButton>
                <UiButton>Secondary</UiButton>
                <UiButton variant="ghost">Ghost</UiButton>
                <UiButton variant="danger">Danger</UiButton>
                <UiButton variant="danger-text">Danger Text</UiButton>
                <UiButton disabled>Disabled</UiButton>
              </div>
              <div class="control-demo">
                <UiButton size="md" variant="primary">Medium</UiButton>
                <UiButton size="md">Cancel</UiButton>
                <UiButton icon="plus" variant="ghost">Add Rule</UiButton>
                <UiButton shortcut="⌘J">New</UiButton>
                <UiButton busy icon="arrowDown">Downloading</UiButton>
                <UiButton busy variant="primary">Saving</UiButton>
              </div>
            </article>

            <article class="component-card">
              <div class="component-card-header"><span>Icon buttons</span><UiBadge>UiIconButton</UiBadge></div>
              <div class="control-demo inline">
                <UiIconButton icon="plus" label="New Tab" shortcut="⌘T" />
                <UiIconButton size={24} icon="copy" label="Copy" />
                <UiIconButton size={22} icon="search" label="Search" />
                <UiIconButton size={20} icon="close" label="Close Tab" />
                <UiIconButton icon="sliders" label="Options" aria-expanded={true} />
                <UiIconButton size={24} icon="close" label="Hang Up" tone="danger" />
                <UiIconButton icon="eye" label="Camera Off" tone="off" />
                <UiIconButton icon="trash" label="Delete" disabled />
              </div>
            </article>

            <article class="component-card">
              <div class="component-card-header"><span>Menus</span><UiBadge>UiSplitButton</UiBadge></div>
              <div class="control-demo inline">
                <UiSplitButton menuLabel="More ways to answer" variants={[{ label: "Always Allow", shortcut: "⌥⌘↩" }, { label: "Never Allow" }].map((variant) => ({ ...variant, onclick: () => undefined }))} onclick={() => undefined}>Allow</UiSplitButton>
                <UiMoreMenu
                  label="More"
                  items={[
                    { label: "Rename", onclick: () => undefined },
                    { label: "Duplicate", shortcut: "⌘D", onclick: () => undefined },
                    { label: "Archive", disabled: true, onclick: () => undefined },
                    { label: "Delete", danger: true, onclick: () => undefined },
                  ]}
                />
              </div>
            </article>

            <article class="component-card">
              <div class="component-card-header"><span>Fields</span><UiBadge>UiTextField</UiBadge></div>
              <div class="field-demo">
                <UiTextField placeholder="Name" ariaLabel="Name" />
                <UiTextField value="not a url" error ariaLabel="Address" />
                <UiSearchField value={demoSearch} shortcut="⌘F" onchange={(value) => (demoSearch = value)} />
                <span class="control-demo inline">
                  <UiSelect value={demoSelect} ariaLabel="Range" options={[{ value: "hour", label: "Last Hour" }, { value: "week", label: "Last Week" }, { value: "all", label: "All Time" }]} onchange={(value) => (demoSelect = value)} />
                  <UiSelect value="off" disabled ariaLabel="Disabled" options={[{ value: "off", label: "Disabled" }]} />
                </span>
              </div>
            </article>

            <article class="component-card">
              <div class="component-card-header"><span>Choices</span><UiBadge>UiCheckbox</UiBadge></div>
              <div class="field-demo">
                <span class="control-demo inline">
                  <UiToggle checked={demoToggle} ariaLabel="Demo toggle" onchange={(checked) => (demoToggle = checked)} />
                  <UiToggle ariaLabel="Off toggle" />
                  <UiToggle checked disabled ariaLabel="Disabled toggle" />
                </span>
                <span class="control-demo inline">
                  <label class="choice"><UiCheckbox checked /> Cookies</label>
                  <label class="choice"><UiCheckbox /> Cache</label>
                  <label class="choice"><UiCheckbox indeterminate /> Some</label>
                  <label class="choice"><UiCheckbox type="radio" name="demo-radio" checked /> One</label>
                  <label class="choice"><UiCheckbox type="radio" name="demo-radio" /> Two</label>
                </span>
                <UiSegmented value={demoSegment} ariaLabel="Theme" options={[{ value: "light", label: "Light" }, { value: "dark", label: "Dark" }, { value: "auto", label: "Automatic" }]} onchange={(value) => (demoSegment = value)} />
              </div>
            </article>

            <article class="component-card">
              <div class="component-card-header"><span>Signals</span><UiBadge>UiBadge</UiBadge></div>
              <div class="control-demo inline">
                <UiBadge>Engine</UiBadge>
                <UiBadge dot="on">Connected</UiBadge>
                <UiBadge dot="active">Acting</UiBadge>
                <UiBadge dot="off">Not Installed</UiBadge>
                <UiBadge tone="running">Running</UiBadge>
                <UiBadge tone="done">Done</UiBadge>
                <UiBadge tone="attention">Waiting for You</UiBadge>
              </div>
              <div class="control-demo inline">
                <UiChip label="example.com" removeLabel="Remove example.com" onremove={() => undefined} />
                <kbd class="keycap">⌘</kbd><kbd class="keycap">K</kbd>
                <kbd class="keycap sm">⇧⌘T</kbd>
                <UiSpinner size={12} />
                <UiSpinner />
                <UiSpinner size={24} />
              </div>
            </article>
          </section>

          <UiInsetList title="Grouped List">
            {#snippet accessory()}Drag to Reorder{/snippet}
            <UiListRow title="Toggle" description="Binary settings that apply right away.">
              {#snippet action()}
                <UiToggle checked ariaLabel="Demo toggle" />
              {/snippet}
            </UiListRow>
            <UiListRow title="Default Browser">
              {#snippet action()}
                <UiBadge dot="on">Default</UiBadge>
              {/snippet}
            </UiListRow>
            <UiLinkRow title="Site Settings" description="Permissions and data for each site." count={12} onclick={() => undefined} />
            <UiListRow title="Website Data">
              {#snippet action()}
                <UiButton variant="danger-text">Remove All</UiButton>
              {/snippet}
            </UiListRow>
          </UiInsetList>
        {:else if activeSection === "patterns"}
          <section class="component-grid" aria-label="Pattern examples">
            <article class="component-card">
              <div class="component-card-header">
                <span>Extension action</span>
                <UiBadge>Recipe</UiBadge>
              </div>
              <div class="extension-pattern-card">
                <div class="extension-pattern-icon">A</div>
                <div class="extension-pattern-copy">
                  <strong>Ad Guard</strong>
                  <span>Blocks trackers and page overlays</span>
                  <div class="extension-pattern-badges">
                    <UiBadge>Popup</UiBadge>
                    <UiBadge>Content</UiBadge>
                    <UiBadge>Background</UiBadge>
                  </div>
                </div>
                <UiToggle checked ariaLabel="Enable extension" />
              </div>
            </article>

            <article class="component-card">
              <div class="component-card-header">
                <span>Diagnostics block</span>
                <UiBadge>Recipe</UiBadge>
              </div>
              <div class="diagnostics-pattern">
                <div class="diagnostics-stat-grid">
                  <div>
                    <span>Startup</span>
                    <strong>412 ms</strong>
                  </div>
                  <div>
                    <span>Tabs</span>
                    <strong>18</strong>
                  </div>
                </div>
                <div class="diagnostics-log-row">
                  <span>Startup timeline</span>
                  <code>restore.finished</code>
                  <UiButton variant="secondary">Copy</UiButton>
                </div>
              </div>
            </article>
          </section>

          <UiInsetList title="Recipes">
            <UiListRow title="Extension row" description="Icon, identity, capability badges, and one immediate action on the right." />
            <UiListRow title="Diagnostics block" description="Small stats first, then logs with a compact copy action." />
            <UiListRow title="Settings list" description="Use UiInsetList when the user edits persistent preferences." />
          </UiInsetList>
        {/if}
    </div>
</UiShellFrame>

<style>
  .design-system-main {
    display: grid;
    gap: 16px;
    width: 100%;
  }

  .component-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(280px, 1fr));
    gap: 12px;
  }

  .component-card {
    display: grid;
    gap: 12px;
    min-width: 0;
    padding: 14px;
    border-radius: var(--radius-box);
    background: var(--group-box-bg);
    box-shadow: inset 0 0 0 1px var(--separator);
  }

  .component-card.wide {
    grid-column: 1 / -1;
  }

  .component-card-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    color: var(--text-primary);
    font-size: var(--font-size-md);
    font-weight: var(--font-weight-bold);
  }

  .sidebar-demo {
    display: grid;
    gap: 4px;
    min-width: 0;
    width: min(340px, 100%);
    padding: 8px;
    border-radius: var(--radius-lg);
    background: color-mix(in srgb, var(--sidebar-bg) 64%, var(--bg-primary));
  }

  .folder-demo-children {
    display: grid;
    gap: 4px;
    margin: -1px 0 0 20px;
    padding: 2px 0 0 8px;
    border-left: 1px solid var(--text-primary-tint-12);
  }

  .panel-demo {
    overflow: hidden;
    border-radius: var(--radius-xl);
    background: color-mix(in srgb, var(--sidebar-bg) 72%, var(--bg-primary));
  }

  .panel-demo-body {
    padding: 0 12px 12px;
  }

  .download-panel-preview {
    display: grid;
    gap: 10px;
  }

  .download-panel-toolbar {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: 8px;
    align-items: center;
  }

  .download-row {
    display: grid;
    grid-template-columns: 36px minmax(0, 1fr) auto;
    gap: 10px;
    align-items: center;
    padding: 10px;
    border-radius: var(--radius-lg);
    background: color-mix(in srgb, var(--bg-primary) 82%, transparent);
  }

  .download-row.active {
    background: color-mix(in srgb, var(--accent) 12%, var(--bg-primary));
  }

  .download-file-icon {
    display: grid;
    place-items: center;
    width: 34px;
    height: 34px;
    border-radius: var(--radius-md);
    background: color-mix(in srgb, var(--accent) 22%, var(--bg-primary));
    color: var(--text-primary);
    font-size: var(--font-size-2xs);
    font-weight: var(--font-weight-bold);
  }

  .download-file-icon.muted {
    background: color-mix(in srgb, var(--text-primary) 9%, transparent);
  }

  .download-copy {
    display: grid;
    gap: 4px;
    min-width: 0;
  }

  .download-copy strong {
    overflow: hidden;
    color: var(--text-primary);
    font-size: var(--font-size-md);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .download-copy span {
    color: var(--text-muted);
    font-size: var(--font-size-sm);
  }

  .download-progress-track {
    height: 5px;
    overflow: hidden;
    border-radius: var(--radius-chip);
    background: var(--text-primary-tint-10);
  }

  .download-progress-fill {
    width: 43%;
    height: 100%;
    border-radius: inherit;
    background: var(--accent);
  }

  .control-demo {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .control-demo.inline {
    justify-content: flex-start;
  }

  .field-demo {
    display: grid;
    justify-items: start;
    gap: 10px;
  }

  .choice {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: var(--font-size-md);
  }

  .extension-pattern-card {
    display: grid;
    grid-template-columns: 42px minmax(0, 1fr) auto;
    gap: 12px;
    align-items: center;
    padding: 12px;
    border-radius: var(--radius-lg);
    background: color-mix(in srgb, var(--bg-primary) 80%, transparent);
  }

  .extension-pattern-icon {
    display: grid;
    place-items: center;
    width: 42px;
    height: 42px;
    border-radius: var(--radius-md);
    background: linear-gradient(145deg, #96f0cc, #7c8cff);
    color: #141826;
    font-size: var(--font-size-2xl);
    font-weight: var(--font-weight-bold);
  }

  .extension-pattern-copy {
    display: grid;
    gap: 4px;
    min-width: 0;
  }

  .extension-pattern-copy strong,
  .diagnostics-stat-grid strong {
    color: var(--text-primary);
    font-size: var(--font-size-md);
  }

  .extension-pattern-copy span,
  .diagnostics-stat-grid span {
    color: var(--text-muted);
    font-size: var(--font-size-sm);
  }

  .extension-pattern-badges {
    display: flex;
    gap: 4px;
    flex-wrap: wrap;
  }

  .diagnostics-pattern {
    display: grid;
    gap: 10px;
  }

  .diagnostics-stat-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 8px;
  }

  .diagnostics-stat-grid div {
    display: grid;
    gap: 4px;
    padding: 12px;
    border-radius: var(--radius-lg);
    background: color-mix(in srgb, var(--bg-primary) 80%, transparent);
  }

  .diagnostics-log-row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto auto;
    gap: 8px;
    align-items: center;
    padding: 10px;
    border-radius: var(--radius-lg);
    background: color-mix(in srgb, var(--bg-primary) 80%, transparent);
    color: var(--text-primary);
    font-size: var(--font-size-sm);
  }

  .token-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
    gap: 10px;
  }

  .token-card {
    display: grid;
    gap: 6px;
    padding: 12px;
    border-radius: var(--radius-lg);
    background: color-mix(in srgb, var(--accent) 6%, var(--bg-primary));
  }

  .token-swatch {
    height: 34px;
    border-radius: var(--radius-md);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--text-primary) 9%, transparent);
  }

  .token-name {
    color: var(--text-primary);
    font-size: var(--font-size-md);
    font-weight: var(--font-weight-semibold);
  }

  code {
    color: var(--text-muted);
    font-size: var(--font-size-xs);
  }

  .layout-preview {
    display: grid;
    grid-template-columns: 220px minmax(0, 1fr);
    min-height: 220px;
    gap: 10px;
    padding: 10px;
    border-radius: var(--radius-lg);
    background: color-mix(in srgb, var(--accent) 6%, var(--bg-primary));
  }

  .layout-sidebar,
  .layout-content {
    display: grid;
    place-items: center;
    border-radius: var(--radius-lg);
    color: var(--text-muted);
    font-size: var(--font-size-md);
    font-weight: var(--font-weight-semibold);
  }

  .layout-sidebar {
    background: color-mix(in srgb, var(--sidebar-bg) 72%, var(--bg-primary));
  }

  .layout-content {
    background: color-mix(in srgb, var(--bg-primary) 82%, transparent);
  }
</style>
