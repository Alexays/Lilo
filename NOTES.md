# Rust window

Base 3ae68da21 on feat/lilo-app. Stitch dc69e93a74 is on origin/main. No local override.
Use CARGO_TARGET_DIR=/Volumes/PSSD/lilo-build/target-lilo-app and CARGO_BUILD_JOBS=4.
Run `make core-test` in a graphical session, then `make app-rs`. LILO_PROFILE overrides ~/.lilo.
The UI bundle comes from build/chrome-ui. The helpers and SDK must use the same revision and ICU data.

With a shared CARGO_TARGET_DIR the former debug helper build reused the
39a3b1ec33 stitch-ipc build-script output after updating to dc69e93a74.
Both make core-test and make app-rs failed on the first loading tab with
"stale helper program (build hash differs)". The host and helper build files
contained different values. Helpers now build under helpers-$(STITCH_COMMIT)
in the target directory (3.7 GiB here). The host and helper fingerprints
matched after the change. The old cache is untouched. Use the same Make
targets, which pass the matching helper directory to tests and the binary.

## Ownership

Lilo owns the active tab and the persisted tree. The chrome owns the layout and the frame color.
Stitch owns clipping, stacking, hit testing, pointer capture and focus traversal.
The UI page is mounted once. A named surface takes the selected view handle directly.
Background tabs are lazy. A hosted view starts with a frozen fallback. Stitch controls visibility
while embedded. Detaching a mounted view restores the fallback. Re-selecting reuses its handle.
The shell does not poll. Tab activation and persistence can still touch history and sidebar data.
The registry is single-window. The web profile is ephemeral. The tab model, space material,
settings and sidebar state survive reopen. Resize writes only the final changed width.
The page, hover preview and Peek dialog all use Surface::replace. Unchanged handles are
a no-op. A warm tab does not need new geometry to look up its view. Only creation reads window geometry. Stitch owns the final embedded bounds. A closed favorite loads on demand. Opening
it promotes the same view. A later preview dismissal must not detach the promoted view.
The UI no longer sends hit rectangles or polls for snapshots. Ordinary snapshot delivery
and pointer transitions over live previews still need end-to-end coverage.
The Swift C interface was removed. The old Swift target has not been migrated and cannot link against it.

## Tab layout state coverage

The header hold gesture, layout picker and command bar all post setSetting.
Before c660e2595 the core stored the value without answering or including it
in initialState. Changing an edge now returns one tabLayoutChanged if the
effective pair changed. Choosing the current default explicitly stores that
choice without repainting. This matters when the next edge has a different default.

- make core-test exercises 16 starting preferences (four edges and an implicit
  or explicit tabs/page/hidden address). tests/layout/transitions.rs sends
  nine commands per start, including duplicate and invalid writes. It checks
  both the reply and the stored values and reopens the store for each start.
- make ui-test runs layoutStates.test.ts. The 192 combinations are four edges,
  three address choices and four booleans (sidebar, rail, toolbar and fullscreen).
  It checks each bootstrap and 1,728 directed single-field changes against the
  expected DOM attributes, visibility and layout preferences.
- For each edge, request another, then any final edge. Execute pending callbacks
  newest first. The first failing trace was left → right → left ending on right.
  All 48 sequences now retain the final choice. The completion fallback used to
  write tabPosition twice. A separate counter expects one write for both an
  ordinary transition and one whose update was skipped.
- The graphical test types :tabs top and :tabs left into the real command bar.
  It requires the page to expand by over 150 CSS pixels, return to its original
  width and keep its Stitch handle. This exercises the full route through the
  Rust handler and Svelte without sending surface rectangles from Lilo.

This covers a bounded model. Store checks do not prove every rendered state.
Next exercise input sequences spanning hover, replacement, focus and close.
Record the starting state, actions and completion order on failure. Replay the
shortest failing sequence in the graphical test before changing the host.

## Sidebar state

The Rust window reads tabs directly on startup and on a space change. The old
profile message actions tabs.initialState, tabs.state and tabs.runtime.get are
gone. No second runtime object from the caller is merged into a tab. Both paths
share the same serializer and write tabs in tree order during the walk. The
500-tab example now restores a real window selection before exercising changes,
so timings are not directly comparable with older versions of that example.

The runtime handler used to recreate a closed tab's overlay and send the same
patch to windows on unrelated spaces. Both failures were reproduced in unit
tests before the fixes. Updates now check the open node under the tab lock.
A hidden space keeps the new values without serializing a patch. Its next
snapshot includes those values. This covers core routing only, not host delivery
of asynchronous Stitch events.

### Optimistic selection across spaces

At 31a34baaf a stale click selected a tab in the previous space. After guarding
the active space and suppressing duplicate commands, spaceEffects still counted
two executions of the untouched space's effect including its initial read.
With SvelteMap that count is one. The active space runs once initially and once
for the new selection. The two clicks on the same tab and a stale click produce
one switchTab command in total. A closed favorite still needs its host command.

Installed Chrome, Vite, isolated copies of the old and new sidebar modules,
target space last, two alternating open tabs, 5,000 calls per sample, one
warmup pair then three interleaved pairs. Mean microseconds per optimistic
selection in each run, with no mounted subscribers, host dispatch or rendering.

| Spaces | 31a34baaf | edb052163 | Median |
| --- | --- | --- | --- |
| 1 | 0.78, 0.66, 0.66 | 1.20, 0.58, 0.56 | 0.66 → 0.58 |
| 20 | 0.98, 0.94, 1.02 | 0.58, 0.58, 0.56 | 0.98 → 0.58 |
| 100 | 2.48, 2.44, 2.50 | 0.56, 0.56, 0.56 | 2.48 → 0.56 |

## Regular spaces

The window shows one regular space in the default profile. Its last selection lives
in settings and each space keeps its own selected tab in the tab store. Restore
publishes the sorted regular spaces and loads only the selected page. A private or
missing saved ID falls back to the first regular space. A request to create a private
space, create another profile or use a different profile is ignored until the host
can isolate those sessions. Do not silently use the ordinary profile for them.

A switch replaces the page in the existing slot. An acknowledgement includes the
pager token even when the requested space was already selected. Late switch and
close commands for a tab in another space cannot select or destroy its view.
Before wiring this up, the graphical test failed immediately after createSpace
because the previous tab was still mounted. The test drives space commands through
the host. It does not automate the editor or swipe gestures.

## Hover preview lifetime

### Trigger ownership and effect counts

A row, tile or strip pill owns the hover by DOM identity. Its removal clears
only its own pending or open card. Leaving a previous row after another has
taken over does nothing. Moving between two representations of the same tab,
URL and preview mode preserves the timer or live surface and updates its anchor.
The selected preview ID is derived from the card. Only a card with something
to show reads geometry. A refresh on the same trigger reuses the anchor.

The nine Playwright removal paths combine three triggers with cancellation
before the delay, after opening, and after another row takes over. Four failed
before the fix under the paused clock. The strip could open a removed tab or
keep its card. A removed row or bookmark could cancel the next hover. Two
separate late-leave cases failed on the sidebar and strip before the guard.

A clock-controlled store test sweeps 0, 519 and 520 ms on either side of a
same-tab transfer. A visible transfer used to send two show/hide pairs and
now sends one. The anchor counter on first display, cached display and refresh
went from three reads to two. An abandoned hover and a pending request with
no image each read zero. In Chrome, a Svelte effect observing the image ran
five times including initialization, while the ID subscriber ran four times.
The latter did not run on the refreshed image. These counts describe the
preview store and its consumers, not all browser layout or CPU work.

At 78209dc1f make ui-lint ui-test passed with 703 tests and no diagnostics.
The 27 targeted Playwright cases and the separate effect test passed using
installed Chrome. The fake host and synthetic mouse events check UI ordering,
not native pointer crossings. make core-test passed with the rebuilt chrome,
Clippy, 133 Rust tests and the graphical browser scenario. The five production
UI files shrank by 23 lines relative to 62cbf062d.

The live registry maps a tab ID to a Stitch handle and the pre-load position described below. The former
Swift notification kept an optional view and a second URL per entry. Sidebar
snapshots use the tab URL if the view state cannot be read. The registry borrow
ends before querying Stitch. A real failure reported by Stitch still carries
its own URL and error.

The graphical test reproduced a closed favorite retaining its helper view
after hideTabGlance. A dismissed or replaced preview now releases the handle
when the tab is closed. An open tab stays in the registry. Selecting the preview
transfers its handle to the page and clears preview ownership. A late hide
cannot destroy it. Shutdown skips history writes for closed favorites even
if the card is still showing. No timer or list walk is involved. Repeated
hover of a closed favorite may require a new load each time.

The test checks registry membership and calls ViewHandle::state on the old
handle after dismissal, promotion and close. These are chrome commands.
They verify view lifetime, not physical pointer movement between renderers.
No measurement of process exit or memory reclaimed follows from handle
invalidation. Stitch main fb490fb735 still has the same embed and input
interface as the pinned SDK. At 8db39e732 make core-test passed and a fresh
make app-rs profile opened a visible 1280 × 800 window.

### Foreground changes while previewing

Creating a foreground tab left the temporary page of a closed favorite alive.
The browser test failed on the old handle's state after creation. Host::show
now ends the live preview on foreground changes, transferring the matching
view or detaching an unrelated one. Closing a background tab skips show unless
that tab is the preview. The test checks the registry and Stitch handle after
creation, selection, redundant selection, an unrelated close and promotion.
This checks command ordering independently of a mouseleave from the chrome.
The full make core-test passed. It does not measure renderer wakeups.

### Preview activation and focus

The old Rust integration test selected the preview before hiding it. Actual
clicks on the card's Open button and the pinned row sent hideTabGlance first,
destroying a closed favorite's temporary view. The tile and top strip left the
card up pending host confirmation. All four failed the UI handoff test. Shared
activation now clears the card locally and sends only switchTab for a matching
preview. Switching elsewhere still dismisses the unrelated preview.

Both pending and visible previews survived window focus loss in strip layouts
with no sidebar. The app now owns preview dismissal. Only hovered rows and
tiles subscribe to local hover cleanup. A DOM blur leaves the card alone when
the embedded page takes keyboard focus. After both fixes make ui-lint ui-test
passed with 698 tests, plus 63 Playwright cases in installed Chrome and make
core-test with the rebuilt UI. The UI tests inspect host commands. The Rust
test checks handle identity separately.

### Keyboard focus on the live card

Moving the pointer away destroyed the focused Open button after the 250 ms grace
period. Pointer presence and focus now hold the card independently. The card no
longer handles every pointer move outside a resize. The regression test moves
away, waits 500 ms, tabs from Open to Close and then out, and checks for one hide.
All 13 preview cases passed in installed Chrome with the fake host, along with
698 UI tests, UI lint and make core-test. This tests focus within the chrome.
A physical crossing into another renderer still needs the SDK work listed below.

### Stationary hover

The Svelte sidebar and address details used to ask the host for tab memory
immediately and again after 2, 4 and 8 seconds of backoff. The Rust host
did not implement that request. The UI now consumes tabMemoryUpdated and
processSnapshotUpdated only. A host without readings leaves the label empty.
In tabPreview.spec.ts, 16 seconds of virtual time with the pointer on one
row produced four getTabMemory messages before the fix and zero after it.
A pushed 42 MB sample is still shown. The six preview tests ran in installed
Chrome with a fake host. This counts messages and does not measure native CPU.

## System screens and covered pages

The Settings menu uses the SDK's standard action. The existing pageShellChanged
message covers Settings, History, Downloads, Process Manager and Diagnostics.
The host unembeds the active page while a screen covers it. Its frozen fallback
keeps the handle in the session registry. Closing the screen binds the current
selection, including a foreground tab requested while the screen was open.
The menu Close Tab dismisses the extension surface, Peek or the system screen
first. An explicit close with a tab ID still targets the specified tab.

The graphical test types :settings in the command bar. The first run closed
the underlying tab. After fixing close order, a 30 ms page timer advanced
from 98 to 114 in a 500 ms interval. With detachment the change is zero.
Closing restores the same handle and its timer resumes. Opening a new tab
over Settings then reselecting the original also preserves that handle.
This exercises the menu command and checks bindings separately. No physical
shortcut or compositor frame count is inferred.

Process Manager uses the host's push events while open. It requests a sample
on visible open, on return to visibility and on Refresh. In installed Chrome
with a fake host, 12 seconds of virtual time without an answer produced seven
requests before and one after. A pushed sample updated the table with no more
requests over the next 12 seconds. The Rust host has no process sample source
at the pinned SDK revision. Its process table still lacks readings.

## Peek

The command bar’s peekURL opens a temporary hosted page without changing the active tab.
The regular UI dialog owns its named surface, title, focus traversal and translated controls.
Promoting it attaches the existing handle to a new tab before embedding it under page.
Stitch transfers the binding. A trailing closePeek cannot destroy the promoted page.
Close Tab dismisses the extension surface, then Peek, before closing tabs. Peek is destroyed on dismissal
or shutdown. Link interception in hosted documents remains separate work.

## Extensions and network

ProfileOptions.remote enables public navigation. LILO_TEST_REMOTE=1 make core-test exercises
HTTPS against example.com. It failed with NetworkAccessDenied before the change.
Unpacked MV3 popups and side panels use the same temporary view path as Peek. Select a trusted
directory through the SDK picker. Only IDs cross the chrome boundary on open. CSS reserves room
only for a panel. A popup reads its anchor once, with no tracking while closed.
This session-only prototype accepts no requested permissions except sidePanel. Site access
is applied after loading. The manifest check is not a sandbox for untrusted or changing directories.
Stitch needs atomic load-time restrictions, submission results per ID and a window-loop
callback for completions. Today the toolbar entry is provisional until the next command drains
the channel. An early click can need a retry. A rejected second submission without a completion
can stall later loads. Live extension calls, badge changes and action overrides remain unsupported.

## History commands

The browser test first failed after relaunch with "history command did not open a tab".
It now exercises Back and Forward destinations in foreground tabs, the forward boundary,
the source view and position after closing a copy, and a background copy saved to disk.
The test sends commands directly. Menu tests check nearest-first offsets, repeated titles,
empty titles and boundaries. A selection is discarded if the view or its history changed
while the menu was open. Native menu selection and the timing of the chrome's enabled
buttons still need verification with real pointer input.

## Copy Page URL

Open Location and Copy Page URL read the mounted view first, falling back to
the selected handle in the page registry while Settings covers it. Reading
the address leaves the page detached. The graphical test submits the same
URL and checks that the original handle returns. It also checks the first
blank tab and repeating Open Location mid-edit. The latter must select the
current text via toggleCommandBar. Reopening the bar reset the draft.
Verified at 0bd7f6953 with make core-test including formatting, Clippy with
warnings denied, 136 Rust tests and the graphical browser journey.

All three toolbar cases failed before the fix. Click, Enter and Space now send
one empty copyPageURL command and wait for urlCopied or urlCopyFailed.
The UI test blocks and counts direct writes and checks keyboard focus.
The palette, File menu and Shift+Cmd+C use the same host action. The host
reads the selected page's current URL, so a redirected URL need not round-trip
through the sidebar. A Peek does not replace the main page for this command.
Blank, missing or non-web pages leave the clipboard untouched.

The Rust tests inject a writer to exercise failure, query strings and fragments.
The graphical history test checks the live URL after a redirect and relaunch.
These checks do not exercise the system clipboard or physical menu shortcut.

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

A bookmark after an HTTP redirect used the requested /go URL instead of /final.
Leaving a page after navigation outside the chrome left /entry in the tab log
instead of /destination. Both regressions were reproduced with a local server.
The graphical journey drains the writer and reopens the store while the browser
is running, checking URL and title. It selects the same live handle again and
navigates back to /entry before close to test reopening independently.

Bookmark, foreground tab creation, tab selection, reopening and space changes
read the delivered history entry in the existing tab transaction. A pending
navigation keeps its requested address. A repeated selection does no work.
This does not refresh the chrome while the user stays on the page. A window
loop callback for committed metadata is still needed in Stitch.

Three interleaved pairs on the same host, core-test, 60 warm switches per run.
Before (7ecde56bf) 569.708, 552.875, 549.833 µs. After (70d5d6b77) 557.375,
609.042, 541.875 µs. Median command time 552.875 → 557.375 µs. Each selection
checks both ID and handle. The machine was shared. No speed claim or estimate
of the cost to present the new page follows from these timings.

## Session restoration

The window shutdown hook and Browser drop share an idempotent shutdown. Before destroying
the loaded views, one tab transaction saves the current committed HTTP(S) or blank URL and
title. History with multiple entries uses ViewHandle::save_history and ViewConfig::session_state.
Each first mount reads only its own file. Invalid history falls back to the stored URL. The
store remembers the digest of each history read so unchanged data is never rewritten. Cold
tabs are not enumerated or deleted at shutdown. Explicit close removes that tab’s saved history.

This is a clean shutdown checkpoint. The SDK offers an mpsc receiver for owned view events
but no window-loop subscription at this revision. A crash can lose in-page navigations since
the last checkpoint. Live title, redirect and back/forward changes still need a push callback.
An immediate shutdown used to write the previous committed URL over an address
that the user had just submitted. The browser test now issues a navigation to a
loopback listener that never replies and exits the child without pumping events.
The parent reopens the store and checks the requested address. A load records
the delivered navigation start, history index and count before submitting the
command. While those values are unchanged, the previous state cannot supersede
the new request. No URL copy, retained page snapshot or timer is involved.
This is a heuristic until Stitch exposes a navigation ID. Rapid successive
requests and an explicit cancellation can still make a delivered state ambiguous.

The Rust host updates one opaque history at a time. Removed Core::put_states,
states.retain and the bulk directory load, replace and prune APIs. A missing
space list in that obsolete Core action deleted every saved history in a test.
It was inaccessible through the Rust UI allowlist. The migration test imports
SQLite blobs through legacy.moveIn and checks that existing spaces win.
A separate store regression covers a miss cached before import. Previously an
explicit close skipped the file because the cache still said it was absent.
Each imported tab now invalidates its own cache entry. The full make core-test
passed at cb1f79f86, including the browser relaunch and migration regressions.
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

The graphical test first reproduced a stale width on returning to a frozen
document, then a settings reset that had no effect. It now checks both
documents at two zoom levels, closes the second, checks the first and resets
it from Settings. The relaunch test saves a bookmarked metrics page behind the
selected tab. In a new process it validates the selected ID, redirect and
history, checks the background ID has no view, selects it, compares its CSS
viewport width with the saved zoom and resets to the original width. A core
test covers host labels, nearest overrides and the private lookup fallback.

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
The switcher, archive protection and lifecycle decisions now follow the same order. The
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

Truncating the last byte of the activation following a move restored tab 11 in
both spaces. Replay now applies the same space and open-tab check to explicit
window selections and history. The test reads the restored selection before
any later edit can repair it.

An activation alone cannot invalidate another window's selection. Only a tree
or tab change triggers reselection at the end of a batch. Closing a pinned tab
still moves both windows showing it and preserves a third window's explicit
empty selection. Log compaction remains possible for durable spaces.
The full make core-test passed, including the graphical browser and both new store tests.

Store microbenchmark against 460d10fe1, same machine and core-test profile.
One window with a saved selection in each private space, two tabs per space.
Increase the space count in one store, alternating the two tabs in space 1
for 40,000 activate + finish pairs at each size. Each cell lists the mean ns
per pair from three interleaved before/after runs. No UI, rendering or disk I/O.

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

The last standalone lifecycle JSON adapter is gone. The capture-grace check now
exercises tabs.runtime and tabs.lifecycle with real store entries and asserts which
engine gets discarded before and after the grace period.

Cross-target checks used the locked core-test profile from macOS, Zig wrappers and
DOCS_RS for V8, with a fontconfig metadata stub for Linux. They check Rust types only.
At 39a3b1ec33 the window backend outside macOS returns Unsupported in window/stub.rs.
Linux x86_64 also fails in stitch-embed/src/hosted.rs. The drain of self.asked at 8498
holds a mutable borrow across self.fail at 8505 and 8520 (E0499). The FnMut callback at
11213 moves shares (E0507). Drain into a local and reborrow shares on each invocation.

Windows x86_64 MSVC stops in stitch-js (23 diagnostics) and stitch-webapi.
runtime.rs:572–605 uses std::os::fd and Unix mmap flags. engine.rs:759 has V8
callback scope errors. stream.rs:311–608 lacks the C++ streaming and allocation
functions on that target. subtle.rs:792 passes an i64 to X509_gmtime_adj where
the target requires i32. Confirm V8 integration again in a native build.
Neither target check reached the app binary.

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

The browser test once missed an edit after extension dismissal, then passed
in isolation unchanged. The fixture now reports input immediately instead
of waiting for a later animation frame. Keep checking both popup and panel
first-key routing. The cause of the intermittent failure is unconfirmed.
Final make core-test passed (136 tests plus the graphical journey, Clippy
and formatting). UI lint and 703 tests passed. Of 65 Playwright checks, 64
passed initially and the favicon case passed on targeted rerun after fixing it.

## Composited tab switches

Run `make app-rs LILO_MEASURE=present` with a graphical session. A fresh
profile uses the default left sidebar. Two local pages are solid red and
blue. The SDK injects a mouse down/up at (115,96) or (115,130) in points.
Every click must select the expected tab and reuse its original handle.
After a single capture, the loop allows 300 ms for the UI to settle before
checking state. The unmeasured initial capture must show blue. Every 100 ms
sample must show the expected page. Shorter deadlines report transitions.

Each sample line gives target color, requested delay in ms, actual time from
click dispatch to capture start in µs, capture duration in µs, and observed
color. The capture includes the window compositor and PNG encoding. Decode
after timing with a separate non-scripted Stitch page. Five points inside
the document must agree. Chrome means all five match the empty sidebar
background, other means neither a known page nor that background.
One snapshot per click avoids repeated encoding during the transition.
No screenshots persist after a successful run. These are observations at
different deadlines, not timestamps of physical display or OS input.

At a62efa9d5 make core-test passed (formatting, Clippy with warnings denied,
136 Rust tests and the graphical journey). A fresh make app-rs session
opened a visible 1280 × 800 window.

With Stitch dc69e93a74, three runs on the same machine with a 1280 × 800 window
at 2x, six switches per deadline per run, alternating directions. Each
cell gives new page / previous page / chrome background. The final column
is the median of the three median capture start times. Click dispatch is
synchronous and can overrun a requested deadline. Do not rank individual
observations solely by requested delay.

| Requested | Run 1 | Run 2 | Run 3 | Actual start |
| --- | --- | --- | --- | --- |
| 0 ms | 0/6/0 | 0/6/0 | 0/6/0 | 16.55 ms |
| 8 ms | 0/6/0 | 0/6/0 | 0/6/0 | 10.49 ms |
| 16 ms | 4/0/2 | 3/0/3 | 2/0/4 | 25.58 ms |
| 32 ms | 6/0/0 | 6/0/0 | 6/0/0 | 46.30 ms |
| 100 ms | 6/0/0 | 6/0/0 | 6/0/0 | 111.08 ms |

All 90 selections reused the correct handle. Nine snapshots showed the
chrome background. Median capture costs were 28.35, 27.86 and 27.85 ms.
These samples do not bound the duration of a blank frame or estimate its
frequency in normal use. Window::capture does not expose a presentation time.
A separate confirmation at a62efa9d5 saw three background captures in
30 clicks and correct pages on all 32 and 100 ms requests.

### Engine experiment on fix/embed-slot-swap

Isolated Stitch worktree on the same volume at wt-stitch-slot, based on
dc69e93a74. No changes to the Lilo dependency pin. Rebuilt only stitch-embed
from local sources in a scratch Cargo workspace and retained the same Git
revision for the other crates and the same helpers. Compare 70d5d6b77 with
the pin against the same app with Stitch 023a087f10. Three interleaved pairs
of 30 clicks per version, core-test. One minute load averages 26.09–29.84.
The results describe these captures on a shared machine.

| Requested | Pin new / previous / background | Engine change | Start pin → change |
| --- | --- | --- | --- |
| 0 ms | 0 / 18 / 0 | 0 / 18 / 0 | 17.34 → 19.37 ms |
| 8 ms | 0 / 18 / 0 | 0 / 18 / 0 | 10.01 → 11.04 ms |
| 16 ms | 7 / 0 / 11 | 12 / 0 / 6 | 24.46 → 25.98 ms |
| 32 ms | 18 / 0 / 0 | 18 / 0 / 0 | 46.25 → 45.80 ms |
| 100 ms | 18 / 0 / 0 | 18 / 0 / 0 | 109.01 → 110.20 ms |

Background counts at the 16 ms request were 4, 4, 3 → 1, 3, 2. All six
remaining blank samples started at 16.08–16.21 ms. Actual start times differ.
This is insufficient to quantify a latency gain. A slot can be placed before
the interface draws again. The engine may still need to reclaim a volatile
surface and attach the layers on the presentation thread. Trace the time
from attachment through first content commit before claiming a seamless swap.
Never display an outgoing document under the incoming document's identity.

The local engine branch has five commits, all relative to dc69e93a74.

| Stitch | Lines | Change |
| --- | ---: | --- |
| d879cb76b5 | -3 | Check the kept surface before the next interface draw |
| 023a087f10 | -3 | Reuse a painted slot on replacement |
| b40f07b8ab | -2 | Check the first key after replacing a focused view |
| 17c57cae32 | -5 | Separate asynchronous surface recovery from synchronous placement |
| 0535e47f5e | -1 | Release stale input targets on replacement and removal |

The first geometry test also expected a non-null surface immediately. The
actual slot had the correct new handle but no pixels yet. The final test
requires synchronous placement, then the original frame without any further
interface paint, allowing the engine thread to reclaim volatile memory safely.
The keyboard test clicked the departing tab, replaced it and sent a key. The
interface title stayed empty instead of receiving “interface b”. The fix
clears the old pointer, press, wheel, focus and pending Tab traversal targets.
It does not synthesize pointer leave or retarget stationary hover.

The pinned build passed make core-test including formatting, Clippy, 136 tests
and the graphical journey. The journey also passed with the local engine at
023a087f10 and 0535e47f5e. The local Stitch embed module passed 31 tests,
with two manual benchmarks ignored. The surface test passed again after
simplifying its repeated resize. Targeted Clippy with warnings denied passed
for stitch-embed and its embed integration test. A fresh make app-rs launch
at the official pin opened a visible 1280 × 800 window. Both full validation gates
were not run. The measurements above precede the focus fix.

## Selection latency

Run `make app-rs-compare` with installed Chrome in a graphical session. For Lilo
alone use `make app-rs LILO_MEASURE=selection`. Each pair uses fresh profiles
and the same HTML over loopback. Chrome matches Lilo's reported inner dimensions
and device scale. The fixture moves one selection among 20 buttons, discards 10
warmups and records 60 synthetic clicks. The two output columns give nearest-rank
p50/p95 milliseconds from entering the click handler to each of two successive
requestAnimationFrame callbacks. It checks the final selection before reporting.
Read each column independently. The second includes the first.

Three initial runs reading the Lilo view state inside run_until gave second
callback medians of 11.2, 11.2, 11.2 ms against 4.5, 4.5, 4.8 ms in Chrome.
Removing those repeated reads gave 10.8, 11.4, 11.6 against 4.9, 4.9, 4.0.
The difference persists without state reads. The test loop still uses
WindowApp::run_until, which pumps events in slices up to 10 ms on this SDK.

Verified make app-rs-compare at f2d65b659, 1004 × 784 CSS px at 2x,
Chrome 159.0.8154.110. Values are p50/p95 in ms.

| Callback | Pair 1 | Pair 2 | Pair 3 | Median |
| --- | --- | --- | --- | --- |
| First, Lilo | 0.4/0.5 | 0.4/0.5 | 0.4/0.5 | 0.4/0.5 |
| First, Chrome | 0.2/0.3 | 0.2/0.3 | 0.2/0.2 | 0.2/0.3 |
| Second, Lilo | 11.8/15.1 | 11.2/15.1 | 11.9/15.4 | 11.8/15.1 |
| Second, Chrome | 4.4/8.8 | 4.5/8.3 | 4.5/8.3 | 4.5/8.3 |

This measures callback scheduling on a small page. It excludes physical input
delivery and does not observe presentation, dropped frames, energy, or how long
a real tab switch takes to appear. Lilo uses core-test with debug helpers,
Chrome is an installed release driven by Playwright. Check both release builds
and actual presentation before making product speed claims.

### Does the test loop delay the second callback?

At 23fcc9dd7 a temporary copy of the selection runner alternated run_until
and WindowApp::run three times on the same machine. The normal-loop branch
read the hosted view title once from a worker after 8.5 seconds and exited
the isolated test process. Both used the same page, 1004 × 784 at 2x.
First callback p50/p95 was 0.4/0.5 ms throughout. Second callback values in ms:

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

CPU and wake counters cover the process tree via proc_pid_rusage. Convert user + system ticks
to ns with mach_timebase_info (125/3 here, verified against process CPU time). Idle runs settle
for 2 s and sample 4 s of the regular event loop. Package and interrupt counters are distinct.
Interrupt wakes remain measurable. These counters do not attribute them to individual tabs. Each switch sample is the upper median
of 60 synchronous switch commands between two warm tabs, spaced 40 ms apart. Presentation is excluded.
Animation translates an 80 px square in requestAnimationFrame, updating the title every ten callbacks.
After warmup, sample CPU before releasing the driver and after 360 callbacks, before teardown.
The driver pumps run_until and reads the title. CPU includes this work. It excludes GPU time.
Callbacks do not guarantee distinct presented frames. The single-tab case never replaces a view.
The CPU ranges overlap. No animation speedup is established.

### Repeating the hosted view measurements

Use `make app-rs LILO_MEASURE=switch` to run the loopback example. Without
LILO_MEASURE it launches Lilo. The example uses its own temporary profile.
Use the same core-test profile, SDK, helper binaries, UI bundle and screen
for both variants. The driver validates the selected ID and original handle
after each timed switch. The output is the upper median of 60 switches in ns.

- `LILO_MEASURE=anim` waits for the title counter, prints ready and reads a
  line from stdin. Sample CPU before sending the line. On the anim line
  (elapsed microseconds and callback count), sample CPU again, then send
  a final line to release the driver. Divide the CPU delta by the reported
  count. This includes the test loop and excludes GPU and presentation time.
- `LILO_MEASURE=1` or `20` loads each tab before creating the next. After
  the start line the window uses the normal event loop. Sample the process
  tree outside Lilo and close the window when done. Count only PIDs present
  at both endpoints. Record any change of membership.

### Selection validation on the same machine

Three interleaved pairs per workload. The same 48f90ccf5 driver was built
against the previous and current Rust sources with the same production
bundle, before removing hover polling. Both versions already embed directly,
freeze hidden views and transfer focus. This measures the cost of the new
selection path. The earlier unembed versus direct replacement comparison
above answers a different question.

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

All animation samples counted 360 callbacks and four processes. Package idle
wakeups were zero for all idle samples. No process joined or left within an
individual sample. One-tab windows had three or four processes early and four
late. Twenty-tab windows had 22 or 23 early and 23 late. The test machine was
shared. A separate headless UI test ran during one single-tab launch.
Keep the spikes in the table. The timing ranges overlap, and these data show
neither a reliable speedup nor zero idle work. The selection change fixes stale
commands. The process counters cannot identify a particular renderer.

### Detached state and zoom

The old bind path sent a fresh ViewState on every replacement. That reset the page zoom
(913 CSS px became 1004 on return). The graphical test zooms a local page, switches away,
checks a 30 ms interval stays stopped for 1.3 s, switches back and checks both the resumed
counter and the zoomed width. The main tab separately exercises animation suspension.
A page released before it has an attachment may only get Hidden in embed.rs release.
The test covers a mounted view. A visibility guarantee for every backend still needs SDK support.

Same protocol as above, three A/B pairs with two core-test executables from the same checkout.
A uses the 9087c04d1 bind path, B the 896242247 path. Neither includes the later focus changes.
The benchmark creates tabs with URLs directly. The switch timer excludes presentation.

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

Switch time rose 3.4% with overlapping ranges. Idle process counts varied by one on two B
samples. The single animated tab never switches. Retain the change for zoom correctness
and the removal of one full state submission per replacement. No overall speedup established.

With focus transfer enabled, three fresh interleaved pairs against 9087c04d1 gave
494417, 483708, 486959 ns versus 546584, 582709, 579208 ns at f91d001a9.
Median switch cost rose from 486959 to 579208 ns (+19%). This comparison includes
both changes. The baseline fails keyboard delivery. No final idle or animation retest
after the focus changes.

### Indexed selection in the Svelte sidebar

A click, stale reply, confirmation and host selection previously read the ID of an
unrelated tab eleven times. The regression test now observes zero reads, checks
the view and record identities and covers closing, reopening and removing a tab.
The sidebar uses its existing tabsById index for activation and notification.
An activation alone allocates no tab, tree or folder maps and no pending field map.
Structural changes still rebuild the view. Finding a space on a click and replacing
the space record still depend on the number of spaces.

Store only, Vite SSR, one sidebar listener reading the selected tab, one space,
prebuilt operations, 5,000 warmups then 20,000 round-robin patches per size.
Three alternating pairs in one process, fresh store module graph per variant.
Numbers are mean ns per patch within each run. JIT variance is high, especially
for small lists. This excludes Rust, DOM updates and presentation.

| Tabs | Before | After | Median ns |
| ---: | --- | --- | --- |
| 20 | 786, 1869, 2743 | 668, 1020, 79 | 1869 → 668 |
| 500 | 9864, 7218, 8146 | 2789, 832, 234 | 8146 → 832 |
| 5000 | 71373, 69350, 68515 | 725, 98, 136 | 69350 → 136 |

Same-machine browser comparison, three interleaved pairs using the same Rust
driver, the production UI built at 4a2511bb8 and the indexed UI. Both include
explicit focus transfer. Same loopback, warmup and timing protocol as the first
embed experiment. The driver selects the bundle directory at startup. The
first trial using a meter without timebase conversion was discarded before
running this series. Values cover the process tree, including test overhead.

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

All three synchronous switch samples improved. This does not measure time to
presentation. Animation results overlap. Idle interrupt wake medians increased.
These short samples do not establish the source of the wakes or an idle saving.

### Startup versus settled idle at bae0f1934

The 2–6 s samples above include startup activity. To distinguish it from
recurring work, three fresh interleaved pairs loaded 1 and 20 static loopback
tabs in the same driver. Start the regular event loop 650 ms after the last
load. Sample each PID at 4, 16 and 28 s. Count user + system CPU in ms and
interrupt wakeups **per 12 s interval**, not per second. Only count processes
present at both ends. With one tab a second helper appeared in the early
interval on all three runs. No processes joined or left in the late intervals.

| Tabs | Interval | Host CPU ms | Host interrupts | All helper CPU ms | Helper interrupts |
| --- | --- | --- | --- | --- | --- |
| 1 | 4–16 s | 3.1883, 3.0404, 2.8192 | 6, 5, 6 | 0.2557, 0.2486, 0.0312 | 2, 1, 2 |
| 1 | 16–28 s | 0.7284, 0.9003, 0.6973 | 0, 1, 1 | 0, 0, 0 | 0, 0, 0 |
| 20 | 4–16 s | 15.7303, 2.9368, 14.7821 | 6, 6, 9 | 1.8488, 2.9638, 2.4096 | 5, 8, 22 |
| 20 | 16–28 s | 0.8083, 0.7529, 17.5377 | 0, 0, 4 | 0, 0, 0.5828 | 0, 0, 0 |

In all late intervals the GPU reported zero CPU and interrupts. In the last
20-tab run one helper used CPU. The SDK cannot map a PID to a visible or hidden
view. All measured package idle wake counts were zero. These counters do not
prove that every hidden view stays asleep. The SDK can launch a spare helper
(stitch-embed/src/hosted.rs, warm), and stitch-helper/src/lib.rs, reducer_due
schedules collection 8 s after a visible page loads. Neither has been established
as the sole cause. Keep startup and steady-state samples separate.

## Hosted document names

Pin dc69e93a74 includes hosted view accessibility (655b937c5f), mounted
UI page accessibility (18a0edb3cb), and traversal of tables, grids and
outlines (dc69e93a74). All Cargo sources, root patches and helper builds
use the same revision. The old page accessibility C calls and their Swift
wrappers were removed upstream. Lilo's Rust host uses none of them. The
test process does not have system accessibility permission. No native
reader or combined tab subtree was verified here.

Chrome exposes a named document for a selected URL, live glance, Peek and
extension surface. A blank tab keeps the same slot without announcing an empty
document. Page layout uses the same content bounds as overlays. Stitch handles
sequential focus on trusted surfaces in stitch-webapi/src/focus.rs and hands
keys to the hosted view in stitch-embed/src/embed.rs, hand_over. Adding a
second keyboard handler for the selected tab would duplicate that route.

The engine maps the document role in stitch-engine/src/ax.rs. The SDK still
needs a Rust API to inspect the combined accessibility tree and verify that
the child document replaces the slot correctly with no duplicate announcement.
Check actual screen readers, focus traversal into and out of a hosted document
and removal of the hidden subtree before declaring accessibility complete.

## Unresponsive tab counters

A background hang only displays a static indicator. The active card now owns
one shared clock while the window has focus. Returning recomputes elapsed
time from the original start, including the Wait deadline. No inactive row
subscribes to elapsed seconds.

In installed Chrome, hangClock.spec.ts counted one-second callbacks under
Playwright virtual time. A background hang went from 5 to 0 in 5 seconds,
an unfocused window from 12 to 0 in 12 seconds and the remaining background
hang after recovery from 5 to 0 in 5 seconds. The selected row and card
shared two callbacks over two seconds. Selecting the background tab showed
24 s then 25 s. Switching away stopped the clock. Five browser cases, 698 UI
tests, UI lint and make core-test passed.

These are JS callbacks with a simulated host. The Rust host does not yet
push pageResponsivenessChanged. This does not measure renderer CPU or wakes.

## Address bar wakeups

At 5c5c82dbe three alternating 1 / 20 static tab pairs sampled the host, GPU and
helpers from 4 to 14 s after the start marker. Only processes present at both
ends contribute. One helper joined during the first 20-tab and third 1-tab interval.
Interrupt counts per interval in run order, using proc_pid_rusage fields 4 for
package idle and 5 for interrupts. Package idle counts were zero.

| Tabs | Host | Helpers | GPU process | Total CPU ms |
| --- | --- | --- | --- | --- |
| 1 | 4, 23, 27 | 2, 2, 2 | 1, 1, 1 | 5.03, 31.07, 33.54 |
| 20 | 166, 6, 25 | 8, 22, 5 | 0, 0, 0 | 134.79, 5.86, 47.69 |

The host accounts for most of the largest spike. These startup samples include
other machine activity and do not identify a view or prove a cause.

A separate controlled test found the URL loading bar woke every 400 ms even
when the window was unfocused. In installed Chrome with the Playwright clock,
three interleaved pairs replaced just URLDisplay and its progress helper.
The active tab was loading at 40%, then 95% after focus returned.
In every pair the callback count fell from 10 to 0 over 4 s unfocused and
from 13 to 0 over 5 s stalled. The display still advances when focused,
stops animating after the 30 s deadline, resumes on fresh progress and
disappears on completion. These are timer counts, not OS wakeups or a CPU gain
for static pages. The deadline is checked on refocus without a background timer.

## Glass design

Today Glass is a saved space preference with translucent controls on an opaque frame.
The UI temporarily resolves Glass to solid under increased contrast or reduced transparency.
Host events and the transparency media query now share one derived value for the frame
and floating panels. Clearing just one leaves the other active. Neither changes the saved
choice. Before the fix a host event left data-material at glass, and media alone left
overlay blur enabled. This does not blur the desktop.

Proposed SDK contract for actual glass. Keep the existing per-space material setting. A change requests a window backdrop once, including
when the editor preview is cancelled. Stitch resolves the request, updates the compositing layer
in place and reports the effective material to the UI. No theme color should cross that boundary.
Keep the page opaque. The frame gets one translucent tint only when a backdrop is available.
When the window becomes inactive, contrast increases or transparency is reduced, apply the
effective material without changing the saved preference or rebuilding the window.

Suggested API names, not present in the pin, are Window::set_backdrop(Backdrop::Glass),
Window::backdrop() and WindowEvent::BackdropChanged. Start opaque. Coalesce identical
requests and report only changes in the effective value. Keep the opaque theme as
the fallback until the compositor can present the new backdrop and translucent tint
together. A platform with no desktop blur can still support frosted panels above a tab.
Do not require an extension or a second window for this.

For overlays above content, reuse Stitch's backdrop-filter path. Check cross-surface sampling first.
stitch-render/src/layer.rs already tracks which backdrops read changed areas in backdrops_reading.
A separately promoted tab might be outside that input. Never flatten a scrolling page into the
chrome on every frame. Verify with a moving checkerboard, a stationary pointer and a blank idle
window. Compare the rendered result, damage and wake counts with the effect off and on.

## Window controls

On a fresh 1280 × 800 window with TitlebarStyle::Hidden, Window::capture
returned 2560 × 1600 pixels. The three native button centers were approximately
(16, 16), (39, 16), (62, 16) in points. The sidebar toggle was at (95, 22).
After a click at (95, 22) the sidebar hid and the native centers stayed put.
Sidebar.svelte reserves a 15 pt leading inset and a default 44 pt header.
For these 14 pt buttons the desired centers are (22, 22), (45, 22), (68, 22).
Use the header center instead of a fixed translation for the 52 pt row.
The native position remains unresolved.

The Rust host emits windowFullscreenChanged alone. The toggle stayed at x=81
instead of x=8 on entry. The UI now derives visibility from window mode unless
the host supplies an explicit value. With installed Chrome, 12 Playwright
cases passed across windowControls, fullscreen and narrowSidebar. The new
case checks entry, exit and explicit visibility. This tests UI spacing only.

## Stitch follow-up

- Eliminate the remaining blank frames in the present benchmark after
  applying the local slot change described above. At dc69e93a74 Embeds::embed clears lift, held and element.
  Window's embed immediately calls update_embeds, which sets unlisted
  groups to zero size and detaches the previous view before the next draw.
  Trace layer transactions to confirm causality. Preserve the existing
  slot geometry and switch atomically to the replacement layer. Freeze
  the old view immediately. Do not retain input or accessibility focus on
  it. Test that no background is exposed between two opaque ready pages,
  including when their dimensions differ and a rounded clip is present.

- Make focus_embedded(child, "") idempotent before the first embed. The
  pinned SDK returns Invalid when the embed registry is absent. Lilo skips
  this call on the initial empty tab where the UI already owns focus.

- Expose process snapshots in stitch-sdk with resident bytes, CPU sample
  interval and the hosted view IDs sharing each helper. Allow one-shot reads
  and change subscriptions with cancellation when the manager is dismissed.
  Lilo should never enumerate native processes or poll the host for changes.

- Trace the gap between consecutive callbacks in examples/pages/selection.html
  under normal WindowApp::run and the test loop. Record display-link tick,
  scheduled deadline, callback, submit and present for the hosted view.
  Expose these timestamps by view ID without enabling sampling in normal use.
  Check for missed deadlines before changing scheduling or wake frequency.

- Support starting a native window drag from the active pointer gesture and
  invoking the configured titlebar double-click action. At 39a3b1ec33 the
  window API exposes neither directly. MenuAction::Zoom exists as menu data.
  The Playwright header drag test checks startWindowDrag was posted only.
  Hold-to-move-tabs and dragging the native window are separate gestures.

- Expose native window control placement in logical points in WindowConfig
  and a runtime Window setter. Accept a leading inset and row center, preserve
  native spacing, resizing, accessibility and hit targets, and report actual
  occupied bounds and visibility. Reapply on fullscreen exit and scale changes.
  Skip unchanged requests. At 39a3b1ec33 and 9638d08e65 there is no placement
  API. Verify the centers above using capture, including after toggling the
  sidebar. Moving the UI page would also move the hosted tab and its hit area.


- Verify the combined tree under Window::embed_view. Stitch's attach tests cover
  mounted UI pages and attached views separately. Add a reader walking from a
  UI button into a hosted document, switching tabs, and checking that the old
  focused node disappears and the new subtree is announced only once.

- Expose a runtime window backdrop request and effective value, with change notification for reduced
  transparency, contrast or unavailable compositing. The pin only offers macOS Vibrancy at creation.
  Keep tint in CSS. Use native behind-window blur when available. For portable in-app glass, sample
  the already composed layers below a clipped overlay, in linear color, recomputing only damaged
  regions plus blur radius. Never read back the desktop. Use the opaque theme if unavailable.
  The effect must leave hit testing and the accessibility tree unchanged.
- Wire reduced transparency through to matchMedia. At 39a3b1ec33 stitch-style/src/media.rs
  returns 0.0 for Feature::ReducedTransparency. The current UI fallback can only react to
  changes the engine reports.
- At the official pin, Embeds::embed replaces the slot but does
  not call forget on the outgoing handle. route returns self.focused for keyboard input,
  and pointed changes on pointer input. Test replacement without pointer movement, including
  a pressed button and wheel momentum. Verify cancellation and hover after layout
  with 0535e47f5e, which clears stale targets.
  Lilo explicitly focuses the new active page, leaving untouched bindings alone.
  Support focus transfer in the embed operation so the SDK can apply both changes
  with one lifecycle update and no separate input processing pass.
- A click on a non-focusable body can generate extra Tab events. Inspect the zero-focus path
  in stitch-embed/src/window/macos.rs around 859 and the synthetic traversal at 1711.
  Distinguish pointer activation from keyboard traversal and test both directions.
- Keep the outer stitch-surface hovered while input goes to its hosted page.
  At 39a3b1ec33 stitch-embed/src/embed.rs route_input sends PointerLeave to
  the chrome. stitch-bindings/src/input.rs handles that event with the last
  chrome position and retargets to None. WindowEvent has no surface boundary
  event. The Rust host cannot emit the old tabGlancePointer notification.
  Crossing into the live page may therefore expire the 250 ms dismissal grace.
  Verify that entering a slot keeps the card alive while stationary, moving
  to another slot sends one leave, and replacement retargets a stationary
  pointer. Do not duplicate pointer moves into the chrome or poll rectangles.
- Add portable pointer move, drag, leave and keyboard traversal tests across a surface, including
  a stationary cursor when overlays appear or the active tab changes. Verify accessibility subtree
  attachment, focus return and hidden subtree removal with platform assistive technology.
- Expose hosted state updates on the window loop without polling a receiver. Deliver committed URLs,
  redirects, titles and navigation history as they change. Correlate load requests with
  commit and cancellation events using a navigation ID. Deliver UI messages produced during draw before sleeping.
  At 39a3b1ec33 call_global_str reaches call_on and the thread-local THREAD
  in stitch-embed/src/lib.rs. A receiver on another thread cannot dispatch to
  the UI that way. Checking the receiver from notify_messages on each frame
  would add polling and miss changes while the window sleeps.
- Index surface bindings by name and skip unchanged geometry/order. The SDK scans mounted slots.
  At the pin, update_embeds in stitch-embed/src/window/macos.rs copies the tab list,
  uses a fixed buffer for 16 visible embeds and runs linear membership tests. It skips
  unchanged frames and order but reapplies corner radius and masking on every update.
  Add a visibility-only API to freeze a detached view without supplying window dimensions.
  Expose per-view render, present and wake counters. End-to-end O(1) and frame CPU cost are unverified.

## Lilo follow-up

Finish space deletion, reordering, profile switching, persistent profile, permission and download handling, extension management,
localized menus and live session updates. Test non-macOS backends.

## Verification

- At faf57f550 make core-test passed with Clippy, 136 Rust tests and the
  graphical relaunch. UI lint, 703 UI tests and three targeted Playwright
  cases in installed Chrome passed for Process Manager.

- At 177c62671 make core-test passed with Clippy, 135 Rust tests and graphical
  relaunch. Removing the test's manual focus command first reproduced a lost
  keystroke. Opening either a popup or panel now sends the first key to the
  hosted document without editing the underlying tab. Close Tab returns focus.
  The test uses SDK input after the document has installed its handler.
- With a zoomed tab frozen, the test requests the same narrower window twice,
  verifies its timer stayed stopped, resumes the same handle, checks the new
  CSS width and restores the original window and zoomed width. Temporary
  tracing observed just two resize events, 1184 × 800 then 1280 × 800.
  No additional size cache is needed for this path.

- At edb052163 UI lint, 703 UI tests, 52 targeted Playwright cases in Chrome
  and make core-test passed, including Clippy and the graphical relaunch.

- After adding copy and selection, make core-test passed with Clippy, 135 Rust
  tests and graphical relaunch. UI lint and 703 UI tests passed, plus four
  targeted Playwright cases with installed Chrome. Full make validate was
  excluded because it regenerates extension outputs and builds the Swift app.

- make core-test passed with Clippy, 133 Rust tests and the graphical relaunch.
  make ui-lint ui-test passed with 701 tests. With installed Chrome, 53 of 54
  Playwright cases passed on the first run across tabPosition, fullscreen,
  windowControls and narrowSidebar. The Agents button click in narrowSidebar
  line 41 timed out after moving outside the viewport. It passed unchanged in
  isolation. The reason for the intermittent visibility change remains open.

- The extension keyboard test sets the title after installing the key handler.
  Before the fix a key reached the popup and the next key after close never
  reached the tab. The graphical test covers a popup and a side panel, checks
  isolation while focused, then dispatches the menu command and checks for
  exactly one new textarea edit. Explicit outside dismissal leaves focus to
  the click target. Physical menu shortcut routing remains untested.

- make core-test passed at e8a75036e, including Clippy with warnings denied
  and the graphical closed-tab regression across processes.

- With the snapshot adapters removed, make core-test passed, including Clippy
  with warnings denied, the graphical relaunch, 54 core and 70 store unit tests
  and six integration tests across core and store. The rebuilt tabs_bench example
  reopened a fresh store and listed all 500 tabs. This was a correctness check,
  not a measurement of restoring 500 renderers.

- After the progress change, make core-test passed with the rebuilt chrome.
  make ui-lint ui-test reported zero diagnostics and 698 passes. With installed
  Chrome, 13 of 14 targeted Playwright cases passed on the first run. The private
  profile switch failed twice because fakeHost nested extension rows under
  browserStateChanged. The protocol expects extensionsChanged. After fixing the
  simulator the same test passed in isolation with its original assertions.
  This checks UI event ordering only. Private profiles still require host support.

- With regular spaces, make app-rs opened a fresh 1280 × 800 window.
  The graphical executable passed across two processes, including restoration of
  the second space, history and zoom, then lazy loading of the original space.
  make core-test passed with Clippy and 53 core unit tests, including profile isolation guards, saved material
  and transition acknowledgements. Glass desktop blur remains a proposal.

- After removing the hover timer, make core-test passed and make app-rs
  opened a 1280 × 800 window with a new profile. After deleting an unused
  CSS selector, make ui-lint ui-test reported zero Svelte diagnostics and
  698 passing tests. The full Swift gate was not run.

- make core-test passed, including workspace Clippy with warnings denied, 52 core unit tests,
  five core integration tests, 70 store unit tests, one store integration test and the graphical browser executable.
  The latter enters a loopback URL character by character, clicks through the chrome, verifies
  address focus and Escape in a textarea, animation pause/resume, preview promotion and handle
  identity across two tabs, closes the other tab, drops the shell
  and starts another process to check the persisted ID, the final URL of a one-shot HTTP redirect,
  then back and forward navigation. The same test clicks in Peek over an active page, checks
  that animation starts there and continues on the same handle after promotion, then checks
  menu dismissal leaves the underlying tab intact. Tab commands use the same
  dispatcher as menus. Without explicit focus after address navigation the first click sometimes
  started the animation without allowing typing. After directly replacing the tab, a keyboard
  event also failed to reach the new page. The test now checks input before opening the address
  bar, isolation while editing it, Escape, the first key on the next tab without a click and
  continued editing after switching back. Both make core-test and the HTTPS run passed.
  System shortcuts, pointer motion and assistive technology remain untested.
- The graphical test loads two local MV3 fixtures, checks the hosted title and origin, closes each
  surface and checks the active tab handle. It rejects host permissions, activeTab and content scripts.
  Fourteen extension Playwright cases passed in installed Chrome, including panel layout and Escape.
- make app-rs launched with an isolated LILO_PROFILE. make ui-lint ui-test passed (698 tests).
  53 Chrome cases passed for named documents, tab positions, hover previews, Peek and extension
  surfaces. The name changes in place and the selected slot retains its bounds. These Playwright
  checks use a simulated host. Native input checks remain in the Rust graphical test.
  The indexed sidebar passed 42 Chrome cases covering the tab switcher, tree and tabs,
  including keyboard traversal and a stationary pointer inside the chrome. The production
  bundle from core-test matched the measured after bundle byte for byte.
  38 targeted Playwright tests passed with installed Chrome on port 5187, using a temporary
  config. Includes theme, editor, rail, preview and strip dismissal. A later run of eight
  preview and strip cases includes Peek actions and Shift+Tab routing. Escape was exercised
  in Chromium, not after giving keyboard focus to a hosted Stitch document. Eight theme and Glass cases passed in installed Chrome, including
  overlapping host events and emulated media preferences. The default headless shell timed out on clickable controls,
  reproduced on 3ae68da21. No full Swift validation was run.
- focus_embedded(child, "") returns Invalid before the first binding. Only request it when a view
  is present. A portable no-op for the already focused root would simplify the SDK contract.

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
