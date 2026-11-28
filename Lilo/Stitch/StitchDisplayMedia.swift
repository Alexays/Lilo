import ScreenCaptureKit

/// A Stitch page's getDisplayMedia: the options it passed, and the source the user's pick gives it.
struct StitchDisplayMedia: Equatable {
    enum Surface: Equatable { case monitor, window, browser }

    /// The source the page shares: `key` is a CGDirectDisplayID, a CGWindowID or a Stitch view's handle.
    struct Grant: Equatable {
        let surface: Surface
        let key: UInt64
        let audio: Bool
    }

    var preferredSurface: Surface?
    var audio = false
    var selfBrowser = false
    var preferCurrentTab = false
    var systemAudio = true
    var excludesMonitors = false

    /// As Chrome: the calling tab is offered when the page includes it, and first under preferCurrentTab.
    var selfTab: String { preferCurrentTab ? "prefer" : selfBrowser ? "include" : "exclude" }
    var offersSystemAudio: Bool { audio && systemAudio && !excludesMonitors }
    var systemModes: SCContentSharingPickerMode { excludesMonitors ? .singleWindow : [.singleDisplay, .singleWindow] }
    var systemStyle: SCShareableContentStyle {
        switch preferredSurface {
        case .monitor where !excludesMonitors: .display
        case .window: .window
        default: .none
        }
    }

    /// What `choice` shares: a tab by its Stitch view's handle, a screen or window by the system picker's pick. Nil
    /// refuses the page, as a cancel does.
    func grant(for choice: TabSharePickerChoice, tabKey: (UUID) -> UInt64?, picked: (style: SCShareableContentStyle, id: UInt64)?) -> Grant? {
        switch choice {
        case .cancel: return nil
        case .tab(let id): return tabKey(id).map { Grant(surface: .browser, key: $0, audio: audio) }
        case .system(let sound):
            guard let picked else { return nil }
            switch picked.style {
            case .display where !excludesMonitors: return Grant(surface: .monitor, key: picked.id, audio: sound && offersSystemAudio)
            case .window: return Grant(surface: .window, key: picked.id, audio: false)
            default: return nil
            }
        }
    }
}
