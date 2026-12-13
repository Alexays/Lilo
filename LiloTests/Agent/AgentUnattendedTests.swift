import XCTest
@testable import Lilo

/// What a page of an agent tab would otherwise raise over the user's window: answered at once.
@MainActor
final class AgentUnattendedTests: AgentToolTestCase {
    func testPermissionRequestsAreDeniedWithoutAPrompt() async throws {
        let tab = try await agentTab(showing: "<p>page</p>")

        // Asked from a click, as a page may ask only then.
        _ = try await js("addEventListener('click', () => Notification.requestPermission()); 1", tab: tab)
        _ = await client.callTool("computer", ["tabId": tab, "action": "left_click", "coordinate": [10, 10]])
        var console = ""
        await pollUntil { console = await self.client.callTool("read_console_messages", ["tabId": tab]).text; return console.contains("denied") }

        XCTAssertTrue(console.contains("notifications permission for http://127.0.0.1"), console)
        XCTAssertTrue(console.contains("denied: agent tabs never ask the user"), console)
        XCTAssertTrue(window.pendingPermissionRequests.isEmpty)
    }

    func testHTTPAuthShowsNoSheetAndTakesTheURLCredentials() async throws {
        let expected = "Authorization: Basic \(Data("ann:secret".utf8).base64EncodedString())"
        let server = try await TinyHTTPServer { request in
            request.contains(expected)
                ? ("200 OK", ["Content-Type: text/html"], Data("<p>welcome</p>".utf8))
                : ("401 Unauthorized", ["Content-Type: text/html", #"WWW-Authenticate: Basic realm="dev""#], Data("<p>denied</p>".utf8))
        }
        let tab = try await newAgentTab()

        _ = await client.callTool("navigate", ["tabId": tab, "url": "http://127.0.0.1:\(server.port)/"])
        let refused = await client.callTool("get_page_text", ["tabId": tab])
        let console = await client.callTool("read_console_messages", ["tabId": tab])
        _ = await client.callTool("navigate", ["tabId": tab, "url": "http://ann:secret@127.0.0.1:\(server.port)/"])
        let signedIn = await client.callTool("get_page_text", ["tabId": tab])

        XCTAssertTrue(refused.text.contains("denied"), refused.text)
        XCTAssertTrue(console.text.contains("asks for a sign-in"), console.text)
        XCTAssertNil(window.window?.attachedSheet)
        XCTAssertTrue(try view(forTab: tab).modalDialogs.isEmpty)
        XCTAssertTrue(signedIn.text.contains("welcome"), signedIn.text)
    }

    func testDownloadsOfAgentTabsSkipTheSavePanel() async throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("lilo-agent-downloads-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        context.settingsStore!.downloadsFolder = folder
        context.settingsStore!.askDownloadLocation = true
        window.setupDownloads()
        let tab = try await agentTab(showing: """
            <!doctype html><body style="margin:0"><a id="d" download="report.csv" style="display:block;width:200px;height:60px">Get</a>
            <script>d.href = URL.createObjectURL(new Blob(['a,b\\n1,2'], { type: 'text/csv' }))</script></body>
            """)

        _ = await client.callTool("computer", ["tabId": tab, "action": "left_click", "coordinate": [100, 30]])
        let saved = folder.appendingPathComponent("report.csv")
        await pollUntil(timeout: 5) { FileManager.default.fileExists(atPath: saved.path) }
        let console = await client.callTool("read_console_messages", ["tabId": tab])

        XCTAssertTrue(FileManager.default.fileExists(atPath: saved.path))
        XCTAssertTrue(console.text.contains("Download saved to \(saved.path)"), console.text)
        XCTAssertNil(window.window?.attachedSheet)
    }
}
