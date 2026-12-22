# Architecture

A technical deep-dive into Lilo's internals: where code lives, how the interface talks to the app, and how pages and extensions run on Stitch. Setup, commands and the pull request flow are in [CONTRIBUTING.md](../CONTRIBUTING.md).

Lilo is one Rust program. It opens the windows, keeps the data and drives [Stitch](https://github.com/Alexays/Stitch), the web engine it is built on. The interface is a Svelte app that Stitch draws like any page.

## Where things live

| Path | Holds |
|------|-------|
| `crates/lilo-app/` | The app: windows, menus, shortcuts, and one module per feature (`little.rs`, `share.rs`, `onboarding.rs`...). Each module's first comment says what it is for |
| `crates/lilo-app/src/addons/` | Extensions: the records of a profile, what they ask of the app, their menus, the review before an install, updates |
| `crates/lilo-app/src/agents/`, `conversations/` | The app's side of agents: consent, the Agents Space, the pages agents see; conversations with the user's own agents |
| `crates/lilo-app/src/terminal/`, `changes/` | Terminal tabs and the Changes view, each a page of the app's own (`served.rs`) |
| `crates/lilo-app/src/tools/` | Tools on the shown page: captures, DevTools, reader, translation, QR code, page windows |
| `crates/lilo-app/src/bin/lilo-mcp.rs` | `lilo-mcp`, the MCP server local agents launch to reach the running Lilo |
| `crates/lilo-app/resources/`, `app.conf` | What the package ships beside the program: icons, the AppleScript dictionary (`Lilo.sdef`), entitlements, `Info.plist`, system prompts (`*.lproj`), zsh integration. `app.conf` holds the version, the update feed and its public key |
| `crates/lilo-app/tests/` | The browser journey, the released data folders and the parity check |
| `crates/lilo-core/` | What needs no window: commands on a profile (`handler/`), sidebar patches (`chrome.rs`), pages and sessions, the extension host (`extensions.rs`), the agents' server and its tools (`agents/`), conversations over the Agent Client Protocol, the updater (`update.rs`) |
| `crates/lilo-store/` | The stores: tabs, settings, history, bookmarks, favicons, downloads, zoom and page histories, and the readers of other browsers' files (`import/`) |
| `crates/lilo-terminal/` | libghostty-vt behind a safe interface: the only code that calls it |
| `crates/lilo-helpers/` | No code: it holds Stitch's helper programs in the workspace, so one cargo build makes them with the app |
| `lilo-ui/src/components/` | Svelte components, grouped by area (`sidebar/`, `spaces/`, `urlbar/`, `commandbar/`, `settings/`, `extensions/`, `downloads/`, `screenshot/`, `diagnostics/`, `banners/`, `page/` for what overlays the page, `onboarding/`, `agents/` for conversations, `strip/` for the top or bottom tab strip, `history/`, `whatsnew/`, and `ui/` for shared controls), each `*Model.ts` beside the component it serves; `DeferredChrome.svelte` is the lazily loaded chunk of everything the first paint does not need |
| `lilo-ui/src/stores/` | UI state (`*.svelte.ts` stores) |
| `lilo-ui/src/lib/` | Shared pure logic, the bridge client and its generated protocol, i18n catalogs |
| `lilo-ui/src/styles/` | Global CSS and the design tokens |
| `lilo-ui/e2e/` | Playwright end-to-end tests |
| `lilo-ui/preview/` | `make ui-preview`: the interface in a browser against the e2e fake host, never shipped |
| `bridge-schema/` | The tab schema `make bridge-gen` generates the interface's protocol from |
| `bench/` | The agent tasks and the browser MCP benchmark ([bench/mcp/README.md](../bench/mcp/README.md)) |
| `scripts/` | Packaging, release and measurement scripts the Makefile runs |
| `site/`, `docs-site/` | getlilo.app ([site/README.md](../site/README.md)) and docs.getlilo.app ([docs-site/README.md](../docs-site/README.md)) |
| `.changie.yaml`, `.changes/` | Release-note configuration, pending notes and prepared release history |
| `Vendor/` | Not committed: `GhosttyVt.xcframework` (`make vt-build`) and Chromium's DevTools front end (`make devtools-frontend`) |

### Placement rule

- A feature gets one module in `crates/lilo-app/src/`, and a folder of the same name once it takes several files.
- What needs no window goes in `lilo-core`, and what reads or writes a data file in `lilo-store`.
- `unsafe` code stays in the few modules that say why they need it: a new one is reviewed as such.
- Unit tests sit in the module they test. A test that needs the engine or a window goes in `crates/lilo-app/tests/`.
- In `lilo-ui/src/`, UI components go in `components/<area>/` with their `*Model.ts` beside them, state in `stores/`, shared pure logic in `lib/`.
- User documentation goes in `docs-site/content/` (published at docs.getlilo.app, rules in [docs-site/AGENTS.md](../docs-site/AGENTS.md)); this `docs/` folder is for contributors.

### Glossary

User-facing docs and the interface capitalize these names as below; code identifiers follow their own casing (`littleWindow`).

| Term | Meaning |
|------|---------|
| **Space** | A set of tabs in the sidebar with its own name, emoji and color, signed in as one profile. Plural "Spaces". |
| **Private Space** | A Space whose browsing is forgotten when it closes. Agents never see one. |
| **Agents Space** | The Space where AI agents open their tabs, one folder per agent task. |
| **profile** | A set of website data, history, bookmarks and extensions. Several Spaces can share one. |
| **pinned tab**, **favorite** | Tabs kept across launches: pinned tabs sit at the top of a Space's list, favorites in the tiles above it. |
| **folder** | A group of tabs in the sidebar, nested up to five levels, optionally locked. Extensions see folders as tab groups. |
| **archive** | Where unpinned tabs go once a Space's idle delay passes. |
| **Peek** | A page opened over the current one, from a pinned tab's link to another site or a `Shift`-click. |
| **Little window** | A small window outside every Space for one link or search. |
| **link rules** | Rules that send a link opened from another app to a Space or a Little window. |
| **split view** | Up to four tabs side by side. |
| **command bar** | The `Cmd+T` field over the page that searches tabs, history, bookmarks, Spaces and actions. |
| **capture card** | The card a screenshot floats as over the page, with edit, save and dismiss. |
| **terminal tab**, **Changes view** | A libghostty-vt terminal in a tab, and the view of a repository's diff. |
| **chrome** (lowercase) | The browser UI layer, the Svelte interface Stitch draws above the pages. |
| **Chrome** (capitalized) | Google Chrome, the browser whose web and extension APIs Lilo matches. |
| **Stitch** | The engine: it runs web pages, extensions and Lilo's own interface. |
| **host** | What the interface or the engine calls Lilo itself: the program that owns the windows and answers them. |

## A window

```text
┌──────────────────────────────────────────────────┐
│ window (transparent title bar)                   │
│                                                  │
│  interface page (whole window, Svelte)           │
│    ┌──────────┐ ┌──────────────────────────────┐ │
│    │ Sidebar  │ │ slot: the tab's page         │ │
│    │          │ │   a page of its own, in a    │ │
│    │          │ │   sandboxed helper process   │ │
│    └──────────┘ └──────────────────────────────┘ │
│    what the interface draws over the slot        │
│    (command bar, menus, cards)                   │
└──────────────────────────────────────────────────┘
```

The interface is one page for the whole window. It lays out named slots, and Stitch shows a tab's page in each: the interface owns the geometry, so a sidebar that slides, a split or a Peek is CSS. Stitch routes every pointer and key to what is painted under it, and moves a page from one slot to another without reloading it (`surfaces.rs`).

The interface's bundle comes from `build/chrome-ui` (`make ui-build`), beside the program once packaged. Why it is web technology rather than native, and when a screen moves to native: [WEB-CHROME.md](WEB-CHROME.md).

### Processes

- **Lilo**: windows, the interface, the network, cookies, storage and every check on what a page asks.
- **`stitch-helper`**: one for each site of a page, sandboxed. It runs the page's scripts, style and layout, and opens no socket.
- **`stitch-media`, `stitch-gpu` and `stitch-rtc`**: media files, WebGPU and calls, each started when a page needs it.
- **`stitch-awake`**: the daemon that keeps the machine awake with its lid closed, started by macOS once you approve it.
- **`lilo-mcp`**: started by an agent, it hands its input and output to the running Lilo.

## Data

The data folder holds the settings (`settings.log`), the index of windows and spaces (`app.log`), what profiles share (`state.log`) and one folder per profile in `Profiles/<id>`: tabs, history, bookmarks, favicons, downloads, page histories, extensions, and the engine's own data in `Stitch/`. `Lilo.lock` gives a folder one writer.

A store is served from memory and appends each change to its log; one thread per process writes them all. A command (`{"action", "payload"}`) reaches a profile's stores through `lilo-core`'s `handler`, which answers with what changed.

A profile opens the first time a window shows one of its Spaces and stays open until Lilo quits; a closed one costs nothing. Windows share Spaces: each window keeps its own selection, and a tab's page is in one window at a time.

## Bridge message flow

```text
interface (Svelte)                        Lilo (Rust)
──────────────────                        ───────────
postMessage({action, payload})
   ├── "core"  ─────────────────────────► lilo-core handler (stores, tabs)
   └── "lilo"  ─────────────────────────► the window (crates/lilo-app)
                                             │
window.__lilo.receive(message)  ◄─────────── one event, or a sequenced
                                             patch of the sidebar
```

- Commands and events are typed in `lilo-ui/src/lib/bridge/protocol.ts`. A tab's fields come from `bridge-schema/tab.json`: `make bridge-gen` writes `tabProtocol.gen.ts` from it.
- `crates/lilo-app/tests/parity.rs` reads that protocol and fails when the interface can send a command the app does not handle, unless [PARITY.md](../PARITY.md) lists it as missing. PARITY.md also names the test that proves each command, event, menu and shortcut.
- Sidebar changes are numbered patches (`lilo-core/src/chrome.rs`): a window that missed one asks for the whole state again. An unchanged field is never sent.

## Menus and shortcuts

`crates/lilo-app/src/menus.rs` is one table: the menu bar, each action's id, title and default keys. Settings lists what it holds, `shortcuts.rs` applies what the user remapped, and the documentation site generates its shortcut table from it. A title is the English text; [I18N.md](I18N.md) says where its translations live.

## Extension architecture

Stitch runs Chrome's Manifest V3 extensions: content scripts in isolated worlds, the worker, the extension's pages, `chrome.storage`, messaging, `declarativeNetRequest` and `webRequest`. What lives in the browser is Lilo's to answer.

- **Records.** `addons.rs` keeps one catalog per opened profile: which extensions it has, where each may run, and what it shows. Any change edits a record, then `follow_addons` hands the engine the whole wanted list and each window the rows that changed. Extensions start after the first window painted.
- **Calls.** An extension's call reaches `lilo-core/src/extensions.rs` with the identity the engine gives it, never one the extension claims. History and bookmarks are answered there; `addons/calls.rs` answers the calls on tabs, windows, popups, the omnibox and permissions. A call neither knows fails, and [COMPATIBILITY.md](../COMPATIBILITY.md) lists those.
- **Spaces are windows.** `addons/placement.rs` tells the engine where each loaded tab is: a Space is a window to extensions, a folder is none.
- **Consent.** An install first lists what the manifest asks for (`addons/manifest.rs`). Optional permissions ask when the extension requests them. A private Space has only the extensions allowed there.
- **Updates.** `addons/updates.rs` looks when the user asks, keeps the previous version until the new one runs, and brings it back if it does not. An update that asks for more waits for the user.

## Content blocker

`filters.rs` fetches the lists into the data folder and hands them to every session; Stitch compiles them, blocks requests, hides elements and runs scriptlets. A short built-in list is under them, so blocking works before the first fetch and offline. Only uBlock Origin's own lists may use trusted scriptlets.

## Pages Lilo makes

- A terminal, a repository's changes and DevTools are pages served from memory, each from a private profile of its own (`served.rs`), so no site, history or extension knows of them.
- Reader mode and translation run Lilo's scripts in an isolated world of the page (`tools/`). `Readability.js` is vendored ([THIRD-PARTY-NOTICES.md](../THIRD-PARTY-NOTICES.md)); the others are edited in place.
- A page sees nothing of Lilo's: what the app adds to a page stays in that isolated world.

## Testing

- **Rust**: unit tests beside the code, and the browser journey of `crates/lilo-app/tests/browser.rs`, which drives real windows out of sight against pages served on this Mac. `tests/folder_check.rs` opens made-up data folders laid out as released versions leave them.
- **Interface**: `*.test.ts` beside the Svelte source, and Playwright specs in `lilo-ui/e2e/` against a fake host.
- **Package**: `make app-check` starts the packaged app on a throwaway folder, and `make update-test` replaces one build with the next.

The commands, and where a new test goes, are in [CONTRIBUTING.md](../CONTRIBUTING.md#tests-and-validation).
