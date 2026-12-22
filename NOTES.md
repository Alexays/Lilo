# Rust window

Base 3ae68da21 on feat/lilo-app. Stitch f52bbe2103 on main, no override. CARGO_TARGET_DIR=/Users/alex/Projects/lilo-build/target-lilo-app and CARGO_BUILD_JOBS=4.
Run `make core-test` in a graphical session. Browser tests, relaunch and measurements use Window::new_offscreen except LILO_MEASURE=present. It requires a desktop window because Stitch capture uses CGWindowListCreateImage, which returned no image offscreen. Plain `make app-rs` launches the desktop app. LILO_PROFILE overrides ~/.lilo. Use `make core-test-headless` without a display. It checks formatting, all-target Clippy, app unit tests and the remaining workspace, skipping app integration tests and doctests.
UI from build/chrome-ui. Match SDK revision and ICU data. Make isolates helpers by revision (3.7 GiB here) to avoid stale stitch-ipc fingerprints.

Find uses Stitch change events. Verify rapid query changes (no request ID in PageState), navigation during load and localized menu titles before Nightly.

## Regular web profile

Stitch obtains the cookie key before opening web/. The macOS Keychain service is fr.arouillard.lilo.stitch, keyed by canonical parent and directory name. Moving a profile requires migrating its key. Other backends return Unsupported.
Never replace a missing key for an existing profile. Session cookies keep Stitch defaults. This does not encrypt localStorage.
The graphical journey uses a synthetic key in an isolated directory. Relaunch failed on 2e7b3b48b without disk storage. With disk storage, make core-test passed formatting, Clippy, 137 Rust tests and graphical relaunch. Check Keychain prompts separately on a signed app.

## Ownership

Lilo persists tabs, spaces, material, settings and final sidebar width. Regular web data lives in Profiles/<id>/Stitch. Removing FFI broke the Swift link.
Svelte owns layout and frame color. Mount once. Surface::replace skips duplicate handles. Only lazy creation reads geometry.
Stitch owns clipping, stacking, hits, focus and capture. Detach restores frozen visibility. Promotion survives delayed dismissal.
Attach and replace visit one slot. Detach visits none and moves at most one binding per registry. Pointer and keyboard focus update only the previous and next slots. Held presses and wheel gestures use direct slot indices. Hit routing checks the live name and painted node and reuses the painted content box. DOM hit testing, placement, window state and wake checks can still scan.
Keep geometry and order independent of the bound view. Commit visibility, pointer, keys and AX subtree together. Retarget stationary hover without synthetic moves.

Stitch 037ad64be1 releases the registry before Rust delivery and retains names through teardown (fc3c8a991e). A 1 MiB drain allocated zero bytes outside JS and parsing.
Lilo borrows messages up to 1 MiB and stops dispatch at shutdown. Navigation and typing after popup dismissal failed intermittently on 037ad64be1.

## Tab layout state coverage

The header hold gesture, layout picker and command bar post setSetting. Since c660e2595 initialState includes layout.
Only effective changes send tabLayoutChanged. Explicit defaults persist because another edge may default differently.
- tests/layout/transitions.rs checks 16 initial preferences (four edges and implicit or explicit tabs/page/hidden), nine commands each including invalid and duplicate writes, replies, storage and all reopens.
- layoutStates.test.ts checks 192 states (four edges, three address choices, sidebar, rail, toolbar and fullscreen), bootstrap and 1,728 transitions against DOM attributes, visibility and preferences.
- All 48 newest-first callback sequences retain the final edge. Left → right → left used to end on right. Ordinary and skipped transitions each write once, including fallback.
- The graphical test types :tabs top and :tabs left. Page width grows by over 150 CSS pixels then returns to its initial value with the same Stitch handle.

Svelte lays out at most four stable slots in reading order. Stitch reports the focused handle through UiPageHandle::drain_input. Mounting compares both slot and handle before moving focus. A page may keep its handle while moving from pane1 to page. Bookmarking froze the selected page before 60ad3c1e9. A sidebar drop persisted the correct tree but lost the next edit at 1efe70c48.
Each cut stays within 10–90%, with five-point arrow steps, Home/End and double-click reset. Earlier UI checks passed lint, 705 tests and 11 Playwright cases. On the internal SSD, make core-test passed formatting, all-target Clippy with warnings denied, 154 tests and the offscreen journey. The journey drags across documents, cancels with Escape, checks that previews never reach disk, releases at 30%, restores 30/70, then resets to 50/50 with Enter. It checks input across both panes and verifies the hidden sibling stops animating after bookmarking via command or replayed core message. The latter does not exercise the sidebar drag source. Test physical drag cancellation, undo, hover after replacement and assistive navigation next.
Stitch f52bbe2103 passed the two offscreen attach checks and scoped Clippy. The live boundary test verifies pointer capture during a drag and hover after a subsequent move in both directions. The full Stitch gate stopped during compilation when PSSD disconnected. The internal worktrees use local branch suffix -internal. Push Lilo HEAD to feat/lilo-app only.

## Sidebar link drops

Stitch exposes drag types during hover and values at drop. The chrome now reads the URI list or plain address then, without a host preflight. Until release, even non-address text can show a tentative marker. The host accepts HTTP(S) links only. It loads the first in the targeted tab, or inserts them all at one resolved position in one store edit, activating only the first. Locked folders and stale parents never redirect to the root.
On the internal SSD, make core-test passed 155 tests, Clippy, formatting and the offscreen journey. A synthetic DOM drag in the mounted Stitch chrome checks the command. A separate replay through Browser::post checks live and lazy views, order and disk state. UI lint, 705 tests and eight Playwright cases passed. Check a physical external drag separately. Local file drops need a portable file access and navigation contract in Stitch.

## Sidebar state

Startup and space changes read tabs directly in tree order through one serializer. Removed tabs.initialState, tabs.state and tabs.runtime.get and the duplicate runtime merge.
The 500-tab example now restores a real selection before timing changes. Older timings are not directly comparable.

Two unit regressions cover a closed tab's overlay coming back and a patch sent to unrelated spaces.
Check open nodes under the tab lock. Hidden spaces retain values for the next snapshot without emitting patches. Asynchronous Stitch events still need host coverage.

### Optimistic selection across spaces

At 31a34baaf a stale click selected a tab in the previous space. With active-space checks, deduplication and SvelteMap, two repeated clicks and one stale click send one switchTab.
spaceEffects now counts one initial read for the untouched space (previously two), plus initial read and selection for the active space. Closed favorites still need their host command.

Installed Chrome, Vite, isolated sidebar modules, target space last, two alternating open tabs. Mean µs per optimistic selection over 5,000 calls, one warmup pair then three interleaved pairs.
No mounted subscribers, host dispatch or rendering.

| Spaces | 31a34baaf | edb052163 | Median |
| --- | --- | --- | --- |
| 1 | 0.78, 0.66, 0.66 | 1.20, 0.58, 0.56 | 0.66 → 0.58 |
| 20 | 0.98, 0.94, 1.02 | 0.58, 0.58, 0.56 | 0.98 → 0.58 |
| 100 | 2.48, 2.44, 2.50 | 0.56, 0.56, 0.56 | 2.48 → 0.56 |

## Regular spaces

Restore only the saved regular space's selected page, falling back to the first regular space. Reject other profiles until isolated. Switching reuses the slot and acknowledges pager tokens even on reselection. Ignore stale switch and close commands. The graphical journey covers creation and switching. Settings can edit inactive regular spaces without switching. Test 2d1ceb6ec (+63) reproduced a missing spaceUpdated event and checks persisted name, theme and archive delay. 4d408872a (−1) fixed inactive edits. After relaunch 3e0b8d468 (+137) mounts the Svelte bundle in a separate offscreen window on the same test profile, routes UI messages to Core, searches Settings, clicks Edit, types, presses Return and checks the updated row and reopened store. The test script only locates hit targets. make core-test passed 141 tests and the graphical journey. Editing spaces in use by another window is still blocked.
The core-channel moveSpace command reuses the restore order, writes changed positions only and keeps the selected space. Test 5bfa53d1a (+66) failed at the missing route. Private, stale and redundant moves emit nothing. Oversized indices clamp to the end. Test 7186e6958 (−1) then caught the selection changing from 1 to 4 after a reorder and reopen without a saved preference. 9fe9a1360 (−5) saves the initial fallback once so ordering cannot change it.

952bcc9b0 (−3) routes deletion. Tests 2bbfd0343 (+39), 62d8593c2 (−1) reproduced retained pages offscreen. 70d5e7abd (+47) covers other windows, private spaces and the last regular space. 1f055e257 (+114) removes histories and releases forgotten pages after switching. Background removal keeps the mounted page. Check deletion during interrupted writes before migration.

### Space transfers
Tree membership (b6c4bca13) removed 3,920 callback bytes per move. Core command median for 100 tabs between regular spaces fell from 322.496 to 257.765 µs (three interleaved pairs, 1,000 warmups and 1,000 moves each).
Avoiding a subtree clone reduced the isolated tree median from 285.782 to 265.843 µs (same protocol, private spaces without disk or rendering, checking space, parent and title). These benchmarks cover different layers.
Regular transfers stage immutable stacks by hard link or copy, then sync the tree before unlinking sources. Interruption can leave unused links. Test crash recovery and the copy fallback before release.
Core tests restore nested folders. Offscreen tests retain a live view and Back history and expect a single space snapshot and archive refresh only when crossing spaces. Ctrl+Tab still needs modifier release events from Stitch.

### Folder removal
deleteTabFolder asks the chrome once and rechecks the shown space, name, split status and ordered descendant IDs. Ordinary folders release tabs and histories. Split removal keeps the panes. Locked and agent-owned trees stay protected until their owners can clean up. The offscreen editor test checks the accessible title, initial Cancel focus, Escape reply and DOM focus restoration. Check screen reader output in a real window.

## Hover preview lifetime

### Trigger ownership and effect counts

Rows, tiles and strip pills own hover by DOM identity. Removal cancels only the owner's pending or open card. Ignore a late leave after ownership changes.
Same tab, URL and preview mode transfer the timer or live surface to a new anchor. The card supplies the ID. Read geometry only for display and reuse the anchor on refresh.

- Nine Playwright removal paths cover three triggers before delay, after opening and after another row takes over. Four failed before the fix. The strip could open a removed tab or retain its card. Removed rows or bookmarks could cancel the next hover. Two late-leave cases failed on sidebar and strip.
- Transfer tests at 0, 519 and 520 ms on either side now send one show/hide pair instead of two. First display, cached display and refresh take two anchor reads instead of three. Abandoned hover and pending without image take none.
- In Chrome the image effect ran five times including initialization. The ID effect ran four times, skipping image refresh. These are subscriber counts only.
- At 78209dc1f UI lint, 703 UI tests, 27 Playwright cases, the effect test, Clippy, 133 Rust tests and the graphical browser scenario passed. Five production UI files shrank by 23 lines from 62cbf062d. Synthetic events check ordering only.

The registry maps IDs to handles and pre-load positions. Release its borrow before querying Stitch. Sidebar snapshots fall back to the tab URL on read failure and preserve real engine errors and URLs.

### Preview ownership

Dismissal, replacement and removal of a closed favorite release its preview. Without a hide command, unbookmarking previously left the handle live.
Open tabs keep their handles. Promotion transfers ownership before a late hide. Shutdown skips history writes for closed favorites.
The graphical journey checks registry membership and view state after redundant selection, foreground creation, switching, removal and closing another tab.
Closing a background preview leaves Settings open. Cmd+W returns to the underlying page. These checks cover no physical mouse movement, renderer wakes or memory reclamation.

### Preview activation and focus

The card and pinned row sent hideTabGlance before switchTab, destroying the temporary view. The tile and top strip waited for host confirmation.
All four failed the UI handoff test. Shared activation now clears the card locally and sends only switchTab for a matching preview.

In strip layouts without a sidebar the app now dismisses pending and visible cards on window blur. DOM blur alone keeps the card when a page takes focus. Only hovered rows and tiles subscribe to cleanup.
698 UI tests, lint, 63 Playwright cases and make core-test passed. UI tests check host commands and Rust checks handles.

### Keyboard focus on the live card

Pointer and focus independently retain the card. Only resizing needs pointer moves. The focused Open button used to disappear after 250 ms.
The regression waits 500 ms after leaving, tabs Open → Close → outside and checks one hide. All 13 fake-host preview cases, 698 UI tests, lint and make core-test passed. Physical crossings still need validation.

### Stationary hover

The sidebar and address details consume tabMemoryUpdated and processSnapshotUpdated.
Without readings the label stays empty. In six tabPreview.spec.ts tests with
installed Chrome and a fake host, the pushed 42 MB sample appeared. In 16 virtual
seconds on a row, getTabMemory messages fell from four (initial, then 2, 4 and 8 s
backoff) to zero. Rust never handled this request. Native CPU was not measured.

## System screens and covered pages

Settings uses the standard SDK menu action. Settings, History, Downloads, Process Manager
and Diagnostics report pageShellChanged. While covered, the selected page stays detached
and frozen in the registry. Closing binds the current selection, including a new foreground
tab. Close Tab dismisses the extension surface, Peek or system screen first. An explicit
tab ID still closes that tab.

The graphical :settings test initially closed the underlying tab. After fixing close order,
its 30 ms timer advanced from 98 to 114 in 500 ms. Detaching stopped it. Closing resumes the
same handle, also preserved across new tab and reselection. No physical shortcut or frame count.

Process Manager requests samples on visible open, return to visibility and Refresh. Chrome
with a fake host sent 7 → 1 requests in 12 virtual seconds without a reply, then none for
12 s after a pushed sample. The pinned Rust SDK has no sample source. The table stays empty.

Proposed internal tabs (not implemented): route lilo://settings, lilo://history and
lilo://downloads from trusted UI actions. Persist the destination in the tab, reuse the
Svelte screens and keep web_url restricted. Grant capabilities at trusted page creation.
Check inputParser.ts, command dispatch, history traversal and restore together.

## Peek

peekURL mounts a temporary page in a translated dialog without changing selection.
Promotion moves its handle directly. During system screen dismissal the host unbinds
Peek first so a trailing close cannot destroy the new tab before pageShellChanged(false).
The graphical test replays both orders and checks the same animation resumes. The first
rerun passed Peek but missed restored zoom width (restore/mod.rs:46). The next passed.
Ordinary dismissal and shutdown destroy Peek.
A Shift-click on any link opens it in a Peek as its page's request (Place::Peek, Host::open_peek), and so does window.open under Shift. In a Little window it opens another one.
A plain click on a link of a pinned or bookmarked tab to another site does the same: ViewRequests.links_out has Stitch hand it over. place_tabs sets it from the pin, the setting and whether an agent drives the tab.
page::tell keeps one record of what Stitch was told of each view, since set_state replaces all of it: change it there, never with a ViewState of your own. The journey's clicks were not run.

## Extensions and network

ProfileOptions.remote enables public navigation. LILO_TEST_REMOTE=1 make core-test exercises
HTTPS against example.com. It failed with NetworkAccessDenied before the change.
The records are the Swift app's, read and written as they are: `<profile> extension <id>` and `<profile> access <id>` in state.log, with the copies in Profiles/<id>/Extensions. Of the whole path a record holds, only what follows the profile's folder counts, so a moved or copied folder runs its own copies: a Lilo Nightly 0.21 made from Lilo ran those of Lilo's. Fields lilo-app does not know stay. A copy the Swift app prepared for WebKit (a `_lilo` folder inside) shows as failed.
addons.rs is the one model: a Catalog per opened profile holds the records, the manifests and what the extensions show. Any change edits a record, then follow_addons hands the engine the whole wanted list (the regular session, then each private space with the extensions allowed there) and each window the rows that changed. Extensions start after the first window painted.
calls.rs answers what the engine leaves to its host. A space is a window to extensions. windows.create opens a tab in the space on screen, windows.remove closes the window that shows it. A call not listed there is refused.
Each file of addons/calls/ is a group of calls. What a call leaves behind is in `Held`, by session and extension, and goes when the extension stops (release_stopped). The engine says once what an extension listens to ("listening"): nothing is watched or compared for an event nobody hears. changes.rs tells groups, spaces, closed pages and zoom by comparing them each time the app settles. apis.js, run by tests/support/addons/apis.rs, checks every call from an extension.
Native messaging reads the registrations of the Lilo folder's NativeMessagingHosts, then those of the browsers of the machine. A program has two threads and its two pipes, and two seconds to leave.
identity: the page ends its flow when its address becomes the extension's own on chromiumapp.org, which no server answers. Google's tokens stay in memory: after a launch, getAuthToken asks for the page again. Never tried against Google.
Of pausing and resuming a download, the test covers only the refusals; of idle, not the locked screen. Limits of these calls: filenameRegex and urlRegex are ignored in downloads queries, the level of notifications always reads as granted, their lists and progress are not shown, system.storage.ejectDevice is refused, tabGroups.move changes nothing, tabs.group keeps to one window, a zoom is a site's.
App::place_tabs tells the engine where each loaded tab is, from App::settle and when a window comes forward. lilo-core sends only what changed. The muted flag of a placement is what silences a page: call it after a mute.
A popup opens in two steps: the engine first grants the tab to the extension, then asks for its popup.
Keys of extension commands are hidden items of the menu bar. An action of Lilo keeps its keys.
Missing, for lack of an API in stitch-sdk: the count of blocked requests.
Which tabs an extension debugs is what debugger.attach and debugger.detach said, less the sessions where the engine no longer runs it.
addons/store.rs installs from the store, whoever asks: a button of the interface (address bar, popover, onboarding), the store's own page or an import. A thread downloads and unpacks through updates.rs, the app's thread puts the folder in place, and a new extension that does not run goes. Asked twice, it comes once. The question comes before the download on the store's page, which sends the manifest, and after it elsewhere. It has no icon.
The store's page gets its calls from the engine on the store's own address alone, which a test cannot serve through stitch-sdk: tests/support/store.rs hands them to Lilo with Browser::store_page, so the page's button itself is only proven by Stitch.
A package must carry the store's signature. outside().store_key, empty but in a test, names one more developer key to trust.
addons/updates.rs looks for updates when the user asks, at launch and when a window comes to the front, by itself at most once per five hours and without a timer. Only the opened profiles are looked at, and a look that failed waits as long. A thread asks the store and unpacks, the app's thread puts the folder in place. The version before waits in `.<id>.update-bak` until the new one runs, and comes back if it does not. An update that adds permissions is only listed until the user asks for it. The new version is loaded over the one that runs, so the extension hears of an update and keeps its alarms. An extension in use is reloaded at once, without runtime.onUpdateAvailable, and two profiles with the same extension download it twice. Never run against the real store.
An icon given as pixels is not drawn.
tests/support/addons is the only test of tab placement and of calls through the engine. Not checked on screen: every dialog, menu and popup of extensions, and a real folder of the Swift app.

## History commands

Offscreen relaunch checks Back and Forward in foreground and background tabs, the forward boundary and the original view after closing a copy. Menu tests check nearest-first offsets, repeated or empty titles, boundaries and stale selections. Verify native menu clicks and enabled state timing separately.
The regular profile used to record zero visits. After restoring opaque session state the child goes forward, back and to a fragment. A refused load, cancellation and shutdown leave exactly those three visits on disk. A URL-only fallback for an already committed tab adds no visit. Both stale snapshot tests check new visits still arrive. Check rapid replacements with identical history positions once Stitch supplies navigation IDs.
History readers refresh directly after writes. No Swift history.changed relay or JSON visit for a hosted load. Extensions hear them too, as history.onVisited.
A seeded profile checks typed HTTPS root completion against a known www site. Literal links, explicit paths, ports and unknown sites retain their URL. Background creates leave the active tab unchanged and have no view.

## Copy Page URL

Open Location and Copy Page URL use the mounted view or the selected handle while Settings covers it.
Reading the address leaves the page detached. Submitting the URL restores the same handle. The graphical journey checks this and the first blank tab.
Repeated Open Location selects the draft through toggleCommandBar. Reopening used to reset it. At 0bd7f6953 make core-test passed (136 tests, journey, Clippy).
At 80dddb889 the mounted input takes focus immediately. Before the fix a first-frame probe found no selection. Initial and repeated selection now pass.
UI lint, 703 UI tests and 61 installed Chrome cases passed. Ten address → Settings → return cycles passed on 9fe0d61a8f with 46f12a3b16 (80 ms before typing, no pause before Enter).
On the pin make core-test passed (136 tests, journey, Clippy) without the 200 ms palette pause. The prior Settings timeout was intermittent. Its link to the focus delay is unproven.

Click, Enter and Space had all failed. Each now posts one copyPageURL and waits for urlCopied or urlCopyFailed. UI tests count and block direct writes and check focus. Palette, File menu and Shift+Cmd+C share the action. The main page supplies the redirected URL even with Peek open. Missing, blank or non-web pages leave the clipboard untouched.
Stitch ae42cc5fbf replaced Clipboard::write_text with Clipboard::write. The injected writer checks a single text/plain item with UTF-8 bytes, full query and fragment, no file name and error reporting. The graphical journey checks a redirected URL on relaunch. Physical shortcuts and system clipboard writes remain unverified.

## Reopening a closed tab

The menu and undo toast use restoreClosedTab. At close, take the last committed
HTTP(S) URL and title from the hosted page when available. Otherwise keep the
stored fields. Record them in the existing store transaction. Reopen the most
recent single regular web tab from the current space. Blank tabs do not displace
it and saved tabs keep their existing placeholders. Closing still discards the
back and forward stack.

The graphical regression navigates outside the address handler, closes the tab
and a blank tab, then relaunches in another process. Before the fix the command
left the source tab selected. It checks the destination and the original view
handle on returning to the source. It calls the command directly, without
injecting the native shortcut.

## Committed destinations during a session

Before a10ce0229 (−4), a redirect left /go in the store until bookmarking /final. A page-initiated
navigation also left /entry instead of /destination. The offscreen test reopens the store before
bookmarking and after a title-only keypress, then reselects the same handle across tab switches.
Hosted (d0d187e03, +60) supplies ViewHandle::create_with callbacks for URL, title, loading and
history. Match ID and handle on the window loop. No polling, receiver thread or read on switch,
bookmark or reopen. Temporary surfaces own their page until dismissal or transfer to a tab.

### Live navigation controls

19b162b84 (+110) and c1fdc6176 (−17) found no canGoBack field after Forward on a restored tab.
Use the same sequenced tabUpdated operation as the runtime overlay. Compare loading, normalized
progress, traversal flags and failure before encoding. Retain no engine snapshot. Full sidebar reads
use the same fields. aff1f9e94 (+35) checks an empty diff, isolated progress and failure clearing.
The offscreen probe replaces the chrome receiver in the consistent snapshot process. It checks the
tab ID and sequence during Forward, Back, fragment navigation, a refused connection and Stop.
With 376441a4b (+87), make core-test passed 145 tests and the scripted UI journey. Physical toolbar clicks and screen reader feedback
still need separate checks.

### Earlier tab switch timings

Three interleaved pairs on the same host, core-test, 60 warm switches per run.
Before (7ecde56bf) 569.708, 552.875, 549.833 µs. After (70d5d6b77) 557.375,
609.042, 541.875 µs. Median command time 552.875 → 557.375 µs. Each selection
checks both ID and handle. The machine was shared. No speed claim or estimate
of the cost to present the new page follows from these timings.

## Session restoration

cc8e7e823 (+62) and 5f86da173 (−20) exposed missing history before shutdown. Multi-entry navigation
queues opaque ViewHandle::save_history bytes on the store writer. Replacements coalesce per path.
Title changes update only tabs.log. Retire writers before deletion. Test 91789f371 (+30) covers
32 replacements, read after write and deletion. Shutdown retries the checkpoint and skips cold tabs.
At 714e0839d, make core-test passed 143 tests and two offscreen relaunches. Snapshots copy tabs.log,
settings.log and the stack after draining writes. The matching case restores /entry, goes forward to
/destination and back. A queued write can still be lost on interruption.

7ba034dcb (+68) and 88fb2ee46 (−13) mixed the files from either side of Back. An old stack opened /destination instead of /entry.
Stitch debfa2d01f (+57), 7ca1a8ad4c (+90), 7974bf8906 (−41) add ViewConfig::session_state_if_current. Require the exact tab URL at the selected index. Identical URLs cannot distinguish generations.
SDK tests cover adjacent fragments, truncation, trailing bytes and format changes. The original session_state API remains unconditional. With 2bb6f9022 (−1), make core-test passed 143 tests and the offscreen journey. Both mismatches restored only the logged URL. Matching files retained Back and Forward.

The pending-load test exits immediately after requesting a silent loopback URL. The parent must read that URL without the previous title. Every commit stores a title, including an empty one. Older imports without a title or a usable stack are indistinguishable from first loads.
Ignore the previous document until navigation start, history index or count changes. Stitch still needs a navigation ID for rapid requests and cancellation.

Removed Core::put_states, states.retain and bulk history APIs. A missing space list could prune all
history outside the UI allowlist. Migration tests at cb1f79f86 cover legacy.moveIn, keeping existing
spaces and invalidating cached misses after import so explicit close removes the imported file.
The app does not promise form or scroll restoration beyond the history supplied by Stitch.

### Site zoom and lazy restoration

The app used to set a zoom override on an individual ViewHandle. That override
survived navigation and a second already loaded tab kept its previous width.
Stitch now owns zoom through SitePolicy. The profile installs saved levels in
its initial settings batch. A menu change updates one host, preserving the
other fields in the same policy. It writes the store after Stitch accepts the
policy. The SDK scans hosted slots for policy changes. Switching tabs does not
resend zoom or read the zoom store. No new UI event loop or timer is involved.

Site keys use the URL host without credentials or port. The nearest matching
host rule wins, then the profile default. Reset removes the exact override and
inherits the next matching rule. This follows PageRules::of in stitch-embed.
The first prototype used history keys, which stripped www and could include
a port. Old keys with a port have no automatic migration. The old JSON
zoom.list, zoom.state and zoom.remove shims were retired. The settings panel
gets one sorted zoomLevelsLoaded event after a reset. Live updates of the
toolbar indicator on navigation still need the hosted state callback.

The graphical test covers the original stale width after thaw and the ineffective
Settings reset. It checks both documents at 110% and 120%, closes the second and
resets the first. Relaunch checks the selected ID, redirect, history and lazy
creation of the bookmarked page. Core tests cover host labels, overrides and private fallback.

A 48 pt resize just before zoom reproduced a false failure. From 1004 CSS px the old test
accepted 956 as the zoomed width. The child correctly showed 913 at 110%. The first
untraced miss may have had a different cause. Both processes now compare the observed
width to the rounded CSS viewport for the requested zoom. Removed 200 + 250 + 250 ms
of fixed waits. This changes test synchronization only.

## Sidebar selection and patches

A stale switch used to dismiss Peek and then return "no such tab or folder".
The browser test promotes a Peek, closes the resulting tab, opens another Peek
and sends the closed ID. The current Peek and underlying page keep their handles.
Core::switch_tab checks the window, space, node kind and active ID under one
store lock before committing. Re-selecting the active tab returns immediately.
The core test checks for zero sidebar messages in all rejected cases.

The host passes the window number separately. There is no extra field inserted
into the parsed message. Rename, collapse and drop now emit sidebar patches
without also serializing a changes object for Swift. Space updates still reply
with spaceUpdated. The separate store command API still reports changes.

## Activation order

Space::history yields most recently activated first. HISTORY records still use this order.
The switcher, archive protection and lifecycle inspection now follow the same order. The
regression test activates 11, 10, 12, 11, reopens, checks the switcher and archive candidates,
then closes tabs in sequence. Previously the oldest entry was protected and the current tab
was an archive candidate. A linked hash set moves an existing ID in expected constant time.
Finishing a batch keeps its last choice per window and space without a second map.

Same-machine store microbenchmark, three alternating runs, core-test profile, 40,000
round-robin activate + finish pairs per size in private spaces, ns per pair. Initial creation,
disk I/O, rendering and chrome delivery are excluded. Compare the old vector against
the linked history and in-place batch consolidation. Each size adds a space to the same store.

| IDs | Before | After | Median ns |
| ---: | --- | --- | --- |
| 20 | 1722, 1999, 1592 | 1084, 1001, 1181 | 1722 → 1084 |
| 500 | 8505, 5622, 7320 | 2987, 3356, 1085 | 7320 → 2987 |
| 5000 | 24885, 17376, 19682 | 4172, 6075, 6445 | 19682 → 6075 |

This measures the store only. The linked structure trades per-entry memory for faster
promotion. At this revision activation still checked active windows and could compact a log.

### Selection across spaces

A truncated activation after a move restored tab 11 in both spaces. Replay now checks space and open state for explicit selections and history before any edit.
Only tree or tab changes trigger reselection. Closing a pinned tab moves both windows showing it and preserves a third window’s empty selection. Durable logs can still compact. Both regressions and graphical core-test passed.
Store-only benchmark against 460d10fe1 on one machine, core-test profile. One window with saved selections in private spaces, two tabs each. Alternate in space 1 for 40,000 activate + finish pairs as spaces increase. Mean ns per pair, three interleaved runs. Excludes UI and disk.

| Spaces | Before | After | Median ns |
| ---: | --- | --- | --- |
| 1 | 1014, 1203, 1361 | 846, 872, 986 | 1203 → 872 |
| 20 | 4950, 12544, 8343 | 1586, 1042, 1737 | 8343 → 1586 |
| 100 | 25005, 57341, 51647 | 3936, 1329, 1647 | 51647 → 1647 |

The timings vary considerably. This isolates the removed scan and cannot
establish constant-time embedding or predict presentation latency.

## Portability

The store uses Jiff for local day boundaries. Store destruction and the app shutdown
hook drain pending writes. The old process-wide C exit hook is gone. SQLite remains a
system library and its file names no longer use Unix traits. Profile copy leaves engine
sessions at the source. It no longer stages WebKit cookies for automatic import.
The standalone Safari reader remains. The write-failure test blocks a log path with a
directory so it also works without Unix permission bits.

The Rust examples require a fresh directory for generated data. They no longer erase
the requested path. Measure platform counters outside the browser. The examples now
report elapsed time and, for tabs, log growth after draining writes. They no longer
collect RSS, thread CPU or logical writes with macOS APIs or ps.

Only read-only tabs.lifecycle inspection remains. The Rust host never requested the Swift freeze, footprint, activeTrim, inactiveTrim or folderDiscard plans.
Capture protects a tab through 30,000 ms and expires at 30,001 ms. Stitch handles cache and frame pressure. Verify a separate resident-tab budget before relying on automatic discard.

Cross checks from macOS used Zig wrappers, DOCS_RS for V8 and Linux fontconfig metadata. No linking or native execution.
Linux x86_64 failed on 39a3b1ec33 and 9fe0d61a8f with the slot patch through 400fed943a. Two E0499 media errors, one E0507 display error.
Linux x86_64 locked core-test type checks passed with 46f12a3b16 on 9fe0d61a8f and again at 9627ae328 on the public pin c33851cd5a. WindowApp::new still returns Unsupported off macOS.
Windows x86_64 MSVC at 39a3b1ec33 stopped before Lilo. stitch-js had 23 diagnostics including Unix fd/mmap in runtime.rs:572–605,
V8 callback scopes at engine.rs:759 and missing C++ functions in stream.rs:311–608. stitch-webapi subtle.rs:792 used i64 for i32 X509_gmtime_adj.

## Sidebar selection and address bar icons

At ba52685ea an optimistic selection immediately notifies the UI. A stale
patch and the matching confirmation still reach holdActivation so it can clear
the timer or reconcile a rejected selection. With unchanged state they no
longer run the same listeners a second time. Field changes in the same patch
and structural changes still notify. The indexed selection test saw b,b,b,a
before the change and b,a after.

Three interleaved pairs in the Vite store harness on one machine, 20 tabs,
100,000 warmups then 500,000 optimistic selections each followed by a host
confirmation. Real command bar, hang and memory stores plus a counting listener.
Mean ns per pair of operations, then the median of those means.

| Store | Run 1 | Run 2 | Run 3 | Median | Notifications per selection |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1e7c02ac5 | 717 | 800 | 884 | 800 | 2 |
| ba52685ea | 513 | 663 | 651 | 651 | 1 |

A shorter 50,000-cycle screen was noisy (1,998/1,636/606 vs 1,098/1,529/765).
This measures JS store work only. It excludes rendering, IPC and the host.

At 0a974f071 the palette reads sidebar icons by site and falls back to history
and archive icons. The old lookup scanned all tabs at open for a field no
longer present. Playwright reproduced a missing icon, then verified a broken
image and a valid replacement on the same row while open. The old test used
the active tab, which was absent from suggestions. Checking a hidden letter
alone passed even if the image never existed.

A Node screen resolving eight rows with identical stored fallback images,
5,000 warmups and 30,000 iterations per run, three pairs, gave these ns/open.
20 tabs 4789/4872/6416 vs 6911/5047/8002, median 4872 vs 6911.
1,000 tabs 9387/9849/7335 vs 8966/7009/6361, median 9387 vs 7009.
The screen uses a plain Map, excludes Svelte rendering and is noisy. Keep
this for correct icons and removal of the full scan. No general speedup
claimed for small tab sets.

After extension dismissal one edit failed, then passed in isolation. Keep checking immediate popup and panel input as well as delayed frames. Cause unconfirmed.
At that revision core-test passed (136 tests plus graphical journey), as did UI lint and 703 tests. Playwright passed 64/65 and the favicon case passed on targeted rerun after fixing it.

## Composited tab switches

Run `make app-rs LILO_MEASURE=present`. From blue, alternate red/blue sidebar clicks at (115,96)/(115,130) pt. Capture once per click. Check visibility and color initially and at 100 ms, selection and handle after 300 ms.
Columns are target, requested ms, actual start and capture cost in µs, then observed color at five points. PNG encoding and composition do not measure physical presentation.
Tests use Accessory activation, run_until and a loopback server. Production stays Regular. The journey checks animation suspension, handle reuse and the first key after tab and window restoration.
At 12c308b4c9 a failed switch off the active desktop lacked a retained frame even after 450 ms. In three pairs 59906150d → f207be652 all 180 selections passed, incoming at 32 and 100 ms, 18/18 → 14/18 at 16 ms (actual median 24.79 → 20.59 ms).
At b94be41919 two runs saw chrome at click ten and another failed initially. Three later runs passed. Both documents could be hidden at 16 ms despite correct selection and binding.

### Resizing a hidden tab

Stitch 468124ec4f (+56 new file) and 2353a7f471 (−31) measure the UI callback and requested frames after a hidden device metrics change, including with another visible tab. The first case reported one wake and a frame. d2401ddba6 (−1) suppresses both and skips reading hidden slots' display state. On return the tab uses the new metrics and renders into the interface. Passed 33 embed tests, offscreen attachment, formatting, Clippy, rules and commit lint.
Same Mac, three alternating pairs before rebasing over spelling changes. A temporary embed fixture ran 1,000 warmups then 100,000 idle UI wake queries. Process CPU ns/query with 1 missing slot 184/211/243 → 228/234/187 (median 211 → 228), with 20 missing slots 332/399/343 → 219/224/319 (343 → 224). This measures explicit queries. Lilo normally detaches background tabs.

Lilo 52eb9e5d5 with 7db1f200e4 → d2401ddba6, including upstream inspector timing and spelling. Three interleaved pairs on one Mac with a temporary offscreen driver, identical UI and matching helpers. Median command 763.83 → 779.00 µs (slower in all pairs), CPU ms/animation callback 2.252 → 2.296, elapsed 7.992 → 8.017. No demonstrated app speedup or physical display timings.
Idle 16–28 s with 1 / 20 tabs (4 / 23 processes). Median CPU % 0.00104 / 0 → 0 / 0.00063, interrupts/s 0.083 / 0 → 0 / 0.083. Host interrupt counts 1/1/1 → 0/0/0 and 0/0/2 → 1/1/1. No helper, GPU or package wakes. A cloned helper cache reused an old IPC build ID. Rebuilding in a fresh revision directory matched IDs and make core-test passed formatting, Clippy, 137 tests and the offscreen relaunch.

### Reusing painted surface geometry

Stitch 9d9eb08d27 (−5) checks held pointer coordinates under padding and a half-scale transform, then a lost release. 7a6749c9a3 (−16) reuses the painted FrameSlot by rank for hosted input and combines size, lift and copy decisions in one pass. Scrolling and transforms still resolve at input time. Other slot_point callers still search surface_nodes.
Passed 33 embed, 12 attachment, 14 engine surface tests and the gesture unit test, formatting, Clippy, rules and commit lint.
Same Mac, 20-slot dispatch, ns/click for three interleaved pairs after 30 warmup clicks, 300 timed clicks per run. bc65830ec6 → candidate on de51a36efe, 43209/44306/41625 → 40752/50058/44161. Medians 43209 → 44161. No demonstrated latency gain. Excluded an incomplete run missing ICU data with an extra placement. Revalidated after rebasing over spelling and clipboard changes.

Lilo 12b9d5672, bc65830ec6 → 7a6749c9a3 with upstream changes. Same Mac, three interleaved pairs. Switch command 563.04 → 536.75 µs, CPU per animation callback 2.251 → 2.266 ms, wall 7.971 → 8.039 ms. Ranges overlap.
Idle 16–28 s with 1 / 20 tabs, median CPU % 0 / 0.00115 → 0.00109 / 0.00042 and interrupt wakes/s 0 / 0.166 → 0.166 / 0.083. No package wakes. One new single-tab sample reached 0.502% and 14.24 interrupts/s. No reliable energy ranking.
Incoming captures out of six at 0/8/16/32/100 ms were 0/0/5/6/6. Median start at the 16 ms target was 26.65 ms. Physical display timing remains unknown.
Formatting, Clippy and 137 Rust checks passed across split runs. The first graphical run timed out at Loaded / with the fixture URL in tabs.log. The isolated retry passed including relaunch. A separate layout test waited in dyld before running.

### Resolving surface hits and preserving input order

Stitch 28e55f609e (−2) reproduced a click still reaching the old tab after a surface rename before paint. 62a394ee7e (−2) checks the live name against the painted node for hits, drag, Tab and accessibility. Duplicate names cannot redirect a hit. This removes a binding scan. Page::slot_box still searches surface_nodes for geometry.
Same Mac, same 20-slot click protocol as below, ae42cc5fbf → 62a394ee7e, rebuilt helpers. Three interleaved pairs in ns/click 44432/43154/41122 → 41721/43230/48902. Medians 43154 → 43230. Discarded an incomplete series after an extra placement in the baseline probe (20,22 instead of 0,2). No demonstrated latency gain.
Stitch 509a6d2f0e (−1) reproduced lost keys when stitch_page_embeds sorted two slots opposite to their binding order. bc65830ec6 (−1) retains up to three slot names across a reorder to repair keyboard, press and wheel indices. The test verifies key delivery and scrolling outside the tab across enumeration and removal. One unit, 33 embed and 12 attachment tests passed along with formatting, Clippy, rules and commit lint.

Lilo 0fdbeca1a with Stitch 8d17af1dfd → bc65830ec6 and the clipboard API migration, including upstream media and AX changes. Same Mac, three interleaved pairs with matching helpers. Median command 597.21 → 602.88 µs, CPU per animation callback 2.458 → 2.482 ms, elapsed 7.935 → 7.952 ms. Switch ranges overlap.
Idle 16–28 s, one tab median CPU 0.16056% → 0.01668%, interrupt wakes/s 1.160 → 0.248. Twenty tabs 0.13907% → 0.00108% and 1.079 → 0.166/s. Host interrupts 14/2/25 → 8/3/0 and 0/33/13 → 12/2/1. No helper or package wakes, but new helpers consumed 0.493 ms on the first one-tab run and 1.358 ms on the first twenty-tab run. Four and 23 processes except one 22-process baseline. High variance precludes ranking energy use.
make core-test passed formatting, Clippy, 137 Rust tests and graphical relaunch. make app-rs LILO_MEASURE=present initially stalled in dyld before launch. The same process completed 30 captures, incoming 0/0/6/6/6 out of six at 0/8/16/32/100 ms. Median start at the 16 ms target was 25.22 ms. No physical display timing guarantee.

### Held gestures across slot changes

Stitch 25d67ff2be (−6) checks the stored indices, replacement, removal and chrome ownership. A hosted page keeps scrolling outside its bounds after an earlier slot detaches. The hosted scenario already passed with the old ID search. The new index assertion failed before 8d17af1dfd (−1), which uses direct slots for pressed moves, button release and latched scrolling. The first hit can still scan.
One unit, 33 embed and 12 native attachment checks passed alongside formatting, Clippy, rules and commit lint. Same 20-slot click protocol as below, 2e236a5287 → 8d17af1dfd, three interleaved pairs. Mean ns/click 45248/41699/43544 → 40777/46096/45354. Median 43544 → 45354 (+4.2%), ranges overlap. The test includes press and release, with no isolated timing of long gestures.

Lilo 39f2a353f with Stitch d89d27b880 → 8d17af1dfd. Same Mac, three interleaved pairs with matching helpers. Median command 570.08 → 547.46 µs, CPU per animation callback 2.381 → 2.382 ms, elapsed 7.926 → 7.966 ms. Switch ranges overlap.
Idle 16–28 s, one tab (4 processes) median CPU 0% → 0.000345% and interrupt wakes/s 0 → 0.083. Twenty tabs (23 processes) 0.000486% → 0.000450% and 0.083/s on both. Only the host woke, with 1/0/0 → 1/0/1 interrupts for one tab and 1/1/0 on both for twenty. No measured helper CPU or package wakes.
make core-test passed formatting, Clippy, 137 Rust tests and graphical relaunch. make app-rs LILO_MEASURE=present saw incoming content 0/0/6/6/6 times out of six at 0/8/16/32/100 ms. Actual 16 ms starts had a 26.24 ms median, excluding capture time.

### Pointer focus between slots

Stitch 58d910b369 (−5) reproduced 20 lifecycle visits on click. d89d27b880 (−2) uses the keyboard focus path after pointer delivery. The 20-slot fixture checks 2 visits across slots, 0 on repeat and 1 each way across chrome.
Native dispatch on 34f722051e and the patch, same Mac and rebuilt helpers. Discarded a stale helper run. Three interleaved pairs, s0 → s19 → chrome, 30 warmup and 300 timed clicks per run. Mean ns/click 45167/52567/49257 → 48808/51358/50731. Medians 49257 → 50731 (+3.0%), overlapping ranges. This bounds lifecycle work, with no demonstrated speedup or presentation measurement.
12 native attachment and 33 embed tests passed, including hover, AX, keyboard traversal and event order. Formatting, Clippy, rules and commit lint passed.
Older standalone comparison binaries remain linked from the PSSD to ~/Library/Caches/lilo/archived-probes.zvlnf9. Cargo caches stayed in place.

Lilo 81e68c8b7 with Stitch 8a5038794b → d89d27b880 including upstream changes. Three interleaved pairs per workload on the same busy Mac with matching helpers. Median command 588.33 → 605.63 µs, CPU per animation callback 2.364 → 2.349 ms, elapsed 7.893 → 7.802 ms. Ranges overlap.
Idle 16–28 s, one tab (4 processes) median CPU 0.000424% → 0% and zero interrupt wakes/s on both. Twenty tabs (23 processes) 0% → 0.000607% and 0 → 0.083/s. Host interrupt counts 0/0/1 → 0/1/0 and 1/0/0 → 2/1/0 respectively. No measured helper CPU, helper wakes or package wakes.
make core-test passed formatting, Clippy, 137 Rust tests and graphical relaunch. Separate make app-rs LILO_MEASURE=present run saw incoming content 0/0/2/5/6 times out of six at 0/8/16/32/100 ms.
Three further interleaved pairs, 180 captures. Both 0/18 at 0 and 8 ms, 16/18 → 17/18 at 16 ms, both 18/18 at 32 and 100 ms. Actual median capture starts 25.06 → 24.85 ms at the 16 ms target and 46.15 → 47.15 ms at 32 ms. No physical display timing guarantee.

### Explicit focus between slots

Stitch 89fc1d9204 (−2) reproduced 20 lifecycle visits on a transfer between two of 20 surfaces. 8a5038794b (−4) tracks focus by slot index and repairs it on swap removal. Two visits for the transfer, none for refocusing the moved slot. Replacing the focused tab still visits one slot.
Native test a_window_places_every_visible_slot on 2ccbf009b7 and the patch. Same Mac and helpers, three interleaved pairs. Alternate s0/s19 for 200 warmups then 2,000 transfers. Mean ns/transfer 11798/12055/12927 → 11962/12118/11805, medians 12055 → 11962. No reliable latency gain.
Discarded the first probe with mismatched helpers. With rebuilt helpers, all 33 embed tests and 10 attachment tests passed, including traversal, hover, wheel, capture and AX. Formatting, Clippy and rules passed.

Lilo 7495ddb0b, a9968d55b3 → 8a5038794b with matching helpers, including upstream changes. Three interleaved pairs on the same Mac. Median command 516.33 → 517.50 µs, CPU per animation callback 2.153 → 2.172 ms, elapsed 7.959 → 7.953 ms.
Idle 16–28 s: one tab medians 0% CPU and 0 interrupt wakes/s on both. At 20 tabs 0 → 0.000456% CPU and 0 → 0.083 interrupt wakes/s. The new host woke once in one of three single-tab and two of three 20-tab runs. No measured helper CPU, helper wakes or package wakes.
make core-test passed Clippy, formatting, 137 Rust tests and graphical relaunch. One make app-rs LILO_MEASURE=present run had incoming content 0/6 at 0 and 8 ms, 6/6 at 16, 32 and 100 ms. Actual 16 ms starts ranged from 16.51 to 27.47 ms, median 26.08 ms. First physical frame timing remains unknown.

### Offscreen windows and switch costs

Stitch 762d9db00c (+43 new test), ad8e935a75 (+124 new module), 7db1f200e4 (−8). Window::new_offscreen keeps native views invisible and non-key in a graphical session. Five desktop cases and an offscreen hide, resume and keyboard pixel test passed. Two startup watchdog aborts led to waiting directly for chromeVisualReady with run_until (12 s). Physical focus, occlusion and display latency still require desktop checks.
Lilo 28677ad67, Stitch d2401ddba6. One diagnostic run, 60 alternating switches. Median µs for core 37.79, lookup 0.63, replace 757.67, focus 3.25. Logging inside the command affects its total. A separate 200 × 150 offscreen Stitch fixture alternated two pages every 40 ms. Last 60 medians in µs: swap 564.04, removal 161.35, display link creation 125.75, input view 68.73, refresh 39.44. The two fixtures have different workloads.
Stitch 9fb86590a0 (−1) reproduced eager display link creation. cfeb048c72 (−2) creates it on frame demand and validates attachment identity. Offscreen animation, static return, 33 embed tests, Clippy, rules and commit lint passed. Same Mac, three alternating pairs against 86c54a66c5, median of last 60 swaps per run in µs (200 × 150): 479.81/422.29/398.92 → 362.58/373.15/369.04.
Lilo 61db68134 (−4), d2401ddba6 → cfeb048c72 including upstream filter changes, fresh matching helpers. Three interleaved offscreen pairs. Switch command µs 758.04/735.71/740.75 → 549.71/538.96/535.33 (median −27.2%). CPU ms per animation callback 2.192 → 2.165, elapsed 8.049 → 8.033. Idle seconds 16–28, 1 / 20 tabs (4 / 23 processes): median CPU % 0.00069 / 0.00040 → 0 / 0.00048 and interrupt wakes/s 0.083 / 0.083 → 0 / 0.083. No helper, GPU or package wakes. make core-test passed 138 tests, relaunch, formatting and Clippy.

### Visibility in the test loop

Stitch fc9980f457 (−1) exposed cached presenter visibility. The mounted page remained hidden even in a visible window. a9968d55b3 (−4) dispatches AppKit window events during run_until, leaving input queued. Nine consecutive hide/show checks passed.
Lilo make core-test passed formatting, Clippy, 137 tests and graphical relaunch. Standalone present passed. Three interleaved pairs on one Mac, 02191d365c → a9968d55b3, both with rebuilt a9968d55b3 helpers. Includes upstream JS changes.
Captures completed 2/3 → 3/3. At 100 ms, 12/13 → 18/18 correct (median start 109.23 → 109.85 ms). Before, a hidden document showed the outgoing page. After, both chrome and document reported visible.
At 16 ms, 12/13 → 15/18 incoming (start 25.84 → 25.87 ms). Three outgoing frames remained. At 32 ms, 13/13 → 18/18 incoming. At 0 and 8 ms no incoming frames.
Median synchronous switch 576.71 → 521.75 µs. CPU ms per animation callback 2.187 → 2.204, elapsed 7.946 → 7.947. One baseline cleanup failed after sampling. All six new exits clean. No causal speed claim.
Idle medians at 1 and 20 tabs (4 and 23 processes), seconds 16–28: 0% CPU and 0 interrupt or package wakes per second before and after. No occlusion probe during idle. These samples cannot guarantee zero long-term activity.

### Frozen slot frames

Stitch ce912c0ca8 (−1) reproduced loss of the 200 × 150 slot frame with a frozen 320 × 210 fallback. 02191d365c (−1) restores the lifecycle without resizing. Ten native checks passed including deferred and pressure-driven tile release.
Lilo core-test passed formatting, Clippy, 137 Rust tests and graphical relaunch with the unchanged b94be41919 helpers. Only stitch-embed changed. Skipped rebuilding helpers.
Three interleaved pairs, same machine and helpers, fd4f4e282 with b94be41919 → 02191d365c (also includes a media timeout fix). Load 22–32. Median switch 585.75 → 632.00 µs, animation CPU 2.352 → 2.305 ms/callback, wall 8.157 → 8.099. No overall speedup.
Idle CPU % at 1 / 20 tabs 0.00131 / 0.00053 → 0.00020 / 0.00055. Interrupts/s ≈0.083 in all four, package wakes zero. No helper CPU or wakes in 12 s samples. Window occlusion unverified.
Capture pairs completed 1/3 → 0/3. At 100 ms 8/9 → 8/8 captures had the correct color, but all three candidates reported hidden at the last sample. See the visibility regression above.
A baseline animation and an earlier switch series raced profile writes during cleanup. Stitch 6c6fa7cd1d and 95d5c4e0dc cover slow disk teardown and expose the write barrier.
Wait after dropping the test browser before launching the second process or removing the measurement profile. Production close stays asynchronous.

### Native attachment registries

At 037ad64be1, 60 direct switches gave median µs 38.79 core, 0.67 handle, 532.04 replace and 2.46 focus (temporary probes).
12c308b4c9 (−22 lines) indexes native views by ID and display links by Arc identity. Running retains the allocation. Reattaching the same view cannot alias an earlier link.
11 native checks passed, including returning a retired view to a different slot, keyboard traversal, hover and AX. Both visible and hidden idle checks recorded 4 host and 0 helper wakes over 2 s.
Three interleaved pairs on b5c6ce534f → 12c308b4c9, load 20–21. Whole 20-slot test median 206 → 193 ms, reattach test 111 → 112 ms. Includes fixture costs. No isolated speed claim.
Lilo make core-test passed formatting, Clippy, 137 Rust tests and graphical relaunch. The first launch probe timed out including build time. A standalone make app-rs retry opened a window.

e4e6b9d21 / 037ad64be1 → e1b60ad68 / 12c308b4c9, same UI and driver, matching helpers, three interleaved pairs. Load 17–63. Includes upstream changes.
- Median switch 595.54 → 631.79 µs. CPU ms/animation callback 2.343 → 2.314, wall 8.020 → 8.028. No reliable speedup.
- Idle CPU % at 1 / 20 tabs 0.00977 / 0.35804 → 0.00891 / 0.32220. Interrupts/s 0.166 / 1.411 → 0.083 / 2.157. Package wakes zero. One 20-tab candidate had 22 processes instead of 23.
- Standalone present passed. Two sets of three interleaved pairs completed 1/3 then 2/3 before, 0/3 then 1/3 after. Seven runs showed chrome at 100–101 ms instead of red. One baseline failed before clicking (transparent center).
  Keep the 100 ms assertion. Correlate attachment ID, visibility, first submitted layer and capture before blaming either registry. No physical display timing from these PNGs.

### Direct message delivery

343c8a811 / c33851cd5a → 58de697bf / 037ad64be1, same protocol as below. Includes upstream changes. Fresh make app-rs window 1280 × 800.
- Synchronous switch µs 572/592/611 → 590/631/641 (medians 592.25 → 630.75). This bypasses message delivery. Investigate before claiming a speedup.
- CPU ms/animation callback 2.361 → 2.342, wall 8.145 → 8.001. At 16 ms requested, capture started at 25.05 → 25.27 ms, incoming 12/18 → 13/18. All 180 handle checks passed. All incoming at 32 and 100 ms.
- Idle CPU % at 1 / 20 tabs 0.00819 / 0.00835 → 0.00781 / 0.42586. Interrupts/s 0 / 0.083 → 0 / 5.731. No package wakes. System load fell across the series.
- Three additional 20-tab pairs, 16–28 then 28–40 s. Host CPU ms 1.45/1.27/1.30 → 2.22/18.95/1.00 then 43.35/29.36/1.25 → 29.00/1.35/1.09. All interrupts came from the host. The 22 helpers together used ≤0.79 ms CPU per interval. Trace sporadic host work before attributing the difference.

### Published revisions

Three interleaved pairs per workload on the same machine, core-test, identical driver and UI, matching debug helpers.
Lilo 8e5a152e9 / Stitch dc69e93a74 → Lilo 343c8a811 / Stitch c33851cd5a. Includes upstream changes and control placement.
- Switch µs 519/511/515 → 546/543/544 (medians 514.67 → 543.88). CPU ms/animation callback 2.254 → 2.381, wall 8.152 → 8.150.
- Idle seconds 16–28, 1 / 20 tabs. CPU % 0.00818 / 0.00717 → 0.12308 / 0.00767. Interrupts/s 0.083 / 0 → 1.244 / 0.
  Package wakes zero. Four and 23 processes, except one baseline with 22. One-tab CPU peaked at 1.059%. A build overlapped part of the idle series.
- Three more one-tab pairs, two consecutive 12 s samples starting at 16 s. All interrupts came from the host.
  Host CPU ms 20.38/17.20/31.58 → 2.06/0.22/1.84 then 14.90/43.72/1.87 → 23.94/14.36/1.02. No reliable energy ranking.
- At the 16 ms target, incoming page 0/5/1 → 5/6/6 out of six per run. Pooled median capture start 26.09 → 25.06 ms.
  Background 10 → 1, outgoing 2 → 0. At 0 and 8 ms all outgoing, at 32 and 100 ms all incoming. All 180 handle checks passed.

### Earlier baseline

At a62efa9d5 make core-test passed (Clippy, 136 tests and graphical relaunch). Fresh 1280 × 800 window at 2x.
Stitch dc69e93a74, six switches per deadline per run. Cells show incoming / outgoing / background. Start is the median of run medians.

| Requested | Run 1 | Run 2 | Run 3 | Actual start |
| --- | --- | --- | --- | --- |
| 0 ms | 0/6/0 | 0/6/0 | 0/6/0 | 16.55 ms |
| 8 ms | 0/6/0 | 0/6/0 | 0/6/0 | 10.49 ms |
| 16 ms | 4/0/2 | 3/0/3 | 2/0/4 | 25.58 ms |
| 32 ms | 6/0/0 | 6/0/0 | 6/0/0 | 46.30 ms |
| 100 ms | 6/0/0 | 6/0/0 | 6/0/0 | 111.08 ms |

All 90 selections reused the correct handle. Nine captures showed chrome. Median cost 28.35/27.86/27.85 ms. Window::capture cannot establish blank-frame duration or real-world frequency.
At a62efa9d5 another 30 clicks produced three background captures and correct pages on all 32 and 100 ms requests.

### Engine experiment on fix/embed-slot-swap

dc69e93a74 → 023a087f10 on wt-stitch-slot. Same Lilo 70d5d6b77, helpers and Git dependencies except local stitch-embed. Three interleaved core-test pairs, 30 clicks per version, load 26.09–29.84.

| Requested | Pin new / previous / background | Engine change | Start pin → change |
| --- | --- | --- | --- |
| 0 ms | 0 / 18 / 0 | 0 / 18 / 0 | 17.34 → 19.37 ms |
| 8 ms | 0 / 18 / 0 | 0 / 18 / 0 | 10.01 → 11.04 ms |
| 16 ms | 7 / 0 / 11 | 12 / 0 / 6 | 24.46 → 25.98 ms |
| 32 ms | 18 / 0 / 0 | 18 / 0 / 0 | 46.25 → 45.80 ms |
| 100 ms | 18 / 0 / 0 | 18 / 0 / 0 | 109.01 → 110.20 ms |

At 16 ms, background counts fell from 4/4/3 to 1/3/2. All six remaining
blank captures started at 16.08–16.21 ms. Presentation time is unknown.

| Stitch | Lines | Change |
| --- | ---: | --- |
| d879cb76b5 | -3 | Check the kept surface before the next interface draw |
| 023a087f10 | -3 | Reuse a painted slot on replacement |
| b40f07b8ab | -2 | Check the first key after replacing a focused view |
| 17c57cae32 | -5 | Separate asynchronous surface recovery from synchronous placement |
| 0535e47f5e | -1 | Release stale input targets on replacement and removal |

Placement precedes volatile recovery without another UI paint. The first key exposed stale pointer, press, wheel, focus and Tab targets. Relaunch passed at 023a087f10 and 0535e47f5e.
The pin passed make core-test (136 tests, graphical journey, Clippy) and opened a fresh 1280 × 800 window. Both full gates remain open.

### Slot placement, attachment and first key

Root UI mounts separately. The table uses pre-rebase IDs for the measurements. The published series (67 commits, -369 lines) drains host references on attachment and retains cross-process AX routing and URL tests.

| Stitch | Lines | Change |
| --- | ---: | --- |
| 7cf5251254 | -1 | Check attachment and red → green pixels before returning to the loop |
| 364df0f83a | -4 | Attach after placement in the same main thread turn unless queued or reentrant |
| 5824325370 | -8 | Require the same native group before and after a tab switch |
| 36c617365d | -3 | Reuse the group and clip, restack on addition or relative order change |
| 8c3ff71cb8 | -4 | Check focus on click, window deactivation, recovery and Tab |
| e024db6116 | -2 | Report nested focus to prevent unintended traversal out of the host |
| a28cbd3f89 | -5 | Require DOM focus at first keydown in a simulated key window |
| c9df739d20 | -34 | Reproduce 16 of 17 visible slots and check the last clip resizes |
| cb363e6e81 | -12 | Read Rust placement directly, cache lift, scale and bounds |
| 115ae7f9d4 | -8 | Require surface hover with no duplicate moves |
| 6e4f355b96 | -2 | Check the last position on window exit |
| 1da1210b9b | -10 | Share hover handling with iframes and update parent boundary events |
| 87376c9779 | -15 | Reverse bindings, reorder, resize, hide and restore 17 surfaces |
| eaa9536377 | -4 | Index surface names and follow paint order across both APIs |
| 824aab1d64 | -7 | Close the original window after transferring the green tab |
| 991395ac9b | -3 | Retire the source attachment before mounting at destination |
| 59a3e431fd | -11 | Reproduce lost focus on a rejected move |
| ece721b0e6 | -1 | Validate the destination before dropping focus |
| d0e2730c41 | -1 | Reproduce a tab still visible 60 s after context teardown |
| 10c4ef3134 | -3 | Release bindings on page and context teardown |
| 269ed47065 | -3 | Check repeated binding, focus events and reuse after destruction |
| 51f8bc6b8f | -5 | Share the surface name with the view and skip identical bindings |
| 625fcfff44 | -7 | Check both published stacks over 32 seeded changes |
| ea6154ae20 | -1 | Check empty and missing focus targets before the first embed |
| 616e6e2f27 | -11 | Accept UI focus before attaching tabs and share Tab event construction |
| 60cabce138 | -21 | Check native control alignment, spacing and hit targets |
| 653e5542c5 | -4 | Position native controls within custom headers |
| 8aecf9976a | -11 | Bound placement visits with one and twenty slots |
| 87c9eef7cb | -24 | Share indexed keys with native slots and avoid a synchronous redraw on swap |
| 7495b177de | -5 | Count lifecycle checks for replacement and removal |
| 0f2a46e32c | -4 | Restrict lifecycle updates to the changed binding |
| 2df846f707 | -5 | Count moves on detach and verify C and native order through reattachment |
| 1afd214dfa | -5 | Store paint rank independently and place one binding at a time |
| 94db9b82ff | -2 | Require pointer exit before hiding the outgoing page |
| 646753bee5 | -8 | Deliver pointer leave before releasing a hovered tab |
| a3a16508c4 | -4 | Require a second pointerover at (40,20) with :hover and no raw, pointer or mouse moves |
| be1ca2b10a | -10 | Route boundary-only input from the current hover target during placement |
| b869f67cfb | -2 | Detect a focus bounce through the UI and duplicate lifecycle visits |
| 2a0d347259 | -2 | Preserve keys on focused window slot swaps. Raw C binding retains its old behavior. |
| f6f5626e27 | -3 | Check activeElement, :focus and Tab through replacement of the actual DOM node |
| dd684e69fb | -3 | Restore focus from placement when a surface element changes |
| 939dc0c0ea | -14 | Reproduce missing accessible input under the chrome document |
| a772b314cb | -4 | Queue reader requests during page opening through engine::command |
| db44041ad8 | -4 | Follow the surface binding for children, focus and hit tests. Retire detached elements |
| 9aa615ca60 | -5 | Require freeze and resume during a fast unbind and rebind with a frozen fallback |
| 46838cff7d | -5 | Restore the frozen fallback on direct release while keeping the slot size |
| a2fc772237 | -1 | Check hover exit before display:none with a stationary pointer |
| 066b3eb8bf | -3 | Send pointerout with :hover cleared before hidden, then reenter after visible |
| 6d0784bced | -1 | Freeze and resume a window between hiding and showing its slot |
| a008b05e25 | -1 | Preserve window freeze while the slot is missing. Previously hidden → visible skipped freeze and resume |
| 9b76fea7a6 | -1 | Require the first key after display:none to reach the interface |
| ce45d500a9 | -1 | Keep the lifted slot across a clone replacement before paint |
| 10a2e97ec3 | -1 | Skip placement for null targets. A script-only draw reported zero surfaces instead of one |
| 400fed943a | -1 | Clear focus and pending Tab when the painted slot disappears. Keep focus on same-frame replacement |
| 02e05d6362 | -3 | Finish draining media requests before reporting a helper error. Only E0507 remained on Linux |
| 46f12a3b16 | -2 | Access shares only when recording a new capture, avoiding the move in a reusable callback |
| 97378eb572 | -2 | Count registry calls on refocus after a swap among 20 slots. Failed at 5 calls |
| 8e95b6887c | -7 | Use typed window calls for bind, unbind and focus. Skip the input pump on unchanged tab focus (one call) |
| bcc006abe8 | -2 | Post from the last animation frame following Shift release in a visible window. Timed out at 60 s |
| 6da61b74d6 | -5 | Notify after drawing, including a failed draw. Same test passed in 131 ms without another event |

After two misses e024db6116 passed the journey, 35 embed/script/header and 13 attach checks. All 36 injected edits landed despite false pre-key document.hasFocus(). Six more found an inactive window. The key window override gives true on the first key.
cb363e6e81 passed 19 attach and 31 embed tests, Clippy and the journey. Clip 17 follows an 8 → 12 pt resize without C buffer or surface lookup. Placement releases the registry before native updates.

Three interleaved pairs on one shared Mac with the same Lilo per pair and matching helpers. Medians for 60 warm switches, 360 animation callbacks (CPU and interval in ms), idle CPU (% of one core) and interrupts/s at 1 / 20 tabs. No package wakeups.

| Stitch change | Switch µs | CPU ms | Interval ms | Idle CPU % | Interrupts/s |
| --- | ---: | ---: | ---: | --- | --- |
| 0535e47f5e → e024db6116 | 539 → 610 | 2.199 → 2.210 | 7.966 → 8.008 | 0.021 / 0.105 → 0.020 / 0.074 | 1.16 / 3.79 → 0.99 / 5.27 |
| e024db6116 → cb363e6e81 | 611 → 590 | 2.260 → 2.335 | 7.947 → 7.934 | 0.024 / 0.073 → 0.361 / 0.078 | 1.32 / 2.64 → 1.64 / 1.98 |
| 1da1210b9b → eaa9536377 | 597 → 619 | 2.206 → 2.203 | 7.999 → 7.978 | 0.062 / 0.137 → 0.054 / 0.818 | 1.32 / 4.30 → 1.46 / 2.64 |
| 991395ac9b → 51f8bc6b8f | 605 → 612 | 2.224 → 2.259 | 7.953 → 8.010 | 0.00031 / 0.00023 → 0.00104 / 0.00094 | 0.083 / 0 → 0.083 / 0.083 |
| 653e5542c5 → 87c9eef7cb | 686 → 683 | 2.287 → 2.282 | 7.975 → 7.974 | 0.00754 / 0.02427 → 0.00814 / 0.21392 | 0.166 / 0.332 → 0.083 / 0.495 |
| 653e5542c5 → 0f2a46e32c | 700 → 695 | 2.206 → 2.173 | 7.970 → 7.924 | 0.01165 / 0.00748 → 0.00731 / 0.00781 | 0.083 / 0 → 0 / 0 |
| 0f2a46e32c → 1afd214dfa | 692 → 696 | 2.182 → 2.212 | 7.931 → 8.030 | 0.00650 / 0.00741 → 0.00633 / 0.00748 | 0 / 0.083 → 0 / 0 |
| be1ca2b10a → dd684e69fb | 813 → 696 | 2.606 → 2.530 | 8.180 → 8.132 | 0.16083 / 0.16073 → 0.21606 / 0.00586 | 0.912 / 0.332 → 0.829 / 0 |
| dc69e93a74 → 46f12a3b16 | 513 → 589 | 2.213 → 2.291 | 8.092 → 7.957 | 0.00695 / 0.00713 → 0.00989 / 0.01047 | 0.083 / 0 → 0.083 / 0.083 |
| 46f12a3b16 → 8e95b6887c | 623 → 553 | 2.303 → 2.258 | 7.989 → 7.992 | 0.00832 / 0.01205 → 0.00840 / 0.01547 | 0 / 0.166 → 0 / 0.249 |

- Rows 1–3 sampled seconds 3–9. The first two baselines missed one late process twice at 20 tabs. Row 1 interrupts overlapped at 3.31–5.10 vs 2.80–5.44/s.
- Row 2 single-tab CPU varied 0.022–0.343 → 0.089–0.748%. At seconds 16–28 (three more pairs, four processes), CPU 0.00257 → 0.00046% and interrupts/s 0 → 0.083 (1/0/0 → 0/1/1).
- Row 3 at 20 tabs missed one process three times, load 31–78, CPU 0.098–0.816 → 0.078–1.251%. Repeating at 16–28 s with all 23 processes gave 0.0121 → 0.0124%, peaks 0.488 → 0.314%, interrupts/s 0.249 → 0.083.
- Rows 4–8 used seconds 16–28 and 4 / 23 processes. Rows 4–7 used core-test. Row 4 load 27.63–68.54. Rows 5–8 used Lilo 816c4b68d and local SDK. Row 5 CPU varied at 20 tabs (0.319/0.008/0.024 → 0.233/0.214/0.012%).
- Row 6 host CPU at 20 tabs was 0.873/1.406/0.901 → 0.908/0.941/7.566 ms per 12 s. Helpers used 0 ms except 0.603 ms in the last run. GPU 0 ms. Only host interrupts (0/1/0 → 0/0/6).
- Row 7 host CPU at 20 tabs was 0.735/1.565/0.894 → 21.360/0.875/0.905 ms. Helpers used 0.678 ms on the first modified run only. Host interrupts 1/3/0 → 5/0/0. Cause unknown.
- Row 8 used unoptimized dev builds. Switch µs 813/809/815 → 819/696/693. Load 22–72. Host interrupts at 1 tab 13/11/2 → 36/1/10 and 20 tabs 0/15/4 → 0/12/0. CPU at 20 tabs 0.006/0.261/0.161 → 0.005/0.157/0.006%. No consistent energy gain. Callbacks and commands exclude presentation. Only patch applicability was checked on 3c9f718e1c.
- Row 9 compares the complete patch on Lilo 12bcfe97a, core-test, matching debug helpers (after from dd684e69fb). Switch µs 511/513/515 → 590/580/589. Idle at 16–28 s, stable 4 / 22 → 4 / 23 processes. Patched 20-tab CPU peaked at 0.157%. No CPU speedup.
  Early idle (3–9 s) CPU 0.0253/0.0856 → 0.0563/0.0732%, interrupts/s 1.16/1.82 → 1.16/2.14. A baseline process joined during one 20-tab sample.
  The 16 ms capture started at median 26.07 → 25.24 ms. Incoming 0/0/0 → 6/6/5, all misses chrome. Capture cost ~28 ms. No exact presentation timestamp.
- Row 10 reused Lilo 12bcfe97a and the same dd684e69fb helpers on both sides. Switch µs 666/623/622 → 568/553/548. Idle at 16–28 s with 4 / 23 processes. At 20 tabs CPU varied 0.332/0.001/0.012 → 0.015/0.171/0.013%. No reliable energy savings.
  Baseline showed chrome at 100 ms once and before clicking on retry. Its unmatched candidate saw three outgoing pages at 16 ms. Three complete pairs gave 18/18 incoming on both sides at the 16 ms target (starts 24.48 → 23.48 ms).

Six clicks per delay per run. At the 16 ms target, incoming counts and median capture starts (ms)
- Row 1 6/5/3 → 6/6/6, 24.88 → 23.44. Background 0/1/2 → 0/0/0, outgoing 0/0/1 → 0/0/0.
- Row 5 6/6/6 → 6/6/6, 24.16 → 25.62.
- Row 7 6/3/6 → 6/6/6, 20.22 → 19.57. Two outgoing and one background in the second baseline.
Complete pairs saw outgoing at 0 and 8 ms and incoming at 32 and 100 ms.

Targeted Clippy and the graphical journey passed, with retries noted below. Idle counts host wakeups shown/hidden over 2 s each. Matching helpers had zero.

| Stitch | Embed / attach | Idle | Checks |
| --- | --- | --- | --- |
| 1da1210b9b | 31 / 19 | 3/5 | Local bindings passed 167 input/iframe cases. Restored pointerenter, correct exit x=100 after x=60 and parent enter/leave without duplicate moves. AX attach.rs:6238 timed out after 60 s then passed alone in 132 ms. Check startup order. |
| eaa9536377 | 31 / 19 | 3/4 | Native paint order |
| 991395ac9b | 31 / 19 | — | Closing the previous window preserves a transferred view (240 ms) |
| 51f8bc6b8f | 32 / 19 | 3/4 | Shared Arc slot key in Seen avoids scanning pages. UI thread only. |
| 616e6e2f27 | 33 / 19 | — | Empty focus before attachment succeeds, unknown names fail |
| 87c9eef7cb | 33 / 20 | 4/4 | Both placement tests failed before. One visit on replacement at 1 and 20 surfaces. |
| 0f2a46e32c | 33 / 20 | 3/5 | Lifecycle checks 20 → 1 per replacement. No placement or lifecycle visits on removal. |
| 1afd214dfa | 33 / 20 | 3/4 | Removing slot two shifted 18 entries, now at most one. C order before redraw, then move slot twenty to second and reattach. |
| 646753bee5 | 33 / 20 | 3/4 | Before, enter → hidden. Now enter → pointerout with :hover false → hidden. Same-handle bind adds no exit. Measurements precede this fix. |
| be1ca2b10a | 33 / 20 | 3/3 | Reattach lacked entry before. Swap and chrome overlay enter/exit pass with a stationary pointer. Resize overwrote the test log, fixed the recorder and reran that case alone. IPC 27, input/navigation 76, frames 128. Build matching helpers for IPC tag 20. |
| 2a0d347259 | 33 / 20 | 3/4 | Before, window blur → focus → blur. Now a single blur, first key reaches the new page without another focus request. One placement and lifecycle visit at 1 and 20 slots, including a redundant focus request at 20. |
| dd684e69fb | 33 / 20 | 3/4 | Cloning the slot left body active. Now the replacement owns focus and Tab advances. First Lilo run missed a page click at focus.rs:16. Same binary passed in isolation. |
| db44041ad8 | 33 / 21 | 3/4 | Combined accessibility, Clippy, both idle cases and the Lilo graphical journey passed. No new latency comparison. |
| 46838cff7d | 33 / 21 | 3/4 | Direct unembed gave hidden → visible, now hidden → freeze → resume → visible. Native detach already restores host visibility. |
| 9fe0d61a8f + diff | 33 / 23 | 4/3 | Includes paragraph and live region checks. Matching helpers, Clippy and graphical Lilo journey passed on both bases. |
| 9fe0d61a8f + a008b05e25 and 400fed943a | 33 / 23 | 3/5 | Both 2 s idle checks passed, helper wakes 0/0. Clippy and graphical relaunch passed with dd9bdf9d1 plus controls. No latency comparison for these event fixes. |
| 9fe0d61a8f + 8e95b6887c | 33 / 23 | 3/4 | Clippy and both idle cases passed. Lilo 12bcfe97a on the patched pin timed out reopening Settings (visibility/shell.rs:28). Same binary passed alone. |
| 9fe0d61a8f + 6da61b74d6 | 33 / 23 | 3/4 | Clippy passed. Both idle tests timed out waiting for a visible window before attaching, then passed in isolation. |

With pointerdown/up markers all six fresh profiles reached tick 2 and a textarea edit. Loaded to tick ≥2 took 44/46/45 ms immediately, 303/303/304 after a 300 ms delay. All six reported loading=false.
With 6da61b74d6 on the pin, Lilo missed a textarea edit after closing Popup and twice timed out waiting for tick 2. A marked fixture missed the edit after tick 2. The SDK experiment without native event dispatch failed before a frame and was replaced by the visible attach fixture.
A diagnostic recording key, focus and active element passed 10 Popup and 10 Panel cycles and relaunch. The unchanged journey then missed a Peek click (peek.rs:21). Check input during promotion and other backends. No proven link to Settings.

## Selection latency

Run `make app-rs-compare` or `make app-rs LILO_MEASURE=selection`. Same loopback HTML, fresh profiles, size and scale. Check final selection among 20 buttons after 10 warmups and 60 synthetic clicks.
Desktop baseline f2d65b659, 1004 × 784 CSS px at 2x, Chrome 159.0.8154.110. Median of three p50/p95 pairs in ms from handler entry to first then second callback. Lilo 0.4/0.5 and 11.8/15.1, Chrome 0.2/0.3 and 4.5/8.3.
Offscreen on d2401ddba6, same dimensions and Chrome version, three interleaved pairs. Lilo 0.4/0.6 and 12.2/17.1, headless Chrome 7.6/15.4 and 23.9/32.2. Different frame clocks change the ranking. These callback times compare scheduling only, with core-test and debug helpers against a Chrome release. Physical input and display latency remain unmeasured.

### Does the test loop delay the second callback?

At 23fcc9dd7 a temporary runner alternated run_until and WindowApp::run three times on the same Mac and page (1004 × 784 at 2x).
In the normal loop a worker read the title once at 8.5 s and exited the test process.
First callback p50/p95 stayed at 0.4/0.5 ms. Second callback in ms:

| Loop | Pair 1 | Pair 2 | Pair 3 | Median |
| --- | --- | --- | --- | --- |
| run_until | 11.1/14.7 | 11.2/15.1 | 11.1/14.9 | 11.1/14.9 |
| run | 11.2/15.0 | 11.1/15.0 | 11.2/15.3 | 11.2/15.0 |

Changing the loop did not explain the earlier gap to Chrome. Next trace the
timing inside Stitch. The SDK provides no per-view presentation timestamps.

## Measurements

Same machine, core-test profile, local HTTP, three alternating A/B pairs per row.
A explicitly unembeds then embeds and hides the old view. B replaces directly and freezes it.
Measured 18a946e8c with a temporary A/B switch in Host::show. Same binary for both variants.

| Metric | A | B | Median A → B |
| --- | --- | --- | --- |
| 1 tab, CPU % | 0.034, 0.036, 0.034 | 0.043, 0.034, 0.176 | 0.034 → 0.043 |
| 1 tab, interrupt wakeups/s | 1.49, 1.98, 1.74 | 1.49, 2.24, 5.69 | 1.74 → 2.24 |
| 20 tabs, CPU % | 0.06, 0.073, 0.043 | 0.055, 0.048, 0.053 | 0.06 → 0.053 |
| 20 tabs, interrupt wakeups/s | 5.94, 5.46, 2.47 | 4.72, 3.73, 3.97 | 5.46 → 3.97 |
| Package idle wakeups/s, 1 and 20 | 0, 0, 0 | 0, 0, 0 | 0 → 0 |
| Switch ns | 643375, 597292, 550375 | 512042, 476500, 465667 | 597292 → 476500 |
| 360 animation callbacks µs | 2959778, 2888772, 2873533 | 2888472, 2897024, 2899977 | 8.024 → 8.047 ms/callback |
| CPU ms/callback | 2.217, 2.225, 2.167 | 2.267, 2.254, 2.196 | 2.217 → 2.254 |

Process tree counters use proc_pid_rusage. Convert user + system ticks using mach_timebase_info (125/3 here).
This earlier idle series sampled seconds 2–6. Interrupt and package counters are distinct. CPU ranges overlap.

### Repeating the hosted view measurements

Use `make app-rs LILO_MEASURE=switch` with a temporary profile. Hold build profile, helpers, UI and screen constant unless comparing SDKs. Switch verifies IDs and handles and reports the upper median ns over 60 warm commands 40 ms apart, excluding presentation.
With `anim`, sample CPU at ready and send a newline. At anim (µs and ≥360 callbacks) sample again and send a newline. A single tab translates an 80 px square and updates its title every ten callbacks. CPU includes run_until and title reads, excludes GPU. Callbacks can share a frame.
Modes `1` and `20` load each tab in turn. At start sample the normal event loop externally, count PIDs present at both endpoints, report membership changes and close the window.

### Selection validation on the same machine

Three interleaved pairs per workload with driver 48f90ccf5 and the same production bundle before hover polling removal. Both builds embed directly, freeze hidden views and transfer focus. This isolates selection.

| Metric | d6ad906be | 290100155 | Median |
| --- | --- | --- | --- |
| Warm switch µs | 686.208, 669.209, 672.375 | 680.917, 674.333, 680.792 | 672.375 → 680.792 |
| Wall ms/callback | 8.0536, 8.0521, 8.041 | 8.0265, 8.0514, 8.0607 | 8.0521 → 8.0514 |
| CPU ms/callback | 2.19318, 2.21609, 2.20955 | 2.19465, 2.21491, 2.18877 | 2.20955 → 2.19465 |
| 1 tab, 2–6 s, CPU % | 0.04489, 0.0461, 0.03744 | 0.0592, 0.03587, 0.04132 | 0.04489 → 0.04132 |
| 1 tab, 2–6 s, interrupts/s | 1.749, 1.756, 1.499 | 2.004, 1.501, 2.284 | 1.749 → 2.004 |
| 1 tab, 16–28 s, CPU % | 0.00657, 1.0807, 0.00421 | 0.00639, 0.00583, 0.23146 | 0.00657 → 0.00639 |
| 1 tab, 16–28 s, interrupts/s | 0.0, 13.159, 0.0 | 0.0, 0.084, 1.084 | 0.0 → 0.084 |
| 20 tabs, 2–6 s, CPU % | 0.04452, 0.0319, 0.04383 | 0.03761, 0.03551, 0.50287 | 0.04383 → 0.03761 |
| 20 tabs, 2–6 s, interrupts/s | 1.759, 1.248, 1.504 | 1.747, 1.501, 4.97 | 1.504 → 1.747 |
| 20 tabs, 16–28 s, CPU % | 0.01214, 0.00599, 0.08525 | 0.02012, 0.00556, 0.18578 | 0.01214 → 0.02012 |
| 20 tabs, 16–28 s, interrupts/s | 0.167, 0.083, 1.334 | 0.083, 0.0, 1.169 | 0.167 → 0.083 |

Animation counted 360 callbacks and four processes. No package idle wakes or membership changes within samples. One tab had 3–4 processes early and 4 late, twenty had 22–23 early and 23 late. Shared Mac with a concurrent headless UI test during one launch. Ranges overlap. These counters do not isolate renderers or show a reliable speedup. Selection fixes stale commands.

### Detached state and zoom

Sending ViewState on every replacement reset zoom (913 → 1004 CSS px). The graphical test checks width after switching away and back, a 30 ms interval stopped for 1.3 s then resumed, and animation suspension. A never-attached page may only get Hidden on release.
Three interleaved core-test pairs on one checkout before focus changes. A binds as in 9087c04d1, B as in 896242247. Tabs start with URLs and switch timing excludes presentation.

| Metric | A | B | Median A → B |
| --- | --- | --- | --- |
| Switch ns | 495833, 479292, 623417 | 537375, 512458, 488083 | 495833 → 512458 |
| 360 animation callbacks µs | 2966178, 2956827, 2958959 | 2888428, 2900802, 2893678 | 8.219 → 8.038 ms/callback |
| CPU ms/callback | 2.2009, 2.1953, 2.2000 | 2.1594, 2.1470, 2.1247 | 2.200 → 2.147 |
| 1 tab, CPU % | 0.043, 0.038, 0.048 | 0.050, 0.114, 0.043 | 0.043 → 0.050 |
| 1 tab, interrupt wakeups/s | 1.74, 1.49, 1.73 | 1.98, 1.98, 1.73 | 1.73 → 1.98 |
| 20 tabs, CPU % | 0.052, 0.052, 0.055 | 0.063, 0.048, 0.047 | 0.052 → 0.048 |
| 20 tabs, interrupt wakeups/s | 3.71, 4.95, 3.70 | 3.46, 2.98, 4.22 | 3.71 → 3.46 |
| Package idle wakeups/s, 1 and 20 | 0, 0, 0 | 0, 0, 0 | 0 → 0 |

Switch cost rose 3.4% with overlapping ranges. Idle process counts varied by one on two B samples. The animated tab never switches. Retained for zoom correctness and one fewer full state submission per replacement.
With focus transfer, three pairs against 9087c04d1 gave 494417/483708/486959 → 546584/582709/579208 ns at f91d001a9. Median 486959 → 579208 ns (+19%). Includes both changes. Baseline fails keyboard delivery. Idle and animation were not rerun at that revision.

### Indexed selection in the Svelte sidebar

The tabsById index reduced unrelated tab ID reads from 11 to zero for a click, stale reply, confirmation and host selection. Tests check view and record identities, closing, reopening and removal. Activation allocates no tab, tree, folder or pending field maps. Structural changes rebuild the view and space lookup and replacement still scale with space count.
Vite SSR store only, one space and one sidebar listener reading selection, prebuilt operations. Three alternating pairs in one process with fresh module graphs. Mean ns per patch, 5,000 warmups then 20,000 round-robin patches per size. High JIT variance for small lists. Excludes Rust, DOM and presentation.

| Tabs | Before | After | Median ns |
| ---: | --- | --- | --- |
| 20 | 786, 1869, 2743 | 668, 1020, 79 | 1869 → 668 |
| 500 | 9864, 7218, 8146 | 2789, 832, 234 | 8146 → 832 |
| 5000 | 71373, 69350, 68515 | 725, 98, 136 | 69350 → 136 |

Three interleaved pairs on one machine, same driver, loopback and warmup with explicit focus transfer. Production 4a2511bb8 or indexed UI selected at startup. Includes test overhead. Discarded a trial missing timebase conversion.

| Metric | Before | After | Median |
| --- | --- | --- | --- |
| Switch ns | 584583, 551625, 641334 | 538083, 532709, 530292 | 584583 → 532709 |
| 360 animation callbacks µs | 2959536, 2884520, 2891933 | 2889271, 2898421, 2907007 | 2891933 → 2898421 |
| CPU ms/callback | 2.2157, 2.1422, 2.1220 | 2.1714, 2.1314, 2.1291 | 2.1422 → 2.1314 |
| 1 tab, CPU % | 0.036, 0.044, 0.038 | 0.037, 0.043, 0.040 | 0.038 → 0.040 |
| 1 tab, interrupt wakeups/s | 1.74, 1.49, 1.73 | 1.99, 1.73, 1.99 | 1.73 → 1.99 |
| 20 tabs, CPU % | 0.065, 0.381, 0.052 | 0.047, 0.069, 0.053 | 0.065 → 0.053 |
| 20 tabs, interrupt wakeups/s | 3.97, 3.46, 3.21 | 4.20, 5.21, 3.70 | 3.46 → 4.20 |
| Package idle wakeups/s, 1 and 20 | 0, 0, 0 | 0, 0, 0 | 0 → 0 |

All synchronous switches improved, excluding presentation. Animation results overlap.
Idle interrupt medians rose. These samples cannot attribute the wakes.

### Startup versus settled idle at bae0f1934

The 2–6 s samples include startup. Three interleaved pairs loaded 1 and 20 static
loopback tabs, entering the event loop 650 ms after load. Count user + system CPU
and interrupts per 12 s for PIDs at both ends. One tab gained a helper in each
early interval. No changes in the late intervals.

| Tabs | Interval | Host CPU ms | Host interrupts | All helper CPU ms | Helper interrupts |
| --- | --- | --- | --- | --- | --- |
| 1 | 4–16 s | 3.1883, 3.0404, 2.8192 | 6, 5, 6 | 0.2557, 0.2486, 0.0312 | 2, 1, 2 |
| 1 | 16–28 s | 0.7284, 0.9003, 0.6973 | 0, 1, 1 | 0, 0, 0 | 0, 0, 0 |
| 20 | 4–16 s | 15.7303, 2.9368, 14.7821 | 6, 6, 9 | 1.8488, 2.9638, 2.4096 | 5, 8, 22 |
| 20 | 16–28 s | 0.8083, 0.7529, 17.5377 | 0, 0, 4 | 0, 0, 0.5828 | 0, 0, 0 |

Late GPU CPU, interrupts and all package idle wakes were zero. One helper used CPU in the last 20-tab run. The SDK lacks PID-to-view mapping. Check hosted.rs warm and stitch-helper reducer_due collection after 8 s separately.
Temporary 46838cff7d attach probe, one page, consecutive 2 s windows. Empty host wakes 15 then 3 with zero Stitch turns. Visible and hidden each saw one turn in their second window.
The last 14 s hidden had 8 host wakes, zero turns and no named Stitch thread CPU change. Next deadline Trim. Helper wakes at hide 1 then 0. The loop pump has its own deadline. Process wakes alone cannot identify the cause.

## Hosted document names

Hosted (655b937c5f) and UI (18a0edb3cb) trees share table, grid and outline traversal (dc69e93a74). Upstream removed C and Swift wrappers.
Chrome names selected URLs, glance, Peek and extension documents. Blank slots stay silent. Overlays use page bounds. Stitch manages sequential focus in webapi focus.rs and embed.rs hand_over.
NSAccessibility links the trees on demand (db44041ad8). Queueing a second request during Entry::Opening fixed autofocus, parent chain, screen point, replacement, detach and stale references after remount in 15/15 isolated runs. Verify VoiceOver separately with system accessibility permission.

## Unresponsive tab counters

Only the focused active card subscribes to the clock. Background rows stay static. Returning derives elapsed time and the Wait deadline from the original start.
With Playwright virtual time in installed Chrome, hangClock.spec.ts counted one-second callbacks. Background hangs fell from 5 to 0 over five seconds before and after recovery of the other tab. An unfocused window fell from 12 to 0 in twelve seconds.
The selected row and card shared two callbacks in two seconds. Selecting the background tab showed 24 s then 25 s. Switching away stopped the clock. Five browser cases, 698 UI tests, UI lint and make core-test passed.
These JS callback counts use a simulated host. Renderer CPU and wakes remain unmeasured here. Rust does not push pageResponsivenessChanged yet.

## Address bar wakeups

5c5c82dbe, three alternating 1 / 20 static tab pairs at 4–14 s. Count interrupts for processes present at both ends using proc_pid_rusage field 5. Package wakes (field 4) were zero. A helper joined during the first 20-tab and third 1-tab interval.

| Tabs | Host | Helpers | GPU process | Total CPU ms |
| --- | --- | --- | --- | --- |
| 1 | 4, 23, 27 | 2, 2, 2 | 1, 1, 1 | 5.03, 31.07, 33.54 |
| 20 | 166, 6, 25 | 8, 22, 5 | 0, 0, 0 | 134.79, 5.86, 47.69 |

The largest spike was mostly in the host. Startup included concurrent machine activity. These totals cannot identify the responsible view.
An unfocused loading bar woke every 400 ms. Three interleaved pairs in installed Chrome with the Playwright clock changed only URLDisplay and its progress helper. At 40% then 95% after refocus, callbacks fell from 10 to 0 over 4 s unfocused and 13 to 0 over 5 s stalled in each pair. The bar advances while focused, stops after 30 s, checks that deadline on refocus without a timer, resumes on progress and disappears on completion. JS counts do not measure static page CPU or OS wakes.

## Glass design

Glass is a per-space preference. Translucent controls currently sit on an opaque frame without desktop blur.
Host events and media queries share one derived value. Increased contrast or reduced transparency forces the frame and floating panels solid until both sources clear. The saved choice survives. Previously a host event left data-material at glass, and media alone left overlay blur enabled.

Proposed SDK additions are Window::set_backdrop(Backdrop::Glass), Window::backdrop() and WindowEvent::BackdropChanged.
Request once per material change, including preview cancellation. Coalesce identical requests. Report changes in effective material on inactivity, contrast, transparency or compositor changes. Keep the existing window, saved preference and opaque page.
Start opaque. When available, present the backdrop and one CSS frame tint together. Keep colors in CSS.

For in-app glass without desktop blur, check whether Stitch backdrop-filter samples promoted tabs. stitch-render/src/layer.rs tracks damage in backdrops_reading.
Avoid flattening a scrolling page every frame. Compare output, damage and wakes with the effect off and on using a moving checkerboard, a stationary pointer and a blank idle window.

## Window controls

At 1280 × 800 (2×), hidden titlebar centers stayed near (16,16), (39,16), (62,16) across a sidebar toggle at (95,22).
Moving individual buttons clipped lower hits. Stitch 653e5542c5 moves the group. Tested centers, spacing and lower hits at widths 300 and 425. Passed 20 attach cases and Clippy.
Lilo sets the control position at startup and after settings events through the window SDK.
Captures (left → top → left) showed x=22/45/68 and y=22 → 26 → 22 pt, matching the 15 pt inset and 44/52 pt header centers.
The journey passed again without captures, as did targeted Clippy.

Deriving visibility from window mode unless overridden fixed fullscreen toggle x=81 → 8.
Passed 12 Chrome Playwright cases (windowControls, fullscreen, narrowSidebar), spacing only.

## Stitch follow-up

- Surface helper staging failure at engine creation. With TMPDIR on PSSD (ownership disabled), ProgramDirectory::open rejects the volume and the pin reports “not a session” until timeout. Both runs failed before sampling. Measurements used /tmp, builds stayed on PSSD.

- Trace layer transactions during resize, memory pressure and rounded clips. Verify focus transfer with assistive technology.
- Lilo detaches covered tabs to restore Frozen. While bound, Stitch owns visibility. A missing slot alone means Hidden unless the window freezes.
- Expose resident bytes, CPU sample interval and hosted IDs per helper via snapshots and cancellable subscriptions. Avoid polling or OS code in Lilo.
- Compare examples/pages/selection.html under WindowApp::run and the test loop. Collect per-view display-link, deadline, callback, submit and present timestamps before changing scheduling.
- Expose native drag during a gesture and titlebar double-click behavior. At 39a3b1ec33 MenuAction::Zoom exists but neither action is public. Playwright only checks startWindowDrag was posted. Keep the tab hold gesture distinct.
- Report native control bounds and visibility. Check 653e5542c5 across fullscreen, scale changes, sidebar toggles and assistive navigation. Only macOS places them.
- Expose portable Rust AX inspection. Check single announcements on swap, copied surfaces, return to chrome and real screen readers. Native tests query getters directly.
- See Glass design. The pin only offers macOS Vibrancy at creation. Request the effective backdrop at runtime. Sample clipped in-app overlays in linear color, recomputing only damage plus blur radius. Never read back the desktop or affect hit testing and AX.
- Wire reduced transparency through to matchMedia. At 39a3b1ec33 stitch-style/src/media.rs returns 0.0 for Feature::ReducedTransparency. The UI can only react to reported changes.
- Check press and momentum cancellation, AX focus return and physical Tab/Shift+Tab after body clicks.
- Link navigation commit/cancel to request IDs. The window callback has a view ID and change flags only.
- Draws match slots and bindings linearly. Native stacking may sort on order changes.
  Expose detached visibility and per-view render, present and wake counters.

## Lilo follow-up

Keep the installed Nightly intact until full parity. Count BridgeCommandPayloadMap including quoted names against ui::handles on the posted channel, Host::command and Host::history. Routing alone cannot prove parity. Verify profile migration on copies, private data isolation, live session updates, multiwindow space editing, permissions, downloads, extensions, agent, terminal, localization, accessibility, packaging and non-macOS backends.

## Closing and archiving

Batch close reselects once and posts one sidebar patch. Undo requests one restore per recorded web entry. Regular spaces share 25 entries. Each private space has its own 25. Tests 54e5ace66 and a3c60fd08 caught public eviction and a stray WINDOW_FORGET. With ec75f9200 and d4a2bf103, active private window closure and private overflow leave tabs.log byte-identical. The test also checks regular replay after private deletion. make core-test passed 156 tests plus the offscreen journey. 
## Windows

App owns the profiles and the open windows, last used last. A Host is one window. Menus act on the front one. Events of the whole app (settings, spaces, profiles) go to every window, a profile's to the windows on it.
A tab has one page, so it is on screen in one window at a time: chrome::displaying says which. Panes::plan is the whole rule. A window shows its layout, or the placeholder when another window has one of its tabs. A click, claimTab or a window opened for a tab claims it. App::settle runs after each command and mounts again only the windows whose plan changed, so a tab let go returns to the window waiting for it.
app.log keeps each window's number, frame and space, written on focus changes, space changes and quit. A window moved then lost to a crash reopens where it was at its last focus change. A window on a private space is not kept. The first window opens alone, the others after it is on screen. Closing the last one quits.
A window closed among others goes to the recently closed: Reopen Closed Tab opens it again.
Stitch frames start at the bottom left as AppKit's do, and app.log keeps them that way for the Swift app. WindowApp::flip converts them to the pages' screen coordinates.

## Menus and shortcuts

menus.rs holds one table: the menu bar, the actions Settings lists and their default keys come from it. An item's command is an action's name, one or several interface messages (one per line) or an event sent to the interface. Context menus (context.rs) use the same strings, so Host::menu_command is the only place that runs a choice.
Menus are filled and enabled as they open, nothing is kept up to date before. Titles go through words.rs, with the interface's catalogs and the system's languages.
A page gets its shortcuts first, as in Chrome, except the ones menus::reserved lists.
The interface draws the recent tabs switcher. The keys are watched only while its modifiers are held.
Edit has the actions Stitch answers: Delete, Spelling, Substitutions, Transformations and Speech. Check Grammar With Spelling and Show Substitutions are left out: pages leave them disabled.
spelling.rs keeps the choices of Spelling and Substitutions, which Stitch forgets at quit. One never made follows the system.
Shortcuts::record decides what recorded keys do: kept, refused for the action that has them, or waited for. The App Shortcuts of System Settings win: set_menu_bar reads what macOS gave each item, Settings shows those keys and they conflict like any other. They come by action, so each action needs a command of its own. They are read when the menus are set, so a change made in System Settings shows at the next one.
words.rs checks that every text written in the sources, menus included, is in the 15 catalogs.
Private spaces have no Move to Space. Folders locked with a password offer only Unlock.
Missing, with its own lot: items for agents. press.rs holds the menu of a press on a page: Stitch asks for its items, those of the extensions included. Little windows, the pages of extensions and DevTools have Stitch's own items only. The drawn menu and a real press on a page are not checked on screen.
tests/support/keys.rs hands App::press the keys Stitch would: recording, the switcher, Command over a link. Not checked on screen: the menus as macOS draws them, the same with real keys, the global shortcut pressed from another app, the page of Lilo Help, which is on the network.

## Packaging and updates

docs/RELEASING.md lists the Makefile targets. package.rs finds what ships with Lilo: ../Resources beside the program when it holds package.json, else the source tree. Nothing else in Lilo knows it is packaged. A folder needed at run time (the interface, the DevTools front end, the shell integration) is copied by scripts/package-app-rs.sh and found by Package::resource.
lilo-helpers holds no code: a program of a git dependency is built only when a workspace member depends on it. It is not a default member, so checks skip it. app-rs-deps could build the debug helpers the same way and drop its own 7 GB target directory.
lilo_core::update is the engine of the updater. Installed::check verifies the feed, reads the newest release this system runs, and Installed::accepts verifies the download. The format is Sparkle's: the last comment of the feed signs what precedes it, and each enclosure carries the signature of its file. A build without a feed, the Nightly, has no Installed. Deltas are ignored: they patch with Sparkle's own format.

updates.rs in lilo-app has one state: idle, looking, ready, installing. It looks at launch, then as a window takes the focus an hour or more after the last look, or when asked. No timer runs. A look fetches the feed, then the image into Update.dmg in the data folder, verified in memory before it is written and again when a later run finds it. An error is told only to who asked.
Ready shows the card, also in windows opened later. Dismissed, the update still installs as Lilo quits: the installation starts with the shutdown and the process waits for it, one minute at most. Stitch's Updater exchanges the two apps in one step, after it checked the signature, team and identifier.
`make app-rs-update-test` runs all of it on ad hoc apps in a temporary folder, with a loopback feed and a throwaway key.
Limits: the image is in memory while it downloads (131 MB). The Swift app's choice of automatic updates is Sparkle's, in the system defaults of fr.arouillard.lilo and nowhere in Lilo's folder, so it is not read: they start on. A Lilo left open with an update ready does not look for a newer one. An update that cannot be installed, as for a user who may not write in /Applications, stays ready.

One arm64 build, ad hoc: Lilo Rust Nightly.app 293 MB, its DMG 131 MB, about 20 minutes with three jobs on a busy Mac. Lilo is 104 MB, stitch-helper 76, lilo-mcp 38, the DevTools front end 22, stitch-rtc 12, the app icons 12. The released 0.21.0, universal and on the system's WebKit, is 58 MB, its DMG 35.6 MB. The next size to win is lilo-mcp: it only relays a pipe, yet links lilo-app and with it much of the engine.
`make app-rs-check` starts the package on a throwaway folder, home and keychain. The packaged example, in a copy of the bundle and offscreen, opens a page and DevTools and starts a shell with its integration. Lilo's own program then restores that folder, in a window shown for a few seconds: it loads the page (2.0 and 3.3 s after its start, a busy Mac), starts the shell, and lilo-mcp lists its tools. The shells start without USER, since login(1) would give them the user's real home: that wrapper is not covered.
An app origin (serve_app) opens a document at / or /index.html alone, in its profile's first view, and never in an incognito profile. DevTools follows that. The pages of served.rs do not: a terminal's page ends in BlockedByClient and stays blank, though its shell runs. ProfileOptions.remote has to be on for a session that leaves this Mac, as the updater's.
Checked besides: an appcast made by app-rs-appcast with a throwaway key, and the published one, verify with openssl over the bytes update.rs reads.
Not checked: how the packaged app looks, DevTools from Lilo's own program, a Swift Lilo updating to this app, an update signed by a team, the published feed read by the app, the universal build, app-rs-release, release.yml.

## Sleep, archive and media

A page nobody sees stays loaded until more than 12 are hidden (24 conservative, 4 aggressive, which also ends one unseen for 10 minutes). The longest unseen goes first; its history is saved and it loads again when shown, as a tab not opened yet. Never asleep: sound, capture, an edited field, a load in progress, Never Sleep, private spaces.
The same pass archives tabs left for longer than their space keeps them. sleep.rs runs it one second after a page leaves the screen, and once at the earliest time a tab falls due. Nothing repeats.
A space opens anew after an absence longer than it keeps tabs (lastQuitAt, removed at launch so that a crash counts for nothing), or with emptyWindowOnLaunch: no tab selected, the pinned ones back home.
media.rs lists the tabs that play or capture for every window. A tab paused from its card stays on it.
The mute flag reaches the engine through the tabs given to extensions.

## Terminals and Changes

Both are pages of the app's own (Hosted::own) in a tab: served by served.rs, each from a profile in memory of its own, since Stitch serves an app to the first page of its profile, at `/`, and to none of an incognito one. So no site, history or extension knows of them. Selection, copy, input methods, zoom and find's bar come from the engine.
crates/lilo-terminal wraps libghostty-vt and holds its unsafe code. It links what `make vt-build` puts in Vendor, or GHOSTTY_VT_DIR.
terminal/session.rs is one shell: a thread sleeps in read, another writes. The page asks for a frame and gets it once something changed, from the thread that changed it: a request that waits holds no thread. Only the changed rows go, and the page asks again at its next animation frame. A program that holds the screen, or fills a read, is drawn a little later by a timer. A silent terminal runs nothing, a flood draws once a frame, and the reader lets go of the screen when a frame waits for it. Lock order: screen, then news.
The shell belongs to the tab, not to its page: the page can sleep. Closing a tab or quitting writes its screen to Terminals/, kept 30 days, and reopening prints it above a new shell.
Files dropped on a terminal are typed as their paths, other text is pasted.
changes.rs reads git when the view opens and when its window takes the focus, on a thread for each request. Nothing watches the folder.
`cat` through the state machine: 562 MB/s, a 120x40 screen as markup: 80 microseconds (one run on a loaded machine, core-test profile, `cargo test -p lilo-terminal -- --ignored`).
terminal/awake.rs holds the machine awake while a command prints or has been silent for less than 5 minutes, or until it ends for one marked so. One timer, armed only while it holds.
With the lid closed too, the hold needs Stitch's daemon stitch-awake, which the user approves in System Settings and which only a build signed by a team can have: any other says "unsigned" and the interface leaves the lid out. The battery and the heat are heard only while that setting is on. The Swift app also darkened the screen, muted the sound, froze apps and summed up what ended behind the lid: none of that is done. tests/support/choices.rs stands for the daemon: the real one, its approval and a real lid are not checked.
Secure input is on while the shown terminal has the keys and its program reads a line without showing it. Output is told to VoiceOver once per line, after the cursor leaves it, from an aria-live region of its own: a redraw says nothing. The hidden field always holds a space, or the menu bar's Select All would not reach the page.
Limits: the automatic theme takes the space's base color, not what the time, the page or the wallpaper adds to it, which only the interface knows. A crash loses the screens. Diffs over 12 MB are not shown. A notification has a button for each of a menu's first three choices; Stitch has none that takes text. Keeping awake with the lid closed needs a helper with more rights: the interface leaves its settings out. The question before quitting is not asked at logout or shutdown, which it would hold. It counts the commands and the downloads. The list of fonts is read on the main thread, only for the settings, not measured.
Stitch lacks: a folder's changes.
Not checked on screen: everything drawn. tests/support/terminal.rs covers the commands, the splits, the bell, Changes and reopening with a shell that tells nothing. tests/support/terminals.rs runs zsh with Lilo's integration: exit codes, which waiting terminal comes next, completions, themes, the page's context menu, closed terminals. `login` sets HOME back to the user's own, so its shell is a script that sets the test's again.

## Agents and conversations

Nothing of this runs while its setting is off (agentControlEnabled, agentsEnabled): no thread, no socket, no process.

### Agents that drive the browser

lilo_core::agents is the server: a Unix socket in Lilo's folder that only the user can open, one thread for each connection, and the Claude in Chrome tool set with the Swift app's names and schemas. `lilo-mcp` is the program the agents' apps start: it relays its input to the socket. No tool touches a window: each asks a `Desk` (lilo-app's agents/office.rs and desk.rs), which goes to the main thread for the step it needs and waits there.
A page is read and driven over its own DevTools protocol (agents/pages.rs, ViewHandle::open_inspector), so an agent sees what DevTools sees. A tab an agent drives is marked in the runtime overlay from the folders it holds, computed again after each change.
An agent gets a space of its own in a profile of its own. One of the user's profiles, or a private space for isolated tabs, is asked for. No tool lists or reaches the user's private spaces.
clients.rs edits the agents' configuration files: only the entry named after this Lilo, and never in a file it cannot parse. Tests run in a home folder of their own (Browser::import_from).
An approval binds to the agent's name and program: the team that signed it, else its path. `lilo-mcp` names the program at the other end of its standard input (`Shell::peer`), and Lilo believes it once the process on the socket is this Lilo's own `lilo-mcp`, before and after a random challenge (`lilo/challenge`, answered by `lilo/answer`): the agent never sees either.
Limits: the kernel only names the other end of a socket. Agents built on Node or Bun start their servers over one; one that uses pipes, or connects to Lilo itself, asks at each connection, and its access to a profile lasts for the session. A script is known by its interpreter. The agent itself answers no challenge. `lilo-mcp` does not start Lilo. The package does not hold it yet: the Makefile's app-rs-bundle and scripts/package-app-rs.sh have to list it beside Stitch's helpers.

The mouse of an agent shows as an arrow that a mascot trails (agents/cursor.png, tinted by Stitch): `Work::mouse` tells each point to the page's `Surface`, pages.rs keeps the last one and draws it with `Window::draw_cursor` when the tab is on screen. Stitch drops it as the tab leaves the screen, so mounting the panes draws it again. It goes once the agent leaves the tab. The Swift app's name tag, ripple and moods are not drawn: they need a cursor of several colors, or a view over the page. tests/support/cursor.rs drives a page from Lilo's socket with a stand-in for the system (`Outside::draw_cursor`), and has not run. The cursor was not looked at on screen.
The edge and the badge of a driven page are the interface's (PageSurface.svelte), from `drivers` in agentActivity: the name of the agent by driven tab. The Swift app sends none and draws its own. They take room beside the page, 2 points around and 22 above, so the page is laid out again once as an agent takes or leaves the tab on screen. The badge cannot float over the page: Stitch copies a page that anything covers into the interface's frame, which costs a copy for each frame. The handle of a split pane and the ring of a shared tab do cover it: the arrow is then drawn over the copy, above what covers it. Nothing moves, so Reduce Motion changes nothing. lilo-ui/e2e/drivenPage.spec.ts measures the room.

With "Stay open for agents" on, closing the last window hides it and leaves the Dock: status.rs then shows an item in the menu bar. The same item tells what keeps the machine awake: a command, a conversation's turn until it waits on the user, or another agent within 5 minutes of its last call (App::agents_at_work). It stays 1.5 s longer than its reason. It is gone the rest of the time. The journey does not enter this state, which would put the test in the Dock as it leaves.

### Conversations

lilo_core::conversations::Host holds them, each behind a lock of its own, and speaks the Agent Client Protocol in both versions over the agent's pipes. What waits on an agent has its own thread. The app hears `News` and only posts them to the main thread, since they are told with locks held. Lock order: starting, then talk. One clock thread sleeps until the next idle stop, save or count.
An agent starts at its conversation's first use and stops after 10 minutes without work, unless it cannot take a session back. Threads are in Agents/Conversations, readiness in Agents/readiness.json, in the Swift app's format.
In the tree a conversation is a folder that its agent tab heads, then the pages its agent opens. Closing the tab closes them first, so that reopening brings the conversation back before its pages. Its thread stays on disk until Lilo quits.
A local picture of a thread is asked for at ./conversation-file/<path>, which the interface's page has no file for: conversations::local_image answers with pictures of the open conversations' folders alone.
A conversation without a project runs in an empty folder of its own (Agents/Folders/<name>). Lilo declares neither files nor terminals to any agent, and in such a folder Host::asked refuses by itself every permission but a web search, a web fetch and Lilo's own tools, which are still asked. A request it cannot tell is refused, so an agent that names its tools in another way loses them there. The folder decides, not the setting: in a project everything is asked.
There a session also starts, each time, in the most careful mode it announces (start.rs, CAREFUL: read-only, ask, default). The protocol says of no mode what it allows, so an agent whose modes have other names keeps its own. Every agent is sent the options of Claude's adapter that leave only WebSearch and WebFetch and load none of the user's settings, hooks or servers: the others ignore them. So a Claude that signs in through the user's settings.json (apiKeyHelper, a gateway in env) may ask to sign in there.
Limit: Lilo refuses only what an agent asks, and an agent is a program with the user's rights. What stays out of reach, read in the packages and never run:
- Claude (claude-agent-acp 0.119.0): what an administrator's managed settings add.
- Codex (codex-acp 2.16.1): in read-only mode it reads any file and runs commands that only read, in its sandbox. The user's config.toml still applies, its servers included.
- Gemini (gemini-cli 0.74.1): it reads, lists and searches files by a rule of its own, in every mode. The user's settings and allow rules still apply. Its plan mode is not used: it refuses Lilo's tools that act.
- Copilot (1.0.129): its modes are agent, plan and autopilot, none of them careful, so it keeps its own. Its protocol code is compiled: its own schema joins names as `lilo/<tool>`, which passes, but what its requests carry could not be read, so its use of Lilo's tools may be refused.
- The registry's others and the user's own commands: their own rules. Names were read in Qwen Code, Kimi Code and OpenCode (`mcp__lilo__<tool>`, `lilo_<tool>`), and pass. OpenCode's modes are build and plan: it keeps its own.
A sign-in on a terminal runs on a session no tab shows, wide enough for a link, whose screen the thread draws. It can move to a terminal tab.
Changes opens over a conversation on what it changed since its first prompt, untracked files included.
Limits: Changes kept in a tab lose the comparison with the first prompt. A file opens by its extension, any other is shown in the Finder.
Stitch lacks: the process that started another (`Shell::parent(pid) -> io::Result<Peer>`), which would name an agent behind a pipe, and a PNG decoder.
Not checked on screen: all of it. tests/support/agents.rs covers the settings, a client's entry, a conversation from its start to its end, a sign-in and a preview. tests/support/control.rs is an agent on the socket: refused, let in, asked before it deletes, logged, revoked. It connects without `lilo-mcp`, so it has no name Lilo can check. tests/support/talk.rs types in the Ask bar, then has a conversation in a repository: its card, questions, options, files, undo, sign-ins and changes.
Stitch lacks: the process that started another (`Shell::parent(pid) -> io::Result<Peer>`), which would name an agent behind a pipe.
Not checked on screen: all of it. tests/support/agents.rs covers the settings, a client's entry, a conversation from its start to its end, a sign-in and a preview. It has not run.

## Screen shares

chrome/share.rs answers a page's getDisplayMedia: the interface's picker for a tab, a native menu of the screens and windows (share.rs in lilo-app) for the rest. Hosted takes the request before anything else: a request left alone makes the engine share the main screen, so one with no tab on screen to ask from (Peek, Little, a page out of sight) is refused.
A shared tab stays visible to the engine out of sight, and neither sleeps nor is archived. A share ends with its page's document.
share::switch puts another tab in the place of the shared one, the page's track kept.
Limits: only a tab the call could have been offered takes the place, so one of its own profile. Sharing another app's window does not bring it forward. The system asks once for the right to record the screen, then Lilo's alert leads to System Settings: when the system had been refused before Lilo's first request, that request shows nothing.
Meetings come from the calendar (meetings.rs), with no code per site. The card of a call in progress comes from what the page captures, on any site.
The system asks for the calendars only when the user turns the setting on. One read covers 24 hours, then one timer waits for the next time the card changes. A change of the calendars or a wake reads again. Off, nothing is read and nothing waits. A refusal turns the setting back off, and one given earlier opens System Settings, the only place that can change it.
Stitch lacks: bringing a shared window forward.
Not checked on screen: all of it. tests/support/share.rs covers a tab share, a switch, its stop and a refusal, and has not run yet.

## Page tools

pages.rs loads the command bar's top hit out of sight for a blank tab, and hands the page over when that tab goes to the same address. It also wakes the page of the space a slide brings in. Host::rest, after each show, freezes or drops what was made ready. Any other tab only connects to the site.
A hang reaches every window's interface once, with the page's host: there is no public suffix list, so two hosts of one site count apart. Reload ends a hung page's process. A window opened during a hang does not learn of it, and a hung page off screen is not ended.
The report of a hang carries the origin only. The WebKit and macOS versions stay empty in the form.
A tab in a locked folder never loads: view_for refuses it and the window shows the lock. Locking again moves the windows to another tab and ends the pages.
Moving a pane swaps it with the one it touches on that side, from the layout's ratios.
Opened files are tabs on file: addresses, left out of the history but reopened as any closed tab. The panel does not filter types: Stitch's has no filter.
tools.rs holds the tools on the shown page, tools/ one file each. Stitch answers off the event that asked: tools::back returns to the window if it is still open.
A capture is copied at once and kept in memory until its card or the editor lets go. It travels to the interface as a PNG data URL, and an edited one comes back the same way, so messages of the editor may reach 256 MiB, the others 1 MiB. A crop is flattened by the interface. A preview is a JPEG as wide as its hover card. A captured area or full page leaves out cross-site frames.
The reader runs the Swift app's scripts in the page's isolated world. A page without an article does nothing.
View Page Source fills a blank tab by script, so it is blank after a relaunch. The QR code opens in Quick Look from a temporary file.
DevTools is Chromium's front end from Vendor/devtools-frontend (make devtools-frontend), shipped in the package, served to a private profile in a window of its own, never docked. Without that folder the commands say so.
Opening DevTools starts the devtools_page of each extension (lilo-core extensions.rs). The panels they add are pages of the inspected profile, mounted in place of the front end: a bar (lilo-ui/panels.html) names them, there as long as there is one. Their sidebar panes, status bar buttons and recorder views are not shown, and onShown gives a panel no window.
Responsive Design Mode clips a device larger than the room, it does not scale it. A split has none.
A page's window opens as a tab beside its opener, one asked for with a size as a Little window. One opened without a click is refused and offered in the toolbar, unless the site is allowed.
The desktop picture is read again when the window takes the focus: nothing tells that it changes.
Translate Page runs translate.js in the page once asked, and never before: it hands over 64 texts at a time, then waits for those the page adds. A second choice, or a refused language download, gives the page its own text back. A page already in the user's language does nothing. The system's translator is not tested, since it can ask for a download.
tests/support/tools.rs covers the reader, the device, the source, page windows and previews. tests/support/events.rs checks what the interface hears of the menus, zoom, find, media and shortcuts. The system's own surfaces (print, share and color panels, Quick Look) are not checked.
Not checked on screen: the lock placeholder, the first frame after a slide. tests/support/pages.rs covers the preload and the slide, and has not run yet.

## What tests replace

`lilo_core::outside` is the last call to the system: questions, clipboard, secrets, Touch ID, default browser, openers, window drag and zoom, search index. tests/support/around.rs stands in for it, notes each call and gives the answers, so the journey leaves nothing on the machine. What the real calls do is not tested.
`Heard` (around.rs) hears the interface's events and hands each one on. While it lives, waits go through it, or the interface gets nothing.
The Sidebar row of PARITY.md names shell.rs for the five levels. Reordering is in panes/removal.rs, pinning in menus.rs, archiving in lilo-core's tab_batches.rs, sound and capture in its media.rs.

## Data folder

lilo-app opens the Swift app's folder as it is: settings.log, state.log and app.log at the root, one folder per profile in Profiles/<id>. The stores need no conversion. LILO_PROFILE names the root and defaults to the package's data folder, or ~/.lilo from the source tree. A new folder gets the same layout.
Both apps lock Lilo.lock with flock, so a folder has one writer. lilo-app refuses to start on a folder in use.
app.log is the one list of spaces, for every profile and, in memory only, the private ones. A space command edits it, and a profile copies its own rows from it when it is shown. Opening alone must not change it: home_folder.rs checks that.
A profile opens the first time a window shows one of its spaces, and stays open until Lilo quits. A closed one costs nothing. A profile sends downloads and extensions to the windows on its spaces. On a copy of a real folder (3 profiles, 5 spaces), opening the stores of another profile took 4 to 16 ms, one run, without its Stitch session.
Deleting the shown space shows the first of the list, then deletes. A tab or folder moved to another profile keeps its history, but its page reloads there, signed in as that profile. A crash between the two halves of that move leaves the tab in both: app.log can record the move, lilo-app does not use it yet.
A whole space moves with its tree, archive, activation order and saved histories. The target is on disk, then app.log names the new owner, then the source drops its copy: a crash leaves a copy the next move replaces, never a lost space. Recently closed tabs stay behind and are forgotten, as in the Swift app.
Deleting a profile moves its spaces to the chosen one, hands over the default role, erases its state keys and renames its folder to .deleted-<id> before erasing it on another thread. The next launch finishes an erasure cut short. Its downloads in progress are cancelled first.
The command bar searches the shown profile only.
The folder of a Lilo from before lilo-core (global.db, lilo.db, ArchivedTabs.json, up to 0.21.0) is taken over by legacy.rs, the code the Swift app calls: the app's part before any window, a profile's part when the profile first opens. Each new store is written whole, synced and renamed, the old files are only read, and a store already there ignores a second import, so a launch killed at any moment is finished by the next one. A failure stops the launch with an alert, since a store opened empty would never import. A damaged database is set aside as .unreadable.
The back and forward pages of a tab saved while WebKit was the engine are a keyed archive, in both kinds of folder. States::read turns one into Stitch's format when its tab opens, with addresses and titles, up to 50 pages. Scroll places and form contents are dropped. Stitch leaves out a history that stands on another address than its tab.
That Lilo keeps its cookies in WebKit's own folder, ~/Library/WebKit/<bundle id>/WebsiteDataStore/<profile>, where the folder's name gives the bundle id as it gives the cookie key. A profile's session takes them as it is made, before any page, while Stitch/cookies does not exist: Stitch replaces that file whole and synced, 30 seconds after the first change, at the end and on a clear, so a launch killed before does it again, one after never does, and a clear stays a clear. The source is only read, and one missing or damaged brings none. WebKit writes no session cookie to it. A cookie kept apart under an extension's page is refused by Stitch.
Cookies.binarycookies: bits 0x18 of the flags are SameSite (0 None, 0x08 Lax, 0x10 not said, 0x18 Strict), and a property list after the strings holds StoragePartition, a bare domain or an origin.
The storage of its extensions is in WebExtensions/<profile>/<extension>/LocalStorage.db (and SyncStorage.db), SQLite with JSON values. An extension takes it as it is about to load, so a disabled one when it is enabled, while Stitch/extensions/<extension> has no file for the area: Stitch writes that file at once and whole, so a launch killed before does it again. Removing an extension leaves the file, so its old items do not come back.
0.21.0 changed every copy of an extension for WebKit (_lilo in its folder), manifest included, and kept no original of what it dropped (entries of web_accessible_resources and externally_connectable, paths of hosts), so a copy cannot be restored. updates.rs downloads each again from the Chrome Web Store, the only place 0.21.0 installed from, on a thread, once per opening of the profile: offline, the next launch tries again. Until then its row stays, off, and says so. The clean copy takes the same folder, with the record, access, pins and settings untouched, loads as one resumed (no onInstalled), and then takes its storage. A newer version that asks for more is listed as an update to accept. An extension the user loaded from a folder ran from a clone, so its own folder is clean. A changed copy with no store behind it keeps its row, which asks to install it again.
Its localStorage is SQLite too (Origins/*/*/LocalStorage, UTF-16 values, the page's origin then the frame's in the file origin beside). import/webkit.rs reads it, and all of it goes to Stitch in one call before any page (94 areas took 0.4 s to read, once). The state store holds "<profile> webkitLocalStorage" from the first open until Stitch has it on its disk: a launch that finds the mark brings it again, and a key the profile has by then stays. Stitch takes no area of an extension's page.
Limit: its IndexedDB stays behind, a site's and an extension's. The databases are SQLite, but their keys and values are WebKit's own serialization, which nothing here decodes.
The screens of its closed terminals (Terminals/<id>.snapshot) are LZFSE, which stitch-sdk does not decode. They are kept and not shown.
tests/folder_check.rs proves that nothing is lost, on two made-up folders, this format's and 0.21.0's: count and digest per kind before, after an open, a clean reopen, a kill -9 during use and the launch after it, and a takeover killed at every millisecond. Any difference without a reason in tests/folder/reasons.rs fails it.
On a real folder: `LILO_HELPERS=<Stitch's programs> scripts/check-folder.sh <folder_check binary> <Lilo folder> <where to work>`. It reads the folder, works on a private copy it deletes, prints counts and digests only, and runs under check-folder.sb, which denies the app the real folder, WebKit's stores, the Keychain, the calendar, the search index, the sound devices, writing the user's defaults and any network but loopback; Stitch's programs run in their own sandboxes. WebKit's cookies are copied and counted too, in place of the ones Stitch holds, which only the Keychain's key opens. The extensions' storage is first compared item by item on a throwaway copy whose extensions have no code, since they change it as they run. It refuses a folder that still holds databases.
Not counted by the check: the time of each visit, HTTP and code caches, the icon of a site in neither the tabs nor the history, filter lists.
Sign-ins carry over both ways: lilo-app opens the profile's Stitch session (Profiles/<id>/Stitch) under the key the Swift app keeps in the Keychain. The folder's name (Lilo, Lilo-Nightly, Lilo-Debug) picks the key. Any other folder gets its own. Session cookies stay too, unless Lilo is set to open with an empty window. A session whose key is missing or refused stops lilo-app before the engine opens the folder.
macOS may ask before giving a differently signed build the Swift app's key. Not checked with the real item.
The cookie file has one format since Stitch 3109ac6831. Site storage does not: this engine rewrites localStorage, IndexedDB and service worker files as version 2, and Cache API files as version 3, which an older engine takes for damaged. Before going back to a Lilo whose engine predates them, keep a copy of the folder.
Folders of the Swift tests (LILO_APP_SUPPORT_DIR) keep their key in a file, which lilo-app does not read.

## Proofs of the features

PARITY.md names one file per feature. The other files that prove its claims:
Tabs, Spaces, profiles, private Spaces and session restore: tests/support/menus.rs, restore/spaces.rs, snapshot/profiles.rs (sign-ins apart, a space changing profile, a profile deleted), snapshot/private.rs (nothing on disk), restore/mod.rs and checkpoint.rs (a relaunch, and one from each half written state).
Hidden address: tabLayout.test.ts, layoutStates.test.ts (192 states), lilo-core/tests/layout.rs (the setting kept), tests/support/menus.rs (Hide Toolbar).
History page: lilo-store/src/history.rs (day rows, their visits, filters, deletion), lilo-core/src/handler.rs (pages and diffs), history.test.ts, history.spec.ts.
Profiles and New Space: profilesModel.test.ts, profiles.spec.ts, spaceEditorModel.test.ts, spaceEditor.spec.ts, lilo-core/src/handler/app.rs (name, icon, color), lilo-core/tests/space_editor.rs (kept), tests/support/events.rs.
Command palette: commandBarRanking.test.ts, commandBarSearch.test.ts, commandBar.spec.ts, lilo-core/src/handler/search.rs.
Localization: translate.test.ts (same keys and placeholders), nativeStrings.test.ts, localization.spec.ts (the system's language and the choice kept).
Import: lilo-store/src/import, lilo-core/src/handler/browsers.rs, tests/support/onboarding.rs, tests/support/store.rs (extensions). Onboarding: onboarding.rs, onboarding.spec.ts, tests/support/onboarding.rs. Password managers: onboardingPasswords.spec.ts (the buttons), tests/support/store.rs (their command, with an extension made for the test: the managers' own packages were never installed).
Extensions: tests/support/store.rs (installs, refusals, updates, automatic or not), tests/support/addons (menus, commands, an optional permission refused then granted), extensionsCluster.spec.ts (the popover: pins, manage, add, the permission request).
Terminals, agents and conversations: tests/support/terminals.rs, control.rs, talk.rs; without a project, the three tests of lilo-core/src/conversations/tests.rs that name one.
Accessibility: tests/support/access.rs reads the tree Stitch gives the system for Changes and a terminal, and goes from tab to address bar, page, terminal, dialog and settings with keys alone; a key it sends has no modifier. The interface: a11yLabels, liveRegions, contrast, reducedMotion and sidebarTree.spec.ts (the arrows, a row's menu with Shift+F10). Nobody has listened to it with VoiceOver yet.
Downloads: files.rs (speed, time left, quarantine, the notifications as asked for). The arc on the Dock icon is not there: Stitch only sets its badge.
Split view: split.rs. Translation: tools.rs, where a stand-in answers: macOS's own translator is not called.
Settings: settings.rs and choices.rs; those of the sidebar and the bars, their specs in lilo-ui/e2e.

What acts on a page: tests/support/captures.rs, files.rs, guard.rs (history menus, metrics, Process Manager, blocker, suggestions, certificates), hang.rs (30 s, Stitch's limit, so it starts first and is awaited last) and devtools.rs, which needs `make devtools-frontend`. Reader and media: tools.rs and events.rs.
lilo_core::outside is the one way to the clipboard, the panels, Finder, Quick Look, drags, sharing, printing, the certificate sheet, the color picker, alerts, notifications and the address of Lilo's own requests. tests/support/around.rs, the only stand-in, there for the whole journey, answers questions and menus as told and keeps what each call was given, so those last calls themselves are not run.
A visible capture right after a full page one can come back at the full height: Stitch's override of the page's size ends a little after its answer. captures.rs waits for it.

## Import and onboarding

lilo_store::import::scan lists the installed browsers of a home folder and what each profile has. Its readers turn one kind of one profile into JSON: Bookmarks and session.rs (the SNSS log) for Chromium, arc.rs for Arc's sidebar, sessionstore for Firefox and Zen, plists for Safari. Core::bring puts that kind into a profile. lilo-app's imports.rs only queues the steps and tells the interface.
A page the space already has is skipped, and spaces and profiles are found by name, so importing twice adds nothing. The first browser profile chosen goes to the window's space, each other one to a Lilo profile named after it.
The steps run on the main loop, one kind at a time with a turn between two: the window does not answer while a big History is read. Stitch has no way back to the main loop from another thread. The duration was not measured on a real profile. Closing Lilo stops the import after the step under way, and a later one completes it.
Chromium's cookies are AES-128-CBC under a key made from a password in the Keychain, read only when a profile has an encrypted one. macOS asks the user first, and that question holds the main loop. The item's names (imports.rs, cookie_password) follow Chromium's convention: none was tried on a real browser. The test opens values OpenSSL made under an invented password.
Extensions are offered from Chromium browsers, those of the store that are Manifest V3. They come last, one after the other from the store, with the pins, without a question each: the user chose them in the list. Their welcome pages open behind the import. A browser is found by its app's name in ~/Applications and /Applications, so Beta and Nightly builds are not. Browser icons are empty, the interface draws its own.
Safari and the browsers macOS protects are offered locked. They are looked at again when the window takes the focus, for as long as the offer is open.
A folder without a space gets the onboarding, one with spaces never does. onboarding.rs keeps the step, the last version whose news were shown and whether the last run ended, in settings.log. The Swift app keeps the last two in its user defaults, so a folder moved from it shows the news of its version once. The refresh rate choice is always offered.
diagnostics.rs times the launch from App::open, not from the start of the process, and keeps the interface's errors in memory. A broken page's report names its host, never its path.
setups.rs keeps the camera, microphone and speaker of each set of displays, in the Swift app's format, and puts them back for 10 seconds after the displays change. It only watches while the setting is on. tests/support/services.rs asks with the setting off, since on it would change the devices of the machine.
Missing until Stitch offers it: a relaunch (Re-import from Lilo).
tests/support/shell.rs opens What's New, copies the diagnostics, asks for System Settings and Passwords, and opens a folder whose last run did not end well. News that show by themselves after an update are not tested. Not checked on screen: the looks of all these.

## Little windows, links and processes

A Little window's page is a Peek with a window of its own (little.rs): no tab holds it, so no store, restore or sleep rule knows of it. Open in Space makes it a tab the way Peek does, live in a space of the same profile, loaded again in another. Closed, it goes to the recently closed of the space the window opened for. Its visits go to the history while no tab does it. A page in no tab has a page::Owner, its window and that window's private space: its prompts, downloads and changes go there until a tab adopts the page. A Peek has one too.
A popup is the same window: the page the engine opens for its opener, centered over it, in its space and session, private or not. It is not recorded as the last frame nor kept as closed. What a Little page opens is another one, as in the Swift app. window.close() asks the page to leave, then closes its tab, Peek, extension surface or Little window (tools/popups.rs).
The interface is the same bundle, which reads `?little` in its address. boot.js puts it there: load_script_file takes a file, not an address. Its events have window numbers past 2^32, so a broadcast reaches it as any other. While it has the focus it takes six commands of the menus (little.rs, COMMANDS), the others go to the front browser window.
links.rs holds the rules for links of other apps: the first that takes the address says where, a space that is gone counts for nothing. A link takes the blank tab on screen, if there is one.
A state of a space names its profile only when the window shows that space: the interface reads the profile as a switch. A neighbour in a profile not opened yet stays a skeleton until the switch: opening its stores and session for a glimpse would cost every launch.
The Process Manager groups tabs by the process of their page. Extensions, the network, Peek and Little pages are not listed. A process ended from it leaves its tabs on the error page, which loads them again; a terminal or Changes loads by itself.
usage.rs reads memory and CPU when the list, a tab's card or a recording asks, never at idle. CPU is a share over the time since the last reading, so a first list is sent again after 200 ms. A tab's share is its process's, divided by its tabs. A recording reads every process of Lilo and its engine twice a second, each named by its role, 10 minutes at most, and saves a Chrome trace. It has no terminal's programs, no hang and no dropped frame.
controls.rs shows the window's buttons where the interface holds them, and tells it so. App::hear_keys is the one listener of the keys: the switcher and the shortcut recorder take it, else it hears ⌘ for the hovered link. The global shortcut is the menu's of New Little Window; another app that has it keeps it.
icons.rs shows the chosen icon and the season's when a window takes the focus. Its images come with the package alone. The icon of the closed app, in Finder and the Dock, stays the package's. Lunar New Year is a table up to 2040.
The interface draws the handle of a split pane over its surface (SplitPaneHandle.svelte): a grip that takes only its own 66 by 10 points from the page.
system.rs asks the system about the default browser when the interface does, and tells the interface of low power and reduced transparency as they change. The Dock's menu runs commands of the menu bar.
Limits of a Little window: it opens over the front window, not on the screen under the pointer, and not over another app's full screen. The start card keeps the traffic lights. Escape in the page goes to the page. Its downloads show in the browser windows. A popup's page has the size asked for, from 360 by 240 to the size of its opener's window: Stitch does not tell the screen's. The spaces it offers are those of its opening.
tests/support/little.rs covers the window and the rules, tests/support/shell.rs the default browser, the processes, full screen and the questions before a terminal is closed. The source tree has no icons, so icons.rs is tested on a folder of its own. Not checked on screen: all of the above.

### Signals that may go

Under Stitch the interface and the page share one window and one input path, so some signals of the Swift app have nothing to say. Their rows stay missing until the drop is approved: cancelDrag (a press in the interface takes the keys, so its own Escape works), tabGlancePointer (the pointer over the preview is the interface's), profileActivated (the state names the profile), sessionRestoreDegraded (never sent), traceSpaceSwipe and traceSpaceDnd (off unless the app traces). splitPaneDrag joins them: the interface draws the handle and drags the pane itself.

### AppleScript, Spotlight, Screen Time

AppleScript: scripts.rs answers Window::on_script by the keys of Lilo/Resources/Lilo.sdef, which both apps share. The package script only swaps the class and the method the dictionary names for Stitch's. A private space, a Little window and DevTools answer no tab. A tab of a locked folder is not reachable. The dictionary has no command that runs a script in a page, as in the Swift app.
Spotlight: spotlight.rs sends the links of `bookmarks.urls`, the store extensions write to, as the Swift app does. The bookmarked tabs of the sidebar are in neither. A change waits a second, then sends only its difference from the profile's `spotlight` file, written once the system confirmed. Nothing tells that the system lost its index, so the first look of a week clears the group and sends it all. The groups have the Swift app's names, so that look also removes its entries. A chosen result comes back through on_open_urls. With 2,000 bookmarks (174 kB) a look that finds nothing new takes 1.8 ms of the main loop and one that finds a new link 6.5 ms, file included (medians of 21 runs of an unoptimized build on a busy M4 Pro). The system's own indexing was not measured, since tests never reach the real index.
Two data folders under the same bundle share the group of a profile with the same id, as a throwaway folder would.
Screen Time: Host::tell_screen_time tells the page of each pane as panes mount, as an address changes and as an agent takes or leaves a tab. A private space and an agent's tab pass `private`: the limits hold and nothing is recorded, as in the Swift app. A covered page has its media paused. Peek, glances and Little windows are not told, as in the Swift app. Media that starts after the cover is not silenced. Run from the source tree, lilo-app tells nothing, so no test reaches the user's record.
Not checked on screen: all of it. Spotlight and Screen Time stop at Stitch's edge in tests, on purpose: tests/support/extensions.rs reads what the index would get, tests/support/shell.rs what each pane would tell and that a limit silences its page. tests/support/services.rs covers scripts through Browser::script, without an Apple event.

### Shortcuts and Focus

crates/lilo-app/intents.json names the actions, their one list (the spaces) and the Focus filter, with the Swift app's titles, parameters and phrases. build.rs hands it to `stitch_swift::intents`, which writes the Swift types the system wants and links them. scripts/package-app-rs.sh copies the description it makes, `Metadata.appintents`, into the bundle before signing. Without Xcode the build goes on without actions, and the packaging stops.
intents.rs answers them, `App::intent`, by the id of the file. A new action is an entry there and an arm here. A private space is never listed, and its tabs are never told. The Focus filter leaves the space as the Focus ends, as in the Swift app, and does not bring Lilo forward.
The system knows an action, the list and the filter by their Swift type and its module: `type` and `module` hold the Swift app's names, for the shortcuts and Focus set up with it. Never rename one. That such a shortcut still runs has to be checked on a real one.
tests/support/intents.rs starts from the request, and packaged.mjs looks for the actions in the package. Not run. Shortcuts, Siri, Spotlight and a real Focus were not tried.

## Private spaces

Each private space owns one in-memory incognito Stitch profile, shared by its tabs, Peek and glances, and ended after its views when the space is deleted or Lilo quits. The journey opens the same site in the regular space and two private ones and checks cookies, localStorage, Peek, switching and deletion, then that no file of the profile names a private page.
Zoom levels start from the regular profile's and then live in the private Stitch session only. Later changes to regular levels do not reach an open private space.
Downloads are listed per space in memory. The chrome gets a snapshot when the listed space changes. Deleting the space or quitting cancels its transfers, since Stitch leaves unfinished files behind when a profile is destroyed. Finished files stay. Skipping the cancellation makes the journey fail on the leftover file. Row ids restart in each private space, so the chrome's unseen and announced marks can mix two lists.
Permission prompts work. Decisions stay in memory with the space. A private space keeps the regular profile's refusals and asks again for what it allows, as Chrome's incognito. The chrome's permission list follows the shown space, so Settings opened there lists private decisions and omits inherited refusals. Core::open_private registers the space's Stitch profile and close_private drops its decisions and transfers before the profile ends.
Extensions run there when the user allows it. Moving tabs between private and regular spaces stays blocked.
Clear protects visible, preview, never-sleep, loading and runtime-protected tabs. Archive undo keeps positions and restores one selection for a single entry. Keep 200 per space and reload by URL. Verify the toast, multiwindow display and archive expiry. Stitch PageState needs per-view audio, recording and screen-sharing activity for live busy-tab protection.

## Saved tabs

The sidebar and host use Tabs::locked. Removed duplicate JSON writes for saved tabs, layout, archives and lifecycle commands. The typed store owns these transitions. In the shown space, pinning captures the home. Editing a home leaves the current document intact. Returning uses the existing view. Duplication opens the stored URL in a fresh tab, without copying back/forward history or form state. Check lazy background tabs and the actual editor before Nightly.

## Regular downloads

A hosted link uses the profile's download folder or Stitch's save dialog. Automatic saves require a gesture and an existing configured directory. Stitch exclusively creates the file. The offscreen fixture checks a name collision, bytes, chrome events, reopening the log and erasing history without deleting the file.
A stalled local response checks that cancellation interrupts the row and removes the partial file before the server closes. The compacted log lost its last update (0 instead of 42 bytes after reopen). Apply changes before encoding. Map session transfer IDs to durable row IDs and ignore late progress.
A row says what its file is. After a crash, a transfer left in flight is complete when its file has the announced length, else interrupted with the bytes on disk, or missing. A failed or cancelled transfer has no file, since Stitch removes it. A file found gone when it is opened marks its row, and so does a new download that takes its path. Only a row that still has its file can delete it.
Transfers stop before their Stitch profile does: when a private space or a profile is deleted they are cancelled. On quit, those the server can give the rest of stay on disk, paused, and the others are cancelled.
A row keeps in its resume data what the server names the body with (a strong ETag or Last-Modified). Retry and Resume are one operation, resume_download: it lets a paused transfer go on, continues the file of an earlier run, or starts over on the same row when nothing names the body. A blob's bytes came from its page, so it offers none. Rows of the Swift app (another source) always start over, their resume data being WebKit's. Every transfer Lilo starts for the user (a retry, Save Page As, a link opened to disk) is in Lists::asked, which lets it in without a gesture of the page.
A download a form started is asked again with a plain request, since the row does not know. Unlike the Swift app, one the network cuts is not resumed by itself. A paused row whose data the Swift app reads back fails to decode there.
Programs ask before they open. Show Downloads Folder opens the chosen folder, else the last download's, since without a chosen one each save asks where.
Not checked on screen: the save dialog, the Downloads screen, Quick Look, Finder and dragging a file out.

## Browsing data

Clear Browsing Data erases the history, then asks the engine for the rest and answers its dialog once that is on the drive. Every path answers, with the first failure if there is one. Cookies also take what the network learned of the sites, site data takes everything the engine keeps, and site permissions when the range is all time. Only the regular profile of the window is cleared.
Sizes give the history and the storage of sites. Cookies come as a count and the cache on disk names no site, so both are left out rather than shown short. On quit, the setting that clears site data opens every profile that was not and waits 5 seconds at most. What was not erased by then, or by a crash, goes at the profile's next open: Stitch lists its unfinished clears on disk. A crash itself clears nothing, as in the Swift app.
allowPopups keeps the site's answer and clears the tab's mark.
A certificate exception holds for the session and that leaf, never for a site that requires HTTPS (HSTS). The certificate sheet shows for a page that failed on its certificate, and for a loaded one while a connection to its server is open.
A site known only by its files in the HTTP cache on disk is not in the list of website data.
Stitch lets no one past a version 1 certificate (no extensions, as `openssl req -x509` makes on macOS): the exception is taken, then the page fails without a certificate error.
Not checked on screen: the dialog, the certificate sheet.

## Settings

parity.rs lists the keys the interface writes and fails on one that nothing reads. A key it cannot name, from an expression it does not know, fails too.
Hold to quit: the first press starts a timer of one second, which quits if the hold is still the same one. Another key, a modifier let go or a window that loses the focus ends it. Stitch tells of keys pressed and of modifiers, not of a letter let go: with the command key still down, letting go of Q alone quits. It needs a `KeyEvent::Up(Shortcut)`.
The Swift app's autoplay setting "all" also stops silent media. Stitch only knows whether sound may start, so here it does what "audio" does.
A default of "block" for the camera and microphone, the location or the notifications refuses a site without an answer, without a prompt.
Not checked on screen: the hold with real keys. Its rules and its prompt have their tests.

## Folder locks

locks.rs keeps a password as the Swift app does: 16 bytes of salt then PBKDF2-HMAC-SHA256 in 600 000 rounds, in the system's store under `<app>.folder-lock` and the folder's id. The data folder's name (Lilo, Lilo-Nightly, Lilo-Debug) picks the app, so existing locks open. Any other folder has a name of its own. The state holds only whether Touch ID may open the folder.
Hashing and the store run on a thread, and the answer comes back to the window that asked. A lock only changes on an open folder: relock keeps it open, protect_folder locks it.
Stitch authenticates by Touch ID or the login password, never by Touch ID alone. A folder that allows Touch ID already opens by the login password, through the forgotten password link.
Folders left open lock again when the user leaves (`on_away`) or is idle for `folderAutoLockMinutes`; one timer, only while a folder is open. The journey stands in for the idle time; a real locked screen or sleep is not checked.
macOS may ask before giving a differently signed build the Swift app's item. tests/support/locks.rs goes through the menu and the forms, with a store and an answer of its own in place of the Keychain and Touch ID. Not checked: a real item, the authentication sheet.

## Content blocker

filters.rs fetches the lists into `filter-lists` of the data folder, and every session gets them before its first page, private ones too. A short built-in list is always under them, so ads are blocked before the first fetch and offline. Only uBlock's own lists are trusted. The elements the user hid and the domains never blocked make a last list.
Lists are fetched when they are four hours old, by one timer, only while the blocker is on. A failure is tried again after ten minutes. Only main.rs starts this, so a test never reaches the network. Sessions take the lists again only when one changed.
Reading the lists happens on the main thread at the opening of each session: about 25 files. Its time was not measured. Stitch compiles them on its own thread and keeps the result.
Going past a blocked page loads it once without the lists.
The lists of the Swift app are in its HTTP cache and are fetched again once. Low Data Mode is not respected.
The count of blocked requests goes to the window that selects the tab, as it changes and when another tab is selected.
Not checked on screen: the status in Settings.

## Site permissions

A loopback page originally got answer:default with no prompt. Only requests can open the drawer. Queries use the regular profile's decision, keyed by serialized top-level origin and kind. Responses are scoped to a view and document and consumed once.
The offscreen probe checks the chrome message contract. Verify the actual drawer and device access separately. Clipboard read never grants write. Unknown kinds use Stitch defaults.
The open page missed live:prompt at 7974bf8906 and receives it without reloading on 24cfb3e726. ProfileHandle::update_permission passed profile and port isolation. Stitch validation stopped on the previously recorded Canvas differences.
The old SQLite table now imports directly into Settings. A fixture verifies case normalization, exact timestamps and preservation of existing decisions. Verify active device shutdown on revocation separately from PermissionStatus changes.

## Rust and Swift apps compared

scripts/compare_apps.swift measures builds of Lilo from outside, the same way for each, and prints the median and the lowest and highest pass:

    swift -O scripts/compare_apps.swift rust=<path>.app swift=<path>.app [--passes 5] [--switches 20] [--settle 30] [--idle 60]

Folder: each app makes its own by the same steps, so that no import is measured. Onboarding is done, the content blocker off so that nothing is downloaded, and the conservative sleep preset keeps 20 tabs awake in both. The app then opens 20 local pages and quits, uncounted. Every pass starts from a copy of that folder. The apps take turns and their order alternates. The pages come from a server in the script, each on a site of its own (page0.localhost, page1.localhost and so on) and in a plain color of its own.

What is on screen is read from the frames macOS says it displayed (ScreenCaptureKit, at the display's rate, a quarter of the size), over a plain backdrop, each with the time it was displayed:

- Start to first drawn window: from the request to open the app (NSWorkspace, as the Dock does) to the first frame where something covers a further 8 % of the backdrop. The window may still be empty.
- Start to first page shown: from the same request to the first frame where the color of the restored tab's page covers over 15 %.
- Tab switch to drawn: from the key press (Option-Command-Right or Left, sent to the app) to the first frame with the other page's color. Median of the pass's switches between two loaded tabs.
- Memory with 20 loaded tabs: 19 more pages are opened as links from another app, each waited for on screen. After the settle time, the physical footprint (the figure of Activity Monitor) summed over the app, its descendants and the processes macOS says it is responsible for, which is how WebKit's are found. Each page keeps a request to the server open, so the script counts the pages still loaded at that moment and prints it: under 20, the memory is not that of 20 tabs. Tabs restored but not loaded are in the folder of both apps.
- Idle CPU: user and system time of those same processes over the idle time, as a share of one core. The recording is stopped. A process that starts and ends within it is missed, and what WindowServer does for the app is not counted.

Needs: an unlocked screen nobody uses, Screen Recording, and for the tab switches Accessibility, both allowed for the app that runs the script. Without Accessibility the switches are left out, and said so. It refuses apps in an Applications folder, the bundle ids of Lilo and Lilo Nightly, and an app already running. Neither app touches the keychain: the folder holds a made-up stitch-cookie-key, which lilo-app reads as the Swift app does.

Apps to give it, each with a bundle id of its own:

- Rust: make app-rs-nightly.
- Swift, as released: Lilo.app copied out of the release's DMG, then with plutil -replace a CFBundleIdentifier of its own and SUEnableAutomaticChecks and SUAutomaticallyUpdate off, then codesign -f -s -. 0.21.0 is the last one on SQLite and WebKit alone.
- Swift, from this tree: make vt-build stitch-build devtools-frontend, then scripts/bench_startup.sh --build-only, which writes .derived.noindex/bench/Build/Products/Release/Lilo.app with the id fr.arouillard.lilo.bench. Its engine library alone takes about 14 GB.

## Verification
- 85ca7c6af (+40) and a2f6d3263 (−2) initially missed all events. Register the probe at document start (618f1b52a, −3). Without the route only the control event arrived. The test attaches a capture page at shutdown before and after relaunch. Only the current default profile is available. Count confirmed session extensions in constant time by excluding the only possible outstanding load at the tail (2277806c9, +24). At f212a027e (−1) make core-test passed 142 tests and the offscreen journey (two loaded, zero after relaunch), before directory restoration.

- Peek above Settings on dc69e93a74 lost focus between pointerdown and click in 5/5 trials. An unexpected Tab blurred the textarea.
  The isolated 04c19b3e80 patch kept focus in 5/5 trials with identical helpers. The journey checks focus at click and the first input after a rendered frame.
- Canvas gradient cells 1 and 5 measured (309, 2) and (1780, 255) on unmodified Stitch cdd64ca0d0 and the focus build. The recorded bounds are (286, 2) and (1779, 255).

- 2ae01a22c and 9627ae328 passed core-test (136 tests plus graphical relaunch). The former opened a temporary 1280 × 800 window.
- At c33851cd5a 33 embed, 8 attach and 3 recovery checks passed, excluding two benchmarks. Retired hosts used to outlive switches.
- Use dedicated private app views (a58914f84a) for internal navigation. Never trust a displayed URL.
- Intermittent Settings timeout at visibility/address.rs:45 on a619c69d1 and 46f12a3b16 over 9fe0d61a8f. Reruns passed.
- Manual focus remains necessary for popup and panel typing. Close Tab restores focus. A frozen zoomed tab resumed on the same handle after duplicate resizes.
- UI lint, 703 tests and three Process Manager cases passed at faf57f550. Full make validate regenerates excluded extension outputs and builds Swift.
- Chrome narrowSidebar:41 intermittently moved Agents offscreen. The isolated retry passed. The headless shell timeout also reproduced on 3ae68da21.

### Regression coverage

- Loopback address entry, Escape, immediate typing after navigation and switching, closing and relaunching with the final redirect, cookies, localStorage, history, zoom and regular space selection. tabs_bench listed 500 stored tabs without loading them.
- Preview and Peek check pause, resume, promotion and dismissal. Two MV3 fixtures cover title, origin, keyboard isolation and dismissal. Reject host permissions, activeTab and content scripts. Verify physical shortcuts, motion and assistive technology separately.
- Chrome with a simulated host covered extensions (14), named documents, positions and previews (53), indexed sidebar and stationary hover (42), theme, editor, rail and dismissal (38), Peek and Shift+Tab (8) and Glass (8). Private switching passed in isolation after splitting extensionsChanged from browserStateChanged.
- Earlier core-test runs covered closed tabs, snapshot adapter removal, progress, spaces and hover. Production and measured indexed sidebar bundles matched byte for byte.

## Implementation commits

| Commit | Net lines | Change |
| --- | ---: | --- |
| cd12e8958 | +1 | fix(core): keep new extension loads distinct from resume |
| 0a047601a | -3919 | refactor(core): replace Swift FFI and deferred routing with typed tab transactions |
| 2677b6ce0 | -3 | fix(ui): keep the page surface mounted across tab changes |
| 1ef8d70eb | -1 | build(stitch): pin the portable window and menu layer |
| b7d82caa7 | -75 | fix(ui): paint the frame and docked sidebar from a single space theme |
| e7493ef07 | +551 | feat(app): host the Lilo chrome and lazy tab views in a Stitch window |
| ddeeda6a9 | +121 | test(app): drive navigation, background suspension and session restore |
| 18a946e8c | -10 | build(app): launch from make with one page registry and no native surface flags |
| ae4c53078 | +95 | docs(app): record embed measurements and portable glass design |
| f15966700 | -2 | fix(app): return keyboard focus to the hosted page after Escape |
| 7c8a15b70 | -220 | feat(app): embed live previews and tabs through the same named surface binding |
| 127e4e3f0 | -47 | perf(ui): stop polling snapshots and warming hidden tabs on hover |
| b8d860cc4 | -5 | fix(core): persist the active space theme from chrome edits |
| 48b3891b2 | -2 | fix(sidebar): persist only the final changed width on release |
| 0c6104e6e | +113 | feat(core): define chrome command access and sidebar preferences |
| bbd415afd | -7 | fix(app): restore sidebar settings and apply preferences to the Stitch session |
| 980db1ce1 | -3 | fix(ui): respect contrast and transparency preferences for glass |
| 429a2adac | +39 | docs(app): record focus, glass and persistence checks and commit deltas |
| 2524bca1b | +64 | test(app): add a single-use redirect and session traversal checks |
| 43e1a63cc | +99 | feat(core): restore lazy views and checkpoint committed Stitch histories |
| 95be0631c | -2 | fix(app): preserve redirect destinations and back history across launches |
| fefdb06c1 | +21 | docs(app): document session restoration and its limits |
| 2dc541bb4 | +79 | test(app): check Peek focus, click routing and live promotion |
| db4e6d4ef | +163 | feat(app): define shared Stitch surface bindings and the Peek dialog |
| 412d6c945 | -25 | fix(app): route Peek through the shared surface and promote its live page |
| 97ddd596e | +24 | docs(app): record Peek verification and remaining SDK constraints |
| 328e5aa16 | +21 | test(app): check public HTTPS navigation on demand |
| dee5ae239 | -6 | fix(app): enable non-loopback navigation in the browser profile |
| 4cfaece13 | +76 | test(app): exercise unpacked popup and panel surfaces and permission boundaries |
| d8b138730 | +326 | feat(app): define a session catalog and a shared extension surface |
| 263f234cd | -51 | feat(app): embed extension views by ID and drop anchor updates |
| 9087c04d1 | +22 | docs(app): record extension limits and HTTPS verification |
| 73b67ce33 | +52 | test(app): check timer suspension and zoom across tab switches |
| 29fa4f93f | -2 | test(app): distinguish click focus from Escape focus restoration |
| 896242247 | -5 | fix(app): preserve zoom by freezing detached views at creation |
| 2a6ebe35c | -1 | fix(app): give the hosted page keyboard focus after address navigation |
| 1221ea3b8 | +66 | test(app): check keyboard delivery to new and reselected tabs |
| f91d001a9 | -32 | fix(app): transfer keyboard focus when the active surface changes |
| 334279886 | +52 | docs(app): record focus, zoom and suspension measurements |
| 24b4ed3b6 | +69 | test(core): check activation order after reopening a space |
| ea7605417 | -3 | fix(tabs): protect the most recent tab and switch in activation order |
| 28102e947 | -2 | perf(store): promote tabs in constant time without shifting activation history |
| beb231036 | +31 | test(core): define and verify fresh benchmark directories |
| 5de38b9e2 | -5 | fix(core): never clear a supplied directory for a benchmark |
| 5e3c38149 | -299 | refactor(core): remove Unix storage hooks and the WebKit cookie handoff |
| 6af82f5a6 | -137 | refactor(core): keep browser benchmarks independent of host APIs |
| 9d370ecdf | -170 | refactor(core): retire the standalone Swift lifecycle evaluator |
| c00210cff | +25 | test(ui): cover overlapping host and media transparency preferences |
| f1cbac0d1 | -3 | fix(ui): respect reduced transparency across the frame and overlays |
| dbe234933 | -10 | perf(ui): resolve sidebar selection through the existing tab index |
| bae0f1934 | +48 | docs(app): record indexed selection and window measurements |
| e674d9e57 | +54 | test(ui): check document names across hosted surfaces and tab changes |
| 3916ed864 | -5 | fix(ui): name hosted documents without remounting the selected page |
| 6aa1b7de5 | +46 | docs(app): distinguish settled idle from helper startup and record accessibility checks |
| b3d138c74 | +34 | test(app): check site zoom after resuming a frozen tab |
| d449e53dd | -2 | test(app): exercise zoom changes during the visibility walkthrough |
| 209ea9ab3 | -1 | fix(zoom): let Stitch apply host zoom across documents and navigation |
| 371a51926 | -5 | fix(zoom): reset live site policies from settings and refresh saved levels |
| fc6d92f5f | +64 | test(app): check lazy document and zoom restoration across processes |
| 472373064 | -4 | test(app): relaunch with a saved tab behind the selected document |
| bf0cc99fd | +20 | test(core): cover inherited zoom at host label boundaries |
| 47c91a996 | -13 | fix(zoom): inherit the nearest site level when adjusting a subdomain |
| 33047bf4d | +37 | docs(app): record site zoom and lazy restoration checks |
| 2265adeb1 | -1 | test(app): check that closing a favorite destroys its hosted views |
| acbeafcba | -61 | refactor(core): keep only Stitch handles in the live page registry |
| 2bb5ab829 | -2 | test(app): require dismissed previews of closed favorites to release their page |
| 625946bd9 | -7 | test(app): preserve the live page when dismissing an open favorite |
| 8db39e732 | -1 | fix(app): release temporary views when a closed favorite leaves the hover card |
| d6ad906be | +30 | docs(app): document preview ownership and graphical checks |
| bea8dc7a1 | -1 | test(app): replay a stale tab selection while Peek is open |
| 290100155 | -6 | fix(tabs): validate chrome selection in core before dismissing Peek |
| 48f90ccf5 | +126 | test(app): add a portable hosted view measurement driver |
| b4820240f | -2 | build(app): expose hosted view measurements through app-rs |
| a86c46873 | -16 | test(ui): hold a stationary hover and check for redundant memory requests |
| 03190aaf6 | -113 | fix(ui): stop polling for memory while the pointer rests on a tab |
| 4d869e95e | -4 | refactor(ui): remove the unreachable divider after page metrics |
| d5175f671 | +88 | docs(app): record interleaved measurements and hover checks |
| dbd72df2b | +41 | test(app): exercise two spaces across a browser relaunch |
| 97daa0da5 | -1 | test(app): restore history and zoom outside the first space |
| d60e0ef22 | +263 | feat(core): manage regular spaces in the profile tab store |
| f8a183c56 | -44 | fix(app): mount and restore the active space in the Rust window |
| 5c5c82dbe | +34 | docs(app): record space restoration and the Glass contract |
| 25679b2c3 | +63 | test(ui): count progress callbacks while the window is unfocused or stalled |
| 7ff1ba4ce | -46 | fix(ui): stop progress ticks in inactive windows and stalled loads |
| f06383034 | -8 | fix(test): deliver profile rows before the space change in the UI host |
| 4355b2281 | +38 | docs(app): distinguish progress callbacks from system wakeups |
| 61d07bbde | -21 | test(core): inspect tab state directly for late and misrouted updates |
| 6b1e01406 | -1 | fix(core): reject late runtime events under the tab lock |
| 18755be2e | -3 | fix(core): send runtime patches only to windows showing the tab space |
| fb31f6838 | -111 | refactor(core): build sidebar snapshots directly from Rust tab state |
| ffacad4eb | +27 | docs(app): record runtime isolation and snapshot checks |
| 77d630cfa | +26 | test(ui): check live preview handoff from the card and tab controls |
| 75d16529d | -14 | fix(ui): promote the live tab preview without destroying its view |
| 1ca7f8447 | +26 | test(ui): distinguish window focus loss from focus entering an embedded tab |
| b248cab15 | -7 | fix(ui): clear live previews on window focus loss in every tab layout |
| 93af3b7a1 | +31 | docs(app): record preview handoff checks and pointer routing limits |
| 47845b633 | +74 | test(app): check history destinations in foreground and background tabs |
| 720dfdfd9 | -15 | test(app): exercise history commands across a browser relaunch |
| 4f43431ce | +105 | feat(app): build history menus from hosted page entries |
| 61d3063cc | -6 | fix(app): route history clicks and long presses from the chrome |
| 569320453 | +19 | docs(app): record history coverage and embedded accessibility gap |
| 52726e482 | +24 | test(ui): reproduce lost keyboard focus when leaving a live preview |
| 13f9a3674 | -1 | fix(ui): keep live previews open during keyboard navigation |
| 8088be997 | +13 | docs(app): record live preview keyboard coverage |
| 6303201a5 | +33 | test(store): reproduce a cross-space selection after a torn move |
| 460d10fe1 | -4 | fix(store): discard selections outside their space during replay |
| fb9d1875e | +34 | test(store): check window selections when closing a shared pinned tab |
| d97d88c86 | -1 | perf(store): skip scanning window selections on tab activation |
| 92146a2a4 | +33 | docs(app): record cross-space recovery and activation measurements |
| 47a8a5c54 | +64 | test(app): check preview lifetime across foreground and background changes |
| ff883eb4d | -25 | test(app): exercise preview cleanup in the browser walkthrough |
| cad5ea337 | -3 | fix(app): release unrelated live previews when changing the foreground tab |
| af0678fc3 | +15 | docs(app): record preview lifetime checks on foreground changes |
| b5dd1bac0 | +33 | test(app): check the requested URL after an immediate shutdown |
| 46ac14053 | -7 | test(app): exit the restored browser before the next response |
| 6017bb0ac | +67 | refactor(core): track the delivered history position before a load |
| 5577a7678 | -20 | fix(app): preserve the requested address on immediate shutdown |
| 16bf6146d | -2 | test(core): protect imported histories from obsolete bulk pruning |
| 360433dcf | -164 | fix(store): remove bulk history replacement and pruning from the old bridge |
| c496fdbc0 | +15 | test(store): reproduce a stale cache miss after history import |
| cb1f79f86 | -1 | fix(store): invalidate cached misses when importing tab histories |
| 4f8d607d5 | +28 | docs(app): record shutdown and history migration checks |
| a1a74f8d6 | +61 | test(ui): count hang timer callbacks in background tabs and inactive windows |
| ca5031e57 | -6 | fix(ui): stop the hang clock outside the active tab and focused window |
| 79563cb55 | +21 | docs(app): record inactive tab timer measurements |
| f4700be75 | +47 | test(app): check reopening a navigated tab after relaunch |
| 7fd17aed9 | -1 | test(app): run the closed tab scenario across processes |
| f9b3b8467 | +89 | feat(core): capture committed pages when recording closed tabs |
| e8a75036e | -1 | fix(app): restore closed tabs from the current space |
| c3325aaf1 | +27 | docs(app): record closed tab checks and window event limits |
| e16013b07 | +47 | test(app): check keyboard delivery across extension dismissal |
| ed0c73af5 | -5 | test(app): exercise keyboard focus for popups and panels |
| bcdf549c0 | -5 | test(app): signal readiness after installing the extension key handler |
| 74f5f3702 | -3 | fix(app): return keyboard focus to the underlying view on menu close |
| 34cc9ce58 | +25 | test(ui): check window control spacing with fullscreen events alone |
| 4b1eb710b | -1 | fix(ui): release the window control inset in fullscreen |
| d0803a6ec | +40 | docs(app): record window control geometry and keyboard coverage |
| 4bea455b3 | +50 | test(core): cover tab edge changes and address placement after restart |
| 337141264 | +45 | test(app): measure hosted page width across command bar layout changes |
| f3cd95c17 | -5 | test(app): exercise edge changes before zoom and suspension |
| c9db97754 | +54 | feat(core): resolve tab and address placement from validated settings |
| c660e2595 | -3 | fix(core): deliver layout changes and restore the chosen tab edge |
| 0e99ababe | +118 | test(ui): enumerate layout transitions and replay late or skipped updates |
| ec7f7fef3 | -3 | fix(ui): ignore outdated tab layout transition callbacks |
| 6fe7218bb | -1 | perf(ui): apply tab layout once even when animation completion fires |
| 9b1be2f86 | +54 | test(core): enumerate layout settings and check persisted choices |
| b7e4848c9 | -16 | test(core): replace the linear layout scenario with the transition matrix |
| 62cbf062d | +55 | docs(app): record layout state coverage and window gesture limits |
| 71070099a | +42 | test(ui): exercise pending and live previews when their owner disappears |
| f156f5bf2 | +59 | test(ui): count geometry reads and ownership transfers for one preview |
| 2252db17b | -6 | fix(ui): tie pending and open previews to their source element |
| 05441fb96 | -7 | perf(ui): measure a preview anchor once when the card appears |
| 74d990b96 | -5 | fix(ui): transfer the hover card without restarting the same preview |
| 7a9768c7b | +25 | test(ui): replay delayed pointer exits across preview sources |
| 807177e3d | +46 | test(ui): count Svelte effects during a cached preview refresh |
| 78209dc1f | -1 | fix(ui): ignore late pointer exits from obsolete preview owners |
| c7b6c2eae | +40 | docs(app): record preview lifetime regressions and effect counts |
| 9be9ea11e | +34 | test(ui): require one host copy request and preserve keyboard focus |
| 6b8acb96c | +71 | feat(app): read the live page address for location and clipboard actions |
| 3b4dc6e46 | -10 | fix(app): route Copy Page URL through Stitch from the toolbar, palette and menu |
| 63925cfe6 | +98 | test(app): share a selection workload and match the Chrome viewport |
| f2d65b659 | -2 | perf(app): compare selection callback latency in three alternating runs |
| 31a34baaf | +64 | docs(app): record paired Chrome measurements and clipboard coverage |
| 0a050b5bb | +41 | test(ui): reproduce a late tab click changing a different space |
| 4296d8c30 | -1 | fix(ui): reject stale and duplicate selections in the active space |
| edb052163 | -21 | perf(ui): invalidate only the sidebar of the selected space |
| 23fcc9dd7 | +27 | docs(app): record cross-space selection costs and effect counts |
| 4615f5dea | +45 | test(app): check zoom and frozen timers across window resizes |
| 47b76e260 | -13 | test(app): resize the live window while a zoomed tab is hidden |
| e82cae42f | -1 | test(app): check first keystroke without forcing extension focus |
| 177c62671 | -1 | fix(app): give a newly opened extension surface keyboard focus |
| 3df1df3f0 | +32 | docs(app): record loop timings, resize behavior and initial focus |
| aa04bd163 | +43 | test(ui): count process requests while idle, hidden and closed |
| 66912c6d1 | -8 | perf(ui): refresh process measurements on demand without polling |
| c251df41b | +38 | test(app): check the tab under Settings for closure and timer activity |
| 39f1692eb | -13 | test(app): exercise system screens from the real command bar |
| 0075535d3 | +33 | refactor(app): separate frontmost dismissal from explicit tab closure |
| dbc1b564e | -12 | fix(app): close the system screen before the tab underneath |
| 21ab6f98c | +69 | test(app): check Settings, Close Tab and Close Window in the menu data |
| faf57f550 | -16 | perf(app): freeze the covered tab until the system screen closes |
| 35923ef51 | +43 | docs(app): record covered page and process manager measurements |
| c788ca538 | +54 | test(app): check edited and covered tab addresses through Stitch input |
| 8305377a8 | -9 | test(app): share address editing across navigation and palette commands |
| 7e0a63fd5 | -1 | fix(app): select the current address edit on repeated Open Location |
| 0bd7f6953 | -1 | fix(app): read the selected address while its surface is frozen |
| 1e7c02ac5 | +18 | docs(app): record address and covered tab regressions |
| ba52685ea | -3 | perf(ui): skip duplicate selection effects on sidebar confirmation |
| 0a974f071 | -39 | fix(ui): resolve command bar icons from the live site cache |
| 72ed24eca | -1 | test(app): report page edits independently of animation frames |
| a66f22aa9 | +49 | docs(app): record selection measurements and keyboard test limits |
| 1252b0826 | -1 | build(deps): pin Stitch with native accessibility for mounted UI pages |
| ca15e4ec4 | -1 | fix(build): isolate Stitch helper IPC fingerprints by revision |
| c8d428c8c | +111 | test(app): sample the composited window after sidebar clicks |
| a62efa9d5 | -7 | test(app): expose composited tab measurements through app-rs |
| e2f003a45 | +79 | docs(app): record tab replacement flash and helper build regression |
| c8a0e6499 | +18 | test(app): check bookmark URL and title after a redirect before shutdown |
| 43fc78b18 | +32 | refactor(core): share committed page metadata across tab actions |
| 7ecde56bf | -2 | fix(app): bookmark the committed destination after a redirect |
| a893df7d5 | +20 | test(app): check the background destination before relaunch |
| 70d5d6b77 | -5 | fix(core): checkpoint the outgoing page in the selection transaction |
| 05bf82f5d | +82 | docs(app): record navigation checkpoints and Stitch slot comparisons |
| 531ea8bd5 | -2 | docs(app): record persistent surface and focus measurements |
| f3f04b8f3 | -2 | docs(app): record surface placement, pointer routing and idle checks |
| d0e337386 | -1 | docs(app): record surface order and window transfer checks |
| 308150bd7 | -9 | docs(app): record binding ownership, focus and context teardown checks |
| 80e726e26 | -7 | docs(app): record native window control placement checks |
| fe2eafdd4 | -6 | docs(app): record indexed replacement costs and idle attribution |
| fa6913287 | -3 | docs(app): record detach order, pointer exit and interleaved measurements |
| 356c2f48f | -1 | docs(app): record stationary hover and overlay checks |
| 9346a3187 | -8 | docs(app): record focus transfer, remount checks and comparison runs |
| 825f42b99 | -4 | docs(app): record embedded accessibility and startup race checks |
| aab96142e | -2 | docs(app): record frozen release, idle attribution and main integration checks |
| c6a4e3724 | -3 | test(app): close Peek during promotion under a system screen |
| 00c9ac958 | -1 | fix(app): preserve a promoted Peek while leaving a system screen |
| 2fad88c75 | -1 | test(app): resize the window as site zoom changes before relaunch |
| dd9bdf9d1 | -11 | fix(tests): verify the requested zoom instead of a transient width |
| 75a855f5a | -1 | docs(app): record hover exit and window freeze checks for hidden slots |
| 4eed25b80 | -1 | docs(app): record focus routing and script-only draw regressions |
| a619c69d1 | -1133 | refactor(core): retire the Swift tab eviction plans and keep protection inspection |
| cb1b48c58 | -1 | docs(app): record Linux type check and Settings timeout |
| 150f78b2c | -10 | test(chrome): check address selection before the next animation frame |
| 80dddb889 | -5 | fix(chrome): select the address when the command bar mounts |
| 261b6515c | -2 | test(app): submit palette commands without a fixed pause |
| 1b01bd822 | -4 | test(app): close a previewed favorite without leaving Settings |
| 12bcfe97a | -5 | fix(app): keep Settings open when closing a previewed background tab |
| 27cb6e7a8 | -2 | docs(app): compare tab presentation and CPU with the pinned engine |
| 8e5a152e9 | -1 | docs(app): record focus cost and last-frame delivery checks |
| 6474a3740 | -3 | build(stitch): pin hosted surfaces and native window controls |
| 89ef480c5 | -3 | test(app): check focus at click and the first edit in Peek and tabs |
| 2ae01a22c | -1 | feat(app): align native window controls with the active header |
| 343c8a811 | -2 | docs(app): record published surface and tab lifecycle checks |
| d473ce4d9 | -2 | test(app): check preview disposal when removing a closed favorite |
| 9627ae328 | -7 | fix(app): release the preview when a closed favorite leaves the store |
| f5a4de751 | -10 | docs(app): compare published builds and record Linux type checking |
| c241f208e | -2 | build(stitch): pin reentrant UI message delivery |
| 58de697bf | -6 | refactor(app): dispatch borrowed chrome commands with typed page handles |
| e4e6b9d21 | -2 | docs(app): record message delivery and idle measurements |
| e1b60ad68 | -5 | build(stitch): pin indexed native attachments and display links |
| 59906150d | -6 | test(app): check document visibility alongside captured tab pixels |
| f207be652 | -3 | fix(app): launch graphical tests and measurements as accessories |
| 6c9856d50 | -15 | test(app): check animation and typing after window and tab restoration |
| 2e7b3b48b | -4 | test(app): require site storage and persistent cookies after relaunch |
| 7d5149dd9 | -1 | build(stitch): pin window profile key support |
| fd4f4e282 | -1 | fix(app): restore persistent cookies and site storage across launches |
| 2834803ce | -2 | build(stitch): retain frozen tab frames at their slot size |
| 617fb4457 | -1 | build(stitch): pin window event delivery and profile write synchronization |
| 0fc445942 | -9 | fix(app): drain test profile writes before relaunch and cleanup |
| 48b2a2a17 | -2 | test(app): check chrome visibility alongside tab pixels and animation |
| b6c4bca13 | -41 | test(core): check tab membership directly and reject redundant notifications |
| 7495ddb0b | -34 | refactor(core): drop duplicate tab membership notifications |
| 81e68c8b7 | -9 | build(stitch): pin indexed keyboard focus transfers |
| 39f2a353f | -7 | build(stitch): pin targeted pointer focus transfers |
| 0fdbeca1a | -4 | build(stitch): pin indexed gesture routing |
| 12b9d5672 | -7 | build(stitch): pin surface routing and migrate URL copies to clipboard items |
| c959d24d7 | -5 | build(stitch): pin painted slot geometry reuse |
| 4a0cc6e11 | -7 | test(app): add a windowless Rust check for local development |
| 1e5c5cce3 | -5 | build(stitch): pin offscreen window support |
| 52eb9e5d5 | -9 | fix(app): wait for chrome readiness in the offscreen browser test |
| 28677ad67 | -1 | build(stitch): pin hidden surface wake suppression |
