# Parity

What lilo-app has to do before it replaces the Swift app. `crates/lilo-app/tests/parity.rs` checks the commands, events and settings against the interface and the sources.

States: `done` names the test that covers it, `untested` is written without one, `missing` is not written, with the Stitch API it waits for if there is one, `dropped` was given up with the maintainer's agreement.

## Commands

| Name | State | Proof |
| --- | --- | --- |
| acceptExtensionHostAccessRequest | done | crates/lilo-app/tests/support/addons/commands.rs |
| agentControlResponse | done | crates/lilo-app/tests/support/control.rs |
| allowCertificateException | done | crates/lilo-app/tests/support/guard.rs |
| allowPopups | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads/files.rs |
| answerConversation | done | crates/lilo-app/tests/support/agents.rs |
| answerConversationQuestion | done | crates/lilo-app/tests/support/talk.rs |
| answerConversationSignIn | done | crates/lilo-app/tests/support/agents.rs |
| answerTerminal | done | crates/lilo-app/tests/support/terminals.rs |
| applyShortcutPreset | done | crates/lilo-app/tests/support/menus.rs |
| authenticateConversation | done | crates/lilo-app/tests/support/agents.rs |
| beginTabFolderLockSetup | done | crates/lilo-app/tests/restore/checkpoint/snapshot/folder.rs |
| bookmarkTab | done | crates/lilo-app/tests/restore/checkpoint/snapshot/panes/removal.rs |
| cancelConversation | done | crates/lilo-app/tests/support/agents.rs |
| cancelDownload | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads/cancel.rs |
| cancelExtensionDebugging | done | crates/lilo-app/tests/support/addons/commands.rs |
| changeTabFolderPassword | done | crates/lilo-app/tests/support/locks.rs |
| checkAgent | done | crates/lilo-app/tests/support/agents.rs |
| checkExtensionUpdates | done | crates/lilo-app/src/addons/updates.rs |
| checkForUpdates | done | crates/lilo-app/examples/update.rs |
| chooseConversationProject | done | crates/lilo-app/tests/support/talk.rs |
| chooseDownloadsFolder | done | crates/lilo-app/tests/support/files.rs |
| chromeVisualReady | done | crates/lilo-app/tests/support/editor.rs |
| claimTab | done | crates/lilo-app/tests/restore/checkpoint/snapshot/windows.rs |
| clearArchivedTabs | done | crates/lilo-app/tests/restore/checkpoint/snapshot/batch.rs |
| clearBrowsingData | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads/files.rs |
| clearExtensionDiagnostics | done | crates/lilo-app/tests/support/addons/commands.rs |
| clearUnpinnedTabs | done | crates/lilo-app/tests/restore/checkpoint/snapshot/batch.rs |
| closeExtensionSurface | done | crates/lilo-app/tests/support/addons/relaunch.rs |
| closeHistoryPage | done | crates/lilo-core/src/handler.rs |
| closeImport | done | crates/lilo-app/tests/support/onboarding.rs |
| closePeek | done | crates/lilo-app/tests/support/peek.rs |
| closeProcessTab | done | crates/lilo-app/tests/support/system.rs |
| closeSplitView | done | crates/lilo-core/tests/split.rs |
| closeTab | done | crates/lilo-app/tests/restore/checkpoint.rs |
| closeTabs | done | crates/lilo-app/tests/restore/checkpoint/snapshot/batch.rs |
| commitSidebarDrop | done | crates/lilo-app/tests/restore/checkpoint/snapshot/panes/removal.rs |
| completeOnboarding | done | crates/lilo-app/src/onboarding.rs |
| connectAgentClient | done | crates/lilo-app/tests/support/agents.rs |
| controlMedia | done | crates/lilo-app/tests/support/events.rs |
| copyAgentClientEntry | done | crates/lilo-app/tests/support/control.rs |
| copyDiagnosticsReport | done | crates/lilo-app/tests/support/shell.rs |
| copyExtensionDiagnostics | done | crates/lilo-app/tests/support/extensions.rs |
| copyPageURL | done | crates/lilo-app/tests/support/events.rs |
| createProfile | done | crates/lilo-app/tests/support/events.rs |
| createSpace | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads/private.rs |
| createTab | done | crates/lilo-app/tests/browser.rs |
| deleteHistoryEntry | done | crates/lilo-core/src/handler.rs |
| deleteHistoryRows | done | crates/lilo-core/src/handler.rs |
| deleteHistorySite | done | crates/lilo-core/src/handler.rs |
| deleteProfile | done | crates/lilo-app/tests/restore/checkpoint/snapshot/profiles.rs |
| deleteSpace | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads/private.rs |
| deleteTabFolder | done | crates/lilo-app/tests/restore/checkpoint/snapshot/folder.rs |
| disableExtension | done | crates/lilo-app/tests/support/addons/commands.rs |
| dismissDefaultBrowserInvite | done | crates/lilo-app/src/onboarding.rs |
| dismissFind | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| dismissMeeting | done | crates/lilo-app/tests/support/services.rs |
| dismissUpdate | done | crates/lilo-app/examples/update.rs |
| dismissWhatsNew | done | crates/lilo-app/tests/support/shell.rs |
| duplicateActiveTab | done | crates/lilo-app/tests/restore/checkpoint/snapshot/saved.rs |
| editCapture | done | crates/lilo-app/tests/support/captures.rs |
| enableExtension | done | crates/lilo-app/tests/support/addons/commands.rs |
| eraseDownload | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads.rs |
| extensionPermissionResponse | done | crates/lilo-app/tests/support/addons/commands.rs |
| findInPage | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| findNext | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| findPrevious | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| focusExtensionSurface | done | crates/lilo-app/tests/support/extensions.rs |
| focusPage | done | crates/lilo-app/tests/support/focus.rs |
| focusPeek | done | crates/lilo-app/tests/support/peek.rs |
| focusProcessTab | done | crates/lilo-app/tests/support/system.rs |
| forceLifecycleTrim | done | crates/lilo-app/tests/support/events.rs |
| forgetDeviceSetup | done | crates/lilo-app/tests/support/services.rs |
| getAgentActionLog | done | crates/lilo-app/tests/support/control.rs |
| getAgentActivity | done | crates/lilo-app/tests/support/control.rs |
| getAgentClients | done | crates/lilo-app/tests/support/control.rs |
| getAppIcons | done | crates/lilo-app/tests/support/shell.rs |
| getAppNames | done | crates/lilo-app/tests/support/shell.rs |
| getBrowsingDataSizes | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads/files.rs |
| getContentBlockerStatus | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads/files.rs |
| getDefaultBrowserStatus | done | crates/lilo-app/tests/support/shell.rs |
| getDeviceSetup | done | crates/lilo-app/tests/support/services.rs |
| getExtensionDebuggers | done | crates/lilo-app/tests/support/addons/commands.rs |
| getExtensionDiagnostics | done | crates/lilo-app/tests/support/addons/commands.rs |
| getKeepAwakeState | done | crates/lilo-app/tests/support/terminal.rs |
| getMediaActivity | done | crates/lilo-app/tests/support/events.rs |
| getOnboardingState | done | crates/lilo-app/src/onboarding.rs |
| getPageMetrics | done | crates/lilo-app/tests/support/guard.rs |
| getProcessSnapshot | done | crates/lilo-app/tests/support/hang.rs |
| getProfileExtensions | done | crates/lilo-app/tests/support/addons/commands.rs |
| getProfileStats | done | crates/lilo-app/tests/restore/stats.rs |
| getRecentHistory | done | crates/lilo-core/src/handler.rs |
| getRunningApps | done | crates/lilo-app/tests/support/shell.rs |
| getSettings | done | crates/lilo-core/src/handler/tabs.rs |
| getShortcuts | done | crates/lilo-app/tests/support/menus.rs |
| getSitePermissions | done | crates/lilo-app/tests/restore/checkpoint/snapshot/permissions.rs |
| getStartupMetrics | done | crates/lilo-app/tests/support/shell.rs |
| getTerminalOptions | done | crates/lilo-app/tests/support/terminals.rs |
| getUpdaterStatus | done | crates/lilo-app/tests/support/shell.rs |
| getWebsiteData | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads/files.rs |
| getZoomLevels | done | crates/lilo-app/tests/support/events.rs |
| goBack | done | crates/lilo-app/tests/restore/checkpoint.rs |
| goForward | done | crates/lilo-app/tests/restore/checkpoint/navigation.rs |
| hideTabGlance | done | crates/lilo-app/tests/support/glance.rs |
| importTerminalTheme | done | crates/lilo-app/tests/support/terminals.rs |
| initialStateApplied | done | crates/lilo-app/tests/support/shell.rs |
| installExtension | done | crates/lilo-app/tests/support/addons/commands.rs |
| installUpdate | done | crates/lilo-app/examples/update.rs |
| joinMeeting | done | crates/lilo-app/tests/support/services.rs |
| littleClose | done | crates/lilo-app/tests/support/little.rs |
| littleCopyLink | done | crates/lilo-app/tests/support/little.rs |
| littleOpenInSpace | done | crates/lilo-app/tests/support/little.rs |
| littleReady | done | crates/lilo-app/tests/support/little.rs |
| loadAgentCatalog | done | crates/lilo-app/tests/support/talk.rs |
| loadArchivedTabs | done | crates/lilo-app/tests/restore/checkpoint/snapshot/batch.rs |
| loadBypassingContentBlocker | done | crates/lilo-app/tests/support/system.rs |
| loadConversationCommands | done | crates/lilo-app/tests/support/talk.rs |
| loadConversations | done | crates/lilo-app/tests/support/talk.rs |
| loadHistoryDiff | done | crates/lilo-core/src/handler.rs |
| loadHistoryPage | done | crates/lilo-core/src/handler.rs |
| loadUnpackedExtension | done | crates/lilo-app/tests/support/extensions.rs |
| lockTabFolder | done | crates/lilo-core/tests/folder_lock.rs |
| maximizeWindow | done | crates/lilo-app/tests/support/shell.rs |
| moveFolderToSpace | done | crates/lilo-app/tests/support/menus.rs |
| moveSpace | done | crates/lilo-core/tests/home_folder.rs |
| moveTabToNewWindow | done | crates/lilo-app/tests/restore/checkpoint/snapshot/windows.rs |
| moveTabToSpace | done | crates/lilo-app/tests/restore/checkpoint/snapshot/profiles.rs |
| muteTab | done | crates/lilo-app/tests/support/menus.rs |
| navigate | done | crates/lilo-app/tests/restore/checkpoint/snapshot/private.rs |
| newSplitView | done | crates/lilo-core/tests/split.rs |
| newTerminal | done | crates/lilo-app/tests/support/terminals.rs |
| omniboxDeleteSuggestion | done | crates/lilo-app/tests/support/addons/commands.rs |
| omniboxInputCancelled | done | crates/lilo-app/tests/support/addons/commands.rs |
| omniboxInputChanged | done | crates/lilo-app/tests/support/addons/commands.rs |
| omniboxInputEntered | done | crates/lilo-app/tests/support/addons/commands.rs |
| omniboxInputStarted | done | crates/lilo-app/tests/support/addons/commands.rs |
| openAgentActionLog | done | crates/lilo-app/tests/support/control.rs |
| openConversationChanges | done | crates/lilo-app/tests/support/talk.rs |
| openConversationFile | done | crates/lilo-app/tests/support/talk.rs |
| openConversationSignInTerminal | done | crates/lilo-app/tests/support/talk.rs |
| openDownload | done | crates/lilo-app/tests/support/files.rs |
| openDroppedLinks | done | crates/lilo-app/tests/restore/checkpoint/snapshot/saved/links.rs |
| openExtensionPopup | done | crates/lilo-app/tests/support/addons.rs |
| openFullDiskAccessSettings | done | crates/lilo-app/tests/support/shell.rs |
| openHistoryInNewTab | done | crates/lilo-app/tests/support/history.rs |
| openLoginItemsSettings | done | crates/lilo-app/tests/support/shell.rs |
| openPasswordsApp | done | crates/lilo-app/tests/support/shell.rs |
| openPeek | done | crates/lilo-app/tests/support/peek.rs |
| pageShellChanged | done | crates/lilo-app/tests/support/peek.rs |
| pauseDownload | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads/cancel.rs |
| peekURL | done | crates/lilo-app/tests/restore/checkpoint/snapshot/private.rs |
| permissionResponse | done | crates/lilo-app/tests/restore/checkpoint/snapshot/permissions.rs |
| preloadTopHit | done | crates/lilo-app/tests/support/pages.rs |
| prepareSpaceSwitch | done | crates/lilo-app/tests/support/pages.rs |
| previewAgentClient | done | crates/lilo-app/tests/support/control.rs |
| previewConversationArtifact | done | crates/lilo-app/tests/support/agents.rs |
| quickLookDownload | done | crates/lilo-app/tests/support/files.rs |
| ready | done | crates/lilo-app/src/diagnostics.rs |
| recordShortcut | done | crates/lilo-app/tests/support/keys.rs |
| releaseCapture | done | crates/lilo-app/tests/support/captures.rs |
| reload | done | crates/lilo-app/tests/support/tools.rs |
| reloadExtension | done | crates/lilo-app/tests/support/addons/commands.rs |
| reloadProcessTab | done | crates/lilo-app/tests/support/system.rs |
| removeAgentClient | done | crates/lilo-app/tests/support/agents.rs |
| removeDownloadFile | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads/files.rs |
| removeTabFolderLock | done | crates/lilo-app/tests/support/locks.rs |
| removeWebsiteData | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads/files.rs |
| renameTab | done | crates/lilo-core/src/handler/tabs.rs |
| reportChromeError | done | crates/lilo-app/src/diagnostics.rs |
| reportUnresponsivePage | done | crates/lilo-app/tests/support/hang.rs |
| requestBrowserStateSync | done | crates/lilo-app/tests/support/shell.rs |
| requestDownloadsSnapshot | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads.rs |
| requestTabPreview | done | crates/lilo-app/tests/support/tools.rs |
| requestWhatsNew | done | crates/lilo-app/src/onboarding.rs |
| resetShortcut | done | crates/lilo-app/tests/support/events.rs |
| resetZoomLevel | done | crates/lilo-app/tests/support/visibility/site.rs |
| resizeSplit | done | crates/lilo-core/tests/split/resize.rs |
| restoreArchivedTabs | done | crates/lilo-app/tests/restore/checkpoint/snapshot/batch.rs |
| restoreClosedTab | done | crates/lilo-app/tests/restore/checkpoint/snapshot/batch.rs |
| restoreClosedTerminal | done | crates/lilo-app/tests/support/terminals.rs |
| restoreConversation | done | crates/lilo-app/tests/support/talk.rs |
| resumeDownload | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads/cancel.rs |
| retryDownload | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads/cancel.rs |
| returnTabHome | done | crates/lilo-app/tests/restore/checkpoint/snapshot/saved.rs |
| revealAgentClientConfig | done | crates/lilo-app/tests/support/control.rs |
| revealTerminal | done | crates/lilo-app/tests/support/terminals.rs |
| revokeAgentClient | done | crates/lilo-app/tests/support/control.rs |
| revokeSitePermission | done | crates/lilo-app/tests/restore/checkpoint/snapshot/permissions.rs |
| runImport | done | crates/lilo-app/tests/support/onboarding.rs |
| runInTerminal | done | crates/lilo-app/tests/support/terminals.rs |
| sampleScreenColor | done | crates/lilo-app/tests/support/captures.rs |
| savePageAs | done | crates/lilo-app/tests/support/files.rs |
| scanImportSources | done | crates/lilo-app/tests/support/onboarding.rs |
| screenshot.cancel | done | crates/lilo-app/tests/support/captures.rs |
| screenshot.copy | done | crates/lilo-app/tests/support/captures.rs |
| screenshot.saveAs | done | crates/lilo-app/tests/support/captures.rs |
| screenshot.saveDefault | done | crates/lilo-app/tests/support/captures.rs |
| screenshotPage | done | crates/lilo-app/tests/support/captures.rs |
| searchConversationFiles | done | crates/lilo-app/tests/support/talk.rs |
| searchHistory | done | crates/lilo-core/src/handler.rs |
| searchSuggestions | done | crates/lilo-app/tests/support/guard.rs |
| sendConversationPrompt | done | crates/lilo-app/tests/support/agents.rs |
| setAgentClientPermission | done | crates/lilo-app/tests/support/control.rs |
| setAutomaticUpdates | done | crates/lilo-app/examples/update.rs |
| setControlTabOrder | done | crates/lilo-app/tests/support/events.rs |
| setConversationConfig | done | crates/lilo-app/tests/support/talk.rs |
| setConversationMode | done | crates/lilo-app/tests/support/agents.rs |
| setDefaultBrowser | done | crates/lilo-app/tests/support/shell.rs |
| setExtensionCommandShortcut | done | crates/lilo-app/tests/support/addons/commands.rs |
| setExtensionPrivateAccess | done | crates/lilo-app/tests/support/addons/commands.rs |
| setExtensionSiteAccess | done | crates/lilo-app/tests/support/addons/commands.rs |
| setExtensionUserScripts | done | crates/lilo-app/tests/support/addons/commands.rs |
| setOnboardingStep | done | crates/lilo-app/src/onboarding.rs |
| setResponsiveMode | done | crates/lilo-app/tests/support/tools.rs |
| setSetting | done | crates/lilo-core/tests/layout.rs |
| setShortcut | done | crates/lilo-app/tests/support/menus.rs |
| setSidebarCollapseLocked | done | crates/lilo-app/tests/support/menus.rs |
| setSidebarRail | done | crates/lilo-core/src/handler/tabs.rs |
| setSitePermission | done | crates/lilo-app/tests/restore/checkpoint/snapshot/permissions/private.rs |
| setTabFolderBiometrics | done | crates/lilo-app/tests/support/locks.rs |
| setTabFolderCollapsed | done | crates/lilo-core/src/handler/tabs.rs |
| setTabFolderLock | done | crates/lilo-app/tests/support/locks.rs |
| setTabHomeURL | done | crates/lilo-app/tests/restore/checkpoint/snapshot/saved.rs |
| setWallpaperColorWatch | done | crates/lilo-app/tests/support/tools.rs |
| shareTabInstead | done | crates/lilo-app/tests/support/share.rs |
| showBackHistoryMenu | done | crates/lilo-app/tests/support/guard.rs |
| showCachedCopy | done | crates/lilo-app/tests/support/system.rs |
| showChanges | done | crates/lilo-app/tests/support/terminals.rs |
| showConversation | done | crates/lilo-app/tests/support/talk.rs |
| showDownloadContextMenu | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads/files.rs |
| showDownloadInFinder | done | crates/lilo-app/tests/support/files.rs |
| showDownloadsFolder | done | crates/lilo-app/tests/support/files.rs |
| showExtensionContextMenu | done | crates/lilo-app/tests/support/addons/commands.rs |
| showFindBar | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| showFolderContextMenu | done | crates/lilo-app/tests/support/menus.rs |
| showForwardHistoryMenu | done | crates/lilo-app/tests/support/guard.rs |
| showHistoryRowMenu | done | crates/lilo-app/tests/support/menus.rs |
| showNextWaitingTerminal | done | crates/lilo-app/tests/support/terminals.rs |
| showSidebarContextMenu | done | crates/lilo-app/tests/support/menus.rs |
| showTabContextMenu | done | crates/lilo-app/tests/support/menus.rs |
| showTabGlance | done | crates/lilo-app/tests/support/glance.rs |
| showTabListMenu | done | crates/lilo-app/tests/support/menus.rs |
| showTabSecurityInfo | done | crates/lilo-app/tests/support/guard.rs |
| showTabStackContextMenu | done | crates/lilo-app/tests/support/menus.rs |
| sidebarOverlayChanged | done | crates/lilo-app/src/controls.rs |
| sidebarResized | done | crates/lilo-core/src/handler/tabs.rs |
| signInAgent | done | crates/lilo-app/tests/support/talk.rs |
| sleepHiddenTabs | done | crates/lilo-app/tests/support/sleep.rs |
| splitTab | done | crates/lilo-app/tests/restore/checkpoint/snapshot/panes/removal.rs |
| splitURL | done | crates/lilo-app/tests/support/split.rs |
| startConversation | done | crates/lilo-app/tests/support/agents.rs |
| startDownloadDrag | done | crates/lilo-app/tests/support/files.rs |
| startupMark | done | crates/lilo-app/src/diagnostics.rs |
| startWindowDrag | done | crates/lilo-app/tests/support/little.rs |
| stopLoading | done | crates/lilo-app/tests/restore/checkpoint/navigation.rs |
| stopTabShare | done | crates/lilo-app/tests/support/share.rs |
| switchConversationAgent | done | crates/lilo-app/tests/support/agents.rs |
| switchSpace | done | crates/lilo-app/tests/restore/checkpoint/snapshot/private.rs |
| switchTab | done | crates/lilo-app/tests/restore/checkpoint.rs |
| switchToRecentTab | done | crates/lilo-app/tests/restore/checkpoint/snapshot/transfer.rs |
| tabShare.resolve | done | crates/lilo-core/src/chrome/share.rs |
| terminalCompletions | done | crates/lilo-app/tests/support/terminals.rs |
| terminateProcess | done | crates/lilo-app/tests/support/system.rs |
| toggleBlockerAllowlist | done | crates/lilo-app/tests/support/addons/commands.rs |
| togglePerfRecording | done | crates/lilo-app/src/menus/tests.rs |
| togglePinActiveTab | done | crates/lilo-app/tests/restore/checkpoint/snapshot/saved.rs |
| toggleReader | done | crates/lilo-app/tests/support/tools.rs |
| toggleSidebar | done | crates/lilo-app/tests/support/menus.rs |
| traceSpaceDnd | dropped | agreed on 2026-12-22: sent only when the Swift app traces, which no setting turns on here |
| traceSpaceSwipe | dropped | agreed on 2026-12-22: sent only when the Swift app traces, which no setting turns on here |
| translatePage | done | crates/lilo-app/tests/support/tools.rs |
| unbookmarkTab | done | crates/lilo-app/tests/restore/checkpoint/snapshot/panes/removal.rs |
| undoConversationFile | done | crates/lilo-app/tests/support/talk.rs |
| uninstallExtension | done | crates/lilo-app/tests/support/addons/commands.rs |
| unlockDeveloperTools | done | crates/lilo-app/tests/support/devtools.rs |
| unlockTabFolder | done | crates/lilo-app/tests/support/locks.rs |
| unmuteTab | done | crates/lilo-app/tests/support/menus.rs |
| unpinTab | done | crates/lilo-app/tests/support/menus.rs |
| unsplitTab | done | crates/lilo-core/tests/split.rs |
| updateExtension | done | crates/lilo-app/src/addons/updates.rs |
| updateFilterLists | done | crates/lilo-app/tests/support/guard.rs |
| updateProfile | done | crates/lilo-app/tests/support/events.rs |
| updateSpace | done | crates/lilo-app/tests/restore/checkpoint/snapshot/profiles.rs |
| updateTabFolder | done | crates/lilo-core/src/handler/tabs.rs |
| viewPageSource | done | crates/lilo-app/tests/support/tools.rs |
| whatsNewPresented | done | crates/lilo-app/tests/support/shell.rs |
| zoomIn | done | crates/lilo-app/tests/restore/checkpoint/snapshot/private.rs |
| zoomOut | done | crates/lilo-app/tests/support/events.rs |
| zoomReset | done | crates/lilo-app/tests/restore/checkpoint/snapshot/private.rs |

## Events

| Name | State | Proof |
| --- | --- | --- |
| agentActionLog | done | crates/lilo-core/src/agents/log.rs |
| agentActivity | done | crates/lilo-app/tests/support/control.rs |
| agentCatalog | done | crates/lilo-app/tests/support/talk.rs |
| agentClientPreview | done | crates/lilo-app/tests/support/control.rs |
| agentClientsLoaded | done | crates/lilo-app/tests/support/control.rs |
| agentControlRequested | done | crates/lilo-app/tests/support/control.rs |
| agentReadiness | done | crates/lilo-app/tests/support/talk.rs |
| appIconsLoaded | done | crates/lilo-app/src/icons.rs |
| appNames | done | crates/lilo-app/src/system.rs |
| archivedTabs | done | crates/lilo-app/tests/restore/checkpoint/snapshot/batch.rs |
| beginFolderLockSetup | done | crates/lilo-app/tests/restore/checkpoint/snapshot/folder.rs |
| beginFolderUnlock | done | crates/lilo-app/tests/support/locks.rs |
| beginTabEdit | done | crates/lilo-app/tests/support/menus.rs |
| blockerAllowlistChanged | done | crates/lilo-app/tests/support/guard.rs |
| browserStateChanged | done | crates/lilo-app/tests/restore/checkpoint/snapshot/transfer/recent.rs |
| browserStatePatch | done | crates/lilo-app/tests/restore/checkpoint/navigation.rs |
| browsingDataSizesLoaded | done | crates/lilo-core/src/handler/visits.rs |
| cancelDrag | dropped | agreed on 2026-12-22: a press in the interface takes the keys, so its own Escape works |
| captureCopied | done | crates/lilo-app/tests/support/captures.rs |
| closeCommandBarAfterNavigation | done | crates/lilo-app/tests/support/events.rs |
| closePageShell | done | crates/lilo-app/tests/support/events.rs |
| commandKeyChanged | done | crates/lilo-app/tests/support/keys.rs |
| confirmFolderRemoval | done | crates/lilo-app/tests/restore/checkpoint/snapshot/folder.rs |
| contentBlockerStatus | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads/files.rs |
| contentPlaceholder | done | crates/lilo-app/tests/restore/checkpoint/snapshot/windows.rs |
| conversationFiles | done | crates/lilo-app/tests/support/talk.rs |
| conversationOpened | done | crates/lilo-core/src/conversations/tests.rs |
| conversationProjectChosen | done | crates/lilo-app/tests/support/talk.rs |
| conversationsChanged | done | crates/lilo-app/tests/support/talk.rs |
| conversationUpdate | done | crates/lilo-app/tests/support/talk.rs |
| crashRecoveryDetected | done | crates/lilo-app/src/onboarding.rs |
| defaultBrowserStatusLoaded | done | crates/lilo-app/src/system.rs |
| deviceSetupLoaded | done | crates/lilo-app/tests/support/services.rs |
| downloadErased | done | crates/lilo-app/tests/support/files.rs |
| downloadMenuAction | done | crates/lilo-app/src/downloads.rs |
| downloadsSnapshot | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads.rs |
| downloadUpdated | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads.rs |
| editTabFolder | done | crates/lilo-app/tests/support/menus.rs |
| extensionActionCompleted | done | crates/lilo-app/tests/support/addons/commands.rs |
| extensionDebuggers | done | crates/lilo-app/tests/support/addons/commands.rs |
| extensionDiagnosticsLoaded | done | crates/lilo-app/tests/support/extensions.rs |
| extensionMenuAction | done | crates/lilo-app/tests/support/addons/commands.rs |
| extensionPermissionRequested | done | crates/lilo-app/tests/support/extensions.rs |
| extensionsChanged | done | crates/lilo-app/src/addons/tests.rs |
| extensionSurfaceChanged | done | crates/lilo-app/tests/support/extensions.rs |
| findInPageResult | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| findPageCommitted | done | crates/lilo-app/tests/support/events.rs |
| findStep | done | crates/lilo-app/tests/support/events.rs |
| folderPasswordRejected | done | crates/lilo-app/tests/support/locks.rs |
| folderUnlockFailed | done | crates/lilo-app/tests/support/locks.rs |
| historyChanged | done | crates/lilo-core/src/handler.rs |
| historyDiff | done | crates/lilo-core/src/handler.rs |
| historyPage | done | crates/lilo-core/src/handler.rs |
| historyResults | done | crates/lilo-core/src/handler.rs |
| historyRowMenuAction | done | crates/lilo-app/tests/support/menus.rs |
| hoveredLinkChanged | done | crates/lilo-app/tests/support/events.rs |
| importFinished | done | crates/lilo-app/tests/support/onboarding.rs |
| importProgress | done | crates/lilo-app/tests/support/onboarding.rs |
| importSourcesLoaded | done | crates/lilo-app/src/imports.rs |
| initialState | done | crates/lilo-core/tests/layout.rs |
| keepAwakeChanged | done | crates/lilo-app/src/terminal/awake.rs |
| littleState | done | crates/lilo-app/src/little.rs |
| mediaActivity | done | crates/lilo-core/src/handler/media.rs |
| meetingChanged | done | crates/lilo-app/tests/support/services.rs |
| omniboxSuggestions | done | crates/lilo-app/src/addons/omnibox.rs |
| onboardingState | done | crates/lilo-app/src/onboarding.rs |
| openAddSpaceEditor | done | crates/lilo-app/tests/support/events.rs |
| openAskBar | done | crates/lilo-app/tests/support/talk.rs |
| openClearBrowsingData | done | crates/lilo-app/src/menus/tests.rs |
| openCommandBar | done | crates/lilo-app/tests/support/events.rs |
| openConversationCard | done | crates/lilo-app/tests/support/talk.rs |
| openDesignSystem | done | crates/lilo-app/src/menus/tests.rs |
| openDiagnostics | done | crates/lilo-app/src/menus/tests.rs |
| openDownloads | done | crates/lilo-app/tests/support/events.rs |
| openExtensions | done | crates/lilo-app/tests/support/addons/commands.rs |
| openHistory | done | crates/lilo-app/tests/support/events.rs |
| openProcessManager | done | crates/lilo-app/src/menus/tests.rs |
| openSettings | done | crates/lilo-app/tests/support/editor.rs |
| openShortcuts | done | crates/lilo-app/tests/support/events.rs |
| openSpaceEditor | done | crates/lilo-app/tests/support/events.rs |
| openWhatsNew | done | crates/lilo-app/src/onboarding.rs |
| pageMetricsLoaded | done | crates/lilo-app/src/processes.rs |
| pageResponsivenessChanged | done | crates/lilo-app/tests/support/hang.rs |
| peekChanged | done | crates/lilo-app/tests/support/events.rs |
| perfRecordingChanged | done | crates/lilo-app/src/usage.rs |
| permissionRequest | done | crates/lilo-app/tests/restore/checkpoint/snapshot/permissions.rs |
| permissionRequestClosed | done | crates/lilo-app/tests/restore/checkpoint/snapshot/permissions.rs |
| powerModeChanged | done | crates/lilo-app/src/system.rs |
| processManagerActionCompleted | done | crates/lilo-app/tests/support/guard.rs |
| processSnapshotUpdated | done | crates/lilo-core/src/handler/processes.rs |
| profileActivated | dropped | agreed on 2026-12-22: `browserStateChanged` names the profile |
| profileCreated | done | crates/lilo-app/tests/support/events.rs |
| profileDeleted | done | crates/lilo-core/tests/home_folder.rs |
| profileExtensionsLoaded | done | crates/lilo-app/tests/support/extensions.rs |
| profileStats | done | crates/lilo-app/tests/restore/stats.rs |
| profileUpdated | done | crates/lilo-app/tests/support/events.rs |
| quitHeld | done | crates/lilo-app/src/quit.rs |
| reduceTransparencyChanged | done | crates/lilo-app/src/system.rs |
| responsiveModeChanged | done | crates/lilo-app/tests/support/tools.rs |
| runningApps | done | crates/lilo-app/src/system.rs |
| screenColorSampled | done | crates/lilo-app/tests/support/captures.rs |
| screenshotCaptured | done | crates/lilo-app/tests/support/captures.rs |
| screenshotCapturing | dropped | agreed on 2026-12-22: the Swift app never sends it either |
| screenshotError | done | crates/lilo-app/tests/support/captures.rs |
| screenshotSaved | done | crates/lilo-app/tests/support/captures.rs |
| searchSuggestions | done | crates/lilo-app/tests/support/guard.rs |
| sessionRestoreDegraded | dropped | agreed on 2026-12-22: the Swift app never sends it |
| settingsActionCompleted | done | crates/lilo-app/tests/support/events.rs |
| settingsLoaded | done | crates/lilo-core/src/handler/tabs.rs |
| shortcutConflict | done | crates/lilo-app/src/shortcuts.rs |
| shortcutKeys | done | crates/lilo-app/tests/support/events.rs |
| shortcutsLoaded | done | crates/lilo-app/tests/support/events.rs |
| sidebarVisibilityChanged | done | crates/lilo-core/src/handler/tabs.rs |
| sitePermissionsLoaded | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads/files.rs |
| spaceCreated | done | crates/lilo-app/tests/support/events.rs |
| spaceDeleted | done | crates/lilo-app/tests/support/events.rs |
| spacesReordered | done | crates/lilo-core/tests/space_order.rs |
| spaceUpdated | done | crates/lilo-app/tests/support/editor.rs |
| splitPaneDrag | dropped | agreed on 2026-12-22: the interface draws the handle and drags the pane itself |
| startOnboarding | done | crates/lilo-app/src/menus/tests.rs |
| startupMetricsLoaded | done | crates/lilo-app/src/diagnostics.rs |
| storesSaved | done | crates/lilo-app/tests/support/extensions.rs |
| tabClosedUndoable | done | crates/lilo-app/tests/restore/checkpoint/snapshot/batch.rs |
| tabGlanceEnded | done | crates/lilo-app/tests/support/events.rs |
| tabGlancePointer | dropped | agreed on 2026-12-22: the interface gets the pointer over its own surface |
| tabLayoutChanged | done | crates/lilo-core/tests/layout.rs |
| tabListMenuAction | done | crates/lilo-app/tests/support/menus.rs |
| tabMemoryUpdated | done | crates/lilo-app/src/usage.rs |
| tabPreviewReady | done | crates/lilo-app/tests/support/tools.rs |
| tabSharePickerDismissed | done | crates/lilo-core/src/chrome/share.rs |
| tabSharePickerRequested | done | crates/lilo-core/src/chrome/share.rs |
| tabSwitcherClosed | done | crates/lilo-app/tests/support/keys.rs |
| tabSwitcherMoved | done | crates/lilo-app/tests/support/keys.rs |
| tabSwitcherOpened | done | crates/lilo-app/tests/support/events.rs |
| terminalActivity | done | crates/lilo-app/tests/support/terminals.rs |
| terminalCompletionResults | done | crates/lilo-app/tests/support/terminals.rs |
| terminalOptions | done | crates/lilo-app/src/terminal/theme.rs |
| toggleCommandBar | done | crates/lilo-app/tests/support/events.rs |
| toggleFindBar | done | crates/lilo-app/tests/support/events.rs |
| toggleNewTab | done | crates/lilo-app/tests/support/events.rs |
| toolbarVisibilityChanged | done | crates/lilo-core/src/handler/tabs.rs |
| trackersBlockedChanged | done | crates/lilo-app/tests/support/guard.rs |
| updateReady | done | crates/lilo-app/examples/update.rs |
| updaterStatus | done | crates/lilo-app/src/updates.rs |
| urlCopied | done | crates/lilo-app/src/address.rs |
| urlCopyFailed | done | crates/lilo-app/tests/support/events.rs |
| wallpaperColorChanged | done | crates/lilo-app/tests/support/tools.rs |
| websiteDataLoaded | done | crates/lilo-app/src/browsing.rs |
| windowChromeStateChanged | done | crates/lilo-app/src/controls.rs |
| windowFocusChanged | done | crates/lilo-app/tests/support/events.rs |
| windowFullscreenChanged | done | crates/lilo-app/tests/support/shell.rs |
| zoomChanged | done | crates/lilo-app/tests/support/events.rs |
| zoomLevelsLoaded | done | crates/lilo-app/tests/support/events.rs |

## Settings

Every setting the interface writes. One is `missing` when neither the app nor the interface, past its settings and onboarding, reads it.

| Name | State | Proof |
| --- | --- | --- |
| addressPlacement | done | lilo-ui/src/stores/tabLayout.test.ts |
| agentActionLog | done | crates/lilo-core/src/agents/log.rs |
| agentAlwaysAllowedSites | done | crates/lilo-core/src/agents/permissions.rs |
| agentAskBeforeActions | done | crates/lilo-core/src/agents/permissions.rs |
| agentBackgroundHost | done | crates/lilo-app/tests/support/services.rs |
| agentCommands | done | crates/lilo-app/tests/support/agents.rs |
| agentControlEnabled | done | crates/lilo-app/tests/support/agents.rs |
| agentConversationPlacement | done | crates/lilo-app/tests/support/agents.rs |
| agentSystemPrompt | done | crates/lilo-core/src/conversations/tests.rs |
| agentSystemPromptText | done | crates/lilo-core/src/conversations/tests.rs |
| agentsEnabled | done | crates/lilo-app/tests/support/agents.rs |
| agentsHidden | done | lilo-ui/e2e/agentList.spec.ts |
| agentsLastAgent | done | lilo-ui/e2e/agentReadiness.spec.ts |
| agentsLastProject | done | lilo-ui/e2e/askBar.spec.ts |
| agentsNotifyDone | done | crates/lilo-app/tests/support/talk.rs |
| agentsProjectFolders | done | lilo-ui/e2e/askBar.spec.ts |
| appIcon | done | crates/lilo-app/tests/support/choices.rs |
| askDownloadLocation | done | crates/lilo-app/tests/support/files.rs |
| autoDeviceSwitching | done | crates/lilo-app/src/setups.rs |
| autoUpdateExtensions | done | crates/lilo-app/tests/support/store.rs |
| autoplayPolicy | done | crates/lilo-app/tests/support/settings.rs |
| blockerAnnoyances | done | crates/lilo-app/src/filters.rs |
| blockerBadware | done | crates/lilo-app/src/filters.rs |
| blockerCookieNotices | done | crates/lilo-app/src/filters.rs |
| blockerRegional | done | crates/lilo-app/src/filters.rs |
| blockerTrackers | done | crates/lilo-app/src/filters.rs |
| clearSiteDataOnQuit | done | crates/lilo-app/tests/support/quit.rs |
| contentBlockerAllowedDomains | done | crates/lilo-app/src/filters.rs |
| contentBlockerEnabled | done | crates/lilo-app/src/filters.rs |
| defaultZoom | done | crates/lilo-app/tests/support/settings.rs |
| emojiRecent | done | lilo-ui/e2e/spaceEditor.spec.ts |
| emojiSkinTone | done | lilo-ui/e2e/spaceEditor.spec.ts |
| emptyWindowOnLaunch | done | crates/lilo-app/tests/support/quit.rs |
| externalLinkDefault | done | crates/lilo-app/tests/support/system.rs |
| externalLinkRules | done | crates/lilo-app/src/links.rs |
| folderAutoLockMinutes | done | crates/lilo-app/tests/support/locks.rs |
| fullRefreshRate | done | crates/lilo-app/tests/support/settings.rs |
| hiddenElements | done | crates/lilo-app/src/filters.rs |
| hideSpaceNames | done | lilo-ui/e2e/spaceLabel.spec.ts |
| holdToQuit | done | crates/lilo-app/src/quit.rs |
| httpsOnly | done | crates/lilo-core/src/session.rs |
| lifecyclePreset | done | crates/lilo-app/tests/support/choices.rs |
| littleWindowHotKey | done | crates/lilo-app/tests/support/choices.rs |
| locale | done | crates/lilo-app/tests/support/choices.rs |
| meetingCard | done | crates/lilo-app/tests/support/services.rs |
| minimumFontSize | done | crates/lilo-app/tests/support/settings.rs |
| onboardingUsage | done | crates/lilo-app/src/onboarding.rs |
| peekPinnedTabLinks | done | crates/lilo-app/tests/support/peek.rs |
| permissionDefault.location | done | crates/lilo-app/tests/support/settings.rs |
| permissionDefault.media | done | crates/lilo-app/tests/support/settings.rs |
| permissionDefault.notifications | done | crates/lilo-app/tests/support/settings.rs |
| pinnedExtensions | done | lilo-ui/src/stores/extensionPins.test.ts |
| preloadTopHit | done | lilo-ui/src/stores/commandBarPreload.test.ts |
| preventCrossSiteTracking | done | crates/lilo-app/tests/support/choices.rs |
| searchEngine | done | lilo-ui/src/stores/commandBarSearch.test.ts |
| searchEngines | done | lilo-ui/e2e/commandBar.spec.ts |
| searchSuggestions | done | crates/lilo-app/tests/support/guard.rs |
| seasonalAppIcon | done | crates/lilo-app/tests/support/choices.rs |
| seenTips | done | lilo-ui/e2e/onboarding.spec.ts |
| sendGPC | done | crates/lilo-app/tests/support/settings.rs |
| showDevelopMenu | done | crates/lilo-app/src/menus/tests.rs |
| sidebarFoldedTrays | done | lilo-ui/e2e/tabStacks.spec.ts |
| sidebarGroupByProject | done | lilo-ui/e2e/tabStacks.spec.ts |
| sidebarGroupByType | done | lilo-ui/e2e/tabStacks.spec.ts |
| sidebarNeverStack | done | crates/lilo-app/tests/support/menus.rs |
| sidebarStackTabs | done | lilo-ui/e2e/tabStacks.spec.ts |
| singleWindow | done | crates/lilo-app/tests/support/settings.rs |
| tabGlance | done | lilo-ui/src/stores/tabPreview.test.ts |
| tabGlanceSize | done | lilo-ui/e2e/tabPreview.spec.ts |
| tabPosition | done | lilo-ui/src/stores/tabLayout.test.ts |
| terminalEnabled | done | crates/lilo-app/tests/support/choices.rs |
| terminalFontFamily | done | crates/lilo-app/tests/support/choices.rs |
| terminalFontSize | done | crates/lilo-app/tests/support/choices.rs |
| terminalLidBatteryFloor | done | crates/lilo-app/tests/support/choices.rs |
| terminalLidClosed | done | crates/lilo-app/tests/support/choices.rs |
| terminalLidFreezeApps | dropped | agreed on 2026-12-22: stopping the other apps takes a helper that signals their processes as root |
| terminalLidMaxHours | done | crates/lilo-app/tests/support/choices.rs |
| terminalLidNeverFreeze | dropped | agreed on 2026-12-22: stopping the other apps takes a helper that signals their processes as root |
| terminalNotifyLongCommands | done | crates/lilo-app/tests/support/choices.rs |
| terminalOptionAsMeta | done | crates/lilo-app/tests/support/choices.rs |
| terminalPreventSleep | done | crates/lilo-app/tests/support/choices.rs |
| terminalScrollbackMB | done | crates/lilo-app/tests/support/choices.rs |
| terminalTheme | done | crates/lilo-app/tests/support/terminals.rs |
| theme | done | crates/lilo-app/tests/support/settings.rs |

## Shortcuts

| Name | State | Proof |
| --- | --- | --- |
| app.settings: Lilo, Settings... | done | crates/lilo-app/tests/support/events.rs |
| app.hide: Lilo, Hide Lilo | done | crates/lilo-app/src/menus/tests.rs |
| app.hideOthers: Lilo, Hide Others | done | crates/lilo-app/src/menus/tests.rs |
| app.quit: Lilo, Quit Lilo | done | crates/lilo-app/src/menus/tests.rs |
| tab.new: File, New Tab | done | crates/lilo-app/tests/support/events.rs |
| window.new: File, New Window | done | crates/lilo-app/tests/restore/checkpoint/snapshot/windows.rs |
| littleWindow.new: File, New Little Window | done | crates/lilo-app/src/menus/tests.rs |
| space.newPrivate: File, New Private Space | done | crates/lilo-app/tests/support/events.rs |
| terminal.newTab: File, New Terminal Tab | done | crates/lilo-app/src/menus/tests.rs |
| terminal.newBeside: File, New Terminal Beside | done | crates/lilo-app/src/menus/tests.rs |
| terminal.newBelow: File, New Terminal Below | done | crates/lilo-app/src/menus/tests.rs |
| agents.ask: File, Ask an Agent | done | crates/lilo-app/tests/support/agents.rs |
| location.open: File, Open Location... | done | crates/lilo-app/tests/support/focus.rs |
| file.open: File, Open File... | done | crates/lilo-app/tests/support/files.rs |
| page.openAsTab: File, Open as Tab | done | crates/lilo-app/tests/support/peek.rs |
| tab.close: File, Close Tab | done | crates/lilo-app/src/menus/tests.rs |
| tab.closeOthers: File, Close Other Tabs | done | crates/lilo-app/tests/support/menus.rs |
| window.close: File, Close Window | done | crates/lilo-app/src/menus/tests.rs |
| page.save: File, Save Page As... | done | crates/lilo-app/tests/support/files.rs |
| page.share: File, Share... | done | crates/lilo-app/tests/support/files.rs |
| page.qrCode: File, Create QR Code... | done | crates/lilo-app/tests/support/files.rs |
| capture.area: File, Capture Selected Area | done | crates/lilo-app/tests/support/captures.rs |
| capture.visible: File, Capture Visible Area | done | crates/lilo-app/tests/support/captures.rs |
| capture.fullPage: File, Capture Full Page | done | crates/lilo-app/tests/support/captures.rs |
| page.print: File, Print... | done | crates/lilo-app/tests/support/files.rs |
| edit.undo: Edit, Undo | done | crates/lilo-app/src/menus/tests.rs |
| edit.redo: Edit, Redo | done | crates/lilo-app/src/menus/tests.rs |
| edit.cut: Edit, Cut | done | crates/lilo-app/src/menus/tests.rs |
| edit.copy: Edit, Copy | done | crates/lilo-app/src/menus/tests.rs |
| page.copyURL: Edit, Copy Page URL | done | crates/lilo-app/tests/support/events.rs |
| page.copyMarkdown: Edit, Copy Page Link as Markdown | done | crates/lilo-app/tests/support/events.rs |
| edit.paste: Edit, Paste | done | crates/lilo-app/src/menus/tests.rs |
| edit.pasteMatchStyle: Edit, Paste and Match Style | done | crates/lilo-app/src/menus/tests.rs |
| edit.selectAll: Edit, Select All | done | crates/lilo-app/src/menus/tests.rs |
| find.show: Edit, Find... | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| find.next: Edit, Find Next | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| find.previous: Edit, Find Previous | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| find.useSelection: Edit, Use Selection for Find | done | crates/lilo-app/tests/support/events.rs |
| spelling.show: Edit, Show Spelling and Grammar | done | crates/lilo-app/src/menus/tests.rs |
| spelling.check: Edit, Check Document Now | done | crates/lilo-app/src/menus/tests.rs |
| sidebar.toggle: View, Toggle Sidebar | done | crates/lilo-app/tests/support/menus.rs |
| toolbar.toggle: View, Toggle Toolbar | done | crates/lilo-app/tests/support/menus.rs |
| tabs.positionLeft: View, Move Tabs to the Left | done | crates/lilo-app/src/menus/tests.rs |
| tabs.positionRight: View, Move Tabs to the Right | done | crates/lilo-app/src/menus/tests.rs |
| tabs.positionTop: View, Move Tabs to the Top | done | crates/lilo-app/src/menus/tests.rs |
| tabs.positionBottom: View, Move Tabs to the Bottom | done | crates/lilo-app/src/menus/tests.rs |
| window.fullScreen: View, Enter Full Screen | done | crates/lilo-app/src/menus/tests.rs |
| page.reload: View, Reload Page | done | crates/lilo-app/tests/support/tools.rs |
| page.reloadFromOrigin: View, Reload Without Cache | done | crates/lilo-app/tests/support/menus.rs |
| page.stop: View, Stop | done | crates/lilo-app/tests/restore/checkpoint/navigation.rs |
| zoom.in: View, Zoom In | done | crates/lilo-app/tests/restore/checkpoint/snapshot/private.rs |
| zoom.out: View, Zoom Out | done | crates/lilo-app/tests/support/events.rs |
| zoom.reset: View, Actual Size | done | crates/lilo-app/tests/restore/checkpoint/snapshot/private.rs |
| page.reader: View, Show Reader | done | crates/lilo-app/tests/support/tools.rs |
| page.translate: View, Translate Page | done | crates/lilo-app/tests/support/tools.rs |
| terminal.showChanges: View, Show Changes | done | crates/lilo-app/tests/support/terminal.rs |
| history.back: History, Back | done | crates/lilo-app/tests/restore/checkpoint.rs |
| history.forward: History, Forward | done | crates/lilo-app/tests/restore/checkpoint/navigation.rs |
| tab.reopenClosed: History, Reopen Last Closed Tab | done | crates/lilo-app/tests/support/menus.rs |
| history.archivedTabs: History, Archived Tabs... | done | crates/lilo-app/tests/support/events.rs |
| history.show: History, Show All History... | done | crates/lilo-app/tests/support/events.rs |
| history.clearBrowsingData: History, Clear Browsing Data... | done | crates/lilo-app/src/menus/tests.rs |
| space.next: Spaces, Next Space | done | crates/lilo-app/tests/support/menus.rs |
| space.previous: Spaces, Previous Space | done | crates/lilo-app/tests/support/menus.rs |
| space.new: Spaces, New Space... | done | crates/lilo-app/tests/support/events.rs |
| space.edit: Spaces, Edit Space... | done | crates/lilo-app/tests/support/events.rs |
| tab.previous: Tab, Show Previous Tab | done | crates/lilo-app/tests/support/menus.rs |
| tab.next: Tab, Show Next Tab | done | crates/lilo-app/tests/support/menus.rs |
| tab.recentNext: Tab, Switch to Recent Tab | done | crates/lilo-app/tests/support/menus.rs |
| tab.recentPrevious: Tab, Switch to Recent Tab Backwards | done | crates/lilo-app/tests/support/events.rs |
| tab.duplicate: Tab, Duplicate Tab | done | crates/lilo-app/tests/restore/checkpoint/snapshot/saved.rs |
| tab.pin: Tab, Pin Tab | done | crates/lilo-app/tests/support/menus.rs |
| tab.bookmark: Tab, Bookmark This Page | done | crates/lilo-app/tests/support/menus.rs |
| tab.moveToNewWindow: Tab, Move to New Window | done | crates/lilo-app/tests/restore/checkpoint/snapshot/windows.rs |
| split.new: Tab, New Split View | done | crates/lilo-core/tests/split.rs |
| split.close: Tab, Separate Split View | done | crates/lilo-app/tests/support/split.rs |
| split.closePane: Tab, Close Split Pane | done | crates/lilo-app/tests/support/events.rs |
| split.maximizePane: Tab, Maximize Split Pane | done | crates/lilo-app/tests/support/split.rs |
| split.movePaneLeft: Tab, Move Pane Left | done | crates/lilo-core/tests/split/moves.rs |
| split.movePaneRight: Tab, Move Pane Right | done | crates/lilo-core/tests/split/moves.rs |
| split.movePaneUp: Tab, Move Pane Up | done | crates/lilo-core/tests/split/moves.rs |
| split.movePaneDown: Tab, Move Pane Down | done | crates/lilo-core/tests/split/moves.rs |
| tab.mute: Tab, Mute Tab | done | crates/lilo-app/tests/support/menus.rs |
| tab.clearUnpinned: Tab, Clear Unpinned Tabs | done | crates/lilo-app/tests/restore/checkpoint/snapshot/batch.rs |
| devtools.inspector: Develop, Show Web Inspector | done | crates/lilo-app/tests/support/devtools.rs |
| devtools.inspectElement: Develop, Inspect Element | done | crates/lilo-app/tests/support/devtools.rs |
| devtools.console: Develop, Show Console | done | crates/lilo-app/tests/support/devtools.rs |
| devtools.responsiveDesign: Develop, Enter Responsive Design Mode | done | crates/lilo-app/tests/support/tools.rs |
| page.viewSource: Develop, View Page Source | done | crates/lilo-app/tests/support/tools.rs |
| devtools.sources: Develop, Show Sources | done | crates/lilo-app/tests/support/devtools.rs |
| app.processManager: Develop, Process Manager | done | crates/lilo-app/src/menus/tests.rs |
| window.minimize: Window, Minimize | done | crates/lilo-app/src/menus/tests.rs |
| window.zoom: Window, Zoom | done | crates/lilo-app/src/menus/tests.rs |
| terminal.nextWaiting: Window, Show Next Waiting Terminal | done | crates/lilo-app/src/menus/tests.rs |
| downloads.show: Window, Downloads | done | crates/lilo-app/tests/support/events.rs |
| help.shortcuts: Help, Keyboard Shortcuts | done | crates/lilo-app/tests/support/events.rs |
| space.select1 to space.select9: Spaces | done | crates/lilo-app/src/menus/tests.rs |
| tab.select1 to tab.select9: Tab, the ninth is the last tab | done | crates/lilo-app/tests/support/menus.rs |
| presets lilo and arc, overrides, conflicts, System Settings shortcuts | done | crates/lilo-app/src/shortcuts.rs |

## Menu bar

| Name | State | Proof |
| --- | --- | --- |
| About Lilo | done | crates/lilo-app/src/menus/tests.rs |
| Check for Updates... | done | crates/lilo-app/examples/update.rs |
| Re-import from Lilo... | dropped | agreed on 2026-12-22: only the Swift Nightly has it, to copy the data of Lilo again. The Rust Nightly starts from its own folder and imports in the onboarding, LILO_PROFILE opens a copy, and a repeated copy would replace what the Nightly kept |
| Settings... | done | crates/lilo-app/tests/support/events.rs |
| Hide Lilo | done | crates/lilo-app/src/menus/tests.rs |
| Hide Others | done | crates/lilo-app/src/menus/tests.rs |
| Show All | done | crates/lilo-app/src/menus/tests.rs |
| Quit Lilo | done | crates/lilo-app/src/menus/tests.rs |
| New Tab | done | crates/lilo-app/tests/support/events.rs |
| New Window | done | crates/lilo-app/tests/restore/checkpoint/snapshot/windows.rs |
| New Little Window | done | crates/lilo-app/src/menus/tests.rs |
| New Private Space | done | crates/lilo-app/tests/support/events.rs |
| New Terminal Tab | done | crates/lilo-app/src/menus/tests.rs |
| New Terminal Beside | done | crates/lilo-app/src/menus/tests.rs |
| New Terminal Below | done | crates/lilo-app/src/menus/tests.rs |
| Ask an Agent | done | crates/lilo-app/tests/support/agents.rs |
| Open Location... | done | crates/lilo-app/tests/support/focus.rs |
| Open File... | done | crates/lilo-app/tests/support/files.rs |
| Open as Tab | done | crates/lilo-app/tests/support/peek.rs |
| Close Tab | done | crates/lilo-app/src/menus/tests.rs |
| Close Other Tabs | done | crates/lilo-app/tests/support/menus.rs |
| Close Window | done | crates/lilo-app/src/menus/tests.rs |
| Save Page As... | done | crates/lilo-app/tests/support/files.rs |
| Share... | done | crates/lilo-app/tests/support/files.rs |
| Create QR Code... | done | crates/lilo-app/tests/support/files.rs |
| Selected Area | done | crates/lilo-app/tests/support/captures.rs |
| Visible Area | done | crates/lilo-app/tests/support/captures.rs |
| Full Page | done | crates/lilo-app/tests/support/captures.rs |
| Print... | done | crates/lilo-app/tests/support/files.rs |
| Undo | done | crates/lilo-app/src/menus/tests.rs |
| Redo | done | crates/lilo-app/src/menus/tests.rs |
| Cut | done | crates/lilo-app/src/menus/tests.rs |
| Copy | done | crates/lilo-app/src/menus/tests.rs |
| Copy Page URL | done | crates/lilo-app/tests/support/events.rs |
| Copy Page Link as Markdown | done | crates/lilo-app/tests/support/events.rs |
| Paste | done | crates/lilo-app/src/menus/tests.rs |
| Paste and Match Style | done | crates/lilo-app/src/menus/tests.rs |
| Delete | done | crates/lilo-app/src/menus/tests.rs |
| Select All | done | crates/lilo-app/src/menus/tests.rs |
| Find... | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| Find Next | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| Find Previous | done | crates/lilo-app/tests/restore/checkpoint/snapshot/find.rs |
| Use Selection for Find | done | crates/lilo-app/tests/support/events.rs |
| Show Spelling and Grammar | done | crates/lilo-app/src/menus/tests.rs |
| Check Document Now | done | crates/lilo-app/src/menus/tests.rs |
| Check Spelling While Typing | done | crates/lilo-app/tests/support/menus.rs |
| Check Grammar With Spelling | done | crates/lilo-app/src/spelling.rs |
| Correct Spelling Automatically | done | crates/lilo-app/tests/support/menus.rs |
| Show Substitutions | done | crates/lilo-app/src/menus/tests.rs |
| Smart Quotes | done | crates/lilo-app/tests/support/menus.rs |
| Smart Dashes | done | crates/lilo-app/tests/support/menus.rs |
| Text Replacement | done | crates/lilo-app/tests/support/menus.rs |
| Make Upper Case | done | crates/lilo-app/src/menus/tests.rs |
| Make Lower Case | done | crates/lilo-app/src/menus/tests.rs |
| Capitalize | done | crates/lilo-app/src/menus/tests.rs |
| Start Speaking | done | crates/lilo-app/src/menus/tests.rs |
| Stop Speaking | done | crates/lilo-app/src/menus/tests.rs |
| Hide Sidebar | done | crates/lilo-app/tests/support/menus.rs |
| Hide Toolbar | done | crates/lilo-app/tests/support/menus.rs |
| Enter Full Screen | done | crates/lilo-app/src/menus/tests.rs |
| Reload Page | done | crates/lilo-app/tests/support/tools.rs |
| Reload Without Cache | done | crates/lilo-app/tests/support/menus.rs |
| Stop | done | crates/lilo-app/tests/restore/checkpoint/navigation.rs |
| Zoom In | done | crates/lilo-app/tests/restore/checkpoint/snapshot/private.rs |
| Zoom Out | done | crates/lilo-app/tests/support/events.rs |
| Actual Size | done | crates/lilo-app/tests/restore/checkpoint/snapshot/private.rs |
| Show Reader | done | crates/lilo-app/tests/support/tools.rs |
| Translate Page | done | crates/lilo-app/tests/support/tools.rs |
| Show Changes | done | crates/lilo-app/tests/support/terminal.rs |
| Back | done | crates/lilo-app/tests/restore/checkpoint.rs |
| Forward | done | crates/lilo-app/tests/restore/checkpoint/navigation.rs |
| Reopen Last Closed Tab | done | crates/lilo-app/tests/support/menus.rs |
| Archived Tabs... | done | crates/lilo-app/tests/support/events.rs |
| Show All History... | done | crates/lilo-app/tests/support/events.rs |
| Clear Browsing Data... | done | crates/lilo-app/src/menus/tests.rs |
| Next Space | done | crates/lilo-app/tests/support/menus.rs |
| Previous Space | done | crates/lilo-app/tests/support/menus.rs |
| New Space... | done | crates/lilo-app/tests/support/events.rs |
| Edit Space... | done | crates/lilo-app/tests/support/events.rs |
| Show Previous Tab | done | crates/lilo-app/tests/support/menus.rs |
| Show Next Tab | done | crates/lilo-app/tests/support/menus.rs |
| Duplicate Tab | done | crates/lilo-app/tests/restore/checkpoint/snapshot/saved.rs |
| Pin Tab | done | crates/lilo-app/tests/support/menus.rs |
| Bookmark This Page | done | crates/lilo-app/tests/support/menus.rs |
| Move to New Window | done | crates/lilo-app/tests/restore/checkpoint/snapshot/windows.rs |
| New Split View | done | crates/lilo-core/tests/split.rs |
| Separate Split View | done | crates/lilo-app/tests/support/split.rs |
| Close Split Pane | done | crates/lilo-app/tests/support/events.rs |
| Maximize Split Pane | done | crates/lilo-app/tests/support/split.rs |
| Left | done | crates/lilo-core/tests/split/moves.rs |
| Right | done | crates/lilo-core/tests/split/moves.rs |
| Top | done | crates/lilo-core/tests/split/moves.rs |
| Bottom | done | crates/lilo-core/tests/split/moves.rs |
| Mute Tab | done | crates/lilo-app/tests/support/menus.rs |
| Keep Awake Until Done | done | crates/lilo-app/src/terminal/awake.rs |
| Clear Unpinned Tabs | done | crates/lilo-app/tests/restore/checkpoint/snapshot/batch.rs |
| Show Web Inspector | done | crates/lilo-app/tests/support/devtools.rs |
| Inspect Element | done | crates/lilo-app/tests/support/devtools.rs |
| Show Console | done | crates/lilo-app/tests/support/devtools.rs |
| View Page Source | done | crates/lilo-app/tests/support/tools.rs |
| Show Sources | done | crates/lilo-app/tests/support/devtools.rs |
| Enter Responsive Design Mode | done | crates/lilo-app/tests/support/tools.rs |
| Toggle Page Profiling | done | crates/lilo-app/tests/support/devtools.rs |
| Process Manager | done | crates/lilo-app/src/menus/tests.rs |
| Load Unpacked Extension... | done | crates/lilo-app/tests/support/extensions.rs |
| Design System | done | crates/lilo-app/src/menus/tests.rs |
| Minimize | done | crates/lilo-app/src/menus/tests.rs |
| Zoom | done | crates/lilo-app/src/menus/tests.rs |
| Show Next Waiting Terminal | done | crates/lilo-app/src/menus/tests.rs |
| Downloads | done | crates/lilo-app/tests/support/events.rs |
| Bring All to Front | done | crates/lilo-app/src/menus/tests.rs |
| Lilo Help | done | crates/lilo-app/src/menus.rs |
| What's New | done | crates/lilo-app/src/menus/tests.rs |
| Keyboard Shortcuts | done | crates/lilo-app/tests/support/events.rs |
| Replay Onboarding | done | crates/lilo-app/src/menus/tests.rs |
| Diagnostics | done | crates/lilo-app/src/menus/tests.rs |
| Record Performance Session | done | crates/lilo-app/src/menus/tests.rs |
| Report an Issue... | done | crates/lilo-app/src/diagnostics.rs |
| Report a Broken Page... | done | crates/lilo-app/src/diagnostics.rs |
| No History | done | crates/lilo-app/src/tabs.rs |
| Add Extension... | done | crates/lilo-app/tests/support/addons/commands.rs |
| Open Popup | done | crates/lilo-app/tests/support/extensions.rs |
| Manage Extensions | done | crates/lilo-app/tests/support/addons/commands.rs |
| Check for Extension Updates | done | crates/lilo-app/tests/support/addons/commands.rs |
| Import and Relaunch | dropped | agreed on 2026-12-22: the button of Re-import from Lilo... |
| Cancel | dropped | agreed on 2026-12-22: the other button of Re-import from Lilo... |

## Menus of AgentBackgroundHost.swift

| Name | State | Proof |
| --- | --- | --- |
| Open for agents | done | crates/lilo-app/src/status.rs |
| Show Lilo | done | crates/lilo-app/src/status.rs |
| Quit Lilo | done | crates/lilo-app/src/status.rs |

## Menus of AppDelegate.swift

| Name | State | Proof |
| --- | --- | --- |
| New Window | done | crates/lilo-app/src/system.rs |
| Quit | done | crates/lilo-app/tests/support/shell.rs |
| Cancel | done | crates/lilo-app/tests/support/shell.rs |

## Menus of KeepAwakeStatusItem.swift

| Name | State | Proof |
| --- | --- | --- |
| Let sleep | done | crates/lilo-app/src/status.rs |

## Menus of StitchTabHost+Extensions.swift

| Name | State | Proof |
| --- | --- | --- |
| Remove | done | crates/lilo-app/tests/support/extensions.rs |
| Cancel | done | crates/lilo-app/tests/support/extensions.rs |

## Menus of TerminalView+Input.swift

| Name | State | Proof |
| --- | --- | --- |
| Paste | done | crates/lilo-app/tests/support/terminals.rs |
| Cancel | done | crates/lilo-app/tests/support/terminals.rs |
| Copy | done | crates/lilo-app/tests/support/terminals.rs |
| Select All | done | crates/lilo-app/tests/support/terminals.rs |
| Clear Screen | done | crates/lilo-app/tests/support/terminals.rs |

## Menus of ContextMenuBuilder.swift

| Name | State | Proof |
| --- | --- | --- |
| Back | done | crates/lilo-app/tests/support/files.rs |
| Forward | done | crates/lilo-app/tests/support/files.rs |
| Reload | done | crates/lilo-app/tests/support/files.rs |
| Copy Page URL | done | crates/lilo-app/tests/support/files.rs |
| Bookmark This Page | done | crates/lilo-app/tests/support/files.rs |
| Translate Page | done | crates/lilo-app/tests/support/files.rs |
| Search with %@ | done | crates/lilo-app/tests/support/files.rs |
| Search Image with %@ | done | crates/lilo-app/tests/support/files.rs |
| Open Link in New Tab | done | crates/lilo-app/tests/support/files.rs |
| Open Link in New Window | done | crates/lilo-app/tests/support/files.rs |
| Open Link in New Private Space | done | crates/lilo-app/tests/support/files.rs |
| Open Link in Split View | done | crates/lilo-app/tests/support/files.rs |
| Open Link in Little Window | done | crates/lilo-app/tests/support/files.rs |
| Download Image | done | crates/lilo-app/tests/support/files.rs |
| Download Linked File | done | crates/lilo-app/tests/support/files.rs |
| Inspect Element | done | crates/lilo-app/tests/support/files.rs |
| Items of extensions | done | crates/lilo-app/src/addons/menus.rs |

## Menus of MainWindowController+ContextMenus.swift

| Name | State | Proof |
| --- | --- | --- |
| Move to Folder | done | crates/lilo-app/tests/support/menus.rs |
| Move to Space | done | crates/lilo-app/tests/support/menus.rs |
| Move Tabs to Space | done | crates/lilo-app/tests/support/menus.rs |
| Open | done | crates/lilo-app/tests/support/menus.rs |
| Open in New Tab | done | crates/lilo-app/tests/support/menus.rs |
| Delete | done | crates/lilo-app/tests/support/menus.rs |
| Cancel | done | crates/lilo-app/tests/support/shell.rs |
| Move Stack to Space | done | crates/lilo-app/tests/support/menus.rs |
| Never Stack | done | crates/lilo-app/tests/support/menus.rs |
| Tab Position | done | crates/lilo-app/tests/support/menus.rs |
| Close | done | crates/lilo-app/tests/support/shell.rs |

## Extension APIs

The `chrome.*` calls the engine leaves to Lilo.

| Name | State | Proof |
| --- | --- | --- |
| search.query | done | crates/lilo-app/tests/support/addons/commands.rs |
| browsingData.remove | done | crates/lilo-app/tests/support/addons/apis.js |
| browsingData.settings | done | crates/lilo-app/tests/support/addons/apis.js |
| downloads.download | done | crates/lilo-app/tests/support/addons/apis.js |
| downloads.search | done | crates/lilo-app/tests/support/addons/apis.js |
| downloads.pause | done | crates/lilo-app/tests/support/addons/apis.js |
| downloads.resume | done | crates/lilo-app/tests/support/addons/apis.js |
| downloads.cancel | done | crates/lilo-app/tests/support/addons/apis.js |
| downloads.erase | done | crates/lilo-app/tests/support/addons/apis.js |
| downloads.open | done | crates/lilo-app/tests/support/addons/apis.js |
| downloads.show | done | crates/lilo-app/tests/support/addons/apis.js |
| downloads.showDefaultFolder | done | crates/lilo-app/tests/support/addons/apis.js |
| downloads.removeFile | done | crates/lilo-app/tests/support/addons/apis.js |
| downloads.acceptDanger | done | crates/lilo-app/tests/support/addons/apis.js |
| downloads.getFileIcon | done | crates/lilo-app/tests/support/addons/apis.js |
| identity.getAuthToken | done | crates/lilo-app/tests/support/addons/apis.js |
| identity.launchWebAuthFlow | done | crates/lilo-app/tests/support/addons/apis.js |
| identity.removeCachedAuthToken | done | crates/lilo-app/tests/support/addons/apis.js |
| identity.clearAllCachedAuthTokens | done | crates/lilo-app/tests/support/addons/apis.js |
| identity.getProfileUserInfo | done | crates/lilo-app/tests/support/addons/apis.js |
| idle.queryState | done | crates/lilo-app/tests/support/addons/apis.js |
| idle.setDetectionInterval | done | crates/lilo-app/tests/support/addons/apis.js |
| notifications.create | done | crates/lilo-app/tests/support/addons/apis.js |
| notifications.update | done | crates/lilo-app/tests/support/addons/apis.js |
| notifications.clear | done | crates/lilo-app/tests/support/addons/apis.js |
| notifications.getAll | done | crates/lilo-app/tests/support/addons/apis.js |
| notifications.getPermissionLevel | done | crates/lilo-app/tests/support/addons/apis.js |
| power.requestKeepAwake | done | crates/lilo-app/tests/support/addons/apis.js |
| power.releaseKeepAwake | done | crates/lilo-app/tests/support/addons/apis.js |
| runtime.connectNative | done | crates/lilo-app/tests/support/addons/apis.js |
| runtime.sendNativeMessage | done | crates/lilo-app/tests/support/addons/apis.js |
| sessions.getRecentlyClosed | done | crates/lilo-app/tests/support/addons/apis.js |
| sessions.restore | done | crates/lilo-app/tests/support/addons/apis.js |
| system.cpu.getInfo | done | crates/lilo-app/tests/support/addons/apis.js |
| system.display.getInfo | done | crates/lilo-app/tests/support/addons/apis.js |
| system.memory.getInfo | done | crates/lilo-app/tests/support/addons/apis.js |
| system.storage.getInfo | done | crates/lilo-app/tests/support/addons/apis.js |
| tabGroups.get | done | crates/lilo-app/tests/support/addons/apis.js |
| tabGroups.query | done | crates/lilo-app/tests/support/addons/apis.js |
| tabGroups.update | done | crates/lilo-app/tests/support/addons/apis.js |
| tabGroups.move | done | crates/lilo-app/tests/support/addons/apis.js |
| tabs.group | done | crates/lilo-app/tests/support/addons/apis.js |
| tabs.ungroup | done | crates/lilo-app/tests/support/addons/apis.js |
| topSites.get | done | crates/lilo-app/tests/support/addons/apis.js |
| tts.speak | done | crates/lilo-app/tests/support/addons/apis.js |
| tts.stop | done | crates/lilo-app/tests/support/addons/apis.js |
| tts.pause | done | crates/lilo-app/tests/support/addons/apis.js |
| tts.resume | done | crates/lilo-app/tests/support/addons/apis.js |
| tts.isSpeaking | done | crates/lilo-app/tests/support/addons/apis.js |
| tts.getVoices | done | crates/lilo-app/tests/support/addons/apis.js |
| windows.remove | done | crates/lilo-app/tests/support/addons/apis.js |

## Features

| Name | State | Proof |
| --- | --- | --- |
| Tabs, Spaces, profiles, private Spaces, session restore | done | crates/lilo-app/tests/restore/checkpoint/snapshot.rs |
| Sidebar with tab folders nested up to five levels, pinning, drag-to-reorder, auto-archive of idle unpinned tabs, and tab sound and capture shown on the favicon | done | crates/lilo-app/tests/support/shell.rs |
| An option to hide the address bar, or only its toolbar apart from the tabs | done | lilo-ui/e2e/tabPosition.spec.ts |
| A history page with a per-visit journal, a day's visits folded by site | done | lilo-ui/src/components/history/historyPageModel.test.ts |
| A profiles page in Settings and a New Space panel (name, icon, color, profile) | done | crates/lilo-app/tests/restore/checkpoint/snapshot/profiles.rs |
| Peek (a link from a pinned tab, or a Shift-click, opens over the page) and page popups in a window of their own | done | crates/lilo-app/tests/support/peek.rs |
| Little window with a global shortcut, and link rules that send links from other apps to a Space or a Little window | done | crates/lilo-app/tests/support/little.rs |
| Import from Arc, Chromium browsers, Firefox, Zen and Safari: bookmarks, tabs and Spaces, history, cookies, extensions | done | crates/lilo-app/tests/support/store.rs |
| Fully custom keyboard shortcuts, with the Lilo and Arc presets, and a `Ctrl+Tab` switcher in recent order | done | crates/lilo-app/tests/support/keys.rs |
| Onboarding with browser import and password manager install | done | crates/lilo-app/tests/support/store.rs |
| Chrome MV3 extensions (WKWebExtension + Gap APIs) with native Web Store install, optional permissions granted at Lilo's prompt, and an Extensions popover to pin, manage and add them | done | crates/lilo-app/tests/support/addons/commands.rs |
| Content blocking (EasyList/EasyPrivacy/uBO lists, cosmetic and procedural filtering, scriptlets), paused per site on every layer | done | crates/lilo-app/tests/support/guard.rs |
| Command palette with ranking and ghost completion | done | lilo-ui/src/stores/commandBarResultKeys.test.ts |
| Reader mode, screenshots (a floating capture card and a markup editor), media controls in the sidebar | done | crates/lilo-app/tests/support/captures.rs |
| Tab lifecycle and memory management, process manager and diagnostics | done | crates/lilo-app/tests/support/system.rs |
| Downloads (speed/ETA, quarantine, notifications), find in page, share menu, QR codes | done | crates/lilo-app/tests/support/files.rs |
| Privacy controls (GPC, HTTPS-Only, clear browsing data, website data manager) | done | crates/lilo-app/tests/restore/checkpoint/snapshot/downloads/files.rs |
| Terminal tabs (libghostty-vt core, native Metal renderer, zsh shell integration), a Changes view of the working tree's diff, and keep-awake while a command runs | done | crates/lilo-app/tests/support/terminal.rs |
| Split view, page translation | done | crates/lilo-app/tests/support/split.rs |
| Tab sharing in screen-share calls (`getDisplayMedia`): a picker with previews, suggestions and folders, and switching the shared tab without a cut from the call card | done | crates/lilo-app/tests/support/share.rs |
| Multiple windows over shared Spaces, with per-window selection and windows restored on relaunch | done | crates/lilo-app/tests/restore/checkpoint/snapshot/windows.rs |
| Accessibility: VoiceOver in the Changes view, the terminal and the other native views, full keyboard reach, Reduce motion and Increase contrast | done | crates/lilo-app/tests/support/access.rs |
| Localization in 15 languages: English, French, Spanish, German, Italian, Dutch, Polish, Turkish, Ukrainian, Russian, Brazilian Portuguese, Japanese, Korean, Simplified and Traditional Chinese | done | crates/lilo-app/src/words.rs |
| Signed, notarized DMG built by CI from a tag, a Homebrew cask, and signed updates through Sparkle, with the release highlights shown after an update | untested | release.yml has not run: it needs a tag, the Apple secrets and STITCH_TOKEN |
| AppleScript dictionary | done | crates/lilo-app/tests/support/services.rs |
| Bookmarks in Spotlight | done | crates/lilo-app/tests/support/extensions.rs |
| Screen Time | done | crates/lilo-app/tests/support/shell.rs |
| Shortcuts actions and a Focus filter | done | crates/lilo-app/tests/support/intents.rs |
| Opt-in AI agent control over local MCP, with Claude in Chrome's tool set (no AI built in): an Agents Space, agent icons in the bottom bar, agent pages in Lilo violet with a mascot cursor, and an approval gate for consequential actions | done | crates/lilo-app/tests/support/agents.rs |
| Opt-in conversations with your own agents over the Agent Client Protocol (Claude Agent, Codex, Gemini CLI, Copilot...), with your subscriptions: `⇧⌘A` from any page, conversations as sidebar rows with the pages the agent opens, answers from the sidebar, checkpoints and worktrees; without a project, only the web and Lilo's own tools can be asked for | done | crates/lilo-core/src/conversations/tests.rs |
