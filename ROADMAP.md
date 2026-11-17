# Lilo Roadmap

Lilo is a macOS browser with a Swift backend: web pages run on WebKit, and the Svelte interface (sidebar, toolbar, panels) is drawn by Stitch. The project bias is KISS: keep WebKit as the only engine for web pages, keep the Makefile as the contributor command surface, and add abstractions only when current code needs them.

Architecture lives in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md); contributor setup and validation in [CONTRIBUTING.md](CONTRIBUTING.md); extension support in [COMPATIBILITY.md](COMPATIBILITY.md).

## Shipped

- Tabs, Spaces, profiles, private Spaces, session restore
- Sidebar with tab folders nested up to five levels, pinning, drag-to-reorder, auto-archive of idle unpinned tabs, and tab sound and capture shown on the favicon
- An option to hide the address bar, or only its toolbar apart from the tabs
- A history page with a per-visit journal, a day's visits folded by site
- A profiles page in Settings and a New Space panel (name, icon, color, profile)
- Peek (a link from a pinned tab, or a Shift-click, opens over the page) and page popups in a window of their own
- Little window with a global shortcut, and link rules that send links from other apps to a Space or a Little window
- Import from Arc, Chromium browsers, Firefox, Zen and Safari: bookmarks, tabs and Spaces, history, cookies, extensions
- Fully custom keyboard shortcuts, with the Lilo and Arc presets, and a `Ctrl+Tab` switcher in recent order
- Onboarding with browser import and password manager install
- Chrome MV3 extensions (WKWebExtension + Gap APIs) with native Web Store install, optional permissions granted at Lilo's prompt, and an Extensions popover to pin, manage and add them
- Content blocking (EasyList/EasyPrivacy/uBO lists, cosmetic and procedural filtering, scriptlets), paused per site on every layer
- Command palette with ranking and ghost completion
- Reader mode, screenshots (a floating capture card and a markup editor), media controls in the sidebar
- Picture-in-Picture, including Document Picture-in-Picture and Google Meet's compact call view
- Tab lifecycle and memory management, process manager and diagnostics
- Downloads (speed/ETA, quarantine, notifications), find in page, share menu, QR codes
- Privacy controls (GPC, HTTPS-Only, clear browsing data, website data manager)
- Terminal tabs (libghostty-vt core, native Metal renderer, zsh shell integration), a Changes view of the working tree's diff, and keep-awake while a command runs
- Split view, page translation
- Tab sharing in screen-share calls (`getDisplayMedia`): a picker with previews, suggestions and folders, and switching the shared tab without a cut from the call card
- Multiple windows over shared Spaces, with per-window selection and windows restored on relaunch
- Accessibility: VoiceOver in the Changes view, the terminal and the other native views, full keyboard reach, Reduce motion and Increase contrast
- Localization in 15 languages: English, French, Spanish, German, Italian, Dutch, Polish, Turkish, Ukrainian, Russian, Brazilian Portuguese, Japanese, Korean, Simplified and Traditional Chinese
- Signed, notarized DMG built by CI from a tag, a Homebrew cask, and signed updates through Sparkle, with the release highlights shown after an update
- AppleScript dictionary, Shortcuts actions and a Focus filter, bookmarks in Spotlight, Screen Time
- Opt-in AI agent control over local MCP, with Claude in Chrome's tool set (no AI built in): an Agents Space, agent icons in the bottom bar, agent pages in Lilo violet with a mascot cursor, and an approval gate for consequential actions
- Opt-in conversations with your own agents over the Agent Client Protocol (Claude Agent, Codex, Gemini CLI, Copilot...), with your subscriptions: `⇧⌘A` from any page, conversations as sidebar rows with the pages the agent opens, answers from the sidebar, checkpoints and worktrees
- Web Serial API (`navigator.serial`) and EyeDropper API

## Next

- VoiceOver for the interface Stitch draws: the sidebar tree and panels, as they read when WebKit drew them
- A launch that feels instant: the sidebar on screen in under 300 ms (about 410 ms today)
- Published energy and memory measurements against Safari, Chrome and Arc, with the method
- Terminal tabs: shell integration beyond zsh
- Password managers: the iCloud Passwords helper needs an entitlement from Apple (see [COMPATIBILITY.md](COMPATIBILITY.md#icloud-passwords-extension))
- More locales

## Non-goals

- No Chromium or CEF abstraction unless the project explicitly changes engine strategy.
- No AI built into Lilo: no models, no API keys, no prompts sent by Lilo itself. Conversations run the agents you choose, signed in to your own accounts; Lilo only fetches the agent list and the agent you pick (see [PRIVACY.md](PRIVACY.md#requests-lilo-makes-on-its-own)). No telemetry, sync protocols, or data collection either: Lilo stays a simple, fast, local browser.
- No generic plugin framework for single-use features.
- No broad Chrome API claims without matching WebKit, Swift handler, JS bridge, and tests.
- No Windows or Linux port.

## How priorities are set

Lilo has a solo maintainer who daily-drives the browser; what breaks or hurts daily use gets fixed first. PRs are welcome, but ones that implement a non-goal will be closed: open a discussion first if unsure.
