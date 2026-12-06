import AppKit

extension BrowserContext {
    /// A Space opens anew at launch, on no tab with its pinned and bookmarked tabs back on their home page, when set to
    /// or after an absence longer than it keeps idle tabs.
    func startsFresh(_ space: Space) -> Bool {
        settingsStore?.emptyWindowOnLaunch == true
            || (space.archiveAfterHours > 0 && (launchAbsence ?? 0) > Double(space.archiveAfterHours) * 3600)
    }

    /// A tab playing sound, in a call or in Picture in Picture, holding unsaved input or driven by an
    /// agent: neither the idle sweep nor Clear takes it.
    func isBusy(_ tab: Tab, engine: WKWebViewTab?) -> Bool {
        tab.isAudioPlaying || tab.isMicrophoneActive || tab.isCameraActive || tab.isScreenSharing || tab.isInCall
            || tab.isAgentControlled || tab.neverSleep || tab.hasUnsavedFormData || engine?.isInPictureInPicture == true
    }

    /// Runs `archiveIdleTabs` every few minutes while Lilo is active, the first pass right after launch: in the
    /// background the timer is suspended, and on return a pass already due runs a few seconds later.
    func startArchiveSweep() {
        guard archiveSweepTimer == nil, !ProcessInfo.isRunningUnderXCTest else { return }
        let timer = DispatchSource.makeTimerSource(queue: .main)
        timer.schedule(deadline: .now() + 5, repeating: 300, leeway: .seconds(60))
        timer.setEventHandler { [weak self] in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.archiveSweepLastPass = Date()
                self.archiveIdleTabs()
            }
        }
        timer.resume()
        archiveSweepTimer = timer
        let center = NotificationCenter.default
        center.addObserver(forName: NSApplication.didResignActiveNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self, !self.archiveSweepSuspended else { return }
                self.archiveSweepSuspended = true
                self.archiveSweepTimer?.suspend()
            }
        }
        center.addObserver(forName: NSApplication.didBecomeActiveNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self, self.archiveSweepSuspended else { return }
                self.archiveSweepSuspended = false
                // Rescheduled first: resumed as is, a deadline missed while suspended fires at once, mid app switch.
                let sinceLastPass = self.archiveSweepLastPass.map { Date().timeIntervalSince($0) } ?? .infinity
                self.archiveSweepTimer?.schedule(deadline: .now() + max(5, 300 - sinceLastPass), repeating: 300, leeway: .seconds(60))
                self.archiveSweepTimer?.resume()
            }
        }
        if !NSApp.isActive {
            archiveSweepSuspended = true
            timer.suspend()
        }
    }

    /// Archives the top-level unpinned web tabs of the loaded Spaces left longer than their Space's
    /// delay, except one a window shows, a Space's active tab, and a busy one; forgets those archived
    /// longer than lilo-core keeps them. Returns what it archived.
    @discardableResult
    func archiveIdleTabs(now: Date = Date()) -> [Tab] {
        guard let spaceManager, let commander = windows.activeWindow ?? windows.windows.first else { return [] }
        for core in browserState.cores() {
            if let expired = try? core.tabs("archive.expire"), !expired.archive.isEmpty { archiveChanged(expired.archive) }
        }
        var archived: [Tab] = []
        var shown = browserState.displayedTabIds
        for window in windows.windows {
            for id in [window.tabManager.activeTabId, window.tabDock.engineId, window.floatingTabPanel.hostedEngineId, window.documentPiP.openerId] {
                if let id { shown.insert(id) }
            }
        }
        for space in spaceManager.spaces where space.archiveAfterHours > 0 {
            guard let snapshot = browserState.space(id: space.id), let core = browserState.core(space.id) else { continue }
            let activeTabId = browserState.history(of: space.id).last
            let cutoff = now.addingTimeInterval(-Double(space.archiveAfterHours) * 3600).timeIntervalSince1970 * 1000
            let host = browserState.liveHost(for: space.id)
            var idle: [Tab] = []
            for (id, fields) in core.tabFields(inSpace: space.id, ["viewedAt"]) {
                guard let viewedAt = fields["viewedAt"] as? Double, viewedAt < cutoff, id != activeTabId, !shown.contains(id),
                      let stored = core.tab(id), stored.kind == .web, stored.url != nil else { continue }
                let tab = browserState.runtimeOverlay.applied(to: stored)
                if !isBusy(tab, engine: host?.engine(for: id) ?? snapshot.engines[id]) { idle.append(tab) }
            }
            guard !idle.isEmpty else { continue }
            let ids = idle.map(\.id)
            guard (try? commander.applyBrowserCommand(.archiveTabs(spaceId: space.id, tabIds: ids, keepsIndex: false))) != nil else { continue }
            if let window = windows.windows(showing: space.id).first {
                window.releaseRuntime(ofTabs: ids)
            } else {
                browserState.discardParkedEngines(Set(ids), spaceId: space.id) { discardEngine($0) }
            }
            archived += idle
        }
        return archived
    }

    /// Each window showing a space whose archive changed gets its list again.
    func archiveChanged(_ spaceIds: [UUID]) {
        for window in windows.windows where window.tabManager.currentSpaceId.map(spaceIds.contains) == true {
            window.sendArchivedTabs()
        }
    }
}
