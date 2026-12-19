import Foundation
import LiloCore

struct TabLifecycleDiagnostics: Sendable, Equatable {
    var trackedSpaceCount: Int = 0
    var activeSpaceEngineCount: Int = 0
    var hiddenSpaceEngineCount: Int = 0
    var totalLiveEngineCount: Int = 0
    var restoringTabCount: Int = 0
    var savedInteractionStateCount: Int = 0
    var discardedOpenTabCount: Int = 0
    var hiddenSpacesWithNormalRetainedEngines: Int = 0

    var bridgeData: [String: Any] {
        [
            "trackedSpaceCount": trackedSpaceCount,
            "activeSpaceEngineCount": activeSpaceEngineCount,
            "hiddenSpaceEngineCount": hiddenSpaceEngineCount,
            "totalLiveEngineCount": totalLiveEngineCount,
            "restoringTabCount": restoringTabCount,
            "savedInteractionStateCount": savedInteractionStateCount,
            "discardedOpenTabCount": discardedOpenTabCount,
            "hiddenSpacesWithNormalRetainedEngines": hiddenSpacesWithNormalRetainedEngines
        ]
    }

    var traceMessage: String {
        [
            "spaces=\(trackedSpaceCount)",
            "activeEngines=\(activeSpaceEngineCount)",
            "hiddenEngines=\(hiddenSpaceEngineCount)",
            "liveEngines=\(totalLiveEngineCount)",
            "restoring=\(restoringTabCount)",
            "interactionStates=\(savedInteractionStateCount)",
            "discardedOpenTabs=\(discardedOpenTabCount)",
            "hiddenSpacesWithNormalEngines=\(hiddenSpacesWithNormalRetainedEngines)"
        ].joined(separator: " ")
    }
}

/// Thin Swift wrapper over `lilo-core`'s `lilo_lifecycle_evaluate` (all protection, grace-period math,
/// candidate filtering and sorting live in Rust).
struct TabLifecycleCoordinator {
    enum Policy: Equatable {
        case foreground
        case background

        var wireValue: String { self == .foreground ? "foreground" : "background" }
    }

    enum LifecycleState: Sendable, Equatable {
        case active
        case loadedHidden
        case frozen
        case restoring(startedAt: Date)
        case discarded
    }

    struct HiddenSpace {
        var id: UUID
        var tabs: [Tab]
        var retainedEngineIds: Set<UUID>
        var restoringTabIds: [UUID: Date] = [:]
        var lastAccessedAt: Date
    }

    var maxNormalRetainedEnginesPerHiddenSpace = 1
    var maxHiddenSpacesWithNormalRetainedEngines = 2
    var audioGracePeriod: TimeInterval = 30
    var captureGracePeriod: TimeInterval = 30
    var restorationGracePeriod: TimeInterval = 10
    /// A tab paused from the media card keeps its playback session this long, to play again from the card.
    var cardPauseGracePeriod: TimeInterval = 30 * 60
    var policy: Policy = .foreground

    func retainedEngineIds(
        tabs: [Tab],
        availableEngineIds: Set<UUID>,
        preferredTabId: UUID?,
        restoringTabIds: [UUID: Date] = [:],
        now: Date = Date()
    ) -> Set<UUID> {
        var payload = basePayload(now: now, restoring: restoringTabIds)
        payload["tabs"] = tabs.map(Self.encodeTab)
        payload["available"] = availableEngineIds.map(\.uuidString)
        payload["preferred"] = preferredTabId?.uuidString
        payload["maxNormalRetainedPerSpace"] = maxNormalRetainedEnginesPerHiddenSpace
        return Self.evaluateIDs("retainedEngineIds", payload)
    }

    func hiddenSpacesToEvict(_ spaces: [HiddenSpace], protectedSpaceId: UUID?, now: Date = Date()) -> Set<UUID> {
        var payload = basePayload(now: now, restoring: [:])
        payload["protectedSpace"] = protectedSpaceId?.uuidString
        payload["maxHiddenSpaces"] = maxHiddenSpacesWithNormalRetainedEngines
        payload["spaces"] = spaces.map { space -> [String: Any] in
            [
                "id": space.id.uuidString,
                "lastAccessedAt": space.lastAccessedAt.timeIntervalSince1970 * 1000,
                "retained": space.retainedEngineIds.map(\.uuidString),
                "restoring": Self.encodeDates(space.restoringTabIds),
                "tabs": space.tabs.map(Self.encodeTab)
            ]
        }
        return Self.evaluateIDs("hiddenSpacesToEvict", payload)
    }

    func protectedEngineIds(
        tabs: [Tab],
        availableEngineIds: Set<UUID>,
        restoringTabIds: [UUID: Date] = [:],
        now: Date = Date()
    ) -> Set<UUID> {
        evaluateProtection("protectedEngineIds", tabs: tabs, available: availableEngineIds, restoring: restoringTabIds, now: now)
    }

    /// `protectedEngineIds` plus muted tabs playing media: a freeze silences nothing, a discard would lose their place.
    func discardProtectedEngineIds(
        tabs: [Tab],
        availableEngineIds: Set<UUID>,
        restoringTabIds: [UUID: Date] = [:],
        now: Date = Date()
    ) -> Set<UUID> {
        evaluateProtection("discardProtectedEngineIds", tabs: tabs, available: availableEngineIds, restoring: restoringTabIds, now: now)
    }

    func idleDiscardProtectedEngineIds(
        tabs: [Tab],
        availableEngineIds: Set<UUID>,
        restoringTabIds: [UUID: Date] = [:],
        now: Date = Date()
    ) -> Set<UUID> {
        evaluateProtection("idleDiscardProtectedEngineIds", tabs: tabs, available: availableEngineIds, restoring: restoringTabIds, now: now)
    }

    /// Active-space engines to keep: the active tab, protected tabs, then the most recent up to `maxLiveEngines`. That budget is caller-owned
    /// (`activeSpaceTrimBudget`) and `policy` does not override it, so a stray `.background` cannot collapse a budgeted space.
    func activeSpaceEnginesToKeep(
        tabs: [Tab],
        availableEngineIds: Set<UUID>,
        activeTabId: UUID?,
        activationHistory: [UUID],
        maxLiveEngines: Int,
        restoringTabIds: [UUID: Date] = [:],
        lastActiveAt: [UUID: Date] = [:],
        discardThreshold: TimeInterval = .infinity,
        now: Date = Date()
    ) -> Set<UUID> {
        var payload = basePayload(now: now, restoring: restoringTabIds)
        payload["tabs"] = tabs.map(Self.encodeTab)
        payload["available"] = availableEngineIds.map(\.uuidString)
        payload["active"] = activeTabId?.uuidString
        payload["history"] = activationHistory.map(\.uuidString)
        payload["maxLiveEngines"] = maxLiveEngines
        if !lastActiveAt.isEmpty { payload["lastActiveAt"] = Self.encodeDates(lastActiveAt) }
        if discardThreshold.isFinite { payload["discardThresholdMs"] = discardThreshold * 1000 }
        return Self.evaluateIDs("activeSpaceEnginesToKeep", payload)
    }

    func lifecycleStates(
        tabs: [Tab],
        availableEngineIds: Set<UUID>,
        activeTabId: UUID?,
        restoringTabIds: [UUID: Date] = [:],
        frozenTabIds: Set<UUID> = []
    ) -> [UUID: LifecycleState] {
        Dictionary(uniqueKeysWithValues: tabs.compactMap { tab in
            guard !tab.isClosed else { return nil }
            if tab.id == activeTabId { return (tab.id, .active) }
            if let restorationStartedAt = restoringTabIds[tab.id] { return (tab.id, .restoring(startedAt: restorationStartedAt)) }
            if availableEngineIds.contains(tab.id) { return (tab.id, frozenTabIds.contains(tab.id) ? .frozen : .loadedHidden) }
            return (tab.id, .discarded)
        })
    }

    private func evaluateProtection(
        _ action: String,
        tabs: [Tab],
        available: Set<UUID>,
        restoring: [UUID: Date],
        now: Date
    ) -> Set<UUID> {
        var payload = basePayload(now: now, restoring: restoring)
        payload["tabs"] = tabs.map(Self.encodeTab)
        payload["available"] = available.map(\.uuidString)
        return Self.evaluateIDs(action, payload)
    }

    private func basePayload(now: Date, restoring: [UUID: Date]) -> [String: Any] {
        var payload: [String: Any] = [
            "policy": policy.wireValue,
            "now": now.timeIntervalSince1970 * 1000,
            "audioGraceMs": audioGracePeriod * 1000,
            "captureGraceMs": captureGracePeriod * 1000,
            "restorationGraceMs": restorationGracePeriod * 1000,
            "cardPauseGraceMs": cardPauseGracePeriod * 1000
        ]
        if !restoring.isEmpty { payload["restoring"] = Self.encodeDates(restoring) }
        return payload
    }

    private static func encodeDates(_ dates: [UUID: Date]) -> [String: Double] {
        Dictionary(uniqueKeysWithValues: dates.map { ($0.key.uuidString, $0.value.timeIntervalSince1970 * 1000) })
    }

    private static func encodeTab(_ tab: Tab) -> [String: Any] {
        var out: [String: Any] = [
            "id": tab.id.uuidString,
            "isClosed": tab.isClosed,
            "isPinned": tab.isPinned,
            "isAgentControlled": tab.isAgentControlled,
            "neverSleep": tab.neverSleep,
            "isAudioPlaying": tab.isAudioPlaying,
            "isMuted": tab.isMuted,
            "isMicrophoneActive": tab.isMicrophoneActive,
            "isCameraActive": tab.isCameraActive,
            "isScreenSharing": tab.isScreenSharing
        ]
        if let at = tab.lastActiveAt { out["lastActiveAt"] = at.timeIntervalSince1970 * 1000 }
        if let at = tab.lastAudioStoppedAt { out["lastAudioStoppedAt"] = at.timeIntervalSince1970 * 1000 }
        if let at = tab.lastCaptureStoppedAt { out["lastCaptureStoppedAt"] = at.timeIntervalSince1970 * 1000 }
        if let at = tab.pausedFromCardAt { out["pausedFromCardAt"] = at.timeIntervalSince1970 * 1000 }
        return out
    }

    private static func evaluateIDs(_ action: String, _ payload: [String: Any]) -> Set<UUID> {
        guard let message = try? JSONSerialization.data(withJSONObject: ["action": action, "payload": payload]) else { return [] }
        var reply = unsafe LiloBytes(start: nil, length: 0)
        unsafe message.withUnsafeBytes { bytes in
            unsafe lilo_lifecycle_evaluate(bytes.baseAddress?.assumingMemoryBound(to: UInt8.self), bytes.count, &reply)
        }
        guard let start = unsafe reply.start, unsafe reply.length > 0 else { return [] }
        let data = unsafe Data(bytesNoCopy: start, count: unsafe reply.length, deallocator: .custom { start, length in
            unsafe lilo_core_free(LiloBytes(start: start.assumingMemoryBound(to: UInt8.self), length: length))
        })
        return Set((try? JSONDecoder().decode([UUID].self, from: data)) ?? [])
    }
}

extension TabLifecycleCoordinator {
    // Declared in an extension so Swift still synthesizes the struct's memberwise init.
    init(config: LifecyclePolicyConfig, policy: Policy = .foreground) {
        self.maxNormalRetainedEnginesPerHiddenSpace = config.maxNormalRetainedEnginesPerHiddenSpace
        self.maxHiddenSpacesWithNormalRetainedEngines = config.maxHiddenSpacesWithNormalRetainedEngines
        self.audioGracePeriod = config.audioGracePeriod
        self.captureGracePeriod = config.captureGracePeriod
        self.restorationGracePeriod = config.restorationGracePeriod
        self.policy = policy
    }
}
