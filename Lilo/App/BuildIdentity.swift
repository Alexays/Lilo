import Foundation

/// Who this build is: a Debug build, the test host and the STITCH_TRIAL build never share the installed app's or a
/// main checkout's Debug data, socket, helper or keychain items. Shared by the app, `lilo-mcp` and the power helper;
/// each identifier matches its LILO_BUNDLE_ID_SUFFIX (project.yml, scripts/build-app.sh).
enum BuildIdentity {
    #if DEBUG
    static let appIdentifier = "fr.arouillard.lilo.stitch-trial.debug"
    static let dataFolderName = "Lilo-Stitch-Trial-Debug"
    #elseif STITCH_TRIAL
    static let appIdentifier = "fr.arouillard.lilo.stitch-trial"
    static let dataFolderName = "Lilo-Stitch-Trial"
    #else
    static let appIdentifier = "fr.arouillard.lilo"
    static let dataFolderName = "Lilo"
    #endif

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
