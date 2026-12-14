import Foundation

/// Who this build is: a Debug or Nightly build never shares the installed app's data, socket, helper or keychain items.
/// Shared by the app, `lilo-mcp` and the power helper; the identifiers match LILO_BUNDLE_ID_SUFFIX and the helpers' in project.yml.
enum BuildIdentity {
    #if DEBUG
    static let appIdentifier = "fr.arouillard.lilo.debug"
    static let dataFolderName = "Lilo-Debug"
    static let powerHelperIdentifier = "fr.arouillard.lilo.power-helper"
    static let mcpServerName = "lilo"
    #elseif NIGHTLY
    static let appIdentifier = "fr.arouillard.lilo.nightly"
    static let dataFolderName = "Lilo-Nightly"
    static let powerHelperIdentifier = "fr.arouillard.lilo.nightly.power-helper"
    /// The name agents know its `lilo-mcp` by: registering it never replaces the installed Lilo's.
    static let mcpServerName = "lilo-nightly"
    #else
    static let appIdentifier = "fr.arouillard.lilo"
    static let dataFolderName = "Lilo"
    static let powerHelperIdentifier = "fr.arouillard.lilo.power-helper"
    static let mcpServerName = "lilo"
    #endif

    /// The installed Lilo's folder, which a Nightly copies in on its first launch and from its app menu, only ever reading
    /// it; nil in other builds and under LILO_APP_SUPPORT_DIR, so an isolated run never reads it.
    static var liloToCopyIn: String? {
        #if NIGHTLY
        guard ProcessInfo.processInfo.environment["LILO_APP_SUPPORT_DIR"]?.isEmpty ?? true else { return nil }
        return FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent("Lilo").path
        #else
        return nil
        #endif
    }

    /// ~/Library/Application Support/<dataFolderName>; a non-empty LILO_APP_SUPPORT_DIR environment
    /// variable overrides it so tests and benchmarks can redirect all persistence, the agent socket included.
    static var appSupportDirectory: String {
        if let override = ProcessInfo.processInfo.environment["LILO_APP_SUPPORT_DIR"], !override.isEmpty {
            return override
        }
        return FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent(dataFolderName).path
    }

    /// ~/Downloads, or Downloads inside LILO_APP_SUPPORT_DIR: an isolated run never writes to the user's folders.
    static var defaultDownloadsDirectory: URL {
        if let override = ProcessInfo.processInfo.environment["LILO_APP_SUPPORT_DIR"], !override.isEmpty {
            return URL(fileURLWithPath: override, isDirectory: true).appendingPathComponent("Downloads", isDirectory: true)
        }
        return FileManager.default.urls(for: .downloadsDirectory, in: .userDomainMask)[0]
    }
}
