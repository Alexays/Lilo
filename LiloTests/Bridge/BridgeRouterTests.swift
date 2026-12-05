import XCTest
@testable import Lilo

/// What the router posts to the chrome, observed through the `javaScriptSink` seam: one call per event, with its engine key.
@MainActor
final class BridgeRouterSendTests: XCTestCase {
    private var router: BridgeRouter!
    private var posted: [(message: [String: Any], key: UInt64)] = []

    override func setUp() {
        super.setUp()
        router = BridgeRouter()
        posted = []
        router.javaScriptSink = { [weak self] message, key in self?.posted.append((message, key)) }
    }

    private var events: [String] { posted.map { $0.message["event"] as? String ?? "" } }

    func testEventsPostAtOnceInOrderAndOnlyStateSyncTakesASequence() {
        router.send(stream: "browserStatePatch", id: "s", data: ["operations": []]) {}
        router.send(event: "urlCopied")
        router.send(event: "browserStateChanged", data: ["states": []])
        XCTAssertEqual(events, ["browserStatePatch", "urlCopied", "browserStateChanged"])
        XCTAssertEqual(posted.map { $0.message["stateSeq"] as? Int }, [1, nil, 2])
        XCTAssertEqual(posted.map(\.key), [0, 0, 0])
    }

    func testALatestValueTakesOneKeyPerEventAndId() {
        router.send(latest: "hoveredLinkChanged", data: ["href": "a"])
        router.send(latest: "downloadUpdated", id: "1", data: ["id": 1])
        router.send(latest: "downloadUpdated", id: "2", data: ["id": 2])
        router.send(latest: "hoveredLinkChanged", data: ["href": "b"])
        router.send(latest: "downloadUpdated", id: "1", data: ["id": 1])
        let keys = posted.map(\.key)
        XCTAssertFalse(keys.contains(0), "a latest value must replace the waiting one")
        XCTAssertEqual(Set(keys).count, 3)
        XCTAssertEqual(keys[3], keys[0])
        XCTAssertEqual(keys[4], keys[1])
        XCTAssertNil(posted[0].message["stateSeq"])
    }

    func testAHiddenWindowSkipsStreamsAndResyncsEachOnceWhenShown() {
        var resyncs: [String] = []
        router.isHidden = true
        for _ in 0..<3 {
            router.send(stream: "browserStatePatch", id: "s1", data: [:]) { resyncs.append("s1") }
        }
        router.send(stream: "browserStatePatch", id: "s2", data: [:]) { resyncs.append("s2") }
        router.send(event: "openSettings")
        router.send(latest: "agentActivity", data: [:])
        XCTAssertEqual(events, ["openSettings", "agentActivity"], "one-off and latest events post while hidden")
        XCTAssertTrue(resyncs.isEmpty)

        router.isHidden = false
        XCTAssertEqual(resyncs.sorted(), ["s1", "s2"])
        router.isHidden = true
        router.isHidden = false
        XCTAssertEqual(resyncs.count, 2, "a resync runs once")
        router.send(stream: "browserStatePatch", id: "s1", data: [:]) {}
        XCTAssertEqual(posted.last?.message["stateSeq"] as? Int, 1, "a skipped patch takes no sequence")
    }
}

/// Commands are hand-typed on the TypeScript side: every action the chrome bridge handles must
/// appear in `BridgeCommandPayloadMap`, or the UI can only send it through an untyped call.
/// The chrome's boot requests reach handlers the window registers only after its database opens.
@MainActor
final class BridgeRouterEarlyMessageTests: XCTestCase {
    private final class Recorder: BridgeHandler {
        let handledActions: Set<String>
        var received: [String] = []
        init(_ actions: Set<String>) { handledActions = actions }
        func handle(message: BridgeMessage) async -> Any? {
            received.append(message.string("n", default: ""))
            return nil
        }
    }

    private func post(_ router: BridgeRouter, _ action: String, _ n: String) throws {
        router.receive(json: try JSONSerialization.data(withJSONObject: ["action": action, "payload": ["n": n]]))
    }

    func testAMessageBeforeItsHandlerReachesItOnceEveryHandlerIsIn() async throws {
        let router = BridgeRouter()
        try post(router, "getSettings", "1")
        try post(router, "getSettings", "2")
        let late = Recorder(["getSettings"])
        router.register(handler: late)
        router.handlersReady()
        _ = await pollUntil { late.received.count == 2 }
        XCTAssertEqual(late.received, ["1", "2"], "the boot requests did not reach their handler in order")

        // Once every handler is in, a message nothing handles is dropped, not held for a later handler.
        try post(router, "unknown", "3")
        let later = Recorder(["unknown"])
        router.register(handler: later)
        router.handlersReady()
        try await Task.sleep(for: .milliseconds(50))
        XCTAssertEqual(later.received, [])
    }
}

@MainActor
final class BridgeCommandMapCoverageTests: XCTestCase {
    func testEveryChromeBridgeActionIsInTheTypeScriptCommandMap() async throws {
        let browserContext = try await TemporaryBrowserContext()
        defer { browserContext.tearDown() }
        let window = MainWindowController(context: browserContext.context)
        window.setupBridgeEarly()
        window.setupBridgeLate()

        let protocolURL = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("lilo-ui/src/lib/bridge/protocol.ts")
        let source = try String(contentsOf: protocolURL, encoding: .utf8)
        let mapBody = try XCTUnwrap(source.components(separatedBy: "export interface BridgeCommandPayloadMap {").last?
            .components(separatedBy: "\n}").first)
        // Top-level members sit one tab deep: `\tname: ...` or `\t"dotted.name": ...`.
        let commandNames = Set(mapBody.split(separator: "\n").compactMap { line -> String? in
            guard line.hasPrefix("\t"), !line.hasPrefix("\t\t"), let colon = line.firstIndex(of: ":") else { return nil }
            return line[line.startIndex..<colon].trimmingCharacters(in: CharacterSet(charactersIn: "\t\"?"))
        })

        let missing = Set(window.bridgeRouter.handlers.keys).subtracting(commandNames)
        XCTAssertTrue(missing.isEmpty, "handled actions missing from BridgeCommandPayloadMap: \(missing.sorted())")
    }
}
