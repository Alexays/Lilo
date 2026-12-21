# Parity

What lilo-app has to do before it replaces the Swift app. `crates/lilo-app/tests/parity.rs` checks the commands and events against the interface and the sources.

States: `done` names the test that covers it, `untested` is written without one, `missing` is not written, `dropped` was given up with the maintainer's agreement.

## Commands

| Name | State | Proof |
| --- | --- | --- |
| acceptExtensionHostAccessRequest | missing | |
| agentControlResponse | missing | |
| allowCertificateException | missing | |
| allowPopups | missing | |
| answerConversation | missing | |
| answerConversationQuestion | missing | |
| answerConversationSignIn | missing | |
| answerTerminal | missing | |
| applyShortcutPreset | missing | |
| authenticateConversation | missing | |
| beginTabFolderLockSetup | missing | |
| bookmarkTab | done | crates/lilo-app/tests/restore/checkpoint/snapshot/panes/removal.rs |
| cancelConversation | missing | |
| cancelDownload | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads/cancel.rs |
| cancelExtensionDebugging | missing | |
| changeTabFolderPassword | missing | |
| checkAgent | missing | |
| checkExtensionUpdates | missing | |
| checkForUpdates | missing | |
| chooseConversationProject | missing | |
| chooseDownloadsFolder | untested | |
| chromeVisualReady | done | crates/lilo-app/tests/support/editor.rs |
| claimTab | done | crates/lilo-app/tests/restore/checkpoint/snapshot/windows.rs |
| clearArchivedTabs | done | crates/lilo-app/tests/restore/checkpoint/snapshot/batch.rs |
| clearBrowsingData | missing | |
| clearExtensionDiagnostics | missing | |
| clearUnpinnedTabs | done | crates/lilo-app/tests/restore/checkpoint/snapshot/batch.rs |
| closeExtensionSurface | done | crates/lilo-app/tests/support/addons/relaunch.rs |
| closeHistoryPage | untested | |
| closeImport | missing | |
| closePeek | done | crates/lilo-app/tests/support/peek.rs |
| closeProcessTab | missing | |
| closeSplitView | done | crates/lilo-core/tests/split.rs |
| closeTab | done | crates/lilo-app/tests/restore/checkpoint.rs |
| closeTabs | done | crates/lilo-app/tests/restore/checkpoint/snapshot/batch.rs |
| commitSidebarDrop | done | crates/lilo-app/tests/restore/checkpoint/snapshot/panes/removal.rs |
| completeOnboarding | missing | |
| connectAgentClient | missing | |
| controlMedia | missing | |
| copyAgentClientEntry | missing | |
| copyDiagnosticsReport | missing | |
| copyExtensionDiagnostics | missing | |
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
| disableExtension | missing | |
| dismissDefaultBrowserInvite | missing | |
| dismissFind | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| dismissMeeting | missing | |
| dismissUpdate | missing | |
| dismissWhatsNew | missing | |
| duplicateActiveTab | done | crates/lilo-app/tests/restore/checkpoint/snapshot/saved.rs |
| editCapture | missing | |
| enableExtension | missing | |
| eraseDownload | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads.rs |
| extensionPermissionResponse | missing | |
| findInPage | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| findNext | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| findPrevious | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| focusExtensionSurface | untested | |
| focusPage | untested | |
| focusPeek | untested | |
| focusProcessTab | missing | |
| forceLifecycleTrim | missing | |
| forgetDeviceSetup | missing | |
| getAgentActionLog | missing | |
| getAgentActivity | missing | |
| getAgentClients | missing | |
| getAppIcons | missing | |
| getAppNames | missing | |
| getBrowsingDataSizes | missing | |
| getContentBlockerStatus | missing | |
| getDefaultBrowserStatus | missing | |
| getDeviceSetup | missing | |
| getExtensionDebuggers | missing | |
| getExtensionDiagnostics | missing | |
| getKeepAwakeState | missing | |
| getMediaActivity | missing | |
| getOnboardingState | missing | |
| getPageMetrics | missing | |
| getProcessSnapshot | missing | |
| getProfileExtensions | missing | |
| getProfileStats | done | crates/lilo-app/tests/restore/stats.rs |
| getRecentHistory | untested | |
| getRunningApps | missing | |
| getSettings | untested | |
| getShortcuts | missing | |
| getSitePermissions | done | crates/lilo-app/tests/restore/checkpoint/snapshot/permissions.rs |
| getStartupMetrics | missing | |
| getTerminalOptions | missing | |
| getUpdaterStatus | missing | |
| getWebsiteData | missing | |
| getZoomLevels | untested | |
| goBack | done | crates/lilo-app/tests/restore/checkpoint.rs |
| goForward | done | crates/lilo-app/tests/restore/checkpoint/navigation.rs |
| hideTabGlance | done | crates/lilo-app/tests/support/glance.rs |
| importTerminalTheme | missing | |
| initialStateApplied | missing | |
| installExtension | missing | |
| installUpdate | missing | |
| joinMeeting | missing | |
| littleClose | missing | |
| littleCopyLink | missing | |
| littleOpenInSpace | missing | |
| littleReady | missing | |
| loadAgentCatalog | missing | |
| loadArchivedTabs | done | crates/lilo-app/tests/restore/checkpoint/snapshot/batch.rs |
| loadBypassingContentBlocker | missing | |
| loadConversationCommands | missing | |
| loadConversations | missing | |
| loadHistoryDiff | untested | |
| loadHistoryPage | untested | |
| loadUnpackedExtension | untested | |
| lockTabFolder | missing | |
| maximizeWindow | missing | |
| moveFolderToSpace | untested | |
| moveSpace | done | crates/lilo-core/tests/home_folder.rs |
| moveTabToNewWindow | done | crates/lilo-app/tests/restore/checkpoint/snapshot/windows.rs |
| moveTabToSpace | done | crates/lilo-app/tests/restore/checkpoint/snapshot/profiles.rs |
| muteTab | missing | |
| navigate | done | crates/lilo-app/tests/restore/checkpoint/snapshot/private.rs |
| newSplitView | done | crates/lilo-core/tests/split.rs |
| newTerminal | missing | |
| omniboxDeleteSuggestion | missing | |
| omniboxInputCancelled | missing | |
| omniboxInputChanged | missing | |
| omniboxInputEntered | missing | |
| omniboxInputStarted | missing | |
| openAgentActionLog | missing | |
| openConversationChanges | missing | |
| openConversationFile | missing | |
| openConversationSignInTerminal | missing | |
| openDownload | missing | |
| openDroppedLinks | done | crates/lilo-app/tests/restore/checkpoint/snapshot/saved/links.rs |
| openExtensionPopup | done | crates/lilo-app/tests/support/addons.rs |
| openFullDiskAccessSettings | missing | |
| openHistoryInNewTab | done | crates/lilo-app/tests/support/history.rs |
| openLoginItemsSettings | missing | |
| openPasswordsApp | missing | |
| openPeek | done | crates/lilo-app/tests/support/peek.rs |
| pageShellChanged | done | crates/lilo-app/tests/support/peek.rs |
| pauseDownload | missing | |
| peekURL | done | crates/lilo-app/tests/restore/checkpoint/snapshot/private.rs |
| permissionResponse | done | crates/lilo-app/tests/restore/checkpoint/snapshot/permissions.rs |
| preloadTopHit | missing | |
| prepareSpaceSwitch | missing | |
| previewAgentClient | missing | |
| previewConversationArtifact | missing | |
| quickLookDownload | missing | |
| ready | missing | |
| recordShortcut | missing | |
| releaseCapture | missing | |
| reload | untested | |
| reloadExtension | missing | |
| reloadProcessTab | missing | |
| removeAgentClient | missing | |
| removeDownloadFile | missing | |
| removeTabFolderLock | missing | |
| removeWebsiteData | missing | |
| renameTab | untested | |
| reportChromeError | missing | |
| reportUnresponsivePage | missing | |
| requestBrowserStateSync | missing | |
| requestDownloadsSnapshot | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads.rs |
| requestTabPreview | missing | |
| requestWhatsNew | missing | |
| resetShortcut | missing | |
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
| runImport | missing | |
| runInTerminal | missing | |
| sampleScreenColor | missing | |
| savePageAs | missing | |
| scanImportSources | missing | |
| screenshot.cancel | missing | |
| screenshot.copy | missing | |
| screenshot.saveAs | missing | |
| screenshot.saveDefault | missing | |
| screenshotPage | missing | |
| searchConversationFiles | missing | |
| searchHistory | untested | |
| searchSuggestions | missing | |
| sendConversationPrompt | missing | |
| setAgentClientPermission | missing | |
| setAutomaticUpdates | missing | |
| setControlTabOrder | missing | |
| setConversationConfig | missing | |
| setConversationMode | missing | |
| setDefaultBrowser | missing | |
| setExtensionCommandShortcut | missing | |
| setExtensionPrivateAccess | missing | |
| setExtensionSiteAccess | missing | |
| setExtensionUserScripts | missing | |
| setOnboardingStep | missing | |
| setResponsiveMode | missing | |
| setSetting | done | crates/lilo-core/tests/layout.rs |
| setShortcut | missing | |
| setSidebarCollapseLocked | missing | |
| setSidebarRail | untested | |
| setSitePermission | done | crates/lilo-app/tests/restore/checkpoint/snapshot/permissions/private.rs |
| setTabFolderBiometrics | missing | |
| setTabFolderCollapsed | untested | |
| setTabFolderLock | missing | |
| setTabHomeURL | done | crates/lilo-app/tests/restore/checkpoint/snapshot/saved.rs |
| setWallpaperColorWatch | missing | |
| shareTabInstead | missing | |
| showBackHistoryMenu | untested | |
| showCachedCopy | missing | |
| showChanges | missing | |
| showConversation | missing | |
| showDownloadContextMenu | missing | |
| showDownloadInFinder | missing | |
| showDownloadsFolder | missing | |
| showExtensionContextMenu | missing | |
| showFindBar | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| showFolderContextMenu | missing | |
| showForwardHistoryMenu | untested | |
| showHistoryRowMenu | missing | |
| showNextWaitingTerminal | missing | |
| showSidebarContextMenu | missing | |
| showTabContextMenu | missing | |
| showTabGlance | done | crates/lilo-app/tests/support/glance.rs |
| showTabListMenu | missing | |
| showTabSecurityInfo | missing | |
| showTabStackContextMenu | missing | |
| sidebarOverlayChanged | missing | |
| sidebarResized | untested | |
| signInAgent | missing | |
| sleepHiddenTabs | missing | |
| splitTab | done | crates/lilo-app/tests/restore/checkpoint/snapshot/panes/removal.rs |
| splitURL | done | crates/lilo-app/tests/support/split.rs |
| startConversation | missing | |
| startDownloadDrag | missing | |
| startupMark | missing | |
| startWindowDrag | missing | |
| stopLoading | done | crates/lilo-app/tests/restore/checkpoint/navigation.rs |
| stopTabShare | missing | |
| switchConversationAgent | missing | |
| switchSpace | done | crates/lilo-app/tests/restore/checkpoint/snapshot/private.rs |
| switchTab | done | crates/lilo-app/tests/restore/checkpoint.rs |
| switchToRecentTab | done | crates/lilo-app/tests/restore/checkpoint/snapshot/transfer.rs |
| tabShare.resolve | missing | |
| terminalCompletions | missing | |
| terminateProcess | missing | |
| toggleBlockerAllowlist | missing | |
| togglePerfRecording | missing | |
| togglePinActiveTab | done | crates/lilo-app/tests/restore/checkpoint/snapshot/saved.rs |
| toggleReader | missing | |
| toggleSidebar | untested | |
| traceSpaceDnd | missing | |
| traceSpaceSwipe | missing | |
| translatePage | missing | |
| unbookmarkTab | done | crates/lilo-app/tests/restore/checkpoint/snapshot/panes/removal.rs |
| undoConversationFile | missing | |
| uninstallExtension | missing | |
| unlockDeveloperTools | missing | |
| unlockTabFolder | missing | |
| unmuteTab | missing | |
| unpinTab | untested | |
| unsplitTab | done | crates/lilo-core/tests/split.rs |
| updateExtension | missing | |
| updateFilterLists | missing | |
| updateProfile | untested | |
| updateSpace | done | crates/lilo-app/tests/restore/checkpoint/snapshot/profiles.rs |
| updateTabFolder | untested | |
| viewPageSource | missing | |
| whatsNewPresented | missing | |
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
| appIconsLoaded | missing | |
| appNames | missing | |
| archivedTabs | done | crates/lilo-app/tests/restore/checkpoint/snapshot/batch.rs |
| beginFolderLockSetup | missing | |
| beginFolderUnlock | missing | |
| beginTabEdit | missing | |
| blockerAllowlistChanged | missing | |
| browserStateChanged | done | crates/lilo-app/tests/restore/checkpoint/snapshot/transfer/recent.rs |
| browserStatePatch | done | crates/lilo-app/tests/restore/checkpoint/navigation.rs |
| browsingDataSizesLoaded | missing | |
| cancelDrag | missing | |
| captureCopied | missing | |
| closeCommandBarAfterNavigation | missing | |
| closePageShell | untested | |
| commandKeyChanged | missing | |
| confirmFolderRemoval | done | crates/lilo-app/tests/restore/checkpoint/snapshot/folder.rs |
| contentBlockerStatus | missing | |
| contentPlaceholder | done | crates/lilo-app/tests/restore/checkpoint/snapshot/windows.rs |
| conversationFiles | missing | |
| conversationOpened | missing | |
| conversationProjectChosen | missing | |
| conversationsChanged | missing | |
| conversationUpdate | missing | |
| crashRecoveryDetected | missing | |
| defaultBrowserStatusLoaded | missing | |
| deviceSetupLoaded | missing | |
| downloadErased | untested | |
| downloadMenuAction | missing | |
| downloadsSnapshot | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads.rs |
| downloadUpdated | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads.rs |
| editTabFolder | missing | |
| extensionActionCompleted | missing | |
| extensionDebuggers | missing | |
| extensionDiagnosticsLoaded | missing | |
| extensionMenuAction | missing | |
| extensionPermissionRequested | missing | |
| extensionsChanged | untested | |
| extensionSurfaceChanged | untested | |
| findInPageResult | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| findPageCommitted | untested | |
| findStep | untested | |
| folderPasswordRejected | missing | |
| folderUnlockFailed | missing | |
| historyChanged | untested | |
| historyDiff | untested | |
| historyPage | untested | |
| historyResults | untested | |
| historyRowMenuAction | missing | |
| hoveredLinkChanged | missing | |
| importFinished | missing | |
| importProgress | missing | |
| importSourcesLoaded | missing | |
| initialState | done | crates/lilo-core/tests/layout.rs |
| keepAwakeChanged | missing | |
| littleState | missing | |
| mediaActivity | missing | |
| meetingChanged | missing | |
| omniboxSuggestions | missing | |
| onboardingState | missing | |
| openAddSpaceEditor | missing | |
| openAskBar | missing | |
| openClearBrowsingData | missing | |
| openCommandBar | untested | |
| openConversationCard | missing | |
| openDesignSystem | missing | |
| openDiagnostics | missing | |
| openDownloads | missing | |
| openExtensions | missing | |
| openHistory | missing | |
| openProcessManager | missing | |
| openSettings | done | crates/lilo-app/tests/support/editor.rs |
| openShortcuts | missing | |
| openSpaceEditor | missing | |
| openWhatsNew | missing | |
| pageMetricsLoaded | missing | |
| pageResponsivenessChanged | missing | |
| peekChanged | untested | |
| perfRecordingChanged | missing | |
| permissionRequest | done | crates/lilo-app/tests/restore/checkpoint/snapshot/permissions.rs |
| permissionRequestClosed | done | crates/lilo-app/tests/restore/checkpoint/snapshot/permissions.rs |
| powerModeChanged | missing | |
| processManagerActionCompleted | missing | |
| processSnapshotUpdated | missing | |
| profileActivated | missing | |
| profileCreated | untested | |
| profileDeleted | done | crates/lilo-core/tests/home_folder.rs |
| profileExtensionsLoaded | missing | |
| profileStats | done | crates/lilo-app/tests/restore/stats.rs |
| profileUpdated | untested | |
| reduceTransparencyChanged | missing | |
| responsiveModeChanged | missing | |
| runningApps | missing | |
| screenColorSampled | missing | |
| screenshotCaptured | missing | |
| screenshotCapturing | missing | |
| screenshotError | missing | |
| screenshotSaved | missing | |
| searchSuggestions | missing | |
| sessionRestoreDegraded | missing | |
| settingsActionCompleted | missing | |
| settingsLoaded | untested | |
| shortcutConflict | missing | |
| shortcutKeys | missing | |
| shortcutsLoaded | missing | |
| sidebarVisibilityChanged | untested | |
| sitePermissionsLoaded | untested | |
| spaceCreated | untested | |
| spaceDeleted | untested | |
| spacesReordered | done | crates/lilo-core/tests/space_order.rs |
| spaceUpdated | done | crates/lilo-app/tests/support/editor.rs |
| splitPaneDrag | missing | |
| startOnboarding | missing | |
| startupMetricsLoaded | missing | |
| storesSaved | missing | |
| tabClosedUndoable | done | crates/lilo-app/tests/restore/checkpoint/snapshot/batch.rs |
| tabGlanceEnded | untested | |
| tabGlancePointer | missing | |
| tabLayoutChanged | done | crates/lilo-core/tests/layout.rs |
| tabListMenuAction | missing | |
| tabMemoryUpdated | missing | |
| tabPreviewReady | missing | |
| tabSharePickerDismissed | missing | |
| tabSharePickerRequested | missing | |
| tabSwitcherClosed | missing | |
| tabSwitcherMoved | missing | |
| tabSwitcherOpened | missing | |
| terminalActivity | missing | |
| terminalCompletionResults | missing | |
| terminalOptions | missing | |
| toggleCommandBar | untested | |
| toggleFindBar | untested | |
| toggleNewTab | missing | |
| toolbarVisibilityChanged | missing | |
| trackersBlockedChanged | missing | |
| updateReady | missing | |
| updaterStatus | missing | |
| urlCopied | untested | |
| urlCopyFailed | untested | |
| wallpaperColorChanged | missing | |
| websiteDataLoaded | missing | |
| windowChromeStateChanged | missing | |
| windowFocusChanged | untested | |
| windowFullscreenChanged | untested | |
| zoomChanged | untested | |
| zoomLevelsLoaded | untested | |

## Shortcuts

| Name | State | Proof |
| --- | --- | --- |
| app.settings: Lilo, Settings... | missing | |
| app.hide: Lilo, Hide Lilo | missing | |
| app.hideOthers: Lilo, Hide Others | missing | |
| app.quit: Lilo, Quit Lilo | missing | |
| tab.new: File, New Tab | missing | |
| window.new: File, New Window | done | crates/lilo-app/tests/restore/checkpoint/snapshot/windows.rs |
| littleWindow.new: File, New Little Window | missing | |
| space.newPrivate: File, New Private Space | missing | |
| terminal.newTab: File, New Terminal Tab | missing | |
| terminal.newBeside: File, New Terminal Beside | missing | |
| terminal.newBelow: File, New Terminal Below | missing | |
| agents.ask: File, Ask an Agent | missing | |
| location.open: File, Open Location... | missing | |
| file.open: File, Open File... | missing | |
| page.openAsTab: File, Open as Tab | missing | |
| tab.close: File, Close Tab | done | crates/lilo-app/src/menus/tests.rs |
| tab.closeOthers: File, Close Other Tabs | missing | |
| window.close: File, Close Window | done | crates/lilo-app/src/menus/tests.rs |
| page.save: File, Save Page As... | missing | |
| page.share: File, Share... | missing | |
| page.qrCode: File, Create QR Code... | missing | |
| capture.area: File, Capture Selected Area | missing | |
| capture.visible: File, Capture Visible Area | missing | |
| capture.fullPage: File, Capture Full Page | missing | |
| page.print: File, Print... | missing | |
| edit.undo: Edit, Undo | missing | |
| edit.redo: Edit, Redo | missing | |
| edit.cut: Edit, Cut | missing | |
| edit.copy: Edit, Copy | missing | |
| page.copyURL: Edit, Copy Page URL | missing | |
| page.copyMarkdown: Edit, Copy Page Link as Markdown | missing | |
| edit.paste: Edit, Paste | missing | |
| edit.pasteMatchStyle: Edit, Paste and Match Style | missing | |
| edit.selectAll: Edit, Select All | missing | |
| find.show: Edit, Find... | missing | |
| find.next: Edit, Find Next | missing | |
| find.previous: Edit, Find Previous | missing | |
| find.useSelection: Edit, Use Selection for Find | missing | |
| spelling.check: Edit, Check Document Now | missing | |
| sidebar.toggle: View, Toggle Sidebar | missing | |
| toolbar.toggle: View, Toggle Toolbar | missing | |
| tabs.positionLeft: View, Move Tabs to the Left | missing | |
| tabs.positionRight: View, Move Tabs to the Right | missing | |
| tabs.positionTop: View, Move Tabs to the Top | missing | |
| tabs.positionBottom: View, Move Tabs to the Bottom | missing | |
| window.fullScreen: View, Enter Full Screen | missing | |
| page.reload: View, Reload Page | missing | |
| page.reloadFromOrigin: View, Reload Without Cache | missing | |
| page.stop: View, Stop | missing | |
| zoom.in: View, Zoom In | missing | |
| zoom.out: View, Zoom Out | missing | |
| zoom.reset: View, Actual Size | missing | |
| page.reader: View, Show Reader | missing | |
| page.translate: View, Translate Page | missing | |
| terminal.showChanges: View, Show Changes | missing | |
| history.back: History, Back | missing | |
| history.forward: History, Forward | missing | |
| tab.reopenClosed: History, Reopen Last Closed Tab | missing | |
| history.archivedTabs: History, Archived Tabs... | missing | |
| history.show: History, Show All History... | missing | |
| history.clearBrowsingData: History, Clear Browsing Data... | missing | |
| space.next: Spaces, Next Space | missing | |
| space.previous: Spaces, Previous Space | missing | |
| space.new: Spaces, New Space... | missing | |
| space.edit: Spaces, Edit Space... | missing | |
| tab.previous: Tab, Show Previous Tab | missing | |
| tab.next: Tab, Show Next Tab | missing | |
| tab.recentNext: Tab, Switch to Recent Tab | missing | |
| tab.recentPrevious: Tab, Switch to Recent Tab Backwards | missing | |
| tab.duplicate: Tab, Duplicate Tab | missing | |
| tab.pin: Tab, Pin Tab | missing | |
| tab.bookmark: Tab, Bookmark This Page | missing | |
| tab.moveToNewWindow: Tab, Move to New Window | missing | |
| split.new: Tab, New Split View | missing | |
| split.close: Tab, Separate Split View | missing | |
| split.closePane: Tab, Close Split Pane | missing | |
| split.maximizePane: Tab, Maximize Split Pane | missing | |
| split.movePaneLeft: Tab, Move Pane Left | missing | |
| split.movePaneRight: Tab, Move Pane Right | missing | |
| split.movePaneUp: Tab, Move Pane Up | missing | |
| split.movePaneDown: Tab, Move Pane Down | missing | |
| tab.mute: Tab, Mute Tab | missing | |
| tab.clearUnpinned: Tab, Clear Unpinned Tabs | missing | |
| devtools.inspector: Develop, Show Web Inspector | missing | |
| devtools.inspectElement: Develop, Inspect Element | missing | |
| devtools.console: Develop, Show Console | missing | |
| devtools.responsiveDesign: Develop, Enter Responsive Design Mode | missing | |
| page.viewSource: Develop, View Page Source | missing | |
| devtools.sources: Develop, Show Sources | missing | |
| app.processManager: Develop, Process Manager | missing | |
| window.minimize: Window, Minimize | missing | |
| window.zoom: Window, Zoom | missing | |
| terminal.nextWaiting: Window, Show Next Waiting Terminal | missing | |
| downloads.show: Window, Downloads | missing | |
| help.shortcuts: Help, Keyboard Shortcuts | missing | |
| space.select1 to space.select9: Spaces | missing | |
| tab.select1 to tab.select9: Tab, the ninth is the last tab | missing | |
| presets lilo and arc, overrides, conflicts, System Settings shortcuts | missing | |

## Menu bar

| Name | State | Proof |
| --- | --- | --- |
| About Lilo | missing | |
| Check for Updates... | missing | |
| Re-import from Lilo... | missing | |
| Settings... | missing | |
| Hide Lilo | missing | |
| Hide Others | missing | |
| Show All | missing | |
| Quit Lilo | missing | |
| New Tab | missing | |
| New Window | done | crates/lilo-app/tests/restore/checkpoint/snapshot/windows.rs |
| New Little Window | missing | |
| New Private Space | missing | |
| New Terminal Tab | missing | |
| New Terminal Beside | missing | |
| New Terminal Below | missing | |
| Ask an Agent | missing | |
| Open Location... | missing | |
| Open File... | missing | |
| Open as Tab | missing | |
| Close Tab | done | crates/lilo-app/src/menus/tests.rs |
| Close Other Tabs | missing | |
| Close Window | done | crates/lilo-app/src/menus/tests.rs |
| Save Page As... | missing | |
| Share... | missing | |
| Create QR Code... | missing | |
| Selected Area | missing | |
| Visible Area | missing | |
| Full Page | missing | |
| Print... | missing | |
| Undo | missing | |
| Redo | missing | |
| Cut | missing | |
| Copy | missing | |
| Copy Page URL | missing | |
| Copy Page Link as Markdown | missing | |
| Paste | missing | |
| Paste and Match Style | missing | |
| Delete | missing | |
| Select All | missing | |
| Find... | missing | |
| Find Next | missing | |
| Find Previous | missing | |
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
| Hide Sidebar | missing | |
| Hide Toolbar | missing | |
| Enter Full Screen | missing | |
| Reload Page | missing | |
| Reload Without Cache | missing | |
| Stop | missing | |
| Zoom In | missing | |
| Zoom Out | missing | |
| Actual Size | missing | |
| Show Reader | missing | |
| Translate Page | missing | |
| Show Changes | missing | |
| Back | missing | |
| Forward | missing | |
| Reopen Last Closed Tab | missing | |
| Archived Tabs... | missing | |
| Show All History... | missing | |
| Clear Browsing Data... | missing | |
| Next Space | missing | |
| Previous Space | missing | |
| New Space... | missing | |
| Edit Space... | missing | |
| Show Previous Tab | missing | |
| Show Next Tab | missing | |
| Duplicate Tab | missing | |
| Pin Tab | missing | |
| Bookmark This Page | missing | |
| Move to New Window | missing | |
| New Split View | missing | |
| Separate Split View | missing | |
| Close Split Pane | missing | |
| Maximize Split Pane | missing | |
| Left | missing | |
| Right | missing | |
| Top | missing | |
| Bottom | missing | |
| Mute Tab | missing | |
| Keep Awake Until Done | missing | |
| Clear Unpinned Tabs | missing | |
| Show Web Inspector | missing | |
| Inspect Element | missing | |
| Show Console | missing | |
| View Page Source | missing | |
| Show Sources | missing | |
| Enter Responsive Design Mode | missing | |
| Toggle Page Profiling | missing | |
| Process Manager | missing | |
| Load Unpacked Extension... | missing | |
| Design System | missing | |
| Minimize | missing | |
| Zoom | missing | |
| Show Next Waiting Terminal | missing | |
| Downloads | missing | |
| Bring All to Front | missing | |
| Lilo Help | missing | |
| What's New | missing | |
| Keyboard Shortcuts | missing | |
| Replay Onboarding | missing | |
| Diagnostics | missing | |
| Record Performance Session | missing | |
| Report an Issue... | missing | |
| Report a Broken Page... | missing | |
| No History | missing | |
| Add Extension... | missing | |
| Open Popup | missing | |
| Manage Extensions | missing | |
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
| New Window | missing | |
| Quit | missing | |
| Cancel | missing | |

## Menus of KeepAwakeStatusItem.swift

| Name | State | Proof |
| --- | --- | --- |
| Let sleep | missing | |

## Menus of StitchTabHost+Extensions.swift

| Name | State | Proof |
| --- | --- | --- |
| Remove | missing | |
| Cancel | missing | |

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
| Move to Folder | missing | |
| Move to Space | missing | |
| Move Tabs to Space | missing | |
| Open | missing | |
| Open in New Tab | missing | |
| Delete | missing | |
| Cancel | missing | |
| Move Stack to Space | missing | |
| Never Stack | missing | |
| Tab Position | missing | |
| Close | missing | |

## Features

| Name | State | Proof |
| --- | --- | --- |
| Tabs, Spaces, profiles, private Spaces, session restore | missing | |
| Sidebar with tab folders nested up to five levels, pinning, drag-to-reorder, auto-archive of idle unpinned tabs, and tab sound and capture shown on the favicon | missing | |
| An option to hide the address bar, or only its toolbar apart from the tabs | missing | |
| A history page with a per-visit journal, a day's visits folded by site | missing | |
| A profiles page in Settings and a New Space panel (name, icon, color, profile) | missing | |
| Peek (a link from a pinned tab, or a Shift-click, opens over the page) and page popups in a window of their own | missing | |
| Little window with a global shortcut, and link rules that send links from other apps to a Space or a Little window | missing | |
| Import from Arc, Chromium browsers, Firefox, Zen and Safari: bookmarks, tabs and Spaces, history, cookies, extensions | missing | |
| Fully custom keyboard shortcuts, with the Lilo and Arc presets, and a `Ctrl+Tab` switcher in recent order | missing | |
| Onboarding with browser import and password manager install | missing | |
| Chrome MV3 extensions (WKWebExtension + Gap APIs) with native Web Store install, optional permissions granted at Lilo's prompt, and an Extensions popover to pin, manage and add them | missing | |
| Content blocking (EasyList/EasyPrivacy/uBO lists, cosmetic and procedural filtering, scriptlets), paused per site on every layer | missing | |
| Command palette with ranking and ghost completion | missing | |
| Reader mode, screenshots (a floating capture card and a markup editor), media controls in the sidebar | missing | |
| Tab lifecycle and memory management, process manager and diagnostics | missing | |
| Downloads (speed/ETA, quarantine, notifications), find in page, share menu, QR codes | missing | |
| Privacy controls (GPC, HTTPS-Only, clear browsing data, website data manager) | missing | |
| Terminal tabs (libghostty-vt core, native Metal renderer, zsh shell integration), a Changes view of the working tree's diff, and keep-awake while a command runs | missing | |
| Split view, page translation | missing | |
| Tab sharing in screen-share calls (`getDisplayMedia`): a picker with previews, suggestions and folders, and switching the shared tab without a cut from the call card | missing | |
| Multiple windows over shared Spaces, with per-window selection and windows restored on relaunch | done | crates/lilo-app/tests/restore/checkpoint/snapshot/windows.rs |
| Accessibility: VoiceOver in the Changes view, the terminal and the other native views, full keyboard reach, Reduce motion and Increase contrast | missing | |
| Localization in 15 languages: English, French, Spanish, German, Italian, Dutch, Polish, Turkish, Ukrainian, Russian, Brazilian Portuguese, Japanese, Korean, Simplified and Traditional Chinese | missing | |
| Signed, notarized DMG built by CI from a tag, a Homebrew cask, and signed updates through Sparkle, with the release highlights shown after an update | missing | |
| AppleScript dictionary, Shortcuts actions and a Focus filter, bookmarks in Spotlight, Screen Time | missing | |
| Opt-in AI agent control over local MCP, with Claude in Chrome's tool set (no AI built in): an Agents Space, agent icons in the bottom bar, agent pages in Lilo violet with a mascot cursor, and an approval gate for consequential actions | missing | |
| Opt-in conversations with your own agents over the Agent Client Protocol (Claude Agent, Codex, Gemini CLI, Copilot...), with your subscriptions: `⇧⌘A` from any page, conversations as sidebar rows with the pages the agent opens, answers from the sidebar, checkpoints and worktrees | missing | |
