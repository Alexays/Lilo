import AppKit
import QuickLookThumbnailing
import UniformTypeIdentifiers

/// What the chrome's page loads from `lilo-chrome://ui/`: its bundle, compiled into the binary, and the images the host
/// makes for it. ChromeView is the page's loader: nothing else resolves the scheme.
@MainActor
enum ChromeUIResources {
    static let indexURL = "lilo-chrome://ui/index.html"
    nonisolated static let conversationFilePrefix = "lilo-chrome://ui/conversation-file/"
    static let downloadPreviewPrefix = "lilo-chrome://ui/download-preview/"
    private static let downloadPreviewPointSize: CGFloat = 80
    private static let origin = "lilo-chrome://ui/"
    /// Captures open in the screenshot editor, by id. Served from the chrome's own origin rather than as data URLs: a
    /// full-page PNG runs to tens of megabytes, and a same-origin image keeps the editor's export canvas untainted.
    private static var screenshots: [String: Data] = [:]
    /// Rendered file-type icons, by extension.
    private static var fileIcons: [String: Data] = [:]
    private static let fileIconPointSize: CGFloat = 64
    /// The projects of open conversations: the only folders `conversation-file/` reads, and images only.
    static var conversationRoots: Set<String> = []
    private nonisolated static let conversationImageTypes: Set<String> = ["png", "jpg", "jpeg", "gif", "webp", "svg", "heic", "avif"]

    /// Holds `png` until `discardScreenshot(id:)` and returns the URL the editor names it by.
    static func publishScreenshot(_ png: Data) -> (id: String, url: URL) {
        let id = UUID().uuidString
        screenshots[id] = png
        // A fixed scheme and a UUID always parse.
        // swiftlint:disable:next force_unwrapping
        return (id, URL(string: "\(origin)screenshot/\(id).png")!)
    }

    static func screenshot(id: String) -> Data? { screenshots[id] }

    static func discardScreenshot(id: String) { screenshots[id] = nil }

    /// The content type and body at `url`, nil when there is nothing there. `conversation-file/` URLs go to
    /// `conversationImage(at:roots:)`, which reads the disk.
    static func resource(at url: String) -> (contentType: String, body: Data)? {
        guard url.hasPrefix(origin) else { return nil }
        let path = String(url.dropFirst(origin.count).prefix { $0 != "?" && $0 != "#" })
        if path.hasPrefix("screenshot/") {
            let id = ((path as NSString).lastPathComponent as NSString).deletingPathExtension
            return screenshots[id].map { ("image/png", $0) }
        }
        if path.hasPrefix("file-icon/") {
            let ext = String(path.dropFirst("file-icon/".count)).removingPercentEncoding?.lowercased() ?? ""
            if let icon = fileIcons[ext] { return ("image/png", icon) }
            let icon = NSWorkspace.shared.icon(for: UTType(filenameExtension: ext) ?? .data)
            let rect = NSRect(x: 0, y: 0, width: fileIconPointSize, height: fileIconPointSize)
            let png = icon.bestRepresentation(for: rect, context: nil, hints: nil)
                .flatMap { unsafe $0.cgImage(forProposedRect: nil, context: nil, hints: nil) }
                .flatMap { NSBitmapImageRep(cgImage: $0).representation(using: .png, properties: [:]) }
                ?? Data()
            fileIcons[ext] = png
            return ("image/png", png)
        }
        // Bundle resources rather than embedded assets: the embed is text only. Release media come whole, as the
        // engine's requests carry no Range.
        if path.hasPrefix("password-managers/") || path.range(of: #"^release-media/[0-9]+\.[0-9]+\.[0-9]+/[a-z0-9-]+\.(png|mp4)$"#, options: .regularExpression) != nil {
            let name = path as NSString
            guard let file = Bundle.main.url(forResource: name.lastPathComponent, withExtension: nil, subdirectory: name.deletingLastPathComponent),
                  let data = try? Data(contentsOf: file, options: .mappedIfSafe) else { return nil }
            return (UTType(filenameExtension: name.pathExtension)?.preferredMIMEType ?? "application/octet-stream", data)
        }
        guard let asset = ChromeUIAssets.assets[path.isEmpty ? "index.html" : path] else { return nil }
        // The literal lives in the binary for the process lifetime, so Data can borrow it.
        let body = unsafe Data(
            bytesNoCopy: UnsafeMutableRawPointer(mutating: asset.text.utf8Start), count: asset.text.utf8CodeUnitCount, deallocator: .none
        )
        return (asset.mimeType, body)
    }

    /// The image at a `conversation-file/` URL when it lies under one of `roots` and is smaller than 20 MB.
    nonisolated static func conversationImage(at url: String, roots: Set<String>) -> (contentType: String, body: Data)? {
        let path = String(url.dropFirst(conversationFilePrefix.count)).removingPercentEncoding ?? ""
        let file = URL(fileURLWithPath: path).standardizedFileURL.resolvingSymlinksInPath()
        guard url.hasPrefix(conversationFilePrefix), conversationImageTypes.contains(file.pathExtension.lowercased()),
              roots.contains(where: { file.path.hasPrefix($0.hasSuffix("/") ? $0 : $0 + "/") }),
              ((try? file.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? .max) < 20_000_000,
              let data = try? Data(contentsOf: file, options: .mappedIfSafe) else { return nil }
        return (UTType(filenameExtension: file.pathExtension)?.preferredMIMEType ?? "application/octet-stream", data)
    }

    /// Quick Look's thumbnail of the file's content, or nil for a type that has none: the chrome then shows the type's icon.
    static func thumbnailPNG(of file: URL) async -> Data? {
        let size = CGSize(width: downloadPreviewPointSize, height: downloadPreviewPointSize)
        let request = QLThumbnailGenerator.Request(fileAt: file, size: size, scale: 2, representationTypes: .thumbnail)
        return await withCheckedContinuation { continuation in
            QLThumbnailGenerator.shared.generateBestRepresentation(for: request) { thumbnail, _ in
                continuation.resume(returning: thumbnail.flatMap {
                    NSBitmapImageRep(cgImage: $0.cgImage).representation(using: .png, properties: [:])
                })
            }
        }
    }
}
