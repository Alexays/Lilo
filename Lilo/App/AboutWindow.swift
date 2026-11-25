import AppKit
import WebKit

/// About Lilo: the version in large numerals, then one row per engine the build holds, all read from the build.
@MainActor
final class AboutWindow: NSWindow {
    struct Engine: Equatable {
        let name: String
        let version: String
        var commit: String?
        var note: String?
    }

    static let contentWidth: CGFloat = 448
    private static var shown: AboutWindow?

    let card = NSStackView()
    private let details: String
    private let open: (URL) -> Void
    private let copyButton = NSButton()

    static func show(open: @escaping (URL) -> Void) {
        let info = Bundle.main.infoDictionary ?? [:]
        let version = info["CFBundleShortVersionString"] as? String ?? ""
        let build = info["CFBundleVersion"] as? String ?? ""
        let commit = (info["LiloStitchCommit"] as? String).flatMap { $0.isEmpty ? nil : $0 }
        let webKit = Bundle(for: WKWebView.self).object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? ""
        let engines = [
            // The engine tells no version of its own: its build is its commit.
            Engine(name: "Stitch", version: String(commit?.prefix(9) ?? ""), commit: commit),
            Engine(name: "WebKit", version: webKit, note: WKEngineFactory.isForkedWebKit ? "Lilo fork".localized : nil)
        ]
        let window = shown ?? AboutWindow(version: version, build: build, engines: engines,
                                          copyright: info["NSHumanReadableCopyright"] as? String ?? "", open: open)
        shown = window
        window.makeKeyAndOrderFront(nil)
    }

    /// One line for a bug report: every version, the engines' full commits, the system and the architecture.
    static func details(version: String, build: String, engines: [Engine]) -> String {
        let os = ProcessInfo.processInfo.operatingSystemVersion
        #if arch(arm64)
        let arch = "arm64"
        #else
        let arch = "x86_64"
        #endif
        let engineParts = engines.map { engine in
            "\(engine.name) \(engine.version)" + ([engine.commit, engine.note].compactMap(\.self).map { " (\($0))" }.joined())
        }
        let system = "macOS \(os.majorVersion).\(os.minorVersion)" + (os.patchVersion > 0 ? ".\(os.patchVersion)" : "") + " \(arch)"
        return (["Lilo \(version) (\(build))"] + engineParts + [system]).joined(separator: ", ")
    }

    /// The version at the largest step of the type scale that fits `width` on one line.
    static func numerals(_ version: String, width: CGFloat) -> NSTextField {
        let label = NumeralsField(labelWithString: "")
        label.spokenValue = unsafe String(format: "Version %@".localized, version)
        for size in stride(from: CGFloat(116), through: 32, by: -12) {
            label.attributedStringValue = NSAttributedString(string: version, attributes: [
                .font: NSFont.monospacedDigitSystemFont(ofSize: size, weight: .heavy),
                .kern: -size * 5 / 116,
                .foregroundColor: Palette.numerals
            ])
            if label.fittingSize.width <= width { break }
        }
        label.lineBreakMode = .byClipping
        return label
    }

    init(version: String, build: String, engines: [Engine], copyright: String, open: @escaping (URL) -> Void) {
        details = Self.details(version: version, build: build, engines: engines)
        self.open = open
        super.init(contentRect: NSRect(x: 0, y: 0, width: 520, height: 400), styleMask: [.titled, .closable, .fullSizeContentView],
                   backing: .buffered, defer: true)
        title = "About Lilo".localized
        titleVisibility = .hidden
        titlebarAppearsTransparent = true
        isMovableByWindowBackground = true
        isReleasedWhenClosed = false
        isRestorable = false
        backgroundColor = Palette.ground
        standardWindowButton(.miniaturizeButton)?.isHidden = true
        standardWindowButton(.zoomButton)?.isHidden = true

        let icon = NSImageView(image: NSApp.applicationIconImage)
        icon.setAccessibilityElement(false)
        let header = Self.row([icon, Self.label("Lilo", .boldSystemFont(ofSize: 17)), Self.spacer(),
                               Self.label("Your internet, in bloom.".localized, .systemFont(ofSize: 13), Palette.secondary)])
        header.alignment = .centerY

        let buildText = NSMutableAttributedString(string: unsafe String(format: "Build %@".localized, build), attributes: [
            .font: NSFont.systemFont(ofSize: 13), .foregroundColor: Palette.secondary
        ])
        let buildRange = (buildText.string as NSString).range(of: build, options: .backwards)
        buildText.addAttributes([.font: NSFont.monospacedDigitSystemFont(ofSize: 13, weight: .semibold), .foregroundColor: Palette.text],
                                range: buildRange)
        copyButton.image = NSImage(systemSymbolName: "doc.on.doc", accessibilityDescription: "Copy Build Details".localized)
        copyButton.isBordered = false
        copyButton.contentTintColor = Palette.secondary
        copyButton.toolTip = "Copy Build Details".localized
        copyButton.target = self
        copyButton.action = #selector(copyDetails(_:))
        let buildLine = Self.row([NSTextField(labelWithAttributedString: buildText), Self.spacer(), copyButton])
        buildLine.alignment = .centerY

        card.orientation = .vertical
        card.spacing = 0
        card.edgeInsets = NSEdgeInsets(top: 4, left: 16, bottom: 4, right: 16)
        for (index, engine) in engines.enumerated() {
            if index > 0 {
                let divider = Self.box(Palette.ground, radius: 0)
                divider.heightAnchor.constraint(equalToConstant: 1).isActive = true
                card.addArrangedSubview(divider)
                divider.widthAnchor.constraint(equalTo: card.widthAnchor, constant: -32).isActive = true
            }
            let mono = NSFont.monospacedSystemFont(ofSize: 12, weight: .regular)
            var views: [NSView] = [Self.label(engine.name, .boldSystemFont(ofSize: 15))]
            if let commit = engine.commit {
                views += [Self.label(engine.version, .monospacedDigitSystemFont(ofSize: 15, weight: .regular)), Self.spacer(),
                          Self.label(String(commit.prefix(7)), mono, Palette.link)]
            } else {
                views += [engine.note.map { Self.label($0, .systemFont(ofSize: 15), Palette.secondary) }, Self.spacer(),
                          Self.label(engine.version, mono, Palette.secondary)].compactMap(\.self)
            }
            let row = Self.row(views)
            row.edgeInsets = NSEdgeInsets(top: 12, left: 0, bottom: 12, right: 0)
            card.addArrangedSubview(row)
            row.widthAnchor.constraint(equalTo: card.widthAnchor, constant: -32).isActive = true
        }
        let cardBox = Self.box(Palette.card, radius: 14)
        cardBox.contentView = card

        let links = [("getlilo.app", "https://getlilo.app"), ("GitHub", "https://github.com/Alexays/Lilo")].compactMap { title, url in
            URL(string: url).map { LinkButton(title: title, url: $0, target: self, action: #selector(openLink(_:))) }
        }
        let footer = Self.row(links + [Self.spacer(), Self.label(copyright, .systemFont(ofSize: 12), Palette.secondary)])
        footer.spacing = 16

        let numerals = Self.numerals(version, width: Self.contentWidth)
        let stack = NSStackView(views: [header, numerals, buildLine, cardBox, footer])
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.distribution = .fill
        stack.spacing = 0
        // AppKit lays a label out at its font's full line height, where the mockup sets the numerals at 0.9 em.
        stack.setCustomSpacing(10, after: header)
        stack.setCustomSpacing(-4, after: numerals)
        stack.setCustomSpacing(26, after: buildLine)
        stack.setCustomSpacing(26, after: cardBox)
        stack.edgeInsets = NSEdgeInsets(top: 40, left: 36, bottom: 26, right: 36)
        stack.translatesAutoresizingMaskIntoConstraints = false
        let content = NSView()
        content.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: content.topAnchor),
            stack.bottomAnchor.constraint(equalTo: content.bottomAnchor),
            stack.leadingAnchor.constraint(equalTo: content.leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: content.trailingAnchor),
            icon.widthAnchor.constraint(equalToConstant: 40),
            icon.heightAnchor.constraint(equalToConstant: 40)
        ] + [header, buildLine, cardBox, footer].map { $0.widthAnchor.constraint(equalToConstant: Self.contentWidth) })
        contentView = content
        // As tall as the rows: one engine more or less moves the footer with the card.
        setContentSize(NSSize(width: 520, height: content.fittingSize.height))
        center()
    }

    override func close() {
        super.close()
        if Self.shown === self { Self.shown = nil }
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        let escape = event.keyCode == 53 && flags.isEmpty
        if escape || flags == .command && event.charactersIgnoringModifiers == "w" {
            performClose(nil)
            return true
        }
        return super.performKeyEquivalent(with: event)
    }

    @objc private func openLink(_ sender: LinkButton) {
        open(sender.url)
    }

    @objc private func copyDetails(_ sender: NSButton) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(details, forType: .string)
        sender.image = NSImage(systemSymbolName: "checkmark", accessibilityDescription: "Copy Build Details".localized)
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) {
            sender.image = NSImage(systemSymbolName: "doc.on.doc", accessibilityDescription: "Copy Build Details".localized)
        }
    }

    private static func label(_ text: String, _ font: NSFont, _ color: NSColor = Palette.text) -> NSTextField {
        let label = NSTextField(labelWithString: text)
        label.font = font
        label.textColor = color
        label.setContentHuggingPriority(.defaultHigh, for: .horizontal)
        return label
    }

    private static func row(_ views: [NSView]) -> NSStackView {
        let row = NSStackView(views: views)
        row.alignment = .firstBaseline
        row.spacing = 10
        row.distribution = .fill
        return row
    }

    private static func spacer() -> NSView {
        let spacer = NSView()
        spacer.setContentHuggingPriority(.init(1), for: .horizontal)
        return spacer
    }

    private static func box(_ color: NSColor, radius: CGFloat) -> NSBox {
        let box = NSBox()
        box.boxType = .custom
        box.borderWidth = 0
        box.fillColor = color
        box.cornerRadius = radius
        box.contentViewMargins = .zero
        return box
    }
}

/// The mockup's lilac and indigo in light, a deep indigo night in dark; every text pair passes AA on ground and card.
@MainActor
private enum Palette {
    static let ground = color(0xE9E4FF, 0x17132E)
    static let card = color(0xFFFFFF, 0x272150)
    static let text = color(0x1B1740, 0xEFEAFF)
    static let secondary = color(0x453F78, 0xB9B1E8)
    static let numerals = color(0x2A1F9C, 0xC8BAFF)
    static let link = color(0x3B2BB8, 0xB6A6FF)

    private static func color(_ light: Int, _ dark: Int) -> NSColor {
        NSColor(name: nil) { appearance in
            let rgb = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? dark : light
            return NSColor(srgbRed: CGFloat(rgb >> 16 & 0xFF) / 255, green: CGFloat(rgb >> 8 & 0xFF) / 255,
                           blue: CGFloat(rgb & 0xFF) / 255, alpha: 1)
        }
    }
}

/// The large version, read once by VoiceOver as a sentence rather than as its digits.
private final class NumeralsField: NSTextField {
    var spokenValue = ""

    @objc func accessibilityValue() -> Any? { spokenValue }
}

/// A text link: keyboard focusable as a button, read as a link, with the pointing hand and its address as a tooltip.
private final class LinkButton: NSButton {
    let url: URL

    init(title: String, url: URL, target: AnyObject, action: Selector) {
        self.url = url
        super.init(frame: .zero)
        isBordered = false
        attributedTitle = NSAttributedString(string: title, attributes: [
            .font: NSFont.systemFont(ofSize: 12), .foregroundColor: Palette.link, .underlineStyle: NSUnderlineStyle.single.rawValue])
        toolTip = url.absoluteString
        self.target = target
        self.action = action
        setAccessibilityRole(.link)
        setContentHuggingPriority(.defaultHigh, for: .horizontal)
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) is not used") }

    override func resetCursorRects() {
        addCursorRect(bounds, cursor: .pointingHand)
    }
}
