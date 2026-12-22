# Parity

What lilo-app has to do before it replaces the Swift app. `crates/lilo-app/tests/parity.rs` checks the commands and events against the interface and the sources.

States: `done` names the test that covers it, `untested` is written without one, `missing` is not written, with the Stitch API it waits for if there is one, `dropped` was given up with the maintainer's agreement.

## Commands

| Name | State | Proof |
| --- | --- | --- |
| acceptExtensionHostAccessRequest | done | crates/lilo-app/tests/support/addons/commands.rs |
| agentControlResponse | missing | |
| allowCertificateException | missing | |
| allowPopups | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads/files.rs |
| answerConversation | missing | |
| answerConversationQuestion | missing | |
| answerConversationSignIn | missing | |
| answerTerminal | missing | |
| applyShortcutPreset | done | crates/lilo-app/tests/support/menus.rs |
| authenticateConversation | missing | |
| beginTabFolderLockSetup | missing | waits for `Secrets::{read, write, remove}`, `pbkdf2_sha256` and `authenticate(reason, policy, done)` |
| bookmarkTab | done | crates/lilo-app/tests/restore/checkpoint/snapshot/panes/removal.rs |
| cancelConversation | missing | |
| cancelDownload | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads/cancel.rs |
| cancelExtensionDebugging | missing | |
| changeTabFolderPassword | missing | waits for `Secrets::{read, write, remove}`, `pbkdf2_sha256` and `authenticate(reason, policy, done)` |
| checkAgent | missing | |
| checkExtensionUpdates | missing | |
| checkForUpdates | missing | |
| chooseConversationProject | missing | |
| chooseDownloadsFolder | untested | |
| chromeVisualReady | done | crates/lilo-app/tests/support/editor.rs |
| claimTab | done | crates/lilo-app/tests/restore/checkpoint/snapshot/windows.rs |
| clearArchivedTabs | done | crates/lilo-app/tests/restore/checkpoint/snapshot/batch.rs |
| clearBrowsingData | missing | |
| clearExtensionDiagnostics | done | crates/lilo-app/tests/support/addons/commands.rs |
| clearUnpinnedTabs | done | crates/lilo-app/tests/restore/checkpoint/snapshot/batch.rs |
| closeExtensionSurface | done | crates/lilo-app/tests/support/addons/relaunch.rs |
| closeHistoryPage | untested | |
| closeImport | done | crates/lilo-app/tests/support/onboarding.rs |
| closePeek | done | crates/lilo-app/tests/support/peek.rs |
| closeProcessTab | untested | |
| closeSplitView | done | crates/lilo-core/tests/split.rs |
| closeTab | done | crates/lilo-app/tests/restore/checkpoint.rs |
| closeTabs | done | crates/lilo-app/tests/restore/checkpoint/snapshot/batch.rs |
| commitSidebarDrop | done | crates/lilo-app/tests/restore/checkpoint/snapshot/panes/removal.rs |
| completeOnboarding | done | crates/lilo-app/src/onboarding.rs |
| connectAgentClient | missing | |
| controlMedia | untested | |
| copyAgentClientEntry | missing | |
| copyDiagnosticsReport | untested | |
| copyExtensionDiagnostics | untested | |
| copyPageURL | untested | |
| createProfile | untested | |
| createSpace | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads/private.rs |
| createTab | done | crates/lilo-app/tests/browser.rs |
| deleteHistoryEntry | untested | |
| deleteHistoryRows | untested | |
| deleteHistorySite | untested | |
| deleteProfile | done | crates/lilo-app/tests/restore/checkpoint/snapshot/profiles.rs |
| deleteSpace | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads/private.rs |
| deleteTabFolder | done | crates/lilo-app/tests/restore/checkpoint/snapshot/folder.rs |
| disableExtension | done | crates/lilo-app/tests/support/addons/commands.rs |
| dismissDefaultBrowserInvite | done | crates/lilo-app/src/onboarding.rs |
| dismissFind | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| dismissMeeting | missing | |
| dismissUpdate | missing | |
| dismissWhatsNew | untested | |
| duplicateActiveTab | done | crates/lilo-app/tests/restore/checkpoint/snapshot/saved.rs |
| editCapture | missing | waits for `HostEvent::snapshot`: the image `ViewHandle::snapshot` asks for, with a rect or the full page |
| enableExtension | done | crates/lilo-app/tests/support/addons/commands.rs |
| eraseDownload | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads.rs |
| extensionPermissionResponse | done | crates/lilo-app/tests/support/addons/commands.rs |
| findInPage | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| findNext | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| findPrevious | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| focusExtensionSurface | untested | |
| focusPage | untested | |
| focusPeek | untested | |
| focusProcessTab | untested | |
| forceLifecycleTrim | untested | |
| forgetDeviceSetup | missing | |
| getAgentActionLog | missing | |
| getAgentActivity | missing | |
| getAgentClients | missing | |
| getAppIcons | missing | waits for `WindowApp::set_icon(png)` |
| getAppNames | missing | waits for `Shell::app_name(id)` |
| getBrowsingDataSizes | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads/files.rs |
| getContentBlockerStatus | missing | |
| getDefaultBrowserStatus | missing | waits for `Shell::is_default_browser()` |
| getDeviceSetup | missing | |
| getExtensionDebuggers | missing | |
| getExtensionDiagnostics | done | crates/lilo-app/tests/support/addons/commands.rs |
| getKeepAwakeState | missing | |
| getMediaActivity | untested | |
| getOnboardingState | done | crates/lilo-app/src/onboarding.rs |
| getPageMetrics | untested | |
| getProcessSnapshot | untested | |
| getProfileExtensions | done | crates/lilo-app/tests/support/addons/commands.rs |
| getProfileStats | done | crates/lilo-app/tests/restore/stats.rs |
| getRecentHistory | untested | |
| getRunningApps | missing | waits for `Shell::running_apps()` |
| getSettings | untested | |
| getShortcuts | done | crates/lilo-app/tests/support/menus.rs |
| getSitePermissions | done | crates/lilo-app/tests/restore/checkpoint/snapshot/permissions.rs |
| getStartupMetrics | untested | |
| getTerminalOptions | missing | |
| getUpdaterStatus | untested | |
| getWebsiteData | missing | |
| getZoomLevels | untested | |
| goBack | done | crates/lilo-app/tests/restore/checkpoint.rs |
| goForward | done | crates/lilo-app/tests/restore/checkpoint/navigation.rs |
| hideTabGlance | done | crates/lilo-app/tests/support/glance.rs |
| importTerminalTheme | missing | |
| initialStateApplied | untested | |
| installExtension | done | crates/lilo-app/tests/support/addons/commands.rs |
| installUpdate | missing | |
| joinMeeting | missing | |
| littleClose | untested | |
| littleCopyLink | untested | |
| littleOpenInSpace | untested | |
| littleReady | untested | |
| loadAgentCatalog | missing | |
| loadArchivedTabs | done | crates/lilo-app/tests/restore/checkpoint/snapshot/batch.rs |
| loadBypassingContentBlocker | missing | |
| loadConversationCommands | missing | |
| loadConversations | missing | |
| loadHistoryDiff | untested | |
| loadHistoryPage | untested | |
| loadUnpackedExtension | untested | |
| lockTabFolder | done | crates/lilo-core/tests/folder_lock.rs |
| maximizeWindow | missing | waits for `Window::zoom()` |
| moveFolderToSpace | untested | |
| moveSpace | done | crates/lilo-core/tests/home_folder.rs |
| moveTabToNewWindow | done | crates/lilo-app/tests/restore/checkpoint/snapshot/windows.rs |
| moveTabToSpace | done | crates/lilo-app/tests/restore/checkpoint/snapshot/profiles.rs |
| muteTab | done | crates/lilo-app/tests/support/menus.rs |
| navigate | done | crates/lilo-app/tests/restore/checkpoint/snapshot/private.rs |
| newSplitView | done | crates/lilo-core/tests/split.rs |
| newTerminal | missing | |
| omniboxDeleteSuggestion | done | crates/lilo-app/tests/support/addons/commands.rs |
| omniboxInputCancelled | done | crates/lilo-app/tests/support/addons/commands.rs |
| omniboxInputChanged | done | crates/lilo-app/tests/support/addons/commands.rs |
| omniboxInputEntered | done | crates/lilo-app/tests/support/addons/commands.rs |
| omniboxInputStarted | done | crates/lilo-app/tests/support/addons/commands.rs |
| openAgentActionLog | missing | |
| openConversationChanges | missing | |
| openConversationFile | missing | |
| openConversationSignInTerminal | missing | |
| openDownload | untested | |
| openDroppedLinks | done | crates/lilo-app/tests/restore/checkpoint/snapshot/saved/links.rs |
| openExtensionPopup | done | crates/lilo-app/tests/support/addons.rs |
| openFullDiskAccessSettings | untested | |
| openHistoryInNewTab | done | crates/lilo-app/tests/support/history.rs |
| openLoginItemsSettings | untested | |
| openPasswordsApp | untested | |
| openPeek | done | crates/lilo-app/tests/support/peek.rs |
| pageShellChanged | done | crates/lilo-app/tests/support/peek.rs |
| pauseDownload | missing | |
| peekURL | done | crates/lilo-app/tests/restore/checkpoint/snapshot/private.rs |
| permissionResponse | done | crates/lilo-app/tests/restore/checkpoint/snapshot/permissions.rs |
| preloadTopHit | untested | |
| prepareSpaceSwitch | untested | |
| previewAgentClient | missing | |
| previewConversationArtifact | missing | |
| quickLookDownload | missing | |
| ready | done | crates/lilo-app/src/diagnostics.rs |
| recordShortcut | untested | |
| releaseCapture | missing | waits for `HostEvent::snapshot`: the image `ViewHandle::snapshot` asks for, with a rect or the full page |
| reload | untested | |
| reloadExtension | done | crates/lilo-app/tests/support/addons/commands.rs |
| reloadProcessTab | untested | |
| removeAgentClient | missing | |
| removeDownloadFile | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads/files.rs |
| removeTabFolderLock | missing | waits for `Secrets::{read, write, remove}`, `pbkdf2_sha256` and `authenticate(reason, policy, done)` |
| removeWebsiteData | missing | |
| renameTab | untested | |
| reportChromeError | done | crates/lilo-app/src/diagnostics.rs |
| reportUnresponsivePage | untested | |
| requestBrowserStateSync | untested | |
| requestDownloadsSnapshot | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads.rs |
| requestTabPreview | missing | waits for `HostEvent::snapshot`: the image `ViewHandle::snapshot` asks for, with a rect or the full page |
| requestWhatsNew | done | crates/lilo-app/src/onboarding.rs |
| resetShortcut | untested | |
| resetZoomLevel | done | crates/lilo-app/tests/support/visibility/site.rs |
| resizeSplit | done | crates/lilo-core/tests/split/resize.rs |
| restoreArchivedTabs | done | crates/lilo-app/tests/restore/checkpoint/snapshot/batch.rs |
| restoreClosedTab | done | crates/lilo-app/tests/restore/checkpoint/snapshot/batch.rs |
| restoreClosedTerminal | missing | |
| restoreConversation | missing | |
| resumeDownload | missing | |
| retryDownload | missing | |
| returnTabHome | done | crates/lilo-app/tests/restore/checkpoint/snapshot/saved.rs |
| revealAgentClientConfig | missing | |
| revealTerminal | missing | |
| revokeAgentClient | missing | |
| revokeSitePermission | done | crates/lilo-app/tests/restore/checkpoint/snapshot/permissions.rs |
| runImport | done | crates/lilo-app/tests/support/onboarding.rs |
| runInTerminal | missing | |
| sampleScreenColor | missing | waits for `sample_screen_color(done)` |
| savePageAs | missing | waits for `ViewHandle::save_page(path, format)` |
| scanImportSources | done | crates/lilo-app/tests/support/onboarding.rs |
| screenshot.cancel | missing | waits for `HostEvent::snapshot`: the image `ViewHandle::snapshot` asks for, with a rect or the full page |
| screenshot.copy | missing | waits for `HostEvent::snapshot`: the image `ViewHandle::snapshot` asks for, with a rect or the full page |
| screenshot.saveAs | missing | waits for `HostEvent::snapshot`: the image `ViewHandle::snapshot` asks for, with a rect or the full page |
| screenshot.saveDefault | missing | waits for `HostEvent::snapshot`: the image `ViewHandle::snapshot` asks for, with a rect or the full page |
| screenshotPage | missing | waits for `HostEvent::snapshot`: the image `ViewHandle::snapshot` asks for, with a rect or the full page |
| searchConversationFiles | missing | |
| searchHistory | untested | |
| searchSuggestions | missing | waits for `ProfileHandle::fetch(url, done)` without cookies |
| sendConversationPrompt | missing | |
| setAgentClientPermission | missing | |
| setAutomaticUpdates | missing | |
| setControlTabOrder | untested | |
| setConversationConfig | missing | |
| setConversationMode | missing | |
| setDefaultBrowser | missing | waits for `Shell::set_default_browser(done)` |
| setExtensionCommandShortcut | done | crates/lilo-app/tests/support/addons/commands.rs |
| setExtensionPrivateAccess | done | crates/lilo-app/tests/support/addons/commands.rs |
| setExtensionSiteAccess | done | crates/lilo-app/tests/support/addons/commands.rs |
| setExtensionUserScripts | done | crates/lilo-app/tests/support/addons/commands.rs |
| setOnboardingStep | done | crates/lilo-app/src/onboarding.rs |
| setResponsiveMode | missing | waits for `ViewHandle::emulate(size, scale)` on an embedded view |
| setSetting | done | crates/lilo-core/tests/layout.rs |
| setShortcut | done | crates/lilo-app/tests/support/menus.rs |
| setSidebarCollapseLocked | done | crates/lilo-app/tests/support/menus.rs |
| setSidebarRail | untested | |
| setSitePermission | done | crates/lilo-app/tests/restore/checkpoint/snapshot/permissions/private.rs |
| setTabFolderBiometrics | missing | waits for `Secrets::{read, write, remove}`, `pbkdf2_sha256` and `authenticate(reason, policy, done)` |
| setTabFolderCollapsed | untested | |
| setTabFolderLock | missing | waits for `Secrets::{read, write, remove}`, `pbkdf2_sha256` and `authenticate(reason, policy, done)` |
| setTabHomeURL | done | crates/lilo-app/tests/restore/checkpoint/snapshot/saved.rs |
| setWallpaperColorWatch | missing | waits for `Window::on_wallpaper(done)` |
| shareTabInstead | missing | |
| showBackHistoryMenu | untested | |
| showCachedCopy | missing | waits for `Navigate::Cached(url)` |
| showChanges | missing | |
| showConversation | missing | |
| showDownloadContextMenu | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads/files.rs |
| showDownloadInFinder | missing | |
| showDownloadsFolder | untested | |
| showExtensionContextMenu | done | crates/lilo-app/tests/support/addons/commands.rs |
| showFindBar | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| showFolderContextMenu | done | crates/lilo-app/tests/support/menus.rs |
| showForwardHistoryMenu | untested | |
| showHistoryRowMenu | done | crates/lilo-app/tests/support/menus.rs |
| showNextWaitingTerminal | missing | |
| showSidebarContextMenu | done | crates/lilo-app/tests/support/menus.rs |
| showTabContextMenu | done | crates/lilo-app/tests/support/menus.rs |
| showTabGlance | done | crates/lilo-app/tests/support/glance.rs |
| showTabListMenu | done | crates/lilo-app/tests/support/menus.rs |
| showTabSecurityInfo | missing | |
| showTabStackContextMenu | done | crates/lilo-app/tests/support/menus.rs |
| sidebarOverlayChanged | missing | waits for `Window::show_controls(bool)` |
| sidebarResized | untested | |
| signInAgent | missing | |
| sleepHiddenTabs | done | crates/lilo-app/tests/support/sleep.rs |
| splitTab | done | crates/lilo-app/tests/restore/checkpoint/snapshot/panes/removal.rs |
| splitURL | done | crates/lilo-app/tests/support/split.rs |
| startConversation | missing | |
| startDownloadDrag | missing | |
| startupMark | done | crates/lilo-app/src/diagnostics.rs |
| startWindowDrag | missing | waits for `Window::start_drag()` |
| stopLoading | done | crates/lilo-app/tests/restore/checkpoint/navigation.rs |
| stopTabShare | missing | |
| switchConversationAgent | missing | |
| switchSpace | done | crates/lilo-app/tests/restore/checkpoint/snapshot/private.rs |
| switchTab | done | crates/lilo-app/tests/restore/checkpoint.rs |
| switchToRecentTab | done | crates/lilo-app/tests/restore/checkpoint/snapshot/transfer.rs |
| tabShare.resolve | missing | |
| terminalCompletions | missing | |
| terminateProcess | missing | waits for `ViewHandle::terminate()` |
| toggleBlockerAllowlist | done | crates/lilo-app/tests/support/addons/commands.rs |
| togglePerfRecording | missing | waits for `process_usage(pid) -> Option<Usage>` |
| togglePinActiveTab | done | crates/lilo-app/tests/restore/checkpoint/snapshot/saved.rs |
| toggleReader | missing | waits for `ViewHandle::evaluate(script, done)` in an isolated world |
| toggleSidebar | done | crates/lilo-app/tests/support/menus.rs |
| traceSpaceDnd | missing | proposed as dropped, needs approval: sent only when the Swift app traces, which no setting turns on here |
| traceSpaceSwipe | missing | proposed as dropped, needs approval: sent only when the Swift app traces, which no setting turns on here |
| translatePage | missing | waits for `ViewHandle::evaluate(script, done)` and `translate(texts, from, to, done)` |
| unbookmarkTab | done | crates/lilo-app/tests/restore/checkpoint/snapshot/panes/removal.rs |
| undoConversationFile | missing | |
| uninstallExtension | done | crates/lilo-app/tests/support/addons/commands.rs |
| unlockDeveloperTools | untested | |
| unlockTabFolder | missing | waits for `Secrets::{read, write, remove}`, `pbkdf2_sha256` and `authenticate(reason, policy, done)` |
| unmuteTab | done | crates/lilo-app/tests/support/menus.rs |
| unpinTab | untested | |
| unsplitTab | done | crates/lilo-core/tests/split.rs |
| updateExtension | missing | |
| updateFilterLists | missing | |
| updateProfile | untested | |
| updateSpace | done | crates/lilo-app/tests/restore/checkpoint/snapshot/profiles.rs |
| updateTabFolder | untested | |
| viewPageSource | missing | waits for `ViewHandle::source(done)` |
| whatsNewPresented | untested | |
| zoomIn | done | crates/lilo-app/tests/restore/checkpoint/snapshot/private.rs |
| zoomOut | untested | |
| zoomReset | done | crates/lilo-app/tests/restore/checkpoint/snapshot/private.rs |

## Events

| Name | State | Proof |
| --- | --- | --- |
| agentActionLog | missing | |
| agentActivity | missing | |
| agentCatalog | missing | |
| agentClientPreview | missing | |
| agentClientsLoaded | missing | |
| agentControlRequested | missing | |
| agentReadiness | missing | |
| appIconsLoaded | missing | waits for `WindowApp::set_icon(png)` |
| appNames | missing | waits for `Shell::app_name(id)` |
| archivedTabs | done | crates/lilo-app/tests/restore/checkpoint/snapshot/batch.rs |
| beginFolderLockSetup | missing | waits for `Secrets::{read, write, remove}`, `pbkdf2_sha256` and `authenticate(reason, policy, done)` |
| beginFolderUnlock | untested | |
| beginTabEdit | untested | |
| blockerAllowlistChanged | untested | |
| browserStateChanged | done | crates/lilo-app/tests/restore/checkpoint/snapshot/transfer/recent.rs |
| browserStatePatch | done | crates/lilo-app/tests/restore/checkpoint/navigation.rs |
| browsingDataSizesLoaded | done | crates/lilo-core/src/handler/visits.rs |
| cancelDrag | missing | proposed as dropped, needs approval: a press in the interface takes the keys, so its own Escape works |
| captureCopied | missing | waits for `HostEvent::snapshot`: the image `ViewHandle::snapshot` asks for, with a rect or the full page |
| closeCommandBarAfterNavigation | untested | |
| closePageShell | untested | |
| commandKeyChanged | missing | waits for `PageState::hovered_link()`, the only thing it is for |
| confirmFolderRemoval | done | crates/lilo-app/tests/restore/checkpoint/snapshot/folder.rs |
| contentBlockerStatus | missing | |
| contentPlaceholder | done | crates/lilo-app/tests/restore/checkpoint/snapshot/windows.rs |
| conversationFiles | missing | |
| conversationOpened | missing | |
| conversationProjectChosen | missing | |
| conversationsChanged | missing | |
| conversationUpdate | missing | |
| crashRecoveryDetected | done | crates/lilo-app/src/onboarding.rs |
| defaultBrowserStatusLoaded | missing | waits for `Shell::is_default_browser()` |
| deviceSetupLoaded | missing | |
| downloadErased | untested | |
| downloadMenuAction | done | crates/lilo-app/src/downloads.rs |
| downloadsSnapshot | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads.rs |
| downloadUpdated | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads.rs |
| editTabFolder | untested | |
| extensionActionCompleted | untested | |
| extensionDebuggers | missing | |
| extensionDiagnosticsLoaded | untested | |
| extensionMenuAction | done | crates/lilo-app/tests/support/addons/commands.rs |
| extensionPermissionRequested | untested | |
| extensionsChanged | done | crates/lilo-app/src/addons/tests.rs |
| extensionSurfaceChanged | untested | |
| findInPageResult | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| findPageCommitted | untested | |
| findStep | untested | |
| folderPasswordRejected | missing | waits for `Secrets::{read, write, remove}`, `pbkdf2_sha256` and `authenticate(reason, policy, done)` |
| folderUnlockFailed | missing | waits for `Secrets::{read, write, remove}`, `pbkdf2_sha256` and `authenticate(reason, policy, done)` |
| historyChanged | untested | |
| historyDiff | untested | |
| historyPage | untested | |
| historyResults | untested | |
| historyRowMenuAction | untested | |
| hoveredLinkChanged | missing | waits for `PageState::hovered_link()` |
| importFinished | untested | |
| importProgress | untested | |
| importSourcesLoaded | done | crates/lilo-app/src/imports.rs |
| initialState | done | crates/lilo-core/tests/layout.rs |
| keepAwakeChanged | missing | |
| littleState | done | crates/lilo-app/src/little.rs |
| mediaActivity | done | crates/lilo-core/src/handler/media.rs |
| meetingChanged | missing | |
| omniboxSuggestions | done | crates/lilo-app/src/addons/omnibox.rs |
| onboardingState | done | crates/lilo-app/src/onboarding.rs |
| openAddSpaceEditor | untested | |
| openAskBar | missing | |
| openClearBrowsingData | done | crates/lilo-app/src/menus/tests.rs |
| openCommandBar | untested | |
| openConversationCard | missing | |
| openDesignSystem | done | crates/lilo-app/src/menus/tests.rs |
| openDiagnostics | done | crates/lilo-app/src/menus/tests.rs |
| openDownloads | untested | |
| openExtensions | done | crates/lilo-app/tests/support/addons/commands.rs |
| openHistory | untested | |
| openProcessManager | done | crates/lilo-app/src/menus/tests.rs |
| openSettings | done | crates/lilo-app/tests/support/editor.rs |
| openShortcuts | untested | |
| openSpaceEditor | untested | |
| openWhatsNew | done | crates/lilo-app/src/onboarding.rs |
| pageMetricsLoaded | done | crates/lilo-app/src/processes.rs |
| pageResponsivenessChanged | untested | |
| peekChanged | untested | |
| perfRecordingChanged | missing | waits for `process_usage(pid) -> Option<Usage>` |
| permissionRequest | done | crates/lilo-app/tests/restore/checkpoint/snapshot/permissions.rs |
| permissionRequestClosed | done | crates/lilo-app/tests/restore/checkpoint/snapshot/permissions.rs |
| powerModeChanged | missing | waits for `WindowApp::on_environment(done)` |
| processManagerActionCompleted | untested | |
| processSnapshotUpdated | done | crates/lilo-core/src/handler/processes.rs |
| profileActivated | missing | proposed as dropped, needs approval: `browserStateChanged` names the profile |
| profileCreated | untested | |
| profileDeleted | done | crates/lilo-core/tests/home_folder.rs |
| profileExtensionsLoaded | untested | |
| profileStats | done | crates/lilo-app/tests/restore/stats.rs |
| profileUpdated | untested | |
| reduceTransparencyChanged | missing | waits for Stitch to give interface pages `prefers-reduced-transparency`, with no event then |
| responsiveModeChanged | missing | waits for `ViewHandle::emulate(size, scale)` on an embedded view |
| runningApps | missing | waits for `Shell::running_apps()` |
| screenColorSampled | missing | waits for `sample_screen_color(done)` |
| screenshotCaptured | missing | waits for `HostEvent::snapshot`: the image `ViewHandle::snapshot` asks for, with a rect or the full page |
| screenshotCapturing | missing | waits for `HostEvent::snapshot`: the image `ViewHandle::snapshot` asks for, with a rect or the full page |
| screenshotError | missing | waits for `HostEvent::snapshot`: the image `ViewHandle::snapshot` asks for, with a rect or the full page |
| screenshotSaved | missing | waits for `HostEvent::snapshot`: the image `ViewHandle::snapshot` asks for, with a rect or the full page |
| searchSuggestions | missing | waits for `ProfileHandle::fetch(url, done)` without cookies |
| sessionRestoreDegraded | missing | proposed as dropped, needs approval: the Swift app never sends it |
| settingsActionCompleted | untested | |
| settingsLoaded | untested | |
| shortcutConflict | untested | |
| shortcutKeys | untested | |
| shortcutsLoaded | untested | |
| sidebarVisibilityChanged | untested | |
| sitePermissionsLoaded | untested | |
| spaceCreated | untested | |
| spaceDeleted | untested | |
| spacesReordered | done | crates/lilo-core/tests/space_order.rs |
| spaceUpdated | done | crates/lilo-app/tests/support/editor.rs |
| splitPaneDrag | missing | waits for the interface to draw the handle over its own surface, with no event then |
| startOnboarding | done | crates/lilo-app/src/menus/tests.rs |
| startupMetricsLoaded | done | crates/lilo-app/src/diagnostics.rs |
| storesSaved | untested | |
| tabClosedUndoable | done | crates/lilo-app/tests/restore/checkpoint/snapshot/batch.rs |
| tabGlanceEnded | untested | |
| tabGlancePointer | missing | proposed as dropped, needs approval: the interface gets the pointer over its own surface |
| tabLayoutChanged | done | crates/lilo-core/tests/layout.rs |
| tabListMenuAction | untested | |
| tabMemoryUpdated | missing | waits for `process_usage(pid) -> Option<Usage>` |
| tabPreviewReady | missing | waits for `HostEvent::snapshot`: the image `ViewHandle::snapshot` asks for, with a rect or the full page |
| tabSharePickerDismissed | missing | |
| tabSharePickerRequested | missing | |
| tabSwitcherClosed | untested | |
| tabSwitcherMoved | untested | |
| tabSwitcherOpened | untested | |
| terminalActivity | missing | |
| terminalCompletionResults | missing | |
| terminalOptions | missing | |
| toggleCommandBar | untested | |
| toggleFindBar | untested | |
| toggleNewTab | untested | |
| toolbarVisibilityChanged | untested | |
| trackersBlockedChanged | missing | |
| updateReady | missing | |
| updaterStatus | untested | |
| urlCopied | untested | |
| urlCopyFailed | untested | |
| wallpaperColorChanged | missing | waits for `Window::on_wallpaper(done)` |
| websiteDataLoaded | missing | |
| windowChromeStateChanged | missing | waits for `Window::show_controls(bool)` |
| windowFocusChanged | untested | |
| windowFullscreenChanged | untested | |
| zoomChanged | untested | |
| zoomLevelsLoaded | untested | |

## Shortcuts

| Name | State | Proof |
| --- | --- | --- |
| app.settings: Lilo, Settings... | untested | |
| app.hide: Lilo, Hide Lilo | untested | |
| app.hideOthers: Lilo, Hide Others | untested | |
| app.quit: Lilo, Quit Lilo | untested | |
| tab.new: File, New Tab | untested | |
| window.new: File, New Window | done | crates/lilo-app/tests/restore/checkpoint/snapshot/windows.rs |
| littleWindow.new: File, New Little Window | done | crates/lilo-app/src/menus/tests.rs |
| space.newPrivate: File, New Private Space | untested | |
| terminal.newTab: File, New Terminal Tab | missing | |
| terminal.newBeside: File, New Terminal Beside | missing | |
| terminal.newBelow: File, New Terminal Below | missing | |
| agents.ask: File, Ask an Agent | missing | |
| location.open: File, Open Location... | done | crates/lilo-app/tests/support/focus.rs |
| file.open: File, Open File... | untested | |
| page.openAsTab: File, Open as Tab | untested | |
| tab.close: File, Close Tab | done | crates/lilo-app/src/menus/tests.rs |
| tab.closeOthers: File, Close Other Tabs | done | crates/lilo-app/tests/support/menus.rs |
| window.close: File, Close Window | done | crates/lilo-app/src/menus/tests.rs |
| page.save: File, Save Page As... | missing | waits for `ViewHandle::save_page(path, format)` |
| page.share: File, Share... | missing | waits for `Window::share(url, title, rect)` |
| page.qrCode: File, Create QR Code... | missing | waits for `Dialog::image(title, png)` |
| capture.area: File, Capture Selected Area | missing | waits for `HostEvent::snapshot`: the image `ViewHandle::snapshot` asks for, with a rect or the full page |
| capture.visible: File, Capture Visible Area | missing | waits for `HostEvent::snapshot`: the image `ViewHandle::snapshot` asks for, with a rect or the full page |
| capture.fullPage: File, Capture Full Page | missing | waits for `HostEvent::snapshot`: the image `ViewHandle::snapshot` asks for, with a rect or the full page |
| page.print: File, Print... | missing | waits for `ViewHandle::print()` |
| edit.undo: Edit, Undo | untested | |
| edit.redo: Edit, Redo | untested | |
| edit.cut: Edit, Cut | untested | |
| edit.copy: Edit, Copy | untested | |
| page.copyURL: Edit, Copy Page URL | untested | |
| page.copyMarkdown: Edit, Copy Page Link as Markdown | untested | |
| edit.paste: Edit, Paste | untested | |
| edit.pasteMatchStyle: Edit, Paste and Match Style | untested | |
| edit.selectAll: Edit, Select All | untested | |
| find.show: Edit, Find... | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| find.next: Edit, Find Next | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| find.previous: Edit, Find Previous | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| find.useSelection: Edit, Use Selection for Find | missing | |
| spelling.check: Edit, Check Document Now | missing | |
| sidebar.toggle: View, Toggle Sidebar | done | crates/lilo-app/tests/support/menus.rs |
| toolbar.toggle: View, Toggle Toolbar | done | crates/lilo-app/tests/support/menus.rs |
| tabs.positionLeft: View, Move Tabs to the Left | untested | |
| tabs.positionRight: View, Move Tabs to the Right | untested | |
| tabs.positionTop: View, Move Tabs to the Top | untested | |
| tabs.positionBottom: View, Move Tabs to the Bottom | untested | |
| window.fullScreen: View, Enter Full Screen | untested | |
| page.reload: View, Reload Page | untested | |
| page.reloadFromOrigin: View, Reload Without Cache | done | crates/lilo-app/tests/support/menus.rs |
| page.stop: View, Stop | done | crates/lilo-app/tests/restore/checkpoint/navigation.rs |
| zoom.in: View, Zoom In | done | crates/lilo-app/tests/restore/checkpoint/snapshot/private.rs |
| zoom.out: View, Zoom Out | untested | |
| zoom.reset: View, Actual Size | done | crates/lilo-app/tests/restore/checkpoint/snapshot/private.rs |
| page.reader: View, Show Reader | missing | waits for `ViewHandle::evaluate(script, done)` in an isolated world |
| page.translate: View, Translate Page | missing | waits for `ViewHandle::evaluate(script, done)` and `translate(texts, from, to, done)` |
| terminal.showChanges: View, Show Changes | missing | |
| history.back: History, Back | done | crates/lilo-app/tests/restore/checkpoint.rs |
| history.forward: History, Forward | done | crates/lilo-app/tests/restore/checkpoint/navigation.rs |
| tab.reopenClosed: History, Reopen Last Closed Tab | done | crates/lilo-app/tests/support/menus.rs |
| history.archivedTabs: History, Archived Tabs... | untested | |
| history.show: History, Show All History... | untested | |
| history.clearBrowsingData: History, Clear Browsing Data... | done | crates/lilo-app/src/menus/tests.rs |
| space.next: Spaces, Next Space | done | crates/lilo-app/tests/support/menus.rs |
| space.previous: Spaces, Previous Space | done | crates/lilo-app/tests/support/menus.rs |
| space.new: Spaces, New Space... | untested | |
| space.edit: Spaces, Edit Space... | untested | |
| tab.previous: Tab, Show Previous Tab | done | crates/lilo-app/tests/support/menus.rs |
| tab.next: Tab, Show Next Tab | done | crates/lilo-app/tests/support/menus.rs |
| tab.recentNext: Tab, Switch to Recent Tab | done | crates/lilo-app/tests/support/menus.rs |
| tab.recentPrevious: Tab, Switch to Recent Tab Backwards | untested | |
| tab.duplicate: Tab, Duplicate Tab | done | crates/lilo-app/tests/restore/checkpoint/snapshot/saved.rs |
| tab.pin: Tab, Pin Tab | done | crates/lilo-app/tests/support/menus.rs |
| tab.bookmark: Tab, Bookmark This Page | done | crates/lilo-app/tests/support/menus.rs |
| tab.moveToNewWindow: Tab, Move to New Window | untested | |
| split.new: Tab, New Split View | done | crates/lilo-core/tests/split.rs |
| split.close: Tab, Separate Split View | done | crates/lilo-app/tests/support/split.rs |
| split.closePane: Tab, Close Split Pane | untested | |
| split.maximizePane: Tab, Maximize Split Pane | done | crates/lilo-app/tests/support/split.rs |
| split.movePaneLeft: Tab, Move Pane Left | done | crates/lilo-core/tests/split/moves.rs |
| split.movePaneRight: Tab, Move Pane Right | done | crates/lilo-core/tests/split/moves.rs |
| split.movePaneUp: Tab, Move Pane Up | done | crates/lilo-core/tests/split/moves.rs |
| split.movePaneDown: Tab, Move Pane Down | done | crates/lilo-core/tests/split/moves.rs |
| tab.mute: Tab, Mute Tab | done | crates/lilo-app/tests/support/menus.rs |
| tab.clearUnpinned: Tab, Clear Unpinned Tabs | done | crates/lilo-app/tests/restore/checkpoint/snapshot/batch.rs |
| devtools.inspector: Develop, Show Web Inspector | missing | waits for `ViewHandle::show_devtools(panel)` |
| devtools.inspectElement: Develop, Inspect Element | missing | waits for `ViewHandle::show_devtools(panel)` |
| devtools.console: Develop, Show Console | missing | waits for `ViewHandle::show_devtools(panel)` |
| devtools.responsiveDesign: Develop, Enter Responsive Design Mode | missing | waits for `ViewHandle::emulate(size, scale)` on an embedded view |
| page.viewSource: Develop, View Page Source | missing | waits for `ViewHandle::source(done)` |
| devtools.sources: Develop, Show Sources | missing | waits for `ViewHandle::show_devtools(panel)` |
| app.processManager: Develop, Process Manager | done | crates/lilo-app/src/menus/tests.rs |
| window.minimize: Window, Minimize | untested | |
| window.zoom: Window, Zoom | untested | |
| terminal.nextWaiting: Window, Show Next Waiting Terminal | missing | |
| downloads.show: Window, Downloads | untested | |
| help.shortcuts: Help, Keyboard Shortcuts | untested | |
| space.select1 to space.select9: Spaces | done | crates/lilo-app/src/menus/tests.rs |
| tab.select1 to tab.select9: Tab, the ninth is the last tab | done | crates/lilo-app/tests/support/menus.rs |
| presets lilo and arc, overrides, conflicts, System Settings shortcuts | missing | |

## Menu bar

| Name | State | Proof |
| --- | --- | --- |
| About Lilo | untested | |
| Check for Updates... | missing | |
| Re-import from Lilo... | missing | |
| Settings... | untested | |
| Hide Lilo | untested | |
| Hide Others | untested | |
| Show All | untested | |
| Quit Lilo | untested | |
| New Tab | untested | |
| New Window | done | crates/lilo-app/tests/restore/checkpoint/snapshot/windows.rs |
| New Little Window | done | crates/lilo-app/src/menus/tests.rs |
| New Private Space | untested | |
| New Terminal Tab | missing | |
| New Terminal Beside | missing | |
| New Terminal Below | missing | |
| Ask an Agent | missing | |
| Open Location... | done | crates/lilo-app/tests/support/focus.rs |
| Open File... | untested | |
| Open as Tab | untested | |
| Close Tab | done | crates/lilo-app/src/menus/tests.rs |
| Close Other Tabs | done | crates/lilo-app/tests/support/menus.rs |
| Close Window | done | crates/lilo-app/src/menus/tests.rs |
| Save Page As... | missing | waits for `ViewHandle::save_page(path, format)` |
| Share... | missing | waits for `Window::share(url, title, rect)` |
| Create QR Code... | missing | waits for `Dialog::image(title, png)` |
| Selected Area | missing | waits for `HostEvent::snapshot`: the image `ViewHandle::snapshot` asks for, with a rect or the full page |
| Visible Area | missing | waits for `HostEvent::snapshot`: the image `ViewHandle::snapshot` asks for, with a rect or the full page |
| Full Page | missing | waits for `HostEvent::snapshot`: the image `ViewHandle::snapshot` asks for, with a rect or the full page |
| Print... | missing | waits for `ViewHandle::print()` |
| Undo | untested | |
| Redo | untested | |
| Cut | untested | |
| Copy | untested | |
| Copy Page URL | untested | |
| Copy Page Link as Markdown | untested | |
| Paste | untested | |
| Paste and Match Style | untested | |
| Delete | missing | |
| Select All | untested | |
| Find... | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| Find Next | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| Find Previous | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| Use Selection for Find | missing | |
| Show Spelling and Grammar | missing | |
| Check Document Now | missing | |
| Check Spelling While Typing | missing | |
| Check Grammar With Spelling | missing | |
| Correct Spelling Automatically | missing | |
| Show Substitutions | missing | |
| Smart Quotes | missing | |
| Smart Dashes | missing | |
| Text Replacement | missing | |
| Make Upper Case | missing | |
| Make Lower Case | missing | |
| Capitalize | missing | |
| Start Speaking | missing | |
| Stop Speaking | missing | |
| Hide Sidebar | done | crates/lilo-app/tests/support/menus.rs |
| Hide Toolbar | done | crates/lilo-app/tests/support/menus.rs |
| Enter Full Screen | untested | |
| Reload Page | untested | |
| Reload Without Cache | done | crates/lilo-app/tests/support/menus.rs |
| Stop | done | crates/lilo-app/tests/restore/checkpoint/navigation.rs |
| Zoom In | done | crates/lilo-app/tests/restore/checkpoint/snapshot/private.rs |
| Zoom Out | untested | |
| Actual Size | done | crates/lilo-app/tests/restore/checkpoint/snapshot/private.rs |
| Show Reader | missing | waits for `ViewHandle::evaluate(script, done)` in an isolated world |
| Translate Page | missing | waits for `ViewHandle::evaluate(script, done)` and `translate(texts, from, to, done)` |
| Show Changes | missing | |
| Back | done | crates/lilo-app/tests/restore/checkpoint.rs |
| Forward | done | crates/lilo-app/tests/restore/checkpoint/navigation.rs |
| Reopen Last Closed Tab | done | crates/lilo-app/tests/support/menus.rs |
| Archived Tabs... | untested | |
| Show All History... | untested | |
| Clear Browsing Data... | done | crates/lilo-app/src/menus/tests.rs |
| Next Space | done | crates/lilo-app/tests/support/menus.rs |
| Previous Space | done | crates/lilo-app/tests/support/menus.rs |
| New Space... | untested | |
| Edit Space... | untested | |
| Show Previous Tab | done | crates/lilo-app/tests/support/menus.rs |
| Show Next Tab | done | crates/lilo-app/tests/support/menus.rs |
| Duplicate Tab | done | crates/lilo-app/tests/restore/checkpoint/snapshot/saved.rs |
| Pin Tab | done | crates/lilo-app/tests/support/menus.rs |
| Bookmark This Page | done | crates/lilo-app/tests/support/menus.rs |
| Move to New Window | untested | |
| New Split View | done | crates/lilo-core/tests/split.rs |
| Separate Split View | done | crates/lilo-app/tests/support/split.rs |
| Close Split Pane | untested | |
| Maximize Split Pane | done | crates/lilo-app/tests/support/split.rs |
| Left | done | crates/lilo-core/tests/split/moves.rs |
| Right | done | crates/lilo-core/tests/split/moves.rs |
| Top | done | crates/lilo-core/tests/split/moves.rs |
| Bottom | done | crates/lilo-core/tests/split/moves.rs |
| Mute Tab | done | crates/lilo-app/tests/support/menus.rs |
| Keep Awake Until Done | missing | |
| Clear Unpinned Tabs | done | crates/lilo-app/tests/restore/checkpoint/snapshot/batch.rs |
| Show Web Inspector | missing | waits for `ViewHandle::show_devtools(panel)` |
| Inspect Element | missing | waits for `ViewHandle::show_devtools(panel)` |
| Show Console | missing | waits for `ViewHandle::show_devtools(panel)` |
| View Page Source | missing | waits for `ViewHandle::source(done)` |
| Show Sources | missing | waits for `ViewHandle::show_devtools(panel)` |
| Enter Responsive Design Mode | missing | waits for `ViewHandle::emulate(size, scale)` on an embedded view |
| Toggle Page Profiling | missing | waits for `ViewHandle::show_devtools(panel)` |
| Process Manager | done | crates/lilo-app/src/menus/tests.rs |
| Load Unpacked Extension... | untested | |
| Design System | done | crates/lilo-app/src/menus/tests.rs |
| Minimize | untested | |
| Zoom | untested | |
| Show Next Waiting Terminal | missing | |
| Downloads | untested | |
| Bring All to Front | untested | |
| Lilo Help | untested | |
| What's New | done | crates/lilo-app/src/menus/tests.rs |
| Keyboard Shortcuts | untested | |
| Replay Onboarding | done | crates/lilo-app/src/menus/tests.rs |
| Diagnostics | done | crates/lilo-app/src/menus/tests.rs |
| Record Performance Session | missing | |
| Report an Issue... | done | crates/lilo-app/src/diagnostics.rs |
| Report a Broken Page... | done | crates/lilo-app/src/diagnostics.rs |
| No History | missing | |
| Add Extension... | done | crates/lilo-app/tests/support/addons/commands.rs |
| Open Popup | untested | |
| Manage Extensions | done | crates/lilo-app/tests/support/addons/commands.rs |
| Check for Extension Updates | missing | |
| Import and Relaunch | missing | |
| Cancel | missing | |

## Menus of AgentBackgroundHost.swift

| Name | State | Proof |
| --- | --- | --- |
| Open for agents | missing | |
| Show Lilo | missing | |
| Quit Lilo | missing | |

## Menus of AppDelegate.swift

| Name | State | Proof |
| --- | --- | --- |
| New Window | missing | waits for `WindowApp::on_dock_menu(fill)` |
| Quit | missing | |
| Cancel | missing | |

## Menus of KeepAwakeStatusItem.swift

| Name | State | Proof |
| --- | --- | --- |
| Let sleep | missing | |

## Menus of StitchTabHost+Extensions.swift

| Name | State | Proof |
| --- | --- | --- |
| Remove | untested | |
| Cancel | untested | |

## Menus of TerminalView+Input.swift

| Name | State | Proof |
| --- | --- | --- |
| Paste | missing | |
| Cancel | missing | |
| Copy | missing | |
| Select All | missing | |
| Clear Screen | missing | |

## Menus of MainWindowController+ContextMenus.swift

| Name | State | Proof |
| --- | --- | --- |
| Move to Folder | done | crates/lilo-app/tests/support/menus.rs |
| Move to Space | done | crates/lilo-app/tests/support/menus.rs |
| Move Tabs to Space | untested | |
| Open | untested | |
| Open in New Tab | untested | |
| Delete | untested | |
| Cancel | untested | |
| Move Stack to Space | untested | |
| Never Stack | untested | |
| Tab Position | done | crates/lilo-app/tests/support/menus.rs |
| Close | missing | |

## Features

| Name | State | Proof |
| --- | --- | --- |
| Tabs, Spaces, profiles, private Spaces, session restore | missing | |
| Sidebar with tab folders nested up to five levels, pinning, drag-to-reorder, auto-archive of idle unpinned tabs, and tab sound and capture shown on the favicon | untested | |
| An option to hide the address bar, or only its toolbar apart from the tabs | missing | |
| A history page with a per-visit journal, a day's visits folded by site | missing | |
| A profiles page in Settings and a New Space panel (name, icon, color, profile) | missing | |
| Peek (a link from a pinned tab, or a Shift-click, opens over the page) and page popups in a window of their own | missing | |
| Little window with a global shortcut, and link rules that send links from other apps to a Space or a Little window | missing | written but the shortcut, which waits for `WindowApp::on_hot_key(shortcut, run)` |
| Import from Arc, Chromium browsers, Firefox, Zen and Safari: bookmarks, tabs and Spaces, history, cookies, extensions | missing | |
| Fully custom keyboard shortcuts, with the Lilo and Arc presets, and a `Ctrl+Tab` switcher in recent order | untested | |
| Onboarding with browser import and password manager install | missing | |
| Chrome MV3 extensions (WKWebExtension + Gap APIs) with native Web Store install, optional permissions granted at Lilo's prompt, and an Extensions popover to pin, manage and add them | missing | |
| Content blocking (EasyList/EasyPrivacy/uBO lists, cosmetic and procedural filtering, scriptlets), paused per site on every layer | missing | |
| Command palette with ranking and ghost completion | missing | |
| Reader mode, screenshots (a floating capture card and a markup editor), media controls in the sidebar | missing | |
| Tab lifecycle and memory management, process manager and diagnostics | missing | the memory and CPU of the process manager wait for `process_usage(pid)` |
| Downloads (speed/ETA, quarantine, notifications), find in page, share menu, QR codes | missing | |
| Privacy controls (GPC, HTTPS-Only, clear browsing data, website data manager) | missing | |
| Terminal tabs (libghostty-vt core, native Metal renderer, zsh shell integration), a Changes view of the working tree's diff, and keep-awake while a command runs | missing | |
| Split view, page translation | missing | |
| Tab sharing in screen-share calls (`getDisplayMedia`): a picker with previews, suggestions and folders, and switching the shared tab without a cut from the call card | missing | |
| Multiple windows over shared Spaces, with per-window selection and windows restored on relaunch | done | crates/lilo-app/tests/restore/checkpoint/snapshot/windows.rs |
| Accessibility: VoiceOver in the Changes view, the terminal and the other native views, full keyboard reach, Reduce motion and Increase contrast | missing | |
| Localization in 15 languages: English, French, Spanish, German, Italian, Dutch, Polish, Turkish, Ukrainian, Russian, Brazilian Portuguese, Japanese, Korean, Simplified and Traditional Chinese | missing | |
| Signed, notarized DMG built by CI from a tag, a Homebrew cask, and signed updates through Sparkle, with the release highlights shown after an update | missing | |
| AppleScript dictionary, Shortcuts actions and a Focus filter, bookmarks in Spotlight, Screen Time | missing | designed in NOTES.md |
| Opt-in AI agent control over local MCP, with Claude in Chrome's tool set (no AI built in): an Agents Space, agent icons in the bottom bar, agent pages in Lilo violet with a mascot cursor, and an approval gate for consequential actions | missing | |
| Opt-in conversations with your own agents over the Agent Client Protocol (Claude Agent, Codex, Gemini CLI, Copilot...), with your subscriptions: `⇧⌘A` from any page, conversations as sidebar rows with the pages the agent opens, answers from the sidebar, checkpoints and worktrees | missing | |
