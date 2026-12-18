import Foundation

/// Represents a browser tab with all its metadata.
struct Tab: Sendable, Equatable {
    static let placeholderTitle = "New Tab"

    enum Kind: String, Sendable {
        /// `changes` shows the diff of the repository at `cwd`; `agent` is a conversation with an ACP agent,
        /// the first tab of its own folder, whose other tabs are the pages the agent opened.
        case web, terminal, changes, agent
    }

    let id: UUID
    var url: URL?
    var title: String
    var faviconDominantColor: String?
    /// Runtime only: the address the favicon came from, which extensions read as `favIconUrl`.
    var faviconURL: URL?
    /// The solid color along the page's top edge, else hex stops read off that edge.
    var pageColor: String?
    var isPinned: Bool
    var isBookmarked: Bool
    var isClosed: Bool
    var homeURL: URL?
    var homeTitle: String?
    var homeFaviconDominantColor: String?
    /// Pinned and bookmarked tabs: the user's name for the tab, shown in the sidebar and previews; the window title, history and
    /// extensions keep `title`.
    var customTitle: String?
    /// The user asked to keep this tab loaded: lifecycle never freezes or discards it, and auto-archive skips it.
    var neverSleep = false
    var isAudioPlaying: Bool = false
    var lastAudioStoppedAt: Date?
    /// Runtime only: paused from the sidebar media card, which keeps it there ready to play again.
    var pausedFromCardAt: Date?
    var isMuted: Bool = false
    var isMicrophoneActive: Bool = false
    var isMicrophoneMuted: Bool = false
    var isCameraActive: Bool = false
    var isScreenSharing: Bool = false
    var hasPopup: Bool = false
    /// Runtime only: an agent drives this tab, so lifecycle never freezes or discards it.
    var isAgentControlled = false
    /// When capture (mic/camera/screen) last transitioned from on to off. Drives a retention grace
    /// period that mirrors `lastAudioStoppedAt`, so a tab still in a call survives WebKit's transient
    /// `.none` capture-state blips (mute/unmute, device switch, track renegotiation) without being trimmed.
    var lastCaptureStoppedAt: Date?
    var lastActiveAt: Date?
    var isNotSecure = false
    /// Web tabs, runtime only: a window the page asked for without a click was refused since it committed.
    var hasBlockedPopup = false
    /// Web tabs, runtime only: the page runs on Stitch instead of WebKit.
    var isOnStitch = false
    var groupId: UUID?
    var spaceId: UUID?
    var windowId: UUID?
    var kind = Kind.web
    /// Terminal tabs: the shell's working directory, where a restored tab starts again. Agent tabs: the project.
    var cwd: String?
    /// Agent tabs: the agent's id in the ACP registry, and its session, resumed with `session/load`.
    var agentId: String?
    var agentSessionId: String?
    /// Terminal tabs: the last interactive or long command, typed at a restored tab's first prompt.
    var resumeCommand: String?
    /// Terminal tabs, runtime only: the branch checked out in `cwd`, empty outside a repository.
    var gitBranch = ""
    /// Terminal and agent tabs, runtime only: the main folder of `cwd`'s repository, the sidebar's project.
    var project = ""
    /// Terminal tabs, runtime only: lines added and removed in that repository against HEAD.
    var diffAdded = 0
    var diffRemoved = 0
    /// Terminal tabs, runtime only: a `TerminalSession.State` raw value, empty before the shell runs.
    var terminalState = ""
    /// Terminal tabs, runtime only: the running or last command, and how it went.
    var terminalCommand = ""
    var terminalStartedAt: Date?
    var terminalExitCode: Int32 = 0
    var terminalDuration: TimeInterval = 0
    var hasUnreadOutput = false
    /// Web tabs, runtime only: the page posted a notification while the tab was not shown.
    var hasUnreadNotification = false
    /// Runtime only: when the terminal's running program, or a page dialog held until the tab shows, started waiting for an answer.
    var awaitingInputSince: Date?

    init(
        id: UUID = UUID(), url: URL? = nil, title: String = "New Tab",
        faviconDominantColor: String? = nil,
        isPinned: Bool = false, isBookmarked: Bool = false, isClosed: Bool = false,
        homeURL: URL? = nil, homeTitle: String? = nil,
        homeFaviconDominantColor: String? = nil,
        groupId: UUID? = nil, spaceId: UUID? = nil, windowId: UUID? = nil,
        kind: Kind = .web, cwd: String? = nil, resumeCommand: String? = nil, customTitle: String? = nil,
        agentId: String? = nil, agentSessionId: String? = nil
    ) {
        self.id = id; self.url = url; self.title = title
        self.faviconDominantColor = faviconDominantColor
        self.isPinned = isPinned; self.isBookmarked = isBookmarked; self.isClosed = isClosed
        self.homeURL = homeURL
        self.homeTitle = homeTitle
        self.homeFaviconDominantColor = homeFaviconDominantColor
        self.groupId = groupId
        self.spaceId = spaceId; self.windowId = windowId
        self.kind = kind; self.cwd = cwd; self.resumeCommand = resumeCommand
        self.customTitle = customTitle
        self.agentId = agentId; self.agentSessionId = agentSessionId
    }

    static func fallbackTitle(for url: URL?) -> String {
        guard let url else { return placeholderTitle }

        if let host = url.host, !host.isEmpty {
            let path = url.path == "/" ? "" : url.path
            let query = url.query.map { "?\($0)" } ?? ""
            let fragment = url.fragment.map { "#\($0)" } ?? ""
            let display = host + path + query + fragment
            if !display.isEmpty {
                return display
            }
        }

        let absoluteString = url.absoluteString.trimmingCharacters(in: .whitespacesAndNewlines)
        return absoluteString.isEmpty ? placeholderTitle : absoluteString
    }

    func matchesHomeURL(_ currentURL: URL?) -> Bool {
        guard let homeURL, let currentURL else { return false }
        // Fast path: identical strings need no normalization, the common "tab sitting at its
        // home URL" case, hit on every navigation/favicon event for pinned/bookmarked tabs.
        if homeURL.absoluteString == currentURL.absoluteString { return true }
        // Otherwise normalize equivalent URL forms (e.g. trailing slash/default port) while still
        // distinguishing different paths/query for home matching.
        return Self.homeURLMatchKey(for: homeURL) == Self.homeURLMatchKey(for: currentURL)
    }

    private static func homeURLMatchKey(for url: URL?) -> String? {
        guard let url else { return nil }
        guard let components = URLComponents(url: url, resolvingAgainstBaseURL: false),
              let rawScheme = components.scheme,
              let rawHost = components.host else {
            let absolute = url.absoluteString.trimmingCharacters(in: .whitespacesAndNewlines)
            return absolute.isEmpty ? nil : absolute
        }

        let scheme = rawScheme.lowercased()
        let host = rawHost.lowercased()
        let port = components.port ?? defaultPort(for: scheme)
        let path = components.percentEncodedPath.isEmpty ? "/" : components.percentEncodedPath
        let query = components.percentEncodedQuery ?? ""
        return "\(scheme)://\(host):\(port ?? -1)\(path)?\(query)"
    }

    private static func defaultPort(for scheme: String) -> Int? {
        switch scheme {
        case "http":
            return 80
        case "https":
            return 443
        default:
            return nil
        }
    }

    /// Serializable dictionary for bridge communication.
    /// Built via exhaustive switch over `TabBridgeField.allCases`, adding a schema field
    /// is a compile error until Swift handles it here.
    var bridgeData: [String: Any] {
        var data = [String: Any](minimumCapacity: TabBridgeField.allCases.count)
        for field in TabBridgeField.allCases {
            switch field {
            case .id:
                data[field.rawValue] = id.uuidString
            case .url:
                data[field.rawValue] = url?.absoluteString ?? ""
            case .title:
                data[field.rawValue] = title
            case .customTitle:
                data[field.rawValue] = customTitle ?? ""
            case .homeTitle:
                if isPinned || isBookmarked, let homeURL, url != nil, !matchesHomeURL(url) {
                    data[field.rawValue] = homeTitle.flatMap { $0.isEmpty ? nil : $0 } ?? Tab.fallbackTitle(for: homeURL)
                } else {
                    data[field.rawValue] = ""
                }
            case .isPinned:
                data[field.rawValue] = isPinned
            case .neverSleep:
                data[field.rawValue] = neverSleep
            case .isBookmarked:
                data[field.rawValue] = isBookmarked
            case .isClosed:
                data[field.rawValue] = isClosed
            case .isAudioPlaying:
                data[field.rawValue] = isAudioPlaying
            case .isMuted:
                data[field.rawValue] = isMuted
            case .isMicrophoneActive:
                data[field.rawValue] = isMicrophoneActive
            case .isMicrophoneMuted:
                data[field.rawValue] = isMicrophoneMuted
            case .isCameraActive:
                data[field.rawValue] = isCameraActive
            case .isScreenSharing:
                data[field.rawValue] = isScreenSharing
            case .hasPopup:
                data[field.rawValue] = hasPopup
            case .isNotSecure:
                data[field.rawValue] = isNotSecure
            case .hasBlockedPopup:
                data[field.rawValue] = hasBlockedPopup
            case .isOnStitch:
                data[field.rawValue] = isOnStitch
            case .faviconDominantColor:
                // Empty, not omitted, when nil: the UI merges patches key by key, so an omitted key
                // would keep the previous site's color.
                data[field.rawValue] = faviconDominantColor ?? ""
            case .pageColor:
                data[field.rawValue] = pageColor ?? ""
            case .groupId:
                if let groupId { data[field.rawValue] = groupId.uuidString }
            case .spaceId:
                if let spaceId { data[field.rawValue] = spaceId.uuidString }
            case .kind:
                data[field.rawValue] = kind.rawValue
            case .cwd:
                data[field.rawValue] = cwd ?? ""
            case .agentId:
                data[field.rawValue] = agentId ?? ""
            case .gitBranch:
                data[field.rawValue] = gitBranch
            case .project:
                data[field.rawValue] = project
            case .diffAdded:
                data[field.rawValue] = Double(diffAdded)
            case .diffRemoved:
                data[field.rawValue] = Double(diffRemoved)
            case .terminalState:
                data[field.rawValue] = terminalState
            case .terminalCommand:
                data[field.rawValue] = terminalCommand
            case .terminalStartedAt:
                data[field.rawValue] = (terminalStartedAt?.timeIntervalSince1970 ?? 0) * 1000
            case .terminalExitCode:
                data[field.rawValue] = Double(terminalExitCode)
            case .terminalDuration:
                data[field.rawValue] = terminalDuration
            case .hasUnreadOutput:
                data[field.rawValue] = hasUnreadOutput
            case .hasUnreadNotification:
                data[field.rawValue] = hasUnreadNotification
            case .awaitingInputSince:
                data[field.rawValue] = (awaitingInputSince?.timeIntervalSince1970 ?? 0) * 1000
            }
        }
        return data
    }
}

private struct TabRuntimeState: Equatable, Sendable {
    let faviconURL: URL?
    let isAudioPlaying: Bool; let lastAudioStoppedAt: Date?; let pausedFromCardAt: Date?; let isMuted: Bool
    let isMicrophoneActive: Bool; let isMicrophoneMuted: Bool
    let isCameraActive: Bool; let isScreenSharing: Bool; let lastCaptureStoppedAt: Date?; let lastActiveAt: Date?
    let hasPopup: Bool
    let isAgentControlled: Bool
    let isNotSecure: Bool
    let hasBlockedPopup: Bool
    let isOnStitch: Bool
    let windowId: UUID?
    let gitBranch: String
    let project: String
    let diffAdded: Int
    let diffRemoved: Int
    let terminalState: String
    let terminalCommand: String
    let terminalStartedAt: Date?
    let terminalExitCode: Int32
    let terminalDuration: TimeInterval
    let hasUnreadOutput: Bool
    let hasUnreadNotification: Bool
    let awaitingInputSince: Date?

    init(_ tab: Tab) {
        faviconURL = tab.faviconURL
        isAudioPlaying = tab.isAudioPlaying; lastAudioStoppedAt = tab.lastAudioStoppedAt; pausedFromCardAt = tab.pausedFromCardAt; isMuted = tab.isMuted
        isMicrophoneActive = tab.isMicrophoneActive; isMicrophoneMuted = tab.isMicrophoneMuted
        isCameraActive = tab.isCameraActive; isScreenSharing = tab.isScreenSharing; lastCaptureStoppedAt = tab.lastCaptureStoppedAt; lastActiveAt = tab.lastActiveAt
        hasPopup = tab.hasPopup
        isAgentControlled = tab.isAgentControlled
        isNotSecure = tab.isNotSecure
        hasBlockedPopup = tab.hasBlockedPopup
        isOnStitch = tab.isOnStitch
        windowId = tab.windowId
        gitBranch = tab.gitBranch
        project = tab.project
        diffAdded = tab.diffAdded
        diffRemoved = tab.diffRemoved
        terminalState = tab.terminalState
        terminalCommand = tab.terminalCommand
        terminalStartedAt = tab.terminalStartedAt
        terminalExitCode = tab.terminalExitCode
        terminalDuration = tab.terminalDuration
        hasUnreadOutput = tab.hasUnreadOutput
        hasUnreadNotification = tab.hasUnreadNotification
        awaitingInputSince = tab.awaitingInputSince
    }

    func applied(to tab: Tab) -> Tab {
        var tab = tab
        tab.faviconURL = faviconURL
        tab.isAudioPlaying = isAudioPlaying; tab.lastAudioStoppedAt = lastAudioStoppedAt; tab.pausedFromCardAt = pausedFromCardAt; tab.isMuted = isMuted
        tab.isMicrophoneActive = isMicrophoneActive; tab.isMicrophoneMuted = isMicrophoneMuted
        tab.isCameraActive = isCameraActive; tab.isScreenSharing = isScreenSharing; tab.lastCaptureStoppedAt = lastCaptureStoppedAt; tab.lastActiveAt = lastActiveAt
        tab.hasPopup = hasPopup
        tab.isAgentControlled = isAgentControlled
        tab.isNotSecure = isNotSecure
        tab.hasBlockedPopup = hasBlockedPopup
        tab.isOnStitch = isOnStitch
        tab.windowId = windowId
        tab.gitBranch = gitBranch
        tab.project = project
        tab.diffAdded = diffAdded
        tab.diffRemoved = diffRemoved
        tab.terminalState = terminalState
        tab.terminalCommand = terminalCommand
        tab.terminalStartedAt = terminalStartedAt
        tab.terminalExitCode = terminalExitCode
        tab.terminalDuration = terminalDuration
        tab.hasUnreadOutput = hasUnreadOutput
        tab.hasUnreadNotification = hasUnreadNotification
        tab.awaitingInputSince = awaitingInputSince
        return tab
    }

    /// Only the lilo-core runtime fields that differ from `old`; empty when only Swift-local fields changed.
    func coreUpdatePayload(from old: TabRuntimeState) -> [String: Any] {
        var fields: [String: Any] = [:]
        if old.isAudioPlaying != isAudioPlaying { fields["isAudioPlaying"] = isAudioPlaying }
        if old.isMuted != isMuted { fields["isMuted"] = isMuted }
        if old.isMicrophoneActive != isMicrophoneActive { fields["isMicrophoneActive"] = isMicrophoneActive }
        if old.isMicrophoneMuted != isMicrophoneMuted { fields["isMicrophoneMuted"] = isMicrophoneMuted }
        if old.isCameraActive != isCameraActive { fields["isCameraActive"] = isCameraActive }
        if old.isScreenSharing != isScreenSharing { fields["isScreenSharing"] = isScreenSharing }
        if old.hasPopup != hasPopup { fields["hasPopup"] = hasPopup }
        if old.hasBlockedPopup != hasBlockedPopup { fields["hasBlockedPopup"] = hasBlockedPopup }
        if old.isOnStitch != isOnStitch { fields["isOnStitch"] = isOnStitch }
        if old.isNotSecure != isNotSecure { fields["isNotSecure"] = isNotSecure }
        if old.hasUnreadOutput != hasUnreadOutput { fields["hasUnreadOutput"] = hasUnreadOutput }
        if old.hasUnreadNotification != hasUnreadNotification { fields["hasUnreadNotification"] = hasUnreadNotification }
        if old.isAgentControlled != isAgentControlled { fields["isAgentControlled"] = isAgentControlled }
        if old.gitBranch != gitBranch { fields["gitBranch"] = gitBranch }
        if old.project != project { fields["project"] = project }
        if old.diffAdded != diffAdded { fields["diffAdded"] = diffAdded }
        if old.diffRemoved != diffRemoved { fields["diffRemoved"] = diffRemoved }
        if old.terminalState != terminalState { fields["terminalState"] = terminalState }
        if old.terminalCommand != terminalCommand { fields["terminalCommand"] = terminalCommand }
        if old.terminalStartedAt != terminalStartedAt {
            fields["terminalStartedAt"] = (terminalStartedAt?.timeIntervalSince1970 ?? 0) * 1000
        }
        if old.terminalExitCode != terminalExitCode { fields["terminalExitCode"] = Int(terminalExitCode) }
        if old.terminalDuration != terminalDuration { fields["terminalDuration"] = terminalDuration }
        if old.awaitingInputSince != awaitingInputSince {
            fields["awaitingInputSince"] = (awaitingInputSince?.timeIntervalSince1970 ?? 0) * 1000
        }
        if old.pausedFromCardAt != pausedFromCardAt {
            fields["pausedFromCardAt"] = (pausedFromCardAt?.timeIntervalSince1970 ?? 0) * 1000
        }
        if old.lastActiveAt != lastActiveAt {
            fields["lastActiveAt"] = (lastActiveAt?.timeIntervalSince1970 ?? 0) * 1000
        }
        if old.lastAudioStoppedAt != lastAudioStoppedAt {
            fields["lastAudioStoppedAt"] = (lastAudioStoppedAt?.timeIntervalSince1970 ?? 0) * 1000
        }
        if old.lastCaptureStoppedAt != lastCaptureStoppedAt {
            fields["lastCaptureStoppedAt"] = (lastCaptureStoppedAt?.timeIntervalSince1970 ?? 0) * 1000
        }
        return fields
    }
}

@MainActor
final class RuntimeOverlayStore {
    private static let emptyState = TabRuntimeState(Tab())
    private var states: [UUID: TabRuntimeState] = [:]

    /// Monotonically increasing on every mutation of the overlay. A cheap dirty signal: callers that
    /// re-derive state from the overlay (e.g. syncActiveBrowserState) can early-return when this is
    /// unchanged since their last read. It only goes up, never resets, so it can never alias.
    private(set) var version: UInt64 = 0
    /// Pushes changed lilo-core runtime fields into the tab's profile core, which emits the authoritative chrome patch.
    var onSync: ((UUID, [String: Any]) -> Void)?
    /// Tells the tab's profile core its engine discarded, resetting transient fields and emitting the chrome patch.
    var onDiscard: ((UUID) -> Void)?

    func setRuntimeState(from tab: Tab) {
        let state = TabRuntimeState(tab)
        let previous = states[tab.id] ?? Self.emptyState
        guard state != previous else { return }
        states[tab.id] = state == Self.emptyState ? nil : state
        version &+= 1
        let diff = state.coreUpdatePayload(from: previous)
        if !diff.isEmpty { onSync?(tab.id, diff) }
    }

    /// Non-default lilo-core runtime fields currently held for `id` (for cross-profile tab moves).
    func coreFields(for id: UUID) -> [String: Any] {
        states[id]?.coreUpdatePayload(from: Self.emptyState) ?? [:]
    }

    func removeRuntimeState(for id: UUID) {
        guard states.removeValue(forKey: id) != nil else { return }
        version &+= 1
    }

    /// A discarded engine takes its runtime state along; the favicon's address, still shown, and what the user or an agent
    /// set on the tab (mute, agent control, a pause from the media card) stay for the engine that replaces it.
    func discardRuntimeState(for id: UUID) {
        guard let state = states[id] else { return }
        var kept = Tab(id: id)
        kept.faviconURL = state.faviconURL
        kept.isMuted = state.isMuted
        kept.isAgentControlled = state.isAgentControlled
        kept.pausedFromCardAt = state.pausedFromCardAt
        let next = TabRuntimeState(kept)
        guard next != state else { return }
        states[id] = next == TabRuntimeState(Tab(id: id)) ? nil : next
        version &+= 1
        onDiscard?(id)
    }

    func applied(to tab: Tab) -> Tab {
        states[tab.id]?.applied(to: tab) ?? tab
    }

    /// Read per tab at the rate extensions query.
    func isMuted(_ id: UUID) -> Bool {
        states[id]?.isMuted ?? false
    }

    func retainRuntimeStates(validTabIds: Set<UUID>) {
        let countBefore = states.count
        states = states.filter { validTabIds.contains($0.key) }
        if states.count != countBefore { version &+= 1 }
    }
}
