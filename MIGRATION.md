# Migration to Stitch

The `stitch` branch moves Lilo to the Stitch engine one surface at a time. It lives next to `main`,
which stays on WebKit and is the fallback, until Stitch carries every surface. There is no runtime
switch and no second code path: on this branch a replaced surface runs on Stitch only.

## What runs on Stitch

The chrome (the Svelte UI: sidebar, toolbar, popups, panels) runs in a scripted Stitch page, in the
app process.

- Stitch's Swift SDK (`Vendor/StitchEmbed/sdk/swift`, the package `Stitch`): the context and the scripted
  page over the C API, which `make core-build` links with Lilo's Rust from the commit pinned in the Makefile,
  `STITCH_COMMIT` (`Vendor/StitchEmbed` holds the helper programs, header and SDK `make stitch-build` downloads).
- `Lilo/Window/ChromeView.swift` replaces `OverlayWebView`: an `NSView` that owns the page, draws
  it into a swap chain of three IOSurfaces set as its layer's contents (the engine writes each frame
  once, the host copies nothing), runs a display link only while the page asks for a frame and one
  timer only for its next task, and forwards mouse, wheel, keys, typed text and window focus.
  - Five seconds after its last frame it swaps the drawn surfaces behind the presented one for
    undrawn ones: an idle chrome holds one frame's memory, and its next frames are drawn whole.
  - A task due before the next display refresh leaves a running display link on, so an animation
    keeps its frames while the page runs it.
  - The page is `STITCH_LIFECYCLE_VISIBLE_FOCUSED` while its window is key and on screen, and
    `STITCH_LIFECYCLE_VISIBLE` otherwise: focus, caret and the active selection color show only
    in the key window. `prefers-reduced-motion` follows the system's Reduce motion
    (`stitch_page_set_reduced_motion`, and NSWorkspace's change notification).
  - The engine's context runs on one thread, the main thread.
  - Its `hitTest` asks the page (`stitch_page_hit_kind`): the view takes a point over an element of
    the chrome and lets every other through, so AppKit routes every event, drag and capture between
    the chrome and the page under it. There it shows the page's cursor, set again at every wake if
    another view replaced it; where the page lets the pointer through, the arrow, unless
    the view under it sets its own (`cursorUpdate`).
  - Typed text goes through `NSTextInputClient.insertText` as `STITCH_INPUT_TEXT`, after the key
    down, which goes as a key. An input method's marked text goes to `stitch_page_mark_text`
    until it commits it (`insertText`, or `unmarkText`, which commits it as it stands) or ends it
    empty. The input method reads the focused field from the page: its text, selection and marked
    range (`stitch_page_text_input`), a range's rectangle (`stitch_page_text_rect`), the character
    under a point (`stitch_page_text_index`), and replaces a range it selects
    (`stitch_page_select_text`).
  - The Edit menu's Cut, Copy, Paste, Select All, Undo and Redo go to the focused chrome page. The pasteboard
    is read only for the user's paste, and written for a script's write the engine reports made
    with the user's activation (`stitch_page_clipboard_detail`). A script's clipboard read is
    refused, unless made during the user's paste. The Tab the host sends as the view takes the
    focus carries `STITCH_INPUT_FLAG_HOST`: it grants no activation.
  - Tab past the chrome's last element (the page gives its focus up, `stitch_page_take_focus`)
    moves the keyboard focus to the content view, and Tab past the content's last element brings it
    back to the chrome's first: the two views are each other's next key view.
  - The page scrolls with the platform's physics (`stitch_page_set_scroll_physics`): WebKit's
    momentum, snap and rubber-band curves, so a pager snaps as the fingers lift.
  - The engine moves a scroll area's retained tiles instead of drawing it again, also over the
    transparent page, unless something drawn over the area or around it refuses it
    (`StitchStats.layer_refusal`). The Spaces pager is not retained whole yet: the panes' blur and
    masks refuse their lists, and the URL bar's drawers lie over the pager while they are open.
  - The page's viewport follows the view's size while the page is hidden too: the chrome lays out
    and measures at its real size before its first frame.
  - In low power mode (`NSProcessInfo`, and its change notification) the page paces frames for
    endless animations at half the display rate (`stitch_page_set_low_power`).
  - A link the user clicks in the chrome (`stitch_page_take_navigations`, http and https only)
    opens in a new tab, in the background with Command; any other navigation of the page is
    refused.
- A failed Stitch call, a panic included (the library unwinds: `STITCH_FEATURE_PANIC_UNWIND`),
  stops the page with its last frame shown, and the window loads a new one, in a new context after
  a panic, which gets the full initial state as at launch: three times a minute at most, then an
  alert offers one more reload or Quit.
- The page's V8 heap is limited to 512 MiB (`StitchContextRef.heapLimit`, seven times a long session's peak):
  a runaway script stops there, long before the 4 GiB pointer cage every window's page shares, and the
  wake's `out_of_memory` makes the view fail the page, which the window loads again as after any failure.
- Assistive apps read and drive the chrome (`ChromeAccessibility`): the view's accessibility children are
  the engine's tree (`stitch_page_ax_update`), made of `NSAccessibilityElement`s with WebKit's roles
  and subroles for the ARIA and HTML roles, names, values, states, frames, rows of outlines and tables,
  the keyboard focus (with `aria-activedescendant`), hit tests, and the actions the engine performs
  (press, focus, value, selection, increment, expand). The tree starts at an assistive app's first
  question to the view and updates after each drawn frame and each wake that reports a change, posting
  focus, value, title, selection, row and layout notifications, and an announcement for a status, alert
  or log whose text changed. It stops at the next update a minute after the last question while
  VoiceOver and Switch Control are off: a window no assistive app asks about keeps nothing.
- The bridge keeps its protocol and payloads. The page posts on `webkit.messageHandlers.lilo` as it
  did; the host posts each event as a call of `__liloHost.receive`, run at the page's next frame, a
  document-start script that hands it to `window.__lilo` or queues it in `__liloBootstrapEvents`
  until the bundle loads. The chrome reports zones (`registerInteractiveZones`) only where the host needs a rect or
  a state: the PiP dock's and the glance's slots, which native views fill, and the find bar.
- The page loads `lilo-chrome://ui/index.html` with the host as its loader
  (`stitch_page_load_script_url`): `ChromeView` takes the page's requests and answers them from
  `ChromeUIResources` (`Lilo/Bridge`), which serves the bundle compiled into the binary
  (`ChromeUIAssets`), the screenshot editor's captures, downloads' file icons, conversation images
  (off the main thread, from open projects only) and password-manager logos. Anything else fails.
- JIT: both entitlements files grant `com.apple.security.cs.allow-jit`.

Deleted, because AppKit's own routing replaces them: `OverlayWebView`, `ChromeEventRouter`,
`ChromeCaptureMachine`, `ChromeHoverStateMachine`, `ChromeInputCoordinator`, the interaction shield,
`HitboxDebugOverlayView`, `ChromeUISchemeHandler` (its responses moved to `ChromeUIResources`), the
chrome's navigation delegate, its process
termination handler, the chrome preload at launch, the Chrome Devtools and Hitbox Debug menu
items, the `LILO_UI_DEV_SERVER` dev server, and their tests.

## What is still WebKit, and why

Tab content stays a `WKWebView`: Stitch has no navigation, network stack for pages, dialogs,
downloads, clipboard, drag and drop, IME or accessibility yet. The chrome reaches into the content
in one place only, `ChromeCoveredContent` (`Lilo/Window/ChromeInteractionRouting.swift`), which the
content view implements: the chrome covers the pointer, the content drops its hover. What else
remains only because the content is a `WKWebView`: `TrackingAreaSuspender` (a WKWebView tracks
every point of its view, the chrome's included) and the hovered-link clear, both driven by the
page's hit test as the pointer moves.

## Known gaps on this branch

- Modifier-only key events are not sent.
- AppKit has no public cursor for `none`, `help`, `progress`, `wait`, `move` and `all-scroll`,
  which show the arrow.
- Stitch gives form controls Chromium's font (13.33px Arial) unless styled: the chrome's reset
  gives `button`, `input`, `select` and `textarea` WebKit's (11px `system-ui`) instead.
- Low power mode and Reduce motion are read but not exercised by a test: no test may switch them
  on.
- The clipboard holds plain text only. No dialogs, no inspector, no title-change notification.
- Release media come whole: the engine's requests carry no `Range` header.
- `stitch_warm_system_fonts` is not called: at launch it moved about 1 ms off the chrome's first
  frame, inside the noise, as AppKit has already loaded CoreText's fonts in an app.
  `stitch_warm_code` is not called either: its gain shows only with the binary out of the file
  cache, which needs `sudo purge` to measure. Nor is `stitch_warm_intl`: started with the window, on
  a utility queue, it moved no time off the first frame beyond the noise.
- A task due at once still waits for a timer with 2 ms of leeway: running it at once boots the
  page before its window lays out (a second layout, a ResizeObserver loop error), and a timer
  without leeway measured no faster.
- A V8 fatal error (a failed check inside V8, or the machine out of memory) ends the app: unwinding cannot
  catch it, and only a helper process for the interface would survive it.
- Tab in a key window that another window covers whole stays in the chrome: the page of an
  occluded window is hidden, and a hidden page holds no keyboard focus to give up.
- `make changelog-media`, `make run-ui-dev` and the startup benchmark's
  `chromePreloadIssued` and `chromeServed:index.js` marks belong to the WebKit chrome.

## Resizing

Every transaction Core Animation commits shows a frame of the window's size: no strip of another
color, not even the page's background, ever shows at the edge being dragged.

1. In the resize callback (`setFrameSize`) the view resizes the page, draws its frame and sets it
   as the layer's contents, actions disabled, in the transaction of the bounds change. A live
   resize draws into surfaces of the screen's pixel size, made at its first growing step, and shows
   the page's part with `contentsRect`: no surface is made or zero-filled per step. One more is
   made when the window server still holds all three. The idle release takes them back to the
   window's size five seconds after the resize ends.
2. Content in another process (later): the host would wait for the content's frame of the new size
   up to a deadline of about one display interval, the 90th percentile of its recent frame times
   capped at the interval, and commit the chrome's frame and the content's together. Nothing on
   this branch exercises it: the content is a `WKWebView`, which WebKit resizes on its own.
3. A frame that misses the callback (`defersResizeFrames` forces it in tests): the last frame stays
   at 1:1 from the top left, cut to the new size; when the window grew, its last column and row
   stretch over the new strips (`contentsCenter` with a one-pixel band), until the display link
   draws the frame of the new size. `extendedFrames` counts it: zero for the chrome in the tests'
   sweep.

The window's background is the chrome's sidebar color, or clear under the glass sidebar, so it
never shows through as another color.

## Merging main

Merge, never rebase: the branch is long-lived and shared.

1. `git fetch origin && git merge origin/main`
2. Conflicts land in the few files this branch edits: `MainWindowController` and its `+Setup`,
   `+Input`, `+WindowChrome` extensions, `BridgeRouter`, `ChromeInteractionRouting`, `Makefile`,
   `project.yml`. A change on main to a deleted file is dropped, and its intent carried over to
   `ChromeView` when it still applies.
3. `make project-sync` when main added or removed Swift files.
4. `make validate`, then commit the merge.

## Measuring the chrome

`ChromeBootBenchmarkTests` (`LiloTests/Window`) boots a window's chrome to its first revealed frame
and writes the app's instructions, CPU time and memory over that interval, plus every bridge message
of the next 3 s, to the JSON file `TEST_RUNNER_LILO_CHROME_BENCH_OUT` names. It skips without it.
Run it alone, one run per test process, alternating with the same test on `main`.

## Build and try

1. `make stitch-build` downloads the helper programs (into `Vendor/StitchEmbed`). Without a
   published build, it compiles them from `../Stitch` (`STITCH_DIR`), a checkout holding `STITCH_COMMIT`:
   cargo, both architectures' Rust targets and the V8 archives Stitch's Makefile pins. `make core-build`
   compiles the engine itself with Lilo's Rust, from the same commit and archives.
2. `make app` builds the Debug app into `build/debug/export/Lilo.app`, bundle identifier
   `fr.arouillard.lilo.debug`: it keeps its own data, apart from an installed release.
3. Open that app. Try the sidebar, the toolbar, popups and menus, keys in the command bar, scroll
   in the sidebar, switching tabs and spaces, the window's focus, and dark mode.
