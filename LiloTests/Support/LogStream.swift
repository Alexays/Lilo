import Foundation
import OSLog
@testable import Lilo

/// This process's Lilo log entries of one category, followed live: info entries live only in memory, where the parallel
/// suite's logging evicts them before a later OSLogStore read.
@MainActor
final class LogStream {
    private let stream = Process()
    private let pipe = Pipe()
    private let output = OSAllocatedUnfairLock(initialState: "")
    private let logger: Logger
    /// Where in the output the last mark ended, in UTF-8 bytes.
    private var marked = 0

    init(category: String) throws {
        logger = Logger(liloCategory: category)
        stream.executableURL = URL(fileURLWithPath: "/usr/bin/log")
        stream.arguments = [
            "stream", "--level", "info", "--style", "compact", "--predicate",
            "processIdentifier == \(getpid()) AND subsystem == '\(Logger.subsystem)' AND category == '\(category)'"
        ]
        stream.standardOutput = pipe
        let output = output
        pipe.fileHandleForReading.readabilityHandler = { handle in
            let text = String(bytes: handle.availableData, encoding: .utf8) ?? ""
            output.withLock { $0 += text }
        }
        try stream.run()
    }

    isolated deinit {
        pipe.fileHandleForReading.readabilityHandler = nil
        stream.terminate()
    }

    struct Stopped: Error {}

    /// Logs a marker until the stream shows it, and returns what the stream showed since the previous mark. A process's
    /// entries stream in order: whatever was logged before the call shows before it.
    func mark() async throws -> String {
        let marker = "test-mark-\(UUID().uuidString)"
        let logger = logger
        let shown = await pollUntil(timeout: 30) {
            logger.info("\(marker, privacy: .public)")
            try? await Task.sleep(for: .milliseconds(200))
            return output.withLock { $0.contains(marker) }
        }
        let text = output.withLock { $0 }
        guard shown, let range = text.range(of: marker) else { throw Stopped() }
        let since = String(text[text.utf8.index(text.startIndex, offsetBy: marked)..<range.lowerBound])
        marked = text.utf8.distance(from: text.startIndex, to: range.upperBound)
        return since
    }
}
