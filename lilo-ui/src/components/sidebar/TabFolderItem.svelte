<script lang="ts">
	import type { FolderState } from "../../stores/folders.svelte";
	import { t } from "../../lib/i18n/state.svelte";
	import { folderActions } from "../../lib/bridge/actions";
	import { on } from "../../lib/bridge";
	import { biometricsAvailable, closeLockPanel, getLockPanel, openLockPanel } from "../../stores/folderLock.svelte";
	import { FOLDER_COLORS, folderColorStyle } from "../../stores/theme.svelte";
	import { FOLDER_TONE } from "../../lib/colorSliders";
	import UiCheckbox from "../ui/UiCheckbox.svelte";
	import UiIconButton from "../ui/UiIconButton.svelte";
	import { closeFolderPeek, getFolderPeek, hoverFolderPeek, leaveFolderPeek, openFolderPeek } from "../../stores/folderPeek.svelte";
	import { isSidebarDragActive } from "../../stores/sidebarDnd.svelte";
	import type { TabState } from "../../stores/tabs.svelte";

	interface Props {
		folder: FolderState;
		onCollapse?: (collapsed: boolean) => void;
		onDelete?: () => void;
		onRename?: () => void;
		onRenameCommit?: (payload: { name: string; color: string }) => void;
		onRenameCancel?: () => void;
		/** A color picked in the editor, not applied yet. */
		onDraftColor?: (color: string) => void;
		onContextMenu?: (rect: DOMRect) => void;
		isRenaming?: boolean;
		/** Depth in the sidebar tree, 1 at the root. */
		level?: number;
		tabStop?: boolean;
		/** The active tab sits somewhere inside this folder: mark the row so a collapsed folder shows where you are. */
		containsActiveTab?: boolean;
		/** The folder's tabs, read only when its popover opens; without it the row opens none. */
		peekTabs?: () => TabState[];
		/** Shown on an open folder: its tabs, its subfolders' included. */
		tabCount?: number;
	}

	let {
		folder,
		onCollapse,
		onDelete,
		onRename,
		onRenameCommit,
		onRenameCancel,
		onDraftColor,
		onContextMenu,
		isRenaming = false,
		level = 1,
		tabStop = true,
		containsActiveTab = false,
		peekTabs,
		tabCount = 0,
	}: Props = $props();

	// A closed folder shows its tabs beside the sidebar; an open one already shows them in the list.
	const peekable = $derived(!!peekTabs && folder.isCollapsed && !folder.isLocked && !folder.isSplit && !isRenaming && !isSidebarDragActive());
	const peek = $derived(getFolderPeek()?.folderId === folder.id ? getFolderPeek() : null);
	let row: HTMLElement | undefined = $state();

	function hasPeek(): boolean {
		return peekable && peekTabs!().length > 0;
	}

	$effect(() => {
		if (peek && !peekable) closeFolderPeek();
	});

	const panel = $derived(getLockPanel()?.folderId === folder.id ? getLockPanel() : null);
	// The last open panel stays rendered, inert, so the extension has content to collapse.
	let shownPanel = $state<ReturnType<typeof getLockPanel>>(null);
	$effect(() => {
		if (panel) shownPanel = panel;
	});
	let password = $state("");
	let confirmation = $state("");
	let allowsBiometrics = $state(true);
	let passwordInput: HTMLInputElement | null = $state(null);
	const setupValid = $derived(password.length > 0 && password === confirmation);

	// The panel's job is done once the folder changes state: unlocked, or freshly locked.
	$effect(() => {
		if (panel?.kind === "unlock" && !folder.isLocked) closeLockPanel();
		if (panel?.kind === "setup" && folder.isLocked) closeLockPanel();
	});

	$effect(() => {
		if (panel) {
			password = "";
			confirmation = "";
			queueMicrotask(() => passwordInput?.focus());
		}
	});

	$effect(() => {
		if (panel?.failed) {
			password = "";
			passwordInput?.focus();
		}
	});

	function handleRowActivate(): void {
		if (folder.isLocked) {
			if (panel?.kind === "unlock") closeLockPanel();
			else openLockPanel(folder.id, "unlock");
			return;
		}
		onCollapse?.(!folder.isCollapsed);
	}

	function submitPanel(): void {
		if (panel?.kind === "unlock") {
			if (password) folderActions.unlockWithPassword(folder.id, password);
		} else if (setupValid) {
			folderActions.setLock(folder.id, password, allowsBiometrics && biometricsAvailable());
		}
	}

	function handlePanelKeydown(e: KeyboardEvent): void {
		if (e.key === "Enter") {
			e.preventDefault();
			submitPanel();
		} else if (e.key === "Escape") {
			e.preventDefault();
			closeLockPanel();
		}
	}

	let editInput: HTMLInputElement | null = $state(null);
	let draftName = $state("");
	let draftColor = $state("");
	let wasRenaming = false;

	$effect(() => {
		if (isRenaming && !wasRenaming) {
			draftName = folder.name;
			draftColor = folder.color;
			queueMicrotask(() => {
				editInput?.focus();
				editInput?.select();
			});
		}
		wasRenaming = isRenaming;
	});

	function commitEdit(): void {
		const trimmed = draftName.trim();
		if (!trimmed) {
			onRenameCancel?.();
			return;
		}
		onRenameCommit?.({ name: trimmed, color: draftColor });
	}

	function handleEditKeydown(e: KeyboardEvent): void {
		if (e.key === "Enter") {
			e.preventDefault();
			commitEdit();
		} else if (e.key === "Escape") {
			e.preventDefault();
			onRenameCancel?.();
		}
	}

	// The screen color sampler takes the focus away while it is up: the edit stays open under it.
	let picking = $state(false);

	function handleEditShellFocusOut(e: FocusEvent): void {
		if (!isRenaming || picking) return;
		if (e.currentTarget instanceof HTMLElement && e.relatedTarget instanceof Node) {
			if (e.currentTarget.contains(e.relatedTarget)) return;
		}
		commitEdit();
	}

	// Turning Touch ID on takes the folder password; turning it off applies at once.
	let enablingBiometrics = $state(false);
	let biometricsPassword = $state("");
	let biometricsRejected = $state(false);
	let biometricsInput: HTMLInputElement | null = $state(null);

	$effect(() => {
		if (!isRenaming || folder.lock?.allowsBiometrics) cancelBiometrics();
	});

	$effect(() =>
		on("folderPasswordRejected", (data) => {
			if (data.id !== folder.id) return;
			biometricsRejected = true;
			biometricsPassword = "";
			biometricsInput?.focus();
		}),
	);

	function handleBiometricsToggle(e: Event): void {
		if ((e.currentTarget as HTMLInputElement).checked) {
			enablingBiometrics = true;
			queueMicrotask(() => biometricsInput?.focus());
		} else if (enablingBiometrics) {
			cancelBiometrics();
		} else {
			folderActions.setBiometrics(folder.id, false);
		}
	}

	function cancelBiometrics(): void {
		enablingBiometrics = false;
		biometricsPassword = "";
		biometricsRejected = false;
	}

	function submitBiometrics(): void {
		if (biometricsPassword) folderActions.setBiometrics(folder.id, true, biometricsPassword);
	}

	function handleBiometricsKeydown(e: KeyboardEvent): void {
		if (e.key === "Enter") {
			e.preventDefault();
			submitBiometrics();
		} else if (e.key === "Escape") {
			e.preventDefault();
			e.stopPropagation();
			cancelBiometrics();
		}
	}

	// The rename editor and the lock panel share the extension: save the edit, then hand over.
	function runLockAction(action: (id: string) => void): void {
		commitEdit();
		action(folder.id);
	}

	function handlePrimaryAction(e: MouseEvent): void {
		e.stopPropagation();
		if (isRenaming) {
			commitEdit();
			return;
		}
		onRename?.();
	}

	function handleContextMenu(e: MouseEvent): void {
		e.preventDefault();
		e.stopPropagation();
		onContextMenu?.((e.currentTarget as HTMLElement).getBoundingClientRect());
	}
</script>

<div
	class="folder-edit-shell"
	class:editing={isRenaming || panel != null}
	style={folderColorStyle(isRenaming ? draftColor || folder.color : folder.color)}
	onfocusout={handleEditShellFocusOut}
>
	<div
		bind:this={row}
		class="folder-row"
		class:collapsed={folder.isCollapsed}
		class:contains-active={containsActiveTab}
		class:relockable={!!folder.lock && !folder.isLocked}
		class:chevronless={folder.isSplit}
		role="treeitem"
		aria-level={level}
		aria-selected={false}
		aria-expanded={!folder.isCollapsed}
		aria-label={folder.isLocked ? `${folder.name}, ${t("tabFolder.locked")}` : folder.name}
		tabindex={tabStop ? 0 : -1}
		onclick={handleRowActivate}
		oncontextmenu={handleContextMenu}
		onmouseenter={() => {
			if (hasPeek()) hoverFolderPeek(folder.id);
		}}
		onmouseleave={leaveFolderPeek}
		onkeydown={(e) => {
			// Only keys aimed at the row itself activate it: the rename input and the action
			// buttons live inside, and their keystrokes bubble through here.
			if (e.target !== e.currentTarget) return;
			if (e.key === " " && (peek || hasPeek())) {
				// Space peeks into a closed folder, as it previews a file in the Finder.
				e.preventDefault();
				if (peek) closeFolderPeek();
				else openFolderPeek(folder.id, true);
			} else if (e.key === "Enter" || e.key === " ") {
				e.preventDefault();
				handleRowActivate();
			} else if (!folder.isLocked && (e.key === "ArrowLeft" ? !folder.isCollapsed : e.key === "ArrowRight" && folder.isCollapsed)) {
				// Left on a closed folder is left to the list, which moves up to the parent folder.
				e.preventDefault();
				onCollapse?.(e.key === "ArrowLeft");
			}
		}}
	>
		<svg class="folder-icon" width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">
			<path d="M1.75 4.25c0-.83.67-1.5 1.5-1.5h2.7c.4 0 .78.16 1.06.44l1 1.06h4.74c.83 0 1.5.67 1.5 1.5v6c0 .83-.67 1.5-1.5 1.5H3.25c-.83 0-1.5-.67-1.5-1.5z" />
		</svg>

		{#if isRenaming}
			<input
				bind:this={editInput}
				bind:value={draftName}
				class="folder-title-input"
				type="text"
				onclick={(e) => e.stopPropagation()}
				onkeydown={handleEditKeydown}
				aria-label={t("tabFolder.folderTitle")}
			/>
		{:else}
			<span class="folder-title">{folder.name}</span>
		{/if}

		{#if tabCount && !isRenaming}
			<span class="folder-count">{tabCount}</span>
		{/if}
		{#if folder.isLocked}
			<svg class="lock-icon" width="12" height="12" viewBox="0 0 16 16" fill="none" role="img" aria-label={t("tabFolder.locked")}>
				<rect x="3" y="7" width="10" height="7" rx="1.8" stroke="currentColor" stroke-width="1.4" />
				<path d="M5.5 7V5.2a2.5 2.5 0 0 1 5 0V7" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" />
			</svg>
		{/if}

		<!-- WebKit buttons do not take focus on click: without this, mousedown blurs the
		     rename input with relatedTarget null and the editor commits before the click. -->
		{#if !folder.isLocked}
		<div class="folder-actions">
			{#if folder.lock}
				<UiIconButton size={22} class="relock-btn" label={t("tabFolder.lockNow")} onmousedown={(e: MouseEvent) => e.preventDefault()} onclick={(e: MouseEvent) => { e.stopPropagation(); folderActions.lock(folder.id); }}>
					<svg width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
						<rect x="3" y="7" width="10" height="7" rx="1.8" stroke="currentColor" stroke-width="1.4" />
						<path d="M5.5 7V5.2a2.5 2.5 0 0 1 4.9-.7" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" />
					</svg>
				</UiIconButton>
			{/if}
			<UiIconButton size={20} label={isRenaming ? t("tabFolder.saveFolder") : t("tabFolder.editFolder")} onmousedown={(e: MouseEvent) => e.preventDefault()} onclick={handlePrimaryAction}>
				<!-- Drawn on the tab close icon's 10px grid and 1.5 stroke, so the row's buttons match. -->
				{#if isRenaming}
					<svg width="10" height="10" viewBox="0 0 10 10" fill="none">
						<path d="M1.8 5.2L4 7.4L8.2 2.8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" />
					</svg>
				{:else}
					<svg width="10" height="10" viewBox="0 0 10 10" fill="none">
						<path d="M6.6 1.9L8.1 3.4L3.4 8.1H1.9V6.6L6.6 1.9Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" />
					</svg>
				{/if}
			</UiIconButton>
			<UiIconButton size={20} class="delete-btn" label={t("tabFolder.deleteFolder")} onmousedown={(e: MouseEvent) => e.preventDefault()} onclick={(e: MouseEvent) => { e.stopPropagation(); onDelete?.(); }}>
				<svg width="10" height="10" viewBox="0 0 10 10" fill="none">
					<path d="M1.5 2.6H8.5M4 2.6V1.5H6V2.6M2.7 2.6L3.2 8.5H6.8L7.3 2.6" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" />
				</svg>
			</UiIconButton>
		</div>
		{/if}
		{#if !folder.isLocked && !folder.isSplit}
			<svg class="folder-chevron" width="11" height="11" viewBox="0 0 16 16" fill="none" aria-hidden="true">
				<path d="m6 3.5 4.5 4.5L6 12.5" />
			</svg>
		{/if}
	</div>

	{#if peek && row && peekTabs}
		<!-- Loaded with the first peek, out of the chrome's first frame. -->
		{#await import("./FolderPopover.svelte") then { default: FolderPopover }}
			<FolderPopover anchor={row} name={folder.name} tabs={peekTabs()} focusSearch={peek.focusSearch} onclose={closeFolderPeek} onenter={() => hoverFolderPeek(folder.id)} onleave={leaveFolderPeek} />
		{/await}
	{/if}

	<div class="folder-edit-extension" class:open={isRenaming}>
		<div class="folder-edit-extension-clip">
			{#if isRenaming}
				<div
					class="folder-edit-form"
					role="dialog"
					aria-label={t("tabFolder.editFolder")}
					tabindex="-1"
				>
					<div class="folder-color" role="group" aria-label={t("tabFolder.folderColor")}>
						<!-- Loaded on the first edit, out of the first frame; the group keeps its height meanwhile. -->
						{#await import("../ui/ColorSliders.svelte") then { default: ColorSliders }}
							<ColorSliders compact color={draftColor || folder.color} tone={FOLDER_TONE} presets={FOLDER_COLORS} bind:picking
								oncolor={(color) => { draftColor = color; onDraftColor?.(color); }} />
						{/await}
						{#if picking}<p class="folder-color-hint" aria-live="polite">{t("colorPicker.pickHint")}</p>{/if}
					</div>
					{#if folder.lock && biometricsAvailable()}
						<label class="lock-check edit-lock-check">
							<UiCheckbox checked={folder.lock.allowsBiometrics || enablingBiometrics} onchange={handleBiometricsToggle} />
							{t("tabFolder.allowTouchId")}
						</label>
						{#if enablingBiometrics}
							<div class="lock-field-row edit-lock-field">
								<input bind:this={biometricsInput} bind:value={biometricsPassword} type="password" class="lock-input" placeholder={t("tabFolder.password")} aria-label={t("tabFolder.password")} onkeydown={handleBiometricsKeydown} />
								<button type="button" class="action-btn" aria-label={t("tabFolder.allowTouchId")} onmousedown={(e) => e.preventDefault()} onclick={submitBiometrics}>
									<svg width="12" height="12" viewBox="0 0 12 12" fill="none" aria-hidden="true"><path d="M2.5 6h7M6.5 3l3 3-3 3" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" /></svg>
								</button>
							</div>
							{#if biometricsRejected}<p class="lock-error" role="alert">{t("tabFolder.wrongPassword")}</p>{/if}
						{/if}
					{/if}
					{#if !folder.isSplit}
						<div class="lock-buttons edit-lock-buttons">
							{#if folder.lock}
								<button type="button" class="lock-secondary" onmousedown={(e) => e.preventDefault()} onclick={() => runLockAction(folderActions.changePassword)}>{t("tabFolder.changePassword")}</button>
								<button type="button" class="lock-secondary" onmousedown={(e) => e.preventDefault()} onclick={() => runLockAction(folderActions.removeLock)}>{t("tabFolder.removeLock")}</button>
							{:else}
								<button type="button" class="lock-secondary" onmousedown={(e) => e.preventDefault()} onclick={() => runLockAction(folderActions.beginLockSetup)}>{t("tabFolder.lockFolder")}</button>
							{/if}
						</div>
					{/if}
				</div>
			{/if}
		</div>
	</div>

	<div class="folder-edit-extension" class:open={panel != null} inert={!panel} ontransitionend={(e) => { if (!panel && e.propertyName === "grid-template-rows") shownPanel = null; }}>
		<div class="folder-edit-extension-clip">
			{#if shownPanel}
				<form class="folder-lock-form" onsubmit={(e) => { e.preventDefault(); submitPanel(); }}>
					{#if shownPanel.kind === "unlock"}
						{#if folder.lock?.allowsBiometrics}
							<button type="button" class="lock-unlock" aria-label={t("tabFolder.unlockTouchId")} onclick={() => folderActions.unlockWith(folder.id, "biometrics")}>
								<svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" aria-hidden="true">
									<path d="M4.2 3.6A5.6 5.6 0 0 1 13.6 8v1.2M2.4 6.4A5.6 5.6 0 0 0 2.4 8v2.4M5.2 13.4A10 10 0 0 0 5.6 8a2.4 2.4 0 0 1 4.8 0c0 1.8-.2 3.6-.8 5.2M8 8c0 2.2-.4 4.2-1.2 6M12.6 11.6c-.2.8-.4 1.6-.8 2.4" />
								</svg>
								{t("tabFolder.unlock")}
							</button>
						{/if}
						<div class="lock-field-row">
							<input bind:this={passwordInput} bind:value={password} type="password" class="lock-input" placeholder={t(folder.lock?.allowsBiometrics ? "tabFolder.passwordPlaceholder" : "tabFolder.password")} aria-label={t("tabFolder.password")} onkeydown={handlePanelKeydown} />
							<button type="submit" class="action-btn" aria-label={t("tabFolder.unlock")}>
								<svg width="12" height="12" viewBox="0 0 12 12" fill="none" aria-hidden="true"><path d="M2.5 6h7M6.5 3l3 3-3 3" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" /></svg>
							</button>
						</div>
						{#if shownPanel.failed}<p class="lock-error" role="alert">{t("tabFolder.wrongPassword")}</p>{/if}
						{#if folder.lock?.allowsBiometrics}
							<button type="button" class="lock-link" onclick={() => folderActions.unlockWith(folder.id, "deviceOwner")}>{t("tabFolder.forgotPassword")}</button>
						{:else}
							<button type="button" class="lock-link" onclick={() => folderActions.delete(folder.id)}>{t("tabFolder.deleteWithTabs")}</button>
						{/if}
					{:else}
						<label class="lock-label" for={`lock-pass-${folder.id}`}>{t("tabFolder.password")}</label>
						<input id={`lock-pass-${folder.id}`} bind:this={passwordInput} bind:value={password} type="password" class="lock-input" onkeydown={handlePanelKeydown} />
						<label class="lock-label" for={`lock-confirm-${folder.id}`}>{t("tabFolder.confirmPassword")}</label>
						<input id={`lock-confirm-${folder.id}`} bind:value={confirmation} type="password" class="lock-input" onkeydown={handlePanelKeydown} />
						{#if biometricsAvailable()}
							<label class="lock-check"><UiCheckbox checked={allowsBiometrics} onchange={(e: Event) => (allowsBiometrics = (e.currentTarget as HTMLInputElement).checked)} /> {t("tabFolder.allowTouchId")}</label>
						{/if}
						<p class="lock-hint">{t(allowsBiometrics && biometricsAvailable() ? "tabFolder.forgotHint" : "tabFolder.noRecoveryHint")}</p>
						<div class="lock-buttons">
							<button type="button" class="lock-secondary" onclick={closeLockPanel}>{t("common.cancel")}</button>
							<button type="submit" class="lock-primary" disabled={!setupValid}>{t("tabFolder.lock")}</button>
						</div>
					{/if}
				</form>
			{/if}
		</div>
	</div>
</div>

<style>
	/* The edit border takes no room, so a folder spaces like a tab and its icon sits on the tab icons' column. */
	.folder-edit-shell {
		position: relative;
		margin: -1px;
		width: calc(100% + 2px);
		min-width: 0;
		border: 1px solid transparent;
		border-radius: var(--radius-md);
		transition:
			background var(--motion-duration-normal) var(--motion-ease-spring),
			border-color var(--motion-duration-normal) var(--motion-ease-spring),
			box-shadow var(--motion-duration-normal) var(--motion-ease-spring);
	}

	/* No padding here: the row keeps its rest geometry so the icon and buttons stay put. */
	.folder-edit-shell.editing {
		background: color-mix(in srgb, var(--folder-accent) 7%, var(--bg-hover));
		border-color: color-mix(in srgb, var(--folder-accent) 24%, transparent);
		box-shadow: inset 0 1px 0 color-mix(in srgb, white 10%, transparent);
	}

	.folder-row {
		display: flex;
		align-items: center;
		gap: 8px;
		width: 100%;
		min-width: 0;
		height: 32px;
		padding: 0 6px 0 8px;
		box-sizing: border-box;
		border-radius: var(--radius-md);
		cursor: pointer;
		overflow: hidden;
		position: relative;
		transition:
			background var(--transition-fast),
			box-shadow var(--transition-fast),
			transform var(--motion-duration-overlay) var(--motion-ease-spring);
	}

	/* The tab rows' hover recipe (TabItem). */
	.folder-row:hover {
		background: var(--bg-hover);
		--row-text: var(--text-primary);
	}

	.folder-row:active {
		background: var(--bg-pressed);
	}

	.folder-row:focus-visible {
		outline: var(--focus-outline);
		outline-offset: -2px;
	}

	/* The folder holding the active tab: a faint persistent wash in its own colour, well under the
	   active tab's own fill, so a collapsed folder still shows where you are. */
	.folder-row.contains-active.collapsed {
		background: color-mix(in srgb, var(--folder-accent) 11%, transparent);
	}

	.folder-icon {
		flex: none;
		color: var(--folder-accent);
	}

	.folder-icon path {
		fill: color-mix(in srgb, currentColor 22%, transparent);
		stroke: currentColor;
		stroke-width: 1.3;
	}

	.folder-count {
		flex: none;
		font-size: var(--font-size-xs);
		font-variant-numeric: tabular-nums;
		color: var(--text-muted);
	}

	.folder-chevron {
		flex: none;
		margin-right: 2px;
		color: var(--text-muted);
		stroke: currentColor;
		stroke-width: 1.8;
		stroke-linecap: round;
		stroke-linejoin: round;
		transition: transform var(--motion-duration-normal) var(--motion-ease-spring);
	}

	.folder-row:not(.collapsed) .folder-chevron {
		transform: rotate(90deg);
	}

	.folder-title {
		flex: 1;
		min-width: 0;
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
		font-size: var(--font-size-md);
		font-weight: var(--font-weight-medium);
		line-height: 1.3;
		color: var(--row-text, var(--text-secondary));
	}

	.folder-title-input {
		flex: 1;
		min-width: 0;
		height: 22px;
		box-sizing: border-box;
		border: 1px solid color-mix(in srgb, var(--folder-accent) 32%, transparent);
		border-radius: var(--radius-sm);
		background: color-mix(in srgb, var(--bg-hover) 88%, transparent);
		color: var(--text-primary);
		font-size: var(--font-size-md);
		line-height: 1.3;
		padding: 0 6px;
		outline: none;
	}

	.folder-title-input:focus {
		border-color: color-mix(in srgb, var(--folder-accent) 68%, var(--text-primary));
		box-shadow: 0 0 0 2px color-mix(in srgb, var(--folder-accent) 18%, transparent);
	}

	/* Over the title's end, beside the chevron: showing them changes no layout, the title only fades under them. */
	.folder-row {
		--folder-actions-width: 44px;
	}

	.folder-row.relockable {
		--folder-actions-width: 70px;
	}

	.folder-actions {
		position: absolute;
		inset-block: 0;
		right: 23px;
		display: flex;
		align-items: center;
		gap: 4px;
		opacity: 0;
		pointer-events: none;
		transition: opacity var(--motion-duration-fast) ease;
	}

	.folder-row.chevronless .folder-actions {
		right: 6px;
	}

	.folder-row:hover .folder-actions,
	.folder-row:focus-visible .folder-actions,
	.folder-actions:focus-within {
		opacity: 1;
		pointer-events: auto;
	}

	.folder-row:is(:hover, :focus-visible, :focus-within) .folder-title {
		mask-image: linear-gradient(to left, transparent var(--folder-actions-width), #000 calc(var(--folder-actions-width) + 12px));
	}

	.folder-row:is(:hover, :focus-visible, :focus-within) .folder-count {
		opacity: 0;
	}

	/* The rename field ends where its buttons start. */
	.folder-edit-shell.editing .folder-actions {
		position: static;
		opacity: 1;
		pointer-events: auto;
	}

	/* Scale in like the tab close button. */
	.folder-actions :global(.ui-icon-button) {
		transform: scale(0.8);
		transition:
			background var(--transition-fast),
			color var(--transition-fast),
			transform var(--transition-fast);
	}

	.folder-row:hover .folder-actions :global(.ui-icon-button),
	.folder-row:focus-visible .folder-actions :global(.ui-icon-button),
	.folder-actions:focus-within :global(.ui-icon-button) {
		transform: none;
	}

	/* The lock form's buttons. Base .action-btn recipe is global (styles/utilities.css), and it carries a surface at
	   rest: the form already paints its own, so drop it and only answer the pointer. */
	.action-btn {
		flex-shrink: 0;
		width: 20px;
		height: 20px;
		background: transparent;
		color: var(--text-muted);
	}

	.action-btn:hover {
		background: var(--text-primary-tint-12);
		color: var(--text-primary);
	}

	.action-btn:active {
		background: color-mix(in srgb, var(--text-primary) 18%, transparent);
	}

	.folder-actions :global(.delete-btn:hover) {
		background: var(--danger-hover);
		color: var(--on-color);
	}

	.folder-edit-extension {
		display: grid;
		grid-template-rows: 0fr;
		opacity: 0;
		transform: translateY(-3px);
		transition:
			grid-template-rows var(--motion-duration-normal) var(--motion-ease-spring),
			opacity var(--motion-duration-fast) ease,
			transform var(--motion-duration-normal) var(--motion-ease-spring);
		overflow: hidden;
	}

	.folder-edit-extension.open {
		grid-template-rows: 1fr;
		opacity: 1;
		transform: translateY(0);
	}

	.folder-edit-extension-clip {
		min-height: 0;
		overflow: hidden;
	}

	.folder-edit-form {
		padding: 4px 6px 6px;
	}

	.folder-color {
		min-height: 38px;
		margin-top: 6px;
	}

	.folder-color-hint {
		margin: 6px 0 0;
		color: var(--text-secondary);
		font-size: var(--font-size-xs);
	}

	.lock-icon {
		flex-shrink: 0;
		color: var(--text-muted);
	}

	.folder-lock-form {
		display: flex;
		flex-direction: column;
		gap: 8px;
		padding: 6px 6px 4px;
	}

	.lock-unlock {
		display: flex;
		align-items: center;
		justify-content: center;
		gap: 6px;
		height: 28px;
		border: none;
		border-radius: var(--radius-sm);
		background: var(--accent-tint-14);
		color: var(--accent-ink);
		font: inherit;
		font-size: var(--font-size-sm);
		font-weight: var(--font-weight-medium);
		white-space: nowrap;
		cursor: pointer;
		transition: background var(--motion-duration-fast);
	}

	.lock-unlock:hover {
		background: var(--accent-tint-22);
	}

	.lock-field-row {
		display: flex;
		align-items: center;
		gap: 6px;
	}

	.lock-input {
		height: 32px;
		box-sizing: border-box;
		padding: 0 10px;
		border: 1px solid var(--border);
		border-radius: var(--radius-sm);
		background: var(--bg-primary);
		color: var(--text-primary);
		font-size: var(--font-size-md);
		font-family: inherit;
		outline: none;
		transition: border-color var(--transition-fast);
	}

	.lock-field-row .lock-input {
		flex: 1;
		min-width: 0;
	}

	.lock-input::placeholder {
		color: var(--text-muted);
	}

	.lock-input:focus {
		border-color: var(--folder-accent);
	}

	.lock-primary {
		height: 28px;
		padding: 0 14px;
		border: none;
		border-radius: var(--radius-sm);
		background: var(--accent);
		color: var(--accent-text);
		font-size: var(--font-size-sm);
		font-weight: var(--font-weight-semibold);
		font-family: inherit;
		cursor: pointer;
	}

	.lock-primary:disabled {
		opacity: var(--disabled-opacity);
		cursor: default;
	}

	.lock-secondary {
		height: 28px;
		padding: 0 14px;
		border: none;
		border-radius: var(--radius-sm);
		background: var(--text-primary-tint-10);
		color: var(--text-primary);
		font-size: var(--font-size-sm);
		font-family: inherit;
		cursor: pointer;
	}

	.lock-buttons {
		display: flex;
		justify-content: flex-end;
		gap: 6px;
	}

	.edit-lock-buttons {
		flex-direction: column;
		margin-top: 8px;
	}

	.lock-label {
		font-size: var(--font-size-sm);
		font-weight: var(--font-weight-medium);
		color: var(--text-muted);
	}

	.lock-hint {
		font-size: var(--font-size-xs);
		color: var(--text-secondary);
	}

	.lock-check {
		display: flex;
		align-items: center;
		gap: 6px;
		font-size: var(--font-size-sm);
		color: var(--text-primary);
	}

	.edit-lock-check {
		margin: 10px 0 6px;
	}

	.edit-lock-field {
		margin-bottom: 4px;
	}

	.lock-error {
		font-size: var(--font-size-xs);
		color: var(--danger-text);
	}

	.lock-link {
		align-self: flex-start;
		border: none;
		background: none;
		padding: 0;
		font-size: var(--font-size-xs);
		font-family: inherit;
		color: var(--text-secondary);
		cursor: pointer;
		text-decoration: underline;
	}

	@media (prefers-reduced-motion: reduce) {
		.folder-edit-shell,
		.folder-edit-extension {
			transition: none;
			transform: none;
		}
	}
</style>
