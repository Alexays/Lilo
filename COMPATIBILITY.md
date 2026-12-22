# Lilo Compatibility Tracker

Web APIs and browser features that are missing in Lilo or differ from Chrome. What works as in Chrome only gets named, never described.

Lilo runs pages and extensions on Stitch, its own engine: V8 for JavaScript, Stylo for style, and its own parser, layout, paint and network. Chrome is the reference for what a page or an extension sees.

---

## Chrome extensions

Manifest V3 only. Stitch runs the extension itself (content scripts, worker, pages, storage, messaging, network rules), and Lilo answers the calls that need its tabs, windows and interface ([docs/ARCHITECTURE.md](docs/ARCHITECTURE.md#extension-architecture)).

### API differences

- **Missing namespaces:** `readingList` fails with "is not available".
- **bookmarks and history** work from regular Spaces only: from a private Space they fail.
- **Native messaging:** an extension reaches a desktop app registered for Chrome or another browser of its family. Apps that only accept Chrome itself refuse Lilo. See [iCloud Passwords extension](#icloud-passwords-extension).
- **downloads:** `filenameRegex` and `urlRegex` are ignored in `search`. No download is ever marked dangerous.
- **identity:** Lilo has no Google account of its own: `getAuthToken` shows Google's sign-in page, and asks again after Lilo restarts.
- **notifications:** the items of a list and a progress bar are not shown, and the permission level always reads as granted.
- **tabGroups:** a group is a folder of the sidebar. It stays in one Space, and `move` changes nothing.
- **Zoom** is kept per site: `setZoomSettings` accepts no other scope.
- **system.storage:** `ejectDevice` is refused.
- **Spaces as windows:** each Space is a window to extensions, and a switch between Spaces a window focus change. `windows.create` opens a tab in the Space on screen and returns that Space, `windows.remove` closes the window that shows it, and `windows.update` only brings a window forward. A Space no window shows reports the `minimized` state.
- **Tabs:** `tabs.remove` fails for a tab whose Space is not on screen. `tabs.move` keeps a tab in its section (favorites, pinned or open), and `tabs.highlight` activates the first tab it names. `tabs.duplicate` opens the tab's address again, without its history. `tabs.onMoved` fires for each tab whose index changed.
- **Action:** an icon given as pixels (`imageData`) is not drawn; one given as a path is.
- **Commands:** keys work while Lilo is the active app. Lilo's own shortcuts win over an extension's.
- **omnibox, side panel, permissions prompts and `debugger`** work through Lilo's own interface: suggestions show in the command bar, a panel docks beside the page, and a bar names the extensions that debug a tab and stops them.
- **devtools:** the panels of `devtools_page` extensions show in a bar above DevTools. Their sidebar panes, status bar buttons and recorder views do not, and `onShown` gives no window.
- **Updates:** Lilo looks for new versions when you ask, at launch and when its window comes to the front, at most once every five hours. An update that adds permissions waits for your agreement, and one that applies reloads the extension at once, without `runtime.onUpdateAvailable`.
- **Content script timing:** `document_start` scripts run once the document is parsed, before the page's own scripts and the first frame. `document_idle` scripts wait for the window's `load`, so they never run on a page whose load does not end.
- **Extension worker:** its global lacks a service worker's members (`registration`, `clients`, `skipWaiting`, the `install`, `activate` and `fetch` events).
- **webRequest:** at most 256 listeners per extension. `onAuthRequired` covers sites, not proxies.
- **cookies:** `onChanged` tells of the changes made through `cookies`, not of those of responses and pages.
- **i18n.detectLanguage** finds no language.
- **Private Spaces:** an extension runs in private Spaces, and sees their tabs, only once you allow it there. Each profile has its own extensions, cookies and storage.

The engine's own list goes further, down to single members: `docs/EXTENSIONS.md` and `docs/LIMITS.md` in the Stitch repository.

### User agent and the Chrome Web Store

- **Pages and extensions** see Chrome's identity followed by the engine's name, as Edge does: `Stitch/<major>` ends `navigator.userAgent`, and `Stitch` is one of the brands of `navigator.userAgentData`.
- **The Chrome Web Store** (`chromewebstore.google.com`) is a web page like any other: the install button of the address bar installs the extension the store page shows, after Lilo names the permissions it asks for.
- **What it means for you:** the store and its terms are made for Chrome, and Google does not endorse Lilo: Google could change the store or its update service so that installs or updates from Lilo stop working.

### Password managers

Lilo ships **no built-in password manager** by design: credential storage and autofill are left to extensions. A manager that unlocks through its desktop app does so only if that app accepts Lilo (see native messaging above): otherwise sign in inside the extension.

## Web APIs

Stitch implements about two thirds of the interfaces Chrome 156 gives a window. `docs/API_COVERAGE.md` in the Stitch repository counts them by area. What people notice:

### Protected video (DRM)

- **FairPlay** (`com.apple.fps`) and ClearKey work. Protected frames cannot be read by a canvas.
- **Widevine and PlayReady:** rejected with `NotSupportedError`. A service that offers its Mac browsers Widevine alone does not play.
- **No persistent licenses:** offline downloads in streaming web apps are not available.

### Video and audio files

- `MediaSource` takes MP4 (H.264, HEVC, VP9, AV1, AAC, Opus) and WebM (VP9, Opus). VP8 and Vorbis have no system decoder.
- A plain file plays from MP4, MP3, WAV, FLAC, Ogg or AAC once it is whole, up to 64 MB. A `.webm` file does not.
- A video's own controls are a play button and a position bar.

### Passkeys and WebAuthn

- **Status:** not implemented. The engine answers as Chrome does on a computer without an authenticator, so a site offers its other ways to sign in.
- **Impact:** an account whose only second factor is a passkey or a security key cannot sign in.

### Picture-in-Picture

- **Not supported on web pages:** neither the one of `<video>` nor Document Picture-in-Picture: Lilo has no window for them, and `document.pictureInPictureEnabled` is false.

### Missing interfaces

- **Devices:** Web Serial, WebUSB, WebHID and Web MIDI.
- **Speech:** `speechSynthesis` and speech recognition.
- **Others:** `PaymentRequest`, `EyeDropper`, `MediaRecorder`, `BarcodeDetector`, WebXR and Chrome's built-in AI. Sites that look for them fall back or hide the feature.

### Protocol handlers (`navigator.registerProtocolHandler`)

- **Status:** not implemented. A `mailto:` link opens the app macOS assigns to the scheme; any other link that is not for the web opens its app after Lilo asks.

### Web Push and service workers

- **No Web Push:** a site cannot notify while none of its pages is open. Notifications a page or its worker shows work.
- **Service workers** serve pages offline. `clients.openWindow()`, `WindowClient.focus()`, background sync and navigation preload are missing.

### Screen sharing

- A page's `getDisplayMedia` shows Lilo's picker of tabs, or the system's for a screen or a window. A shared tab has no sound.

### Private Spaces

- A private Space has one set of cookies, storage and service workers, shared by its tabs and gone when the Space closes, as Chrome's incognito windows share theirs.

### Privacy signals

- `navigator.globalPrivacyControl` is true, a member Chrome lacks. `hardwareConcurrency` and `deviceMemory` are 8 whatever the Mac has.

---

## Known limitations

### iCloud Passwords extension

- **Symptom:** the "iCloud Passwords" extension cannot connect to its helper in Lilo.
- **Root cause:** the helper is a native messaging host of Apple's, which accepts only the browsers of a fixed list, or an app holding the `com.apple.developer.web-browser.public-key-credential` entitlement.
- **Lilo's handling:** none.

### No list of dangerous sites

- **Symptom:** Lilo does not warn before a known phishing or malware site.
- **Root cause:** the engine has no Safe Browsing, and asking such a service would send it what you visit.
- **Lilo's handling:** the content blocker's lists stop many of those sites.
