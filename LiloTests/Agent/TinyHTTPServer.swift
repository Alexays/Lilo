import Foundation
import Network
import os
import XCTest

/// A local HTTP server: `respond` turns each raw request into a status line ("200 OK"), extra header
/// lines and a body.
final class TinyHTTPServer: @unchecked Sendable {
    typealias Response = (status: String, headers: [String], body: Data)
    private let listener: NWListener
    let port: UInt16
    /// Connections accepted, a preconnect's included: it sends no request.
    var connections: Int { accepted.withLock { $0 } }
    private let accepted: OSAllocatedUnfairLock<Int>

    /// Serves `/` as `index` and answers 404 for anything else.
    convenience init(index: String, contentType: String = "text/html", encoding: String.Encoding = .utf8) async throws {
        let body = try XCTUnwrap(index.data(using: encoding))
        try await self.init { request in
            request.hasPrefix("GET / ")
                ? ("200 OK", ["Content-Type: \(contentType)"], body)
                : ("404 Not Found", ["Content-Type: text/html"], Data("missing".utf8))
        }
    }

    /// Over TLS with a certificate for 127.0.0.1 no one trusts when `tls`.
    init(tls: Bool = false, respond: @escaping @Sendable (String) -> Response) async throws {
        let listener = try NWListener(using: tls ? NWParameters(tls: try Self.untrustedTLS()) : .tcp, on: .any)
        self.listener = listener
        let accepted = OSAllocatedUnfairLock(initialState: 0)
        self.accepted = accepted
        listener.newConnectionHandler = { connection in
            accepted.withLock { $0 += 1 }
            connection.start(queue: .global())
            connection.receive(minimumIncompleteLength: 1, maximumLength: 65536) { data, _, _, _ in
                let response = respond(String(decoding: data ?? Data(), as: UTF8.self))
                let head = (["HTTP/1.1 \(response.status)"] + response.headers + ["Content-Length: \(response.body.count)", "Connection: close", "", ""])
                    .joined(separator: "\r\n")
                connection.send(content: Data(head.utf8) + response.body, completion: .contentProcessed { _ in connection.cancel() })
            }
        }
        let ready = AsyncStream<UInt16> { continuation in
            listener.stateUpdateHandler = { state in
                if case .ready = state { continuation.yield(listener.port?.rawValue ?? 0); continuation.finish() }
            }
        }
        listener.start(queue: .global())
        var port: UInt16 = 0
        for await value in ready { port = value }
        self.port = port
    }

    deinit { listener.cancel() }

    /// A self-signed RSA certificate for 127.0.0.1 and its key, in PKCS #12 (3DES, which the system imports) with the password "test".
    private static let untrustedIdentity = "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"

    private static func untrustedTLS() throws -> NWProtocolTLS.Options {
        var items: CFArray?
        let status = unsafe SecPKCS12Import(
            try XCTUnwrap(Data(base64Encoded: untrustedIdentity)) as CFData, [kSecImportExportPassphrase: "test", kSecImportToMemoryOnly: true] as CFDictionary, &items)
        let item = try XCTUnwrap((items as? [[String: Any]])?.first, "SecPKCS12Import: \(status)")
        let identity = item[kSecImportItemIdentity as String] as! SecIdentity
        let options = NWProtocolTLS.Options()
        sec_protocol_options_set_local_identity(options.securityProtocolOptions, try XCTUnwrap(sec_identity_create(identity)))
        return options
    }
}
