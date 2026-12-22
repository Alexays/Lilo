# Privacy

Lilo is a local browser. It has no account, no sync, no telemetry and no analytics, and the project
runs no server: nothing you do in Lilo is sent to its developers.

## What stays on your Mac

History, bookmarks, sessions, settings, site permissions, downloads, cookies, site storage and
extension data live in files under `~/Library/Application Support/Lilo`, separated per profile.
Private Spaces keep theirs in memory, gone when they close. Bookmarks are also indexed in Spotlight,
on this Mac only, so they show up in Spotlight searches. Lilo has no password manager. The macOS
keychain holds the key that encrypts each profile's cookies, and a hash of each folder lock's password.

Features that keep their own data, all on this Mac:

- **Auto-archive:** unpinned tabs left idle past a Space's delay (12 hours by default, or never) move
  to the Space's archive, which keeps their URL and title for 30 days, at most 200 per Space.
  Private Spaces are never written to disk.
- **Terminal tabs** run your shell as you. Lilo saves each terminal's screen and scrollback
  under `Terminals/` to restore it on relaunch, and deletes a saved screen not reopened for 30 days.
  Terminals of private Spaces are not saved.
- **Link rules** (Settings, links opened from other apps) are matched on your Mac to choose the Space
  or Little window a link opens in.
- **Peek and Little windows** open pages in the profile of the Space they belong to, like any tab.
  The Little window shortcut works from any app through a system hot key: Lilo needs no
  Accessibility permission and sees no other keystrokes.
- **Downloads** are stamped with macOS quarantine (the file's source URL, agent "Lilo"), so
  Gatekeeper checks them when you first open them.
- **Diagnostics** (Help > Diagnostics) are built on demand: "Copy Report" puts the launch's
  timings and the interface's errors on your clipboard, for you to paste where you choose. Lilo sends no crash
  report; macOS keeps its own under `~/Library/Logs/DiagnosticReports`.
- **Performance recordings** (Help > Record Performance Session) are written to your Downloads
  folder when you stop one, for you to share or delete: the CPU and memory of Lilo and its processes.
  They contain no URL, page title, name or text you typed.

## Import from other browsers

Import reads, on your Mac, the data of Chrome, Arc, Brave, Edge, Vivaldi, Dia, Comet, Opera,
Chromium, Firefox, Zen and Safari: bookmarks, open tabs and Spaces, history, cookies and the list of
installed extensions. It never reads passwords or payment data. Chromium cookies are decrypted with
the browser's "Safe Storage" keychain item, which macOS asks you to allow; Safari needs Full Disk
Access. Imported extensions are installed again from the Chrome Web Store by id: their data stays in
the other browser.

## AI agents

Lilo has no AI of its own. Agent control is off until you turn on Settings > Agents > "Let
agents use Lilo". Agents connect through `lilo-mcp`, a local MCP server in the app bundle, over a
Unix socket (`agent.sock` in Lilo's support folder) that only your user account can reach; nothing
listens on the network.

- **Each client is approved once:** Lilo asks the first time it connects, and ties the approval to
  the program behind it (its code signature, or its path when unsigned). Settings lists approved
  clients and can revoke them.
- **Agents work in their own Agents Space**, in a separate "Agents" profile with none of your
  cookies, sign-ins or history, wiped at launch and when the last agent leaves. An agent can move it
  to one of your profiles only after you allow that profile.
- **What agents can read:** the pages of their own tabs (text, accessibility tree, screenshots,
  console, network, cookies of the sites those tabs show). They never see your other tabs, and never
  see or act on a private Space. Their `fetch` tool never returns `Set-Cookie` or `Authorization`.
- **Approval gate:** unless you turn it off, Lilo asks before an agent clicks or presses Enter on
  something that sends, pays, buys, orders, deletes, transfers, publishes or signs up (Allow once,
  Always allow on the site, Deny), and before it sends a request other than GET or HEAD with your
  cookies. Sites you always allow are listed in Settings. Handing a page one of your files always
  asks, whatever the setting.

- **Action log:** one line per agent tool call (tool, time, result, the host of the page, and the
  arguments without typed text, cookie values or bodies) is written to a local file in Lilo's
  support folder, never sent anywhere. Turn it off in Settings > Agents, or delete the
  `Agents/Actions` folder. See [docs/AI-AGENTS.md](docs/AI-AGENTS.md#the-action-log).

The gate is a safety net, not a sandbox: code an agent runs in a page can act without asking. See
[docs/AI-AGENTS.md](docs/AI-AGENTS.md).

## Requests Lilo makes on its own

Besides the pages you open, Lilo contacts these services:

| What | Where | When | How to turn it off |
|---|---|---|---|
| Filter lists for content blocking | `easylist.to`, `ublockorigin.github.io`, and for the regional lists of your languages `easylist-downloads.adblockplus.org` and `raw.githubusercontent.com` | Every four hours at most | Disable content blocking in Settings; turn off Regional lists in Settings |
| Search suggestions | Your search engine's suggestion endpoint (Google, Bing, DuckDuckGo, Brave) with what you type in the address bar | While typing | Turn off search suggestions in Settings |
| Preload top hit | A site from your history you visit often, loaded with your cookies as if you had opened it | While you type its address in a blank tab, before you press Return | Turn off Preload top hit in Settings |
| Extension installs and updates | `clients2.google.com` (Chrome Web Store), with the ids and versions of your store extensions | On install, and when you ask for updates in Settings > Extensions | Remove store extensions |
| Agents for Conversations | `cdn.agentclientprotocol.com` (the ACP registry, kept a day) and the icon addresses it lists; then the chosen agent itself: its package from npm or PyPI, or its archive from the address the registry lists, checked against the registry's SHA-256 | When you pick an agent or start a conversation | Leave "Conversations with your agents" off in Settings > Agents (off by default) |
| App updates | `github.com` (the latest release's `appcast.xml`, then the update itself), with Lilo's version in the User-Agent; no system profile | At launch, then once an hour at most | Turn off automatic updates in Settings |

Extensions install from the Chrome Web Store through the address bar's install button (see
[COMPATIBILITY.md](COMPATIBILITY.md#user-agent-and-the-chrome-web-store)). A Lilo run
from the sources never checks for app updates.

## What macOS does

- **Page translation** runs on device with Apple's Translation framework.
- **Screen Time** receives the sites you visit outside Private Spaces, to report usage and enforce
  the limits set in System Settings > Screen Time.

Lilo has no Safe Browsing: it asks no service about the addresses you visit. The content blocker stops
known dangerous sites from lists kept on your Mac.

## Cross-site tracking and GPC

Cross-site tracking prevention is on by default. A site embedded in another (an iframe, an image, a
script) gets none of its own cookies there, so it cannot recognize you across the sites that embed
it. Its storage is kept apart for each site embedding it, and so are the cookies it marks
`Partitioned`, so embedded apps that sign in with them keep working. Turned off in
Settings > Privacy, embedded sites get cookies kept apart for each site embedding them.

The content blocker lets bot-defense and captcha vendors through (PerimeterX/HUMAN, DataDome, Arkose
Labs, hCaptcha, Cloudflare Turnstile): sites rely on their scripts to tell people from bots, and with
them blocked they show a captcha on every visit. They can still see your visits to the sites using them.

Lilo sends the Global Privacy Control signal (`Sec-GPC`, `navigator.globalPrivacyControl`) to every
site.

## Tab sharing

When a page asks to share your screen, Lilo's picker lists your tabs. The tab you pick is captured
inside Lilo and handed to that page only, video only; the sidebar marks the shared tab. "Share a screen or window instead" opens the macOS
picker. Extensions using `chrome.tabCapture` or `chrome.desktopCapture` go through the same pickers.

## Extensions

Extensions you install run with the permissions they request, which Lilo shows before installing.
What an extension does with your data is governed by that extension's own privacy policy.

## Contact

Questions about privacy: open a [discussion](https://github.com/Alexays/Lilo/discussions).
Security issues: see [SECURITY.md](SECURITY.md).
