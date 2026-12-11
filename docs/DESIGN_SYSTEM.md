# Lilo design system

The redesign's tokens, components and screens, with exact metrics. Board copy is French; the English given here maps to Lilo's existing i18n keys (reuse them, add a key to every catalog only when none exists).

## How to use this document

- It governs every screen of the redesign. Build each area from it alone; the mockups are not needed.
- [DESIGN.md](DESIGN.md) keeps the cross-screen rules (landmarks, surface families, button order, copy). Where the two differ, this document wins.
- Tokens only. Colors, radii, font sizes, durations and shadows are always tokens (`lilo-ui/src/styles/global.css`, `utilities.css`); `styles/tokens.test.ts` enforces most of it. Spacing uses `--space-*` where a step exists, px otherwise. Heights with no token are written in px and listed here.
- Every value is in CSS px. "Snap" means a board value that is off the scale and takes the token named instead.
- The tokens of section 2.4 exist in `global.css`; the "(to add)" marks in the tables name new ones.
- Restyle what exists. A board element Lilo lacks is built only if small and clearly intended; otherwise it is in "Not built yet" (section 16).

## 1. Principles

- **Calm.** A neutral grey base, a sidebar in the Space's own color with neutral text on it, few lines, no decoration that competes with the page. Linear's visual quality first, then Arc's.
- **One violet.** `--accent` (#6A56EE, from the logo) marks the selection and the single primary action of a view, nothing else. The page loading bar is the one exception. A secondary action next to a primary one is neutral ("Join" on the meeting card is neutral; "Restart" on the update card is violet).
- **Two status colors.** Amber (`--attention`) means "Lilo asks you something": an agent waiting, a page not responding, a certificate problem. Red (`--danger`) means failure, and dangerous sites. Everything else is neutral: unread dots, spinners' tracks, running dots, the camera icon is green but its time is grey, "Running", "Done" and engine pills are grey.
- **One signal per row.** A row shows its one actionable signal; secondary detail appears only on the selected row; hover swaps the accessory for the close button.
- **Motion.** Everything that appears shares one curve (`--motion-ease-spring`); nothing jumps: rows open from 0 and close to 0, neighbours glide. Reduce motion leaves only fades and spinners.
- **Nothing at idle.** No loop runs without an event. The update shine, the mascot blink and the equalizer run only on appearance, on hover, or while audio plays. Spinners run only while something loads. Loops pause when the window loses focus (`html.window-unfocused`) and stop under Reduce motion and Low Power Mode.

## 2. Tokens

### 2.1 Color by role

Text takes four steps whose values are the boards'. "Measured" is APCA-W3 0.0.98G for the value on `--bg-primary` (dark #0C0C0E, light #FFFFFF). Every step passes WCAG AA where it carries reading text; `--text-faint` never does and never carries it.

| Role | Token | Dark | Light | Step | Measured dark / light |
|---|---|---|---|---|---|
| Page, window content | `--bg-primary` | #0C0C0E | #FFFFFF | | |
| Panel, code box, diff card | `--bg-secondary` | #131316 | #F5F5F7 | | |
| Floating surface (menu, popover, modal, toast, tooltip) | `--bg-elevated` | #1A1A1E | #FFFFFF | | |
| Avatar, thumb wells | `--bg-tertiary` | #222227 | #EDEDF0 | | |
| Titles, selected text | `--text-primary` | #EDEDF0 | #18181B | 1 | 96 / 105 |
| Body, row titles at rest | `--text-secondary` | #B6B6BE | #3F3F46 | 2 | 63 / 94 |
| Details, placeholders, hints, section headers | `--text-muted` | #8C8C96 | #62626C | 3 | 41 / 80 |
| Inactive glyphs only | `--text-faint` | #5C5C66 | #A1A1AA | 4 | 19 / 50 |
| Hover layer | `--bg-hover` | white 6% | black 5% | | |
| Pressed layer | `--bg-pressed` (to add) | white 8.5% | black 7% | | |
| Selected surface | `--bg-selected` | white 10% | #FFFFFF (sidebar: white 55%) | | |
| Line around controls, rings | `--border` | white 8% | black 8% | | |
| Line between rows, hairlines | `--separator` | white 6% | black 6% | | |
| Grouped box fill | `--group-box-bg` | white 4% | black 3.5% | | |
| Open folder well | `--folder-well` (to add) | black 17% | white 38% | | |
| Accent fill (primary button, toggle on, check, menu highlight) | `--accent` | #6A56EE | #6A56EE | | white on it: 80 |
| Accent stroke (focus ring, caret, spinner arc, bars) | `--accent-ring` (to add) | #8B7CF6 | #6E5BEF | 45 | 41 / 73 |
| Accent text | `--accent-ink` | violet 35% over text | violet 70% over text | 60 | |
| Accent wash (drop target, recording key, user bubble) | `--accent-tint-14` | | | | |
| Selected list row (pages) | `--accent-tint-22` | | | | |
| Text on accent | `--accent-text` | #FFFFFF | #FFFFFF | | |
| Amber fill, dots | `--attention` (revalue) | #FF9F0A | #FF9F0A | | |
| Amber words | `--attention-text` (to add) | #FFB547 | #9A5800 | 60 | 71 / 77 |
| Red fill, failure dots | `--danger` | #EF4444 | #EF4444 | | |
| Red words and icons | `--danger-text` (revalue) | #FCA5A5 | #B91C1C | 60 | 66 / 80 |
| Danger button hover fill | `--danger-hover` (to add) | #DC2626 | #DC2626 | | white on it: 77 |
| Green words, icons, diff additions | `--success-text` | #4ADE80 | #166534 | 60 | |
| Text on a saturated fill | `--on-color` | #FFFFFF | #FFFFFF | | |
| Scrim | `--backdrop-dim` (to add) | black 42% | rgba(24,24,40,.16) | | |
| Agents mascot stroke | `--agents` | #6A56EE | #6A56EE | | |

Rules:

- Tints are `color-mix(in srgb, var(--token) N%, transparent)`; `utilities.css` names the common ones. A white sheen is `color-mix(in srgb, white N%, transparent)`.
- Floating surfaces (`.float-surface`) reset text and layers to the app palette; the sidebar (`.tabs-surface`) maps them to its Space palette (section 6.13). Both must also map `--bg-pressed` (to `--float-pressed` and `--sidebar-active`).
- The board's yellow "page blocked" (#FACC15), red #F04438 and green #34C759 are gone: amber, `--danger` and `--success-text` replace them.

### 2.2 Accent discipline

| Uses violet | Never violet |
|---|---|
| Primary button (one per view), toggle on, checkbox and radio on, menu item highlight, keyboard-selected row of a command list, focus ring, caret, spinner arc, insertion bar, drop target wash, page load bar, progress fills, the selected card in a picker, the user's message bubble | Count badges, unread dots, running dots and pills, section headers, icons in rows, the meeting card's Join, live card icons, Space buttons, the Agents button |

### 2.3 Status colors

| State | Color | Form |
|---|---|---|
| Agent waiting for you | `--attention` | 7 px badge on the tab icon; "Waiting for You" attention pill in the agent header |
| Page not responding | `--attention` | 7 px badge on the tab icon; hang modal; process row tint `color-mix(--attention 7%)` |
| Certificate problem | `--attention` | amber glyph tile on the error page, 12 px amber lock before the host |
| Failure (terminal exit, download, agent) | `--danger`, text `--danger-text` | 7 px badge on the tab icon; red detail line |
| Dangerous site | `--danger` | red glyph tile on the error page |
| Camera on | `--success-text` icon | time in `--text-muted`, no pill |
| Unread, running, done, engine | neutral | `--text-secondary` dot, spinner, check, grey pill |

### 2.4 Tokens to add or change

The color tokens below are in `global.css`. The widths and the `sidebarTheme.ts` changes belong to the Window and sidebar area. Areas do not otherwise edit `global.css`; removing a replaced token once unused is part of the area that last uses it.

| Token | Dark | Light | Its one role |
|---|---|---|---|
| `--accent-ring` (add) | #8B7CF6 | #6E5BEF | Violet strokes and thin indicators: focus ring, caret, spinner arc, insertion bar, load bar, progress fills, the selected ring of a card |
| `--focus-outline` (change) | `2px solid color-mix(in srgb, var(--accent-ring) 65%, transparent)` | same | The focus ring, everywhere, including the sidebar and floats (drop their opaque override) |
| `--danger-text` (revalue) | #FCA5A5 | #B91C1C | Red words and icons: danger buttons, failures, diff removals |
| `--danger-hover` (add) | #DC2626 | #DC2626 | Danger button and danger menu item fill on hover and press |
| `--attention` (revalue) | #FF9F0A | #FF9F0A | Amber fills: dots, badges, tinted tiles and rows |
| `--attention-text` (add) | #FFB547 | #9A5800 | Amber words: the "Waiting for You" pill, conflict and warning text |
| `--bg-pressed` (add) | rgba(255,255,255,.085) | rgba(0,0,0,.07) | Pressed state of any transparent control or row; off toggle track; "on" filter chip. Replaces `--bg-active`, which is removed once unused |
| `--backdrop-dim` | rgba(0,0,0,.42) | rgba(24,24,40,.16) | The one scrim: modals, command bar, switcher, sheets, share picker. Replaces `--dialog-backdrop-tint`; no backdrop blur |
| `--folder-well` (add) | rgba(0,0,0,.17) | rgba(255,255,255,.38) | An open folder's or stack's well. Replaces the per-hue `--folder-open-bg` from `deriveFolderColorVariables` |
| `--sidebar-width` (change) | 256px | 256px | Default sidebar width (was 260) |
| `--sidebar-rail-width` (change) | 84px | 84px | The compact rail (was 76); `MainWindowController.sidebarRailWidth` changes with it |

`sidebarTheme.ts` changes (no new names): `--sidebar-selected` white 10% dark, white 55% light; `--sidebar-hover` and `--sidebar-active` match `--bg-hover` and `--bg-pressed`, except a light sidebar's hover at black 3% so the selected row stays the stronger; `--sidebar-accent` is Lilo's violet on every Space (contrast-guarded), never the Space hue (section 6.13).

### 2.5 Elevation

Four steps, nothing between. An inset ring (`inset 0 0 0 1px var(--border)`) is a border, not an elevation. No hand-written drop shadow.

| Step | Token | Used by |
|---|---|---|
| 0 flat | none | rows, fields, grouped boxes, the sidebar |
| 1 control | `--elev-1` | page card, selected row and tile, segmented thumb, toggle knob, primary button, update and live cards, user message |
| 2 floating | `--elev-2` | menus, popovers, tooltips, toasts, drawers, find bar, peek card, lifted drag row, link pill, composer |
| 3 modal | `--elev-3` | modals, command bar, tab switcher, sheets, share picker, selection bar |

Values (from `global.css`): light `--elev-1` = `0 0 0 1px rgba(0,0,0,.06), 0 1px 2px rgba(0,0,0,.06)`; `--elev-2` adds `0 4px 12px rgba(0,0,0,.08), 0 1px 3px rgba(0,0,0,.06)`; `--elev-3` = `0 0 0 1px rgba(0,0,0,.07), 0 24px 60px rgba(0,0,0,.16), 0 6px 16px rgba(0,0,0,.08)`. Dark uses a white 9% ring, stronger shadows and a 1px white top highlight on steps 2 and 3. The board's selected shadow (`--selsh`) is `--elev-1`.

### 2.6 Type

System font, `-webkit-font-smoothing: antialiased`, base 13 px, line-height 1.35. Numbers are tabular everywhere (`font-variant-numeric: tabular-nums`). Mono is `ui-monospace` (SF Mono).

| Use | Size token | Weight | Tracking |
|---|---|---|---|
| Onboarding headline | `--font-size-headline` 28 | 600 | -0.022em |
| Onboarding sheet title, What's New title | `--font-size-3xl` 22 | 600 | -0.02em |
| Page title, sidebar panel title, error and locked-page title | `--font-size-2xl` 20 | 600 | -0.015em |
| Modal title, Welcome line | `--font-size-modal` 17 | 600 (title) / 400 | -0.01em (title) |
| Command bar input, per-site header host | `--font-size-xl` 16 | 400 / 600 | |
| Share picker title | `--font-size-lg` 14 | 600 | |
| Body, row titles, fields, menu items, popover titles | `--font-size-md` 13 | 400 body, 500 row title, 600 popover title | |
| Details, buttons, tooltips, section headers, captions | `--font-size-sm` 12 | 400, 500 buttons and headers | |
| Accessories, counts, keycaps, pills, mono accessory | `--font-size-xs` 11 | 400 counts, 500 pills and keycaps | |
| Small keycap, thumbnail text, letter favicons, axis labels | `--font-size-2xs` 10 | 500 to 700 | |
| Badge counters, file type chips | `--font-size-3xs` 9 | 700 | |

Board sizes off the scale snap: 8.5 to 9; 9.5 to 10; 10.5 to 11 (mono accessory) or 10 (axis); 11.5 to 11; 12.5 to 12; 13.5 to 13; 19 to 20; 22 (page title) to 20; 24 to 22; 40 to 28. No new size is added.

### 2.7 Spacing

Layout sits on a 4 px grid (4, 8, 12, 16, 20, 24, 28, 40); `--space-2`, `-6`, `-10` are insets inside controls. Recurring values:

| Value | Where |
|---|---|
| 8 | content inset around the page card (`--content-inset`), sidebar side padding, gap between sidebar blocks |
| 2 | gap between tab rows, between Space buttons, between header icon buttons |
| 6 | gap between chips and badges |
| 11 x 14 | grouped row padding |
| 38 | nested grouped row left padding |
| 28 / 40 / 56 | page area top / sides / bottom padding |
| 28 above, 8 below | section header in a page |

### 2.8 Radii

| Token | Value | Elements |
|---|---|---|
| `--radius-2xs` | 2 | load bar end, insertion bar, progress bars, file type chip |
| `--radius-xs` | 4 | favicons and 16 to 20 px icon tiles, checkbox, segmented segment |
| `--radius-sm` | 6 | buttons, icon buttons, close buttons, fields, selects, segmented track, keycaps, tooltips, menu items, command rows, crumb chip |
| `--radius-md` | 10 | page card, tab rows, strip tabs, favorite tiles, nav rows, list rows, Space buttons, address field, cards, update card, thumbnails, subfolder well, notice banners |
| `--radius-box` | 12 | grouped boxes, folder well, menus, command bar, find bar, downloads popover, stat tiles, choice cards, 32 px and larger app tiles, tips |
| `--radius-lg` | 14 | popovers with a header, drawers, modals, peek card, share picker, error glyph tile |
| `--radius-xl` | 16 | tab switcher, ask bar, composer, onboarding sheet, What's New sheet |
| `--radius-chip` | 999 | toasts, pills, filter chips, status capsules, toggle track, counters |

Board radii snap: 3 to 2; 5 to 6; 7 to 6; 8 to 10 for rows, tiles, pills and thumbnails, to 6 for controls; 9 to 10; 11 to 12; 13 to 10 (a thumbnail). A box nested in a padded one takes its parent's radius less the padding when that lands on a token or a `calc()` of one (`calc(var(--radius-lg) - 6px)` for popover rows).

### 2.9 Heights

| Height | Token | Elements |
|---|---|---|
| 16 | | small keycap, counter |
| 18 | | changed pill in shortcuts, meeting dismiss |
| 20 | | status pill, keycap, row close button, segmented segment |
| 22 | | small icon button, crumb chip, Stop in the share line |
| 24 | `--control-height-sm` | button (default), select, segmented track, filter chip, tooltip, icon button in cards |
| 26 | | menu item, toast action |
| 28 | `--control-height-md` | medium button, header icon button, Space button, unlock button, plan header, work summary toggle |
| 30 | | nav row in a sidebar panel, strip tab |
| 32 | `--control-height-lg` | text field, search field, tab row, popover row, page toolbar address, result row |
| 34 | | list row in pages |
| 36 | | sidebar address field, command row, toast, live card |
| 40 | | favorite tile, selection bar, downloads popover row |
| 44 | `--top-strip-height`, `--page-toolbar-height` | sidebar header row, strip, page toolbar |
| 52 | | command bar field row |

### 2.10 Icons

16 px on a 16 grid, stroke 1.5, round caps and joins, through `Icon.svelte`. Sizes: 12 in buttons and pills, 14 in small icon buttons and rows' accessories, 16 in toolbars, rows and navigation, 26 in error glyph tiles, 32 in empty states. `Icon.svelte` scales the stroke to `1.5 * 16 / size`, so a 14 px icon draws 1.71: the board draws 1.3 at 14 and under. Change `Icon.svelte` to keep the on-screen stroke near 1.5 at 16 and 1.3 under 16.

### 2.11 Motion

| Token | Value | Use |
|---|---|---|
| `--motion-duration-fast` | 120 ms | hover, press, color changes, anything leaving (fade out, row collapse), tooltip fade, accessory swap |
| `--motion-duration-normal` | 200 ms | toggle, toast in, row insert, folder expand and chevron, Space button padding, page content fade, sidebar color change |
| `--motion-duration-overlay` | 220 ms | menu, popover, modal, command bar, peek, sheet resize, sidebar width, Space list slide, swipe snap back |
| `--motion-duration-reduced` | 150 ms | every appearance under Reduce motion (fade only) |
| `--motion-ease-spring` | cubic-bezier(.22,1,.36,1) | everything that appears or moves |
| `--motion-ease-standard` | cubic-bezier(.4,0,.2,1) | leaving, collapsing, progress |
| `--motion-ease-bounce` | sampled spring | the download done bounce only |

Board durations snap: 100 to 120; 160 to 120 (leaving) or 200 (fade in); 170 and 180 to 200; 260, 300 and 340 to 220.

| Entrance | From |
|---|---|
| Pop (menu, popover, drawer, command bar, modal) | opacity 0, `translateY(-6px)` toward its anchor (`+6px` when it opens upward), scale .98; `--motion-duration-overlay` spring. Replaces `float-popover-in` (scale .96) |
| Rise (toast, live card, permission card, Space hint) | opacity 0, `translateY(8px)`; `--motion-duration-normal` spring |
| Peek | opacity 0, `translateX(-6px)`, scale .98; `--motion-duration-overlay` spring |
| Row in | height 0 to 32 with opacity; `--motion-duration-normal` spring |
| Row out | to height 0, opacity 0; `--motion-duration-fast` standard; neighbours glide up |
| Leave (any surface) | opacity to 0; `--motion-duration-fast` |

Keyframe animations keep their own timing and run only on their event:

| Animation | Timing | Runs | Reduce motion |
|---|---|---|---|
| Spinner | 900 ms linear, infinite | while loading, shown after 300 ms | keeps spinning (exempt it from the global Reduce motion rule) |
| Page load bar | follows load progress, fades at 100% | while the page loads | fade only |
| Equalizer | 1 s ease-in-out, bars offset 0 / -.3 / -.6 s | while audio plays | static bars |
| Update shine | one 1.2 s sweep | when the card appears, on hover | off |
| Mascot blink | one 200 ms blink | on appearance, on hover | off |
| Mascot hop | 1 px, 700 ms | while the agent works | off |
| Waiting halo | 1.6 s ease-out, two pulses | when the agent starts waiting | off |
| Download done bounce | 500 ms, once | on completion | off |
| Answer caret | 1 s blink | while the answer types | off |

The global Reduce motion rule in `global.css` collapses every animation; spinners and the 150 ms appearance fades need their exemption (`!important`), as the README describes for fades.

### 2.12 Shared states

| State | Rule |
|---|---|
| Hover | `--bg-hover`, text to `--text-primary`; `--motion-duration-fast` |
| Pressed | `--bg-pressed` |
| Selected | `--bg-selected` + `--elev-1`, text `--text-primary` |
| Focus | `outline: var(--focus-outline); outline-offset: 1px` (`-2px` on a box that clips). Never a color change alone. Fields are the exception (section 3.4) |
| Disabled | `opacity: var(--disabled-opacity)` (.45, one value for buttons, icon buttons, fields, toggles and menu items), `cursor: default` |
| Hairline | `1px` of `--separator` or `--border` (0.5 px on 2x displays once a token holds it, section 17) |
| Lists | scroll areas fade their top 6 and bottom 8 px with a mask instead of cutting a row |

## 3. Components

### 3.1 Button (`UiButton`)

Anatomy: inline-flex, centered, gap 6: optional leading 12 px icon or spinner, label, optional trailing 16 px keycap. Labels are verbs in Title Case.

| Size | Height | Padding x | Font | Radius | Used in |
|---|---|---|---|---|---|
| `sm` (default) | 24 | 10 | 12/500 | `--radius-sm` | rows, headers, cards, popovers, drawers |
| `md` | 28 | 12 | 13/500 | `--radius-sm` | modals, sheets, error pages, share picker, Welcome |

With a trailing keycap, padding right is 4.

| Variant | Rest | Hover | Pressed |
|---|---|---|---|
| `primary` | `--accent`, `--accent-text`, `box-shadow: inset 0 1px 0 color-mix(in srgb, white 18%, transparent), var(--elev-1)` | `filter: brightness(1.08)` | `brightness(.92)` |
| `secondary` | `--bg-hover`, ring `inset 0 0 0 1px var(--border)`, `--text-primary` | `--bg-pressed` | `--bg-pressed` + `inset 0 1px 2px color-mix(in srgb, black 15%, transparent)` |
| `ghost` | transparent, `--text-secondary` | `--bg-hover`, `--text-primary` | `--bg-pressed` |
| `danger` | `color-mix(in srgb, var(--danger) 14%, transparent)`, `--danger-text` | `--danger-hover`, `--on-color` | `--danger-hover` + `brightness(.92)` |
| `danger-text` | transparent, `--danger-text` | `--bg-hover` | `--bg-pressed` |

- `danger` is the tinted red of destructive buttons in the chrome; `danger-text` is the plain red text button inside Settings and detail pages (Apple style).
- Focus: the ring, same in every variant. Disabled: `--disabled-opacity`.
- Loading: a 12 px spinner (section 3.16) replaces the leading icon, label stays visible, width does not change, `aria-busy`. On `primary` and `danger` hover the spinner is track white 35%, arc white.

`UiButton` must change: add `size` (`sm`, `md`); add leading icon and trailing keycap slots with the 6 gap; primary gets the inset highlight and `--elev-1`, hover and press by brightness (stop using `--accent-hover`); secondary gets the `--border` ring and `--bg-pressed`; merge `danger` and `destructive` into `danger` as above and add `danger-text`; busy keeps the label visible with the shared spinner.

### 3.2 Icon button (new `UiIconButton`)

| Size | Box | Radius | Icon | Used in |
|---|---|---|---|---|
| 28 | 28 x 28 | `--radius-sm` | 16 | header row, page toolbar, panel close, Space "+", downloads button |
| 24 | 24 x 24 | `--radius-sm` | 14 | live card controls, find bar, popover headers, diff card |
| 22 | 22 x 22 | `--radius-sm` | 14 | inside the address field, New Tab row tools, relock |
| 20 | 20 x 20 | `--radius-sm` | 10 | a row's close button |

- Rest: transparent, `--text-muted`. Hover: `--bg-hover`, `--text-primary`. Pressed and open (`aria-expanded="true"`): `--bg-pressed`, `--text-primary`. Focus ring. Disabled: `--disabled-opacity`.
- Always a tooltip with its name and shortcut. `aria-label` is the tooltip's text.
- `danger` tone (hang up): rests `color-mix(--danger 14%)` with `--danger-text`, hovers `--danger-hover` with `--on-color`.
- Toggled off (mic, camera): icon `--danger-text` with the slashed glyph.

`UiIconButton` replaces `.hdr-ctl`, `.action-btn` (which rests on a 10% tint; the board rests transparent) and `UiMoreMenu`'s button (which rests `--text-secondary`).

### 3.3 Split button (`UiSplitButton`)

- Two `primary` segments, 1 px apart (the surface shows through; no divider line). Main: radius `6 0 0 6`, padding 0 10. Chevron: radius `0 6 6 0`, padding 0 6, chevron-down 10 px, stroke 2.
- Each segment takes the primary states on its own. Height follows the size (`sm` 24, `md` 28).
- The menu is a menu (section 3.13) opened under the chevron segment, right-aligned. It holds the variants of the default choice ("Always Allow", "Never Allow"), never a third button.

`UiSplitButton` must change: chevron segment padding 0 6 (not a 20 px box), 10 px chevron at stroke 2, a real 1 px gap instead of the inset divider, brightness states, menu items in the menu style (accent highlight), not `.float-row`.

### 3.4 Text field (`UiTextField`)

- Box: height 32, padding 0 10, gap 8, radius `--radius-sm`, background `--bg-hover`, ring `inset 0 0 0 1px var(--separator)`. Text 13 `--text-primary`; placeholder `--text-muted`; `caret-color: var(--accent-ring)`. Optional leading 14 px icon `--text-muted`.

| State | Change |
|---|---|
| Hover | ring `--border` |
| Focus | `box-shadow: inset 0 0 0 1px var(--accent-ring), 0 0 0 3px var(--accent-tint-14)`; no outline |
| Error | `inset 0 0 0 1px var(--danger-text), 0 0 0 3px color-mix(in srgb, var(--danger-text) 18%, transparent)` |
| Disabled | `--disabled-opacity` |

- One height everywhere: the sidebar unlock field, the find bar, inline add forms and settings fields are all 32. Mono fields (never-blocked requests, shell) use 11 mono.

`UiTextField` must change: drop the 12% border for the separator ring, background `--bg-hover`, radius 10 to `--radius-sm`, focus outline to the accent ring and halo, add hover, error and disabled.

### 3.5 Search field (`UiSearchField`)

- The text field (3.4) with a leading 14 px magnifier and, once filled, a trailing 16 px clear button (icon button 20 style, 10 px glyph). Esc clears, a second Esc blurs.
- A search that owns a shortcut shows it as a trailing 16 px keycap while empty (Settings: `⌘F`).
- Large search (empty window): 560 x 52, radius `--radius-box`, `--bg-elevated`, `--elev-2`, padding 0 16, gap 12, 16 px text, placeholder `--text-muted`, trailing `⌘K` keycap.

`UiSearchField` must change: ring, hover state, focus halo instead of the outline, radius, 32 height kept.

### 3.6 Select (`UiSelect`)

- Native `<select>` (the macOS menu), skinned as a secondary control: height 24, padding 0 6 0 10, gap 6, radius `--radius-sm`, `--bg-hover`, ring `inset 0 0 0 1px var(--border)`, 12/500 `--text-primary`, trailing up-down chevron 12 px `--text-muted`.
- Hover `--bg-pressed`. Focus ring. Disabled `--disabled-opacity`.
- A select with a leading icon (download folder) puts a 14 px icon first, gap 6.

`UiSelect` must change: add the ring, weight 500, the up-down glyph instead of the CSS chevron, hover `--bg-pressed`.

### 3.7 Toggle (`UiToggle`)

- Track 32 x 19, radius `--radius-chip`. Off: `--bg-pressed`, ring `inset 0 0 0 1px var(--separator)`. On: `--accent`, no ring.
- Knob 15, `--on-color`, `--elev-1`, at 2 from the left; travel 13.
- Motion: knob and color on `--motion-duration-normal` spring. Focus ring. Disabled `--disabled-opacity`.
- The row is the hit target in a grouped box; the toggle is its accessory.

`UiToggle` must change: off fill and ring, motion 120 to 200 ms.

### 3.8 Checkbox and radio (new `UiCheckbox`)

A native `<input type="checkbox|radio">` with `appearance: none`. Replaces the raw inputs in `SettingsBrowsingData`, `TabSharePicker`, `QuestionForm`, `OnboardingImport` and `TabFolderItem`.

| | Off | On | Mixed |
|---|---|---|---|
| Checkbox | 14 x 14, radius `--radius-xs`, `--bg-hover`, ring `inset 0 0 0 1px var(--border)` | `--accent`, no ring, white check 10 px, stroke 2 | `--accent`, white bar 8 x 2, radius 1 |
| Radio | 14 circle, same off skin | `--accent`, 6 px `--on-color` dot | |

Focus ring, disabled `--disabled-opacity`. The label is the hit target. Onboarding's 16 px checkbox is this 14 px one.

### 3.9 Segmented control (`UiSegmented`)

- Track: height 24, padding 2, radius `--radius-sm`, `--bg-hover`, ring `inset 0 0 0 1px var(--separator)`, no gap.
- Segment: height 20, padding 0 10, radius `--radius-xs`, 12/500 `--text-secondary`. Hover `--text-primary`.
- Selected: `--bg-elevated`, `--elev-1`, `--text-primary`. The thumb moves on `--motion-duration-normal` spring.
- Labels in Title Case; an icon per segment (12 px, gap 6) when it chooses a visual.
- Arrow keys move the selection; the group is one tab stop.

`UiSegmented` must change: add the ring, remove the 2 px gap, weight 500, unselected `--text-secondary` (`--text-muted` is under Lc 60 in dark), selected `--bg-elevated` + `--elev-1` (not `--bg-active`).

### 3.10 Filter chip

- Height 24, padding 0 10, radius `--radius-chip`, 12/500 `--text-muted`, ring `inset 0 0 0 1px var(--border)`; chips 6 apart.
- Hover `--text-primary`. On (`aria-pressed="true"`): `--bg-pressed`, `--text-primary`, same ring. Focus ring.
- No screen in this document uses it yet: build it with its first caller. `UiChip` stays the removable value chip (22 high, `--radius-sm`, `--bg-hover`, remove button 16) and takes `--bg-pressed` for its remove button's press.

### 3.11 Badges, counters, dots, pills (`UiBadge`)

Status pill (`UiBadge`): height 20, padding 0 8, radius `--radius-chip`, 11/500, inline-flex, gap 4.

| Tone | Background | Text | Leading |
|---|---|---|---|
| neutral | `--bg-hover` | `--text-primary` | none, or a 6 px dot (`--success-text` Connected, Allowed, default browser; `--accent-ring` Acting; `--text-muted` Not installed) |
| running | `--bg-hover` | `--text-secondary` | 12 px spinner |
| done | `--bg-hover` | `--text-secondary` | 10 px check, stroke 2 |
| attention | `color-mix(--attention 14%)` | `--attention-text` | 6 px `--attention` dot |

`UiBadge` must change: height 20 (not min 18 with 2 px padding), weight 500, gap 4, the tones above replace success/danger/accent.

| Badge | Spec |
|---|---|
| Counter | min-width 16, height 16, padding 0 5, radius `--radius-chip`, `--text-primary` fill, `--bg-primary` text, 10/700 tabular |
| Counter on a favorite tile | height 14, min-width 14, padding 0 4, 9/700 (`--font-size-3xs`), top 4, left 50% + 3, ring `0 0 0 2px var(--sidebar-bg)`; same neutral fill (not accent) |
| Icon state badge | 7 px circle at right -3, bottom -3 of a 16 px icon, ring 2 px of the row's background; `--attention` (waiting, not responding) or `--danger` (failed) |
| Unread dot | 6 px `--text-secondary` in the accessory slot |
| Status dot | 6 px, in pills and peek footers |

### 3.12 Keycap (`.keycap`)

- Default: height 20, min-width 20, padding 0 6, radius `--radius-sm`, `--bg-hover`, ring `inset 0 0 0 1px var(--separator)`, 11/500 `--text-muted`, tabular. Keycaps in a group are 3 apart.
- Small: height 16, min-width 16, padding 0 4, `--font-size-2xs`: in tooltips, buttons, toasts, drawer hints. Add it as `.keycap.sm` in `utilities.css`; the tooltip's own pill goes.
- Shortcut text always comes from the shortcut table that runs it.

### 3.13 Menu (`UiMoreMenu`, split menus, context menus)

- Panel: `.float-surface`, min-width 180, max-width 280, padding 6, radius `--radius-box`, `--elev-2`. Opens under its trigger, whatever the layout (above only when no room), with the pop motion.
- Item: height 26, padding 0 8, gap 8, radius `--radius-sm`, 13 px `--text-primary`; optional 14 px leading icon.
  - Hover or keyboard: `--accent` fill, `--accent-text` text and icon, shortcut `color-mix(--accent-text 75%)`.
  - Shortcut: right-aligned, 12 px `--text-muted`.
  - Submenu: chevron-right 10, stroke 2, `margin-left: auto`; opens beside after 200 ms or on Right arrow.
  - Checked: 12 px check in the leading slot.
  - Disabled: `--disabled-opacity`, no highlight.
  - Danger: last, under a separator, `--danger-text`; hover `--danger-hover` with `--on-color`.
- Separator: 1 px `--separator`, margin 4 8.
- Space submenu: 150 wide, each Space with its 8 px hue dot and `⌃N` shortcut.
- Tab context menu: Duplicate `⌘D`, Pin or Unpin, Mute (audio tabs only), Move to Space (submenu), separator, Close Tab `⌘W`.

Add a `.menu-item` class in `utilities.css` for these rows; `.float-row` stays for popover list rows (3.14). Menus' radius is `--radius-box`, not `--float-radius-popover`.

### 3.14 Popover

- `.float-surface.float-popover`, padding 6, radius `--radius-lg`, `--elev-2`, anchored to its button with a 6 px gap, pop motion. Esc and a click outside close it; focus goes to its first useful control and back to the trigger.
- Header: padding 6 8 8; title 13/600; one text button at the right in `--accent-ink`.
- Rows (`.float-row`): height 32, padding 0 8, gap 10, radius `calc(var(--radius-lg) - 6px)`, 13 px. A row that runs one command highlights like a menu item (accent fill) on hover and keyboard; a row that holds its own buttons (downloads, extensions) hovers `--bg-hover`.
- Section header inside: 12/500 `--text-muted`, padding 10 8 4.
- Footer: a row under a separator ("Show All History `⌘Y`").

`.float-popover` must change: gap 4 to 0 (rows are 2 apart at most), entry motion to pop.

### 3.15 Tooltip (`lib/tooltip.ts`)

- Height 24, padding 0 8 (0 4 0 8 with a keycap), gap 6, radius `--radius-sm`, `--bg-elevated`, `--elev-2`, 12/400 `--text-primary`, nowrap. Keycap: small (3.12).
- Below its target with a 6 px gap, centered; above when there is no room below.
- After 600 ms hover, fades in with a 2 px slide on `--motion-duration-fast`; leaves at once on pointer down.
- Content: the name, then its shortcut keycap; extra state after a comma ("Agents, 1 Waiting for You").

`tooltip.ts` must change: delay 400 to 600 ms, 11/500 to 12/400, padding, below by default, small keycap, fast fade instead of the spring.

### 3.16 Spinner (new `UiSpinner`)

An SVG ring with a track: track `--border`, arc `--accent-ring`, round cap, 900 ms linear rotation. Replaces every component's own spinner (`.tab-loader`, `.extension-spinner`, `.work .spinner`, the button's border spinner).

| Size | r | Stroke | Arc / gap dash |
|---|---|---|---|
| 12 | 4.75 | 1.5 | 8.4 / 29.8 |
| 16 | 6.25 | 1.75 | 11.0 / 39.3 |
| 24 | 9.5 | 2 | 16.7 / 59.7 |

Shown only past 300 ms of loading; before that, nothing. No "Loading" text in the chrome.

### 3.17 Progress

| Kind | Spec |
|---|---|
| Page load bar | 2 px `--accent-ring` along the top of the page card, radius `0 2 2 0`; width follows load progress on `--motion-ease-standard`, reaches 100% then fades on `--motion-duration-fast` |
| Bar (downloads, plan, capture) | height 4, radius `--radius-2xs`, track `--bg-pressed`, fill `--accent-ring`; paused fill `--text-muted`; failed fill `--danger` |
| Downloads button | see 6.12 |
| Context gauge | 14 px ring, stroke 2, track `--border`, arc `--accent-ring` from 12 o'clock; label 12 `--text-muted` tabular, gap 6 |
| Memory bar (processes) | height 8, radius `--radius-xs`, segments 2 apart on `--bg-pressed`: tabs `--accent-ring`, sleeping `--accent-ring` 45%, system `--text-muted` |
| Equalizer | 3 bars 2 x 9, radius 1, gap 1.5, `--text-muted`; `scaleY(.35)` to 1 while audio plays |

### 3.18 Empty state

- Column centered, padding 20 12, gap 8: 32 px icon (stroke 1.5) `--text-muted`, one 12 px sentence `--text-muted`, one `sm` secondary button.
- Cases: empty Space ("No tabs in this Space." + New Tab), empty folder (a 30-high row, padding-left 32, 12 px `--text-muted` "Empty Folder"), offline, no results ("No Results."), a locked folder's page (section 6.9), empty downloads popover ("Closed and archived tabs come back here.").

## 4. Grouped lists (`UiInsetList`, `UiListRow`)

Used by Settings, drawers' detail boxes, onboarding boxes and modals.

| Part | Spec |
|---|---|
| Section header | normal case, 12/500 `--text-muted`, 28 above (first one: 0), 8 below, inset 4; optional right hint 12/400 `--text-muted` ("Drag to Reorder") or a select (profile picker) |
| Box | radius `--radius-box`, `--group-box-bg`, ring `inset 0 0 0 1px var(--separator)` |
| Row | flex, gap 16, padding 11 14, min content height 28 (about 50 with one line, 58 with a description); rows after the first have a 1 px `--separator` top line |
| Row title | 13/400 `--text-primary`, line-height 1.35 |
| Row description | 12 `--text-muted`, margin-top 2, line-height 1.4 |
| Row visual | 20 px favicon or tile (radius `--radius-xs`), or 28 px tile (radius `--radius-sm`), 14 from the text |
| Accessory | right: toggle, select, `sm` button, pill, keycaps; several are 8 apart |
| Nested row | `padding-left: 38px`, title `--text-secondary`; appears with a fade (`--motion-duration-normal`) and is removed when its switch is off |
| Add row | padding 6 8, a ghost `sm` button with a 12 px plus ("Add Rule", "New Space", "Add Extensions") |
| Inline add form | a row on `--bg-hover`, padding 14: labeled fields (label 12/500 `--text-muted`, 4 above the field), then ghost Cancel and primary Add, right-aligned |
| Hover-only action | ghost button, opacity 0 to 1 on row hover or focus-within, `--motion-duration-fast` |

`UiInsetList` must change: its title to the section header above (12/500 normal case, not 11/600). `UiListRow` must change: title weight 500 to 400.

## 5. Choice pickers

| Picker | Spec |
|---|---|
| Thumbnail picker | column, gap 8: preview with ring `inset 0 0 0 1px var(--border)`, radius `--radius-md`; caption 12 `--text-secondary` (selected `--text-primary` 500). Hover: `0 0 0 4px var(--bg-hover)`. Selected: `0 0 0 2px var(--accent-ring), 0 0 0 5px var(--accent-tint-14)`. Row padding 16 14 14, centered, gap 20 |
| Theme thumbnails | 120 x 76 |
| Layout thumbnails | 96 x 60 |
| App icons | 40 x 40, radius `--radius-md`, caption 11, gap 4 |
| Choice card | radius `--radius-md`, padding 12 14, ring `--border`; selected `inset 0 0 0 1.5px var(--accent-ring)` on `--accent-tint-14`, with a radio |
| Option row (onboarding) | padding 14 16, radius `--radius-box`, ring `--border`, gap 14; 36 px icon tile radius `--radius-md`; title 13/600, subtitle 12 `--text-muted`; radio at the right; hover `--bg-hover`; on as a choice card |
| Color swatches | 22 circles, gap 8; selected `0 0 0 2px var(--bg-elevated), 0 0 0 3.5px <swatch>` |

## 6. Window and sidebar

### 6.1 Frame and page card

| Item | Spec |
|---|---|
| Window | radius 12 (drawn by macOS), background the Space color (`--sidebar-bg`), 1 px `--border` ring |
| Page card | inset `--content-inset` (8) from every window edge not taken by the sidebar or a strip; radius `--radius-md`; `--bg-primary`; `--elev-1`; clips its content |
| Tabs left | page card left = sidebar width (the sidebar includes its own 8 right padding) |
| Tabs right | page card left 8, right = sidebar width |
| Page change | new content fades in on `--motion-duration-normal` |
| Load bar | section 3.17, at the page card's top edge |

### 6.2 Header geometry

The sidebar's top line is 44 tall (`--top-strip-height`). It holds only the traffic lights, the sidebar toggle and navigation.

| Element | Spec |
|---|---|
| Traffic lights | 12 diameter, 8 apart, first at x 15, y 16 (`trafficLightsInset = 15` in `Sidebar.svelte` `.address-corner`); bottom edge at y 28 |
| Sidebar toggle | 28 icon button, 12 after the lights (x 79) |
| Spacer | flex 1 |
| Back, Forward, Reload | 28 icon buttons, 2 apart, the last one's right edge on the content column's right edge. Back and Reload never leave the line; on a narrow sidebar only an unavailable Forward gives way. Unavailable: `--disabled-opacity` |
| Address field | directly under the line at y 44, leaving 16 under the lights |

Minimum widths that keep the top line whole stay as in [DESIGN.md](DESIGN.md) (203 with the address in the sidebar).

### 6.3 Sidebar anatomy, top to bottom

The sidebar (`.tabs-surface`) is a column, padding 0 8 8 8, gap 8. The top line has `margin-bottom: -8px` so the address sits right under it.

1. Top line (6.2).
2. Address field (6.5).
3. Favorites grid (6.6).
4. Tab list, scrolling: pinned tabs, the pin divider, folders and stacks, today's tabs, the New Tab row (6.7 to 6.10). With the scrollbar hidden; mask fades 6 at the top, 8 at the bottom; padding 6 8 8 with margin -4 -8 0 so rows' focus rings and selected shadows are not clipped; rows 2 apart.
5. Live cards: call, media, meeting, in that order (6.11).
6. Update card (6.12).
7. Bottom bar: downloads button, Spaces, "+" (6.12).

Space change slides the tab list 24 px on `--motion-duration-overlay` spring; the sidebar color changes on `--motion-duration-normal`.

### 6.4 Metrics per width

| Element | Compact rail 84 | 220 narrow | 256 standard | 300 wide |
|---|---|---|---|---|
| Content column | 56 (14 each side) | 204 | 240 | 284 |
| Top line | lights centered (15 each side) at y 16, then the sidebar toggle centered under them (a fixed landmark, DESIGN.md); navigation leaves for the command bar | 44 | 44 | 44 |
| Address | site button 56 x 36 at y 40, radius `--radius-md`, `--bg-hover` + `--separator` ring, 18 px favicon | 204 x 36 | 240 x 36 | 284 x 36 |
| Favorites | 1 column, tiles 56 x 36, 4 apart, from y 86 | 4 columns, tiles 46.5 x 40, 6 apart | 55.5 x 40 | 66.5 x 40 |
| Tab row | 56 x 32, icon centered, no title, badges kept | 204 x 32 | 240 x 32 | 284 x 32 |
| Row inside a folder well | 50 | 198 | 234 | 278 |
| Live cards | hidden; the call's controls go to its tab's hover preview | 204 | 240 | 284 |
| Update card | 56 x 32 icon button, radius `--radius-md`, no text, no shine | 204 x 53 | 240 x 53 | 284 x 53 |
| Bottom bar | a column: downloads 28, Spaces 56 x 30 icon only 4 apart, "+" 28 | 32 tall | 32 | 32 |
| Space buttons | icon only | all 28 x 28, the active one's name hidden | active 80 with its name, others 28 | active 80, others 28 |
| Page card left | 84 | 220 | 256 | 300 |

- Dragging the sidebar edge under 150 folds it to the rail; past 150 unfolds it at its width. Width changes animate on `--motion-duration-overlay` spring.
- The rail never unfolds on hover. Every icon has a tooltip; a row's title shows in its hover preview after 220 ms.
- A folder in the rail is its folder icon (tile 32 high); clicking opens its tabs in a popover beside the rail: 280 wide, padding 6, radius `--radius-box`, `--elev-2`, a search field (margin 2 2 6), rows min 40 with 16 favicon, title and host (11 `--text-muted`); empty "No Matching Tabs" 12 `--text-muted`, centered, padding 16 0. A locked folder offers to unfold the sidebar to unlock it.

### 6.5 Address field

- 36 tall, padding 0 4, radius `--radius-md`, `--bg-hover`, ring `inset 0 0 0 1px var(--separator)`. Hover: `--bg-pressed`. Focus: ring.
- Leading: 22 icon button, site controls (opens the site drawer); pressed while it is open. Always visible.
- Text: a button, padding 0 6, ellipsis: host `--text-primary` 500, path `--text-muted`.
- Trailing: three 22 icon buttons (content blocking, screenshot with its menu, copy link), opacity 0, shown on field hover, focus-within or while one's menu is open, `--motion-duration-fast`. The tracker count goes in the content blocking tooltip, never a badge.
- In-field status: a confirmation replaces the address text for 1.4 s ("Link Copied" `--accent-ink` 500, a zoom level "125 %"); a new one replaces the last.
- On a Chrome Web Store page, an "Install" `sm` secondary button is added at the end.

### 6.6 Favorites

- Grid of 4 equal columns, gap 6, margin-top 2.
- Tile: 40 tall (36 in the rail), radius `--radius-md`, `--bg-hover`. Hover `--bg-pressed`. Current page: `--bg-selected` + `--elev-1`. Focus ring.
- Favicon 18, radius `--radius-xs`; a site without one shows its first letter, 10/700 on its derived color.
- Count badge (3.11) for unread items; equalizer at bottom 6, left 50% + 12 while audio plays.
- Edit favorite: a popover under the grid, 264 wide, padding 10, radius `--radius-lg`: 24 favicon + name field (focused), URL field (invalid: error state), "Use Current Page" ghost, then Cancel (ghost) and Save (primary, disabled while invalid) on the right.

### 6.7 Tab row

Anatomy (all tab types: web, terminal, agent):

| Part | Spec |
|---|---|
| Row | 32 tall, radius `--radius-md`, `--text-secondary` |
| Hit area | padding 0 6 0 8, gap 8 |
| Icon | 16, radius `--radius-xs`, ring `inset 0 0 0 1px color-mix(in srgb, black 8%, transparent)`: the favicon, else the domain's first letter (10/700) on its derived color; an agent shows the mascot; a terminal its tile |
| Title | 13/500, ellipsis, flex 1 |
| Accessory slot | right, padding-right 8, gap 4, 11 `--text-muted` tabular; one signal |
| Close | 20 icon button at right 6, top 6, hidden until hover; its hover `--bg-pressed` + `--text-primary` |

States:

| State | Spec |
|---|---|
| Hover | `--bg-hover`, `--text-primary`; the accessory fades out and the close button fades in (`--motion-duration-fast`) |
| Pressed | `--bg-pressed` |
| Selected | `--bg-selected` + `--elev-1`, `--text-primary` |
| Focus | ring, offset -2 |
| Loading | a 16 spinner replaces the icon (past 300 ms) |
| Sleeping | title `--text-muted` 400; icon `filter: saturate(0)`, opacity .55. No moon icon |
| Dragged | see 6.18 |

Signals, one per row:

| Signal | Form | Visible |
|---|---|---|
| Agent waiting | 7 px `--attention` badge on the icon | always |
| Page not responding | 7 px `--attention` badge on the icon | always |
| Failure (terminal exit, agent error, crashed page) | 7 px `--danger` badge on the icon | always |
| Camera on (call) | 12 px camera, stroke 1.5, `--success-text` | always |
| Call time | "12:04" after the camera, gap 4, `--text-muted` | selected row only |
| Audio, muted | 14 px speaker or muted speaker | always |
| Unread | 6 px `--text-secondary` dot | always |
| Shared tab | 14 px screen icon `--accent-ring`, tooltip "Shared" | always |
| Terminal command | the running command, mono 11, ellipsis ("zsh", "exit 2" when failed) | selected row only |
| Agent diff | `+184` `--success-text`, `-62` `--danger-text`, 11 mono, gap 4 | selected row only |
| Agent working | the mascot icon hops (2.11) | always |

- Accessory priority when several apply: camera, then audio or muted, then unread. Badges on the icon combine with any accessory.
- "Waiting for You" appears once, on the row of the agent concerned (its title line on the selected row, the badge otherwise). The Agents button carries no badge.
- A request tied to a tab lives in a single drawer; the row keeps only the badge.

### 6.8 Pinned tabs and the pin divider

- Pinned tabs are plain tab rows above the divider. A folder right under a pin gets margin-top 4.
- Divider: 17 tall, padding 0 8, a centered hairline of `--border`. Height and color transition `--motion-duration-normal`.
- Hover: an "Archive" button at right 4: 20 tall, padding 0 6, radius `--radius-sm`, 11/500 `--text-muted`, 11 px icon, gap 4, background `--sidebar-bg`; its hover `--bg-pressed` + `--text-primary`. It archives today's unpinned tabs.
- While dragging a tab: the line becomes 2 px `--accent-ring`; the Archive button hides; "Drop to Pin" 11/600 `--accent-ink` sits at right 8 on `--sidebar-bg` with padding-left 8.

### 6.9 Folders, wells and stacks

Folder row (tab row metrics):

| Part | Spec |
|---|---|
| Icon | 16 folder glyph: fill the folder color at 22%, stroke the folder color 1.3 (`--folder-accent`, guarded for contrast by `deriveFolderColorVariables`) |
| Title | 13/500 |
| Lock | 12 lock glyph `--text-muted` when locked; no count then |
| Count | 11/400 `--text-muted` tabular, when open and not empty; counts the subfolders' tabs too |
| Chevron | 11, stroke 1.8, `--text-muted`, margin-right 2; 0deg closed, 90deg open on `--motion-duration-normal` spring |

Open well:

- The header and its children sit in one continuous well: `--folder-well`, padding 0 3, the head row's top corners and the last child's bottom corners `--radius-box`, padding-top 3 on the head and padding-bottom 3 on the last child, no seam between rows.
- First-level tabs have no left margin: their icons align with the folder's icon; rows are 6 narrower than the column.
- A subfolder sits in a second, deeper well (`--folder-well` drawn again), inset 0 3 0 9, radius `--radius-md`; its rows indent 6.
- Opening expands the children from 0 on `--motion-duration-normal` spring; closing collapses them on `--motion-duration-fast`.
- Empty open folder: one 30-tall row, padding-left 32, 12 px `--text-muted` "Empty Folder".

Locked folder:

- Clicking a locked folder opens the unlock prompt inside its well: padding 6 6 4, column, gap 8.
- Unlock button: 28 tall, full width, `--accent-tint-14` background, `--accent-ink` text, 14 px fingerprint icon then "Unlock", on one line, not filled. Busy: a 12 spinner replaces the icon.
- Password field: the text field (32), placeholder "or password".
- Unlocked: a 22 "Lock Now" icon button at right 44, top 5, on hover only.
- The folder's page while locked: centered column 360: 32 lock icon, 20/600 title ("Banking Is Locked", the folder's name), body `--text-muted` line-height 1.5, then "Use Password" (secondary) and "Unlock with Touch ID" (primary, last).

Site stack: a row whose icon is up to three 16 tiles offset (+3,-3 at .45 opacity; +1.5,-1.5 at .7; 0,0); title = host; count 11 `--text-muted`; chevron -90deg closed, 0 open. Open, it uses the folder well.

### 6.10 New Tab row and the Agents button

- The last row of the list, margin-top 2, `--text-muted`: 16 plus icon, title 13/400 "New Tab".
- Trailing, right-aligned with the close buttons' column: a 22 icon button for a new terminal (tooltip "New Terminal `⌥⌘T`"), then the Agents button.
- Agents button: 22 icon button holding the outline mascot (stroke `currentColor`, no fill), `--text-muted` at rest, `--text-primary` on hover. No badge, no ring, no spinning ring. Tooltip "Agents, 1 Waiting for You `⌘J`" (the count part only when one waits). Shown whenever Agents are on.
- In the rail the row becomes a column: New Tab 28, terminal 28, Agents 28.
- The header never holds an Agents button.

### 6.11 Live cards

- Container above the update card: `--bg-selected` + `--elev-1`, radius `--radius-md`, clips; cards separated by an inset hairline of `--border`; each enters with the rise motion. Hidden in the rail.
- A card: padding 2; one 32-tall line, padding-right 4, gap 2.
- Title button: 28 tall, padding 0 6, radius `--radius-sm`, 12 px `--text-primary`, 16 favicon, gap 8, ellipsis; hover `--bg-hover`; activates the tab.
- Controls: 24 icon buttons.

| Card | Height | Controls |
|---|---|---|
| Call | 36 | mic, camera, hang up (danger tone); off state: `--danger-text` slashed icon |
| Call while sharing | 36 + 28 | second line: 14 px screen icon `--accent-ring`, "Sharing: <tab>" 12 `--text-secondary` ellipsis, "Share This Tab" ghost 22 when another tab is in view, Stop (`danger`, 22 tall, padding 0 8) |
| Media | 36 | previous, play or pause, next, mute; equalizer in the favicon slot while playing |
| Meeting | min 48 | padding 8 8 8 10, gap 8: calendar icon `--text-secondary`, title 12/500 ellipsis, "In 4 min" 11 `--text-muted` on one line, "Join" `sm` secondary (neutral, not violet); dismiss 18 round button (`--bg-tertiary` + `--elev-1`) at top 4, right 4, on hover only |

Real titles truncate with an ellipsis; nothing wraps.

### 6.12 Update card, downloads button, Spaces bar

Update card:

- Radius `--radius-md`, `--bg-selected` + `--elev-1`, padding 10 8 10 12, gap 10, flex row.
- Text: title 12/600 ("Lilo 0.22"), subtitle 12 `--text-muted` margin-top 2 ("Ready to Install").
- Button: `sm` primary "Restart" with a 12 icon: the view's single primary action.
- Shine: one sweep of a 40%-wide `color-mix(in srgb, white 10%, transparent)` gradient across the card, 1.2 s, when the card appears and on hover. Never on a timer. Off under Reduce motion.
- In strip layouts the update card stays at the end of the tab collection (DESIGN landmark).

Bottom bar: 32 tall, gap 4. Downloads at the left, Spaces centered between it and "+", "+" at the right.

Downloads button:

- 28 icon button, always visible (its menu is also the archived tabs).
- Rest: tray icon (downloads and archives).
- Downloading: a 16 arrow whose bottom stroke (10 x 1.5, radius 1, 4 under the icon center) fills with progress: track `--border`, fill `--text-primary`; paused fill `--text-muted`.
- Failed: icon `--danger-text`. Done: one 500 ms bounce (`--motion-ease-bounce`), then rest.
- Opens the downloads and archived popover (section 8.2) upward from its bottom-left corner.

Spaces bar:

| Part | Spec |
|---|---|
| Group | centered, gap 2 |
| Space button | 28 tall, radius `--radius-md`, 14 px icon (emoji or glyph), 12/600 |
| Inactive | padding 0 7, transparent, `--text-muted`, icon only; hover `--bg-hover` + `--text-primary` |
| Active | padding 0 10 0 8, `--bg-selected` + `--elev-1`, `--text-primary`, the name fades in |
| Motion | background `--motion-duration-normal`; padding on `--motion-duration-normal` spring |
| New Space | 28 icon button "+" |
| Drop target while dragging a tab | `--accent-tint-14` + `inset 0 0 0 1.5px var(--accent-ring)`, and a hint pill centered over the sidebar 50 above its bottom: 28 tall, radius `--radius-chip`, padding 0 12, `--bg-elevated`, `--elev-2`, 12 `--text-primary`, a 6 px dot in the Space's hue, "Move to Work"; rise motion |
| Switching | `⌃1` to `⌃4`, a click, or a two-finger swipe (6.20) |

### 6.13 The Space color

What a Space's color picker shows is what its window wears: the sidebar, the window frame and every swatch of the color (the picker's well and thumbs, the bottom bar, the strip, Settings) paint the same surface color, and everything on it stays neutral.

Derivation (`spaceSurfaceColor` in `sidebarTheme.ts`, mirrored by `NSColor+CSSHex.swift`, OKLab): keep the Space color's hue and chroma; raise its lightness (light) or lower it (dark) in 0.005 steps, giving up only the chroma sRGB cannot hold at that lightness, until every text level reads at its role's APCA target with less contrast than the level above it (three distinct steps), and Lilo's violet stands apart (Lc 15). The targets: primary Lc 60, also over the elevated fill; secondary Lc 60; muted Lc 45 (icons). Under Increase contrast the surface is derived again with that mode's targets: primary Lc 75 over the elevated fill, and secondary and muted pushed to Lc 75. Each level is measured as the theme guards it. A color that already meets the targets is painted as picked. Glass and Grain apply on top.

| Layer on the sidebar | Dark | Light | Token |
|---|---|---|---|
| Background | base | base | `--sidebar-bg` |
| Selected row, tile, card, active Space | white 10% + `--elev-1` | white 55% + `--elev-1` (a lighter shade of the Space color, not a white pill) | `--sidebar-selected` |
| Hover | white 6% | black 5% | `--sidebar-hover` |
| Pressed | white 8.5% | black 7% | `--sidebar-active` |
| Folder well | black 17% | white 38% | `--folder-well` |
| Text | `--text-primary`, `-secondary`, `-muted` (neutral) | same | `--sidebar-contrast`, `-secondary`, `-muted` |
| Accent | Lilo's violet | Lilo's violet | `--sidebar-accent` |
| Badge ring | 2 px of `--sidebar-bg` | same | |

- The page color, wallpaper and time of day modes go through the same derivation.
- Beyond the sidebar the Space color appears as an 8 px dot (menus, Little window, move hints) and in the Space editor, always as its surface color.
- The strip and the page toolbar take the same palette.

### 6.14 Layouts

Tab position (left, right, top, bottom) times address (with the tabs, above the page, hidden). Ten are drawn on the boards; right-hidden and bottom-hidden follow their siblings.

| Tabs | Address | Sidebar or strip | Page toolbar | Page card (x, y; at 1280 x 800) |
|---|---|---|---|---|
| Left | with tabs (default) | sidebar: lights, toggle, navigation, address | none | 256, 8 to 1272, 792 |
| Left | above page | sidebar keeps lights and toggle; navigation and address leave it | 44: Back, Forward, Reload at the page's left; address centered, max 680, 32 tall | top 44 |
| Left | hidden | sidebar keeps navigation; no address anywhere | none | top 8 |
| Right | with tabs | sidebar at the right without lights; toggle stays in it; address in it | 44 over the page column: lights at x 14, navigation, centered title 12/500 `--text-secondary` | 8, 44 |
| Right | above page | as above | 44: lights, navigation, address | 8, 44 |
| Right | hidden | as right with tabs, no address | 44: lights, navigation, title | 8, 44 |
| Top | with tabs | strip 44 at the top with navigation and address | none | 8, 44 |
| Top | above page | strip without navigation | 40 under the strip: navigation + address 688 x 32 centered | 8, 84 |
| Top | hidden | strip with navigation, no address | none | 8, 44 |
| Bottom | with tabs | strip 44 at the bottom with the address | 44 at the top: lights, navigation, title | 8, 44 to 756 |
| Bottom | above page | strip at the bottom without address | 44 at the top: lights, navigation, address | 8, 44 to 756 |
| Bottom | hidden | strip at the bottom without address | 44 at the top: lights, navigation, title | 8, 44 to 756 |

- With the address hidden, the page's buttons (site controls, content blocking, screenshot, copy link, extensions) wait behind one 28 icon button at the end of the top line and open in a row under it.
- With the sidebar hidden, nothing stays over the page; the left edge reveals it, `⇧⌘S` toggles it.
- A layout setting with no effect is disabled with a sentence saying why.
- The page toolbar is 44 in every layout (the bottom-tabs toolbar too; `MainWindowController.compactToolbarHeight` and the 36 px override in `global.css` change with it).

### 6.15 Horizontal strip

44 tall, padding 0 8, gap 4, background the Space color, the sidebar palette. Left to right:

| Part | Spec |
|---|---|
| Traffic lights | top strip only; 10 after them |
| Space pill | 30 tall, padding 0 8, radius `--radius-md`, 12/600, `--bg-selected` + `--elev-1`, 14 icon + name ("Hide Space Names" setting keeps the icon only); click cycles Spaces |
| Tool capsule | padding 2, radius `--radius-md`, `--bg-hover`: 26 icon buttons: sidebar toggle, then Back, Forward, Reload when there is no page toolbar |
| Address | 240 x 32, the address field anatomy |
| Divider | 1 x 16 `--border`, margin 0 4 |
| Favorites | 30 x 30 icon tiles, radius `--radius-md`, 16 favicon, hover `--bg-hover`; then a divider |
| Pinned | the same tiles; selected `--bg-selected` + `--elev-1`; state badges as on tab rows |
| Divider | 1 x 16 `color-mix(--accent-ring 55%)` before today's tabs |
| Tabs | 30 tall, `flex: 0 1 200px`, min 112, padding 0 6 0 8, radius `--radius-md`, gap 8, 12 px `--text-secondary`; hover `--bg-hover` + `--text-primary`; selected fixed 200, `--bg-selected` + `--elev-1` + `--text-primary`; close (20) on hover and on the selected tab; overflow masked by a 24 px fade at the right |
| New tab | 30 icon button; then the Agents button (28, outline mascot) |
| Trailing | 28 icon buttons: meeting Join (`--text-secondary`), mic, media play or pause, downloads; the update card's compact form at the end of the tab collection |

### 6.16 Page toolbar

- 44 tall, over the page column, the sidebar palette.
- Navigation: three 28 icon buttons at the page's left (after the lights when they are in the toolbar), 2 apart.
- Address: 32 tall, centered, max 680, the address field anatomy; its trailing actions as in 6.5.
- Title (address elsewhere): centered, 12/500 `--text-secondary`, ellipsis, padding-right 84 so it centers on the window.

### 6.17 Little window

- Radius 12, `--elev-3` + `--border` ring, the Space color background.
- Start: 420 x 380, a 44 title row, then the command panel (radius `--radius-box`) with a 52 field "Search or Enter Address".
- Page: 560 x 380; a 52 bar: centered address 220 x 30, split button "Open in <Space>" (primary, its menu lists the other Spaces); 2 px load bar; the page inset 6, radius `--radius-md`.
- Space menu: the menu (3.13), header "Open in Another Space", items with the Space icon and `⌃N`.

### 6.18 Drag and drop

| Phase | Spec |
|---|---|
| Start | after 4 px of movement |
| Lifted row | `--bg-elevated` + `--elev-2`, scale 1.02, follows the pointer; accessory and close hidden; no rotation |
| Insertion bar | 2 px `--accent-ring`, radius `--radius-2xs`, inset 6 left and right, at the row's top or bottom -2, ring 2 px of `--sidebar-bg` |
| Over a folder | the folder row `--accent-tint-14` + `inset 0 0 0 1.5px var(--accent-ring)`, `--text-primary`; drop files the tab |
| Over the pin divider | 6.8; drop pins or unpins |
| Over a Space button | 6.12; drop moves the tab to that Space |
| Over the page | split view zones: halves inset 8, radius `--radius-md`, `--bg-hover` + 1.5 px `--border` ring, 12/500 `--text-muted` ("Open on the Left", "Open on the Right", "Swap"); active `--accent-tint-18` + 1.5 px `--accent-ring` |
| Drop | the row settles on `--motion-duration-normal` spring; the cursor stays "grabbing" through the drag |

`#dnd-action-dragged-el` scale changes from 1.03 to 1.02; the tinted preview background in `global.css` becomes `--bg-elevated`.

### 6.19 Hover preview

- After 520 ms on a row (220 ms in the rail); nothing on a quick pass. Hides on click, on leaving the row, on scroll.
- Card: 280 wide, padding 12, radius `--radius-lg`, `--bg-elevated`, `--elev-2`; left = sidebar width + 6, aligned to the row; peek motion.
- Thumbnail 256 x 144, radius `--radius-md`, `--bg-primary`, ring `inset 0 0 0 1px var(--border)`.
- Title 13/600 margin-top 10; host 12 `--text-muted` margin-top 2.
- Footer: margin-top 10, padding-top 10, a top hairline; 12 `--text-muted` tabular, gap 8: 6 px state dot (`--text-muted`; amber or red per 2.3), state `--text-secondary` (flex 1), memory.

### 6.20 Two-finger swipe

- A horizontal two-finger swipe on the sidebar switches Space. The tab list follows at 0.5x the finger, its opacity falls to .5, and the sidebar color mixes toward the next Space in OKLab during the gesture.
- Past 90 px it commits (the list slides in from the side); under it, it snaps back on `--motion-duration-overlay` spring.
- Reduce motion: no follow; past 90 px the Space changes with a 150 ms fade.

### 6.21 Keyboard

- `⌘K` command bar; `⌥Tab` (or `⌃Tab` per Settings) recent tabs, releasing opens the chosen one; `⌃1` to `⌃4` Spaces; arrows move in the sidebar; `⌘T`, `⌘W` bound in the app.
- Focus rings everywhere; every tooltip shows its shortcut.

## 7. Command bar

| Part | Spec |
|---|---|
| Scrim | `--backdrop-dim` over the page area, fades on `--motion-duration-fast`; a click closes |
| Panel | 640 wide, centered on the page area, top = page top + 88; radius `--radius-box`; `--bg-elevated`; `--elev-3`; pop motion; one field, no scope chips, no preview pane, no footer, no Esc hint |
| Field row | 52 tall, padding 0 16, gap 10: 16 magnifier `--text-muted`, input 16 px (`--font-size-xl`), caret `--accent-ring`; placeholder "Search, enter an address or > command" |
| List | max-height 344, scrolls with edge fades; padding 4 6 6; a top hairline of `--border` |
| Section header | 12/500 `--text-muted`, normal case, padding 10 10 4 ("Recent", "Actions") |
| Row | 36 tall, padding 0 10, gap 10, radius `--radius-sm`, 13 px; selected `--bg-hover`; hover selects |
| Row icon | 20, radius `--radius-xs` (favicon, letter 10/700, Space icon on its hue, or action glyph) |
| Title | `--text-primary`; while typing, the unmatched part `--text-secondary` and the match `--text-primary` 600 |
| Detail | `--text-muted`, margin-left 8, same line, ellipsis |
| Trailing, not selected | the shortcut, 12 `--text-muted`, or a 10 chevron for a sub-level |
| Trailing, selected | the Enter action label 12 `--text-muted` + a 16 Return keycap, fading in on `--motion-duration-fast` |
| Empty result | padding 20 16, 13 `--text-muted`: "No Results.", "No Space Matches.", "Type a command to run in a new terminal." |

Content:

- Empty query: "Recent" (the 4 most recent tabs, the current one excluded) then "Actions" (3: Move Tab to a Space (sub-level), Ask an Agent `⌘J`, Copy Link `⇧⌘C`).
- Typing: first the query itself ("Open Address", Enter "Open", when it has a dot and no space; else "Search the Web", Enter "Search"); then up to 4 matching open tabs (detail = host, Enter "Go to Tab"); then matching actions, including those not shown when empty (Downloads and Archived Tabs `⌥⌘L`, Archive Unpinned Tabs, New Terminal `⌥⌘T`, Settings `⌘,`).
- Shell: a query starting with `>` gives one row: the command, detail "in a new terminal", Enter "Run", icon a terminal tile (`--terminal-tile-*`); it opens a terminal tab running it.
- Sub-level: "Move Tab" pushes a level. A crumb chip sits before the input: 22 tall, padding 0 8 0 6, radius `--radius-sm`, `--bg-hover`, ring `--border`, 12/500 `--text-secondary`, a 10 back chevron (stroke 2), gap 4. Rows are the other Spaces (20 icon on the hue, detail "N tabs", shortcut `⌃N`, Enter "Move"). Placeholder "Choose a Space".
- Keys: Up and Down move; Enter runs; `⌘⌫` closes the selected tab row; Esc, and Backspace in an empty field, go up one level; Esc at the root closes.
- Empty window: the command bar in place (3.5 large search), 180 from the page top, with a favorites grid under it (4 columns, gap 12, tiles 76 tall: 24 favicon + 12 px name) and recent conversations.

## 8. Floating surfaces

| Surface | Elevation | Radius | Padding | Motion in / out |
|---|---|---|---|---|
| Tooltip | `--elev-2` | `--radius-sm` | 0 8 | 600 ms delay, fade + 2 px / fade |
| Menu | `--elev-2` | `--radius-box` | 6 | pop / fade |
| Popover | `--elev-2` | `--radius-lg` | 6 | pop / fade |
| Downloads and archived | `--elev-2` | `--radius-box` | 6 | pop upward / fade |
| Drawer | `--elev-2` | `--radius-lg` | 16 | pop from the arrow / fade |
| Modal | `--elev-3` | `--radius-lg` | 20 | pop over the dimming scrim / fade |
| Toast | `--elev-2` | `--radius-chip` | 0 6 0 14 | rise / fade |
| Find bar | `--elev-2` | `--radius-box` | 4 | pop / fade |
| Tab switcher | `--elev-3` | `--radius-xl` | 14 | after 150 ms, pop / fade |
| Hover preview | `--elev-2` | `--radius-lg` | 12 | peek / fade |
| Link hover pill | `--elev-2` | `--radius-chip` | 0 10 | fade / fade |
| Status capsule (sharing) | `--elev-2` | `--radius-chip` | 0 4 0 12 | rise / fade |
| Tip | `--elev-2` | `--radius-box` | 10 8 10 12 | rise / fade |

Every surface: `.float-surface`, `--bg-elevated`, focus into it on open and back to its trigger on close; Tab stays inside a drawer or modal. Under Reduce motion every entrance is a 150 ms fade.

### 8.1 Toast

- Capsule at the bottom center of the page area, 20 above its bottom edge. One at a time, queued.
- Height 36, padding 0 6 0 14, gap 4, radius `--radius-chip`, `--bg-elevated`, `--elev-2`.
- Message: 13/500, max 340, ellipsis; margin-right 6 (10 without an action).
- Action: 26 tall, padding 0 10, radius `--radius-chip`, `--accent-ink` 500, gap 8, a small keycap (`⇧⌘T`, `⌘Z`, `⌥⌘L`); hover `--bg-hover`.
- Duration 5 s; 6 s for a notice to read. Dismissed by time or its action; no close button.
- Examples: "Tab Closed" + Reopen `⇧⌘T`; "Capture Copied" + Show; "Previous session restored after an unexpected quit." + Report (6 s).

### 8.2 Popovers

| Popover | Spec |
|---|---|
| Archived (and Surfaces sample) | under its 28 button; header title 13/600 + `--accent-ink` text button; rows 32; footer "Show All History `⌘Y`" |
| Downloads and archived | 296 wide, from the downloads button upward. Header 28: section header "Downloads" + 24 icon buttons Clear and Open Folder. Rows min 40, padding 4 6 4 8, gap 10, radius `calc(var(--radius-box) - 6px)`, hover `--bg-hover`: 32 file tile radius `--radius-sm` (type chip 9/700 `--on-color`), name 13/500, detail 11 `--text-muted` (failure `--danger-text`), progress bar 4; a done row shows Reveal on hover. Section "Archived": rows min 32, age 11 `--text-muted`, "Restore" ghost `sm`. Empty: "Closed and archived tabs come back here." |
| Extensions | 320 wide: title, "Pinned" header, rows min 34 (status pill, pin button `--accent-ink`), separator, rows with an inline "Allow" secondary `sm`; footer under a hairline: "Manage Extensions", "Add Extensions" (ghost) |
| Agents | 320 wide: title 600 + "New `⌘J`" secondary `sm`; sections "Waiting for You" (row with inline Allow primary + split menu, Don't Allow secondary), "Running" (detail + Space pill), "Done" (age). With no conversation, the button opens New directly |
| Details sheet (terminal, agent) | 340 wide, padding 14: title 600; mono path 12 `--text-muted` (last segment `--text-primary`); key-value grid 96 / 1fr, gap 8 12, 12 px, keys `--text-muted` (Engine, Branch, Command, Running Since, Changes with "View" `--accent-ink`); footer under a hairline: "Show in Finder", "Copy Path" (secondary) |

### 8.3 Drawer

- Floats over the page, anchored to its source by an arrow: a 12 square rotated 45deg, at left 22, top -6, ring `-1px -1px 0 var(--border)`. Width: the page width less 48, max 520. Nothing is pushed.
- Title 13/600; rows with a 28 icon tile (radius `--radius-sm`, `--bg-hover`; error: `color-mix(--danger 12%)`; ok: `color-mix(--success-text 12%)`); text 12 `--text-secondary`, the subject `--text-primary` 600.
- Buttons right: Cancel-like secondary ("Don't Allow"), then the default as a split button ("Allow", menu "Always Allow on This Site", "Never Allow"). Never a third button, never "Deny".
- Hint under the buttons, 11 `--text-muted` with small keycaps: "`⌘` Return Allow, Esc Don't Allow". `⌘Return` triggers the default, Esc the cancel.
- Variants (same anatomy): site permission, agent request, extension access (+ a detail line `--text-muted`), pop-up blocked (Keep Blocking, Always Allow), default browser (Later, Set as Default), failure.
- Site drawer (site controls): 330 wide; header padding 14 14 10: 28 favicon radius `--radius-sm`, host 600, "Secure Connection" 12 `--text-muted`, engine pill (neutral); sections padding 0 14: 3 metric tiles (padding 8 10, radius `--radius-md`, `--bg-hover`), permission rows 32 with selects; footer padding 10 14 on `--bg-hover` with the bottom radius.

### 8.4 Modal

- Centered on the page area over `--backdrop-dim`; blocking; no close button; Esc cancels, `⌘Return` the default.
- Width 400 (alerts) to 520 (forms); padding 20; title 17/600 -0.01em, an optional 24 favicon before it; body 13 `--text-secondary` line-height 1.5, margin-top 8.
- Buttons row, margin-top 20, `md` size, right-aligned: Cancel, then the default, last on the right. A destructive action that is not the default stands apart on the left in `danger`.
- Clear Browsing Data: a grouped box (section 4) of rows with checkboxes and a time-range select; buttons Cancel, then "Clear" in `danger` as the default (the destructive action is the default here).
- Page not responding: see section 13.

### 8.5 Find bar

- 360 wide at the top right of the page (12 from its top and right edges), padding 4, gap 2, radius `--radius-box`, `--elev-2`.
- Field (3.4, 32 tall, flex 1) with the count inside at its end, 11 `--text-muted` tabular ("2 of 7").
- 24 icon buttons: Match Case "Aa" (11/600; on: `--bg-pressed`), Previous, Next (disabled with no result), Close.
- No result: the field's error state; count "No Results" `--danger-text`.
- Enter and `⇧Enter` step; Esc closes. Matches use WebKit's find highlight.

### 8.6 Tab switcher

- `⌥Tab` (or `⌃Tab`); shows nothing before 150 ms, so a quick press-release switches without a flash. Over `--backdrop-dim`.
- Panel: radius `--radius-xl`, padding 14, `--elev-3`, centered on the page area. Header: "Recent Tabs" 13/600 + "Release the key to open." 12 `--text-muted`.
- Up to 5 cards, gap 10: 192 wide, padding 8, radius `--radius-box`; thumbnail 176 x 108 radius `--radius-md`; 16 favicon + title 12/500 (gap 6, margin-top 8); time 11 `--text-muted` indented 22.
- Chosen: `--accent-tint-14` + `inset 0 0 0 1.5px var(--accent-ring)`. Releasing the modifier opens it.

### 8.7 Link hover pill

- Bottom left of the page (12 from the edges), 24 tall, padding 0 10, gap 6, radius `--radius-chip`, `--elev-2`.
- 11 `--text-muted`, host `--text-primary` 500, path ellipsis. With `⌘` held: "Background Tab" `--accent-ink` + a 12 icon.
- Fades in and out on `--motion-duration-fast`.

### 8.8 Capture

- Screenshot menu from the address field's screenshot button: a menu 180 wide: "Full Page", "Visible Area", separator, "Selection...".
- Capture panel (screenshot editing): replaces the sidebar, 300 wide, padding 14, radius `--radius-lg`: title + two 24 icon buttons; "Tools" grid of 5 columns, gap 4, tools 32 tall radius `--radius-sm` with a 9 px shortcut letter at the bottom right, selected `--accent` fill + `--accent-text`; "Layers" rows min 32, 12 px, 12 color dot; footer: split "Save" (primary, last), "Copy" secondary, spacer, "Cancel" ghost. Order right to left: Save, Copy; Cancel at the left.
- After a copy or save: the toast "Capture Copied" (or "Capture Saved") with "Show".

### 8.9 Notices and status capsules

- One notice at a time at the top of the page area: a capsule `--radius-lg`, `--elev-2`, rows min 40, padding 6 6 6 14, gap 10, 12 px; the next ones collapse into a chip "2 More Notices" (22 tall) in the same capsule; expanded rows are separated by hairlines. Banner variant: radius `--radius-md`, `--bg-hover` + `--separator` ring. Error banner: `color-mix(--danger 12%)`, ring `color-mix(--danger-text 35%)`, text `--danger-text`.
- Status capsules (sharing, 12.2): rise in at the top center of the page.

## 9. Agents

### 9.1 Conversation screen

The page card holds the conversation; the sidebar is unchanged (the agent's row is selected). The address field shows a folder icon, "Agent" `--text-primary` 500, ", ~/project" `--text-muted`, and the branch 11 `--text-muted`.

| Part | Spec |
|---|---|
| Header | 48 tall, padding 0 12 0 20, gap 10, bottom 1 px `--separator`: 20 mascot + title 13/600; status pill (3.11: attention "Waiting for You", running, done); "Separate Copy" neutral pill 20 with a tooltip; spacer; context gauge + "34 %"; "Review" secondary `sm`; 28 more button |
| Transcript | scrolls; column max 720, centered, padding 28 32 24, gap 20 |
| User message | right-aligned, max 520, padding 10 14, radius `14 14 4 14` (`--radius-lg` corners, `--radius-xs` tail), `--accent-tint-14` background, 13 line-height 1.55; inline code mono 12 |
| Agent turn | gap 10; meta line 12 `--text-muted`: 14 mascot, "Agent" 600 `--text-primary`, the model name |
| Work summary | toggle 28 tall, padding 0 8, margin-left -8, radius `--radius-sm`, 12 `--text-muted`, hover `--bg-hover` + `--text-secondary`, 11 chevron: "Read 6 files, 2 searches, edited 3 files". Open: list padding-left 20, rows 24, verb 64 wide `--text-secondary`, mono path 11; rows rise in |
| Prose | 13 `--text-secondary`, line-height 1.65, paragraphs 10 apart; inline code mono 12 `--text-primary` |
| Diff card | radius `--radius-md`, `--bg-secondary`, ring `--border`; header 36, padding 0 8 0 12, bottom `--separator`: mono path 12, `+6 -9` 11 mono (`--success-text`, `--danger-text`), spacer, "Hide" / "Show Changes" filter-chip-style button 22, 24 icon button. Body mono 12, line-height 20, padding 6 0; line numbers 36 wide right-aligned `--text-muted` .7; added lines `color-mix(--success-text 8%)`, removed `color-mix(--danger-text 8%)`. Folds |
| Permission card | radius `--radius-box`, `--bg-elevated`, `--elev-2`, padding 14 14 12 16, rise: 6 `--attention` dot + "Run a Command" 600; command box mono 12, padding 8 10, radius `--radius-md`, `--bg-secondary`, `--separator` ring; cwd 12 `--text-muted`; buttons right: "Don't Allow" secondary, split "Allow" (menu "Always Allow", "Never Allow") |
| Running output | radius `--radius-md`, `--bg-secondary`, `--border` ring; header 34, padding 0 10 0 12, 12 `--text-muted`: icon, mono command `--text-primary`, elapsed tabular ("1.2 s"), spacer, small keycap "esc" + "to stop"; body mono 11, line-height 1.7, padding 8 12; lines stream in as they arrive, each fading up 3 px on `--motion-duration-normal` |
| Result row | 32 tall, radius `--radius-md`, `--bg-secondary`, `--separator` ring, 12 `--text-muted` ("89 tests passed in 1.9 s") |
| Answer | types in word by word as it streams, with a 7 x 14 `--accent-ring` block caret blinking only while typing |
| Turn footer | under 1 px `--separator`, 12 `--text-muted`: "Worked for 2 min 14 s, 3 files changed", spacer, "Copy Answer" ghost, "Review" secondary |
| Composer area | padding 0 24 20 |
| Plan tray | max 696, radius `--radius-box` top corners only, `--bg-hover`, `--separator` ring, padding 0 6 4, overlaps the composer by 4. Header 32, 12 px: icon, "Plan" 600, "2/4" `--text-muted`, the current step ellipsis `--text-muted`, a 64 x 4 progress bar (width on `--motion-duration-overlay` spring). Open list: padding 2 8 12 28, gap 8, 12 px. Steps: todo 12 circle ring 1.5 `--border`, `--text-secondary`; doing 12 spinner, `--text-primary` 500; done 12 `--accent` disc with an 8 white check (pops in), `--text-muted` struck through |
| Composer | max 720, radius `--radius-xl`, `--bg-secondary`, `--elev-2`, padding 12 12 8 14; input 13, placeholder "Reply, @ to add an item, / for commands"; toolbar margin-top 10, gap 4: attach 24, model chip (14 provider swatch radius `--radius-xs`), mode chip "Mode: Edit", spacer, send 28 radius `--radius-sm` (`--accent` + white with a draft, else `--bg-hover` + `--text-muted`, `--motion-duration-fast`) |

A conversation without a project (the agent works in a folder Lilo made for it) is for research and questions: no project, branch, "Separate Copy" or context gauge in the header, no mode or effort chip in the composer, only the model; placeholder "Ask a follow-up, @ to add a tab"; the empty conversation suggests "Research a topic...", "Compare options..." and "Explain a concept...".

Agent question (asked in the conversation): radius `--radius-xl`, padding 14: mascot with the amber badge, the question 500, attention pill "Waiting for You"; options padding 8 10, radius `--radius-md`, with a radio, title + detail, keycaps 1 to 9; buttons right: "Skip" ghost with an esc keycap, "Reply" primary with a Return keycap.

Ask bar (new conversation): radius `--radius-xl`, padding 12 12 10, `--elev-2`: placeholder 14 `--text-muted` "Ask an agent, @ to add an item"; toolbar: project ghost (only with "Work in a project folder" on), spacer, provider and model ghosts with chevrons, 28 round send (`--accent`).

### 9.2 Mascot

- Drawn from `MascotGlyph.svelte` and `AgentMascot.svelte`: a 22 viewBox, body circle r 9.25 filled `--on-color`, stroke `--agents` 1.5; eyes ellipses rx 1.8 ry 2.3 in `--agents`. The outline form (Agents button) strokes `currentColor`, no fill.
- Sizes: 16 (tab row), 20 (command bar, header), 24, 40 (empty page).
- Blink: once on appearance and on hover. Working: a 1 px hop every 700 ms and a slow look aside, while the agent works. Waiting: two halo pulses (`--agents`, 1.6 s, opacity .45 scale .85 to opacity 0 scale 1.5) when it starts waiting, then the static amber badge. All still under Reduce motion and when the window is unfocused.

### 9.3 Agents button

See 6.10: outline mascot at the end of the New Tab row, after the terminal button; no badge, no ring; tooltip with the waiting count and `⌘J`; its popover is 8.2.

## 10. System screens and Settings

### 10.1 Panel template (`SectionNavPanel`)

A system screen (Settings, History, Downloads, Processes, Diagnostics) replaces the sidebar with its own panel; the page area holds its content. No three-column layout. With tabs at the top or bottom, the screen opens as a tab with the same panel inside. The panel slides in from the side and back on `--motion-duration-overlay`.

| Part | Spec |
|---|---|
| Width | 256, padding 0 8 8 (the same column as the tab sidebar) |
| Top line | 44: traffic lights (6.2), then the close button at the right: 28 icon button, 14 X, `--text-muted`; Esc closes too |
| Title | 20/600 -0.015em, margin 2 8 10 (`PanelHeader`) |
| Search | the search field (3.5), 32, margin-bottom 10; placeholder per screen ("Search", "Search History"); Settings shows `⌘F` |
| Nav row | 30 tall, padding 0 8, gap 8, radius `--radius-md`, 13/500 `--text-secondary`; 16 icon (stroke 1.5) `--text-muted`; hover `--bg-hover` + `--text-primary`; selected `--bg-selected` + `--elev-1` + `--text-primary` (icon too); rows 1 apart |
| Count | right, 11/600 `--text-muted` tabular; an error count `--danger-text` |
| Group label | the section header style (12/500 `--text-muted`), padding 14 8 4 |
| Separator | 1 px `--separator`, margin 8 8 |
| Command row | one nav-styled row after the last separator for the screen's command ("Clear Browsing Data...", "Open Folder", "Record a Session") |

`SectionNavPanel` and `PanelHeader` must change: title 16 to 20 with the tracking; nav rows 28 to 30 with the selected `--elev-1`; group labels to the section header style; counts 600; Settings uses the same panel with its close button and title (the boards' Settings sidebar lacks them: follow the code).

### 10.2 Page area

| Part | Spec |
|---|---|
| Column | centered in the page card, padding 28 40 56; max width 760 (History, Downloads, Processes, Diagnostics), 640 (a Settings section), 680 (a Settings sub-screen) |
| Header | flex, gap 10, min-height 28, margin-bottom 16 |
| Title | 20/600 -0.015em, `--text-primary` |
| Note | 12 `--text-muted`, margin-top 4, under the title ("42 pages, 12 sites", "Changes apply right away") |
| Actions | after a flex spacer, right: `sm` ghost or secondary text buttons, the main one last |
| Group header in a list | the section header style, padding 16 10 4; optional 12/400 hint after it |
| List row | 34 tall, padding 0 10, gap 10, radius `--radius-md`; hover `--bg-hover`; hover-only actions are 24 icon buttons, opacity 0 to 1 on `--motion-duration-fast` |
| Selected rows | `--accent-tint-22`; their muted text becomes `--text-secondary` |
| Selection bar | bottom 20, centered, 40 tall, radius `--radius-box`, `--bg-elevated`, `--elev-3`, padding 0 6 0 14, gap 6, 13/500: "2 pages selected", actions, a 24 X to deselect |

The page area always holds its screen's content; it is never blank or showing an unrelated page. A system screen edits live: no Cancel and Save pair.

### 10.3 Settings anatomy

- Panel (10.1) with the title "Settings", search with `⌘F`, and the nav in order: General, Appearance, Tabs and Spaces, Audio and Video, Privacy, Extensions (count), group "Tools": Terminal, Agents; separator; Advanced. Icons: lines, half circle, sidebar, speaker, shield, puzzle, terminal, mascot outline, gear.
- Page: title, note, then sections: each a section header and a grouped box (section 4).
- Search results list matching rows across sections with their section as a group header; no row is selected in the nav.

### 10.4 Settings sections

Controls are listed in order. "Note" is the text under the title.

**General** (note "Changes apply right away")

| Section | Row (title / description) | Control |
|---|---|---|
| Browser | Default browser / "Lilo opens links from other apps." | neutral pill, `--success-text` dot "Lilo is the default browser", or `sm` "Set as Default" |
| | Import from another browser / "Bookmarks, history, cookies and extensions." | `sm` "Import..." |
| | Language / "Menus and dialogs change at next launch." | select "System (French)" |
| Links from other apps (hint "The first matching rule decides") | Open links in / "When no rule applies." | select "Current Space" |
| | rule rows: 20 favicon, `--text-muted` "Host is" or "URL contains", the value | select (Little Window, a Space) + 22 remove X |
| | Add Rule | add row |
| Search | Search engine / "Address bar and command bar." | select |
| | Search suggestions / "What you type is sent to the engine." | toggle |
| | Preload top result / "Loads a frequent site while typing. More memory and data." | toggle |
| | Engines and keywords / "Add, reorder or remove engines." | `sm` "Manage..." (sub-screen) |
| Downloads | Download folder | select with a 14 folder icon |
| | Ask where to save each file | toggle |
| Lilo | Lilo 0.21.0 / "Checked today at 09:12. macOS WebKit." | `sm` "Check" |
| | Install updates automatically / "Installed when Lilo restarts." | toggle |
| | Keyboard shortcuts / "Change any shortcut." | `sm` "Edit..." (sub-screen) |

**Appearance**

| Section | Row | Control |
|---|---|---|
| Theme | System, Light, Dark | 3 thumbnails 120 x 76 |
| | App icon / "Only Classic follows macOS dark, tinted and clear icon styles." | 9 icon tiles (Classic, Night, Frost, Blueprint, Riso, Pixel, Neon, Graphite, Candy) |
| | Seasonal icon / "A festive icon around holidays like Halloween." | toggle |
| Layout | Tabs / "Where your tabs, Spaces and favorites live. You can also drag the bar to another edge." | 4 thumbnails 96 x 60: Left, Right, Top, Bottom |
| | Address / "Hidden, the command bar takes addresses." | segmented: With the Tabs, Above the Page, Hidden |
| | (Top and Bottom only, nested) Hide Space names / "The bar shows each Space by its icon alone." | toggle |
| Pages | Default zoom / "For pages without their own zoom." | select "100 %" |
| | Minimum font size / "Page text is never shown smaller." | select "None" |

No "Smoother scrolling" or refresh-rate option, ever: pages always render at the display's full rate.

**Tabs and Spaces** (note "4 Spaces, 2 profiles")

| Section | Row | Control |
|---|---|---|
| Spaces (hint "Drag to Reorder") | per Space: 20 tile (Space hue 22% + 8 dot), name, "14 tabs" | profile pill + ghost "Edit" (opens the Sidebar editor) |
| | New Space | add row |
| Profiles (hint "Cookies, sign-ins and extensions kept apart") | per profile: 28 round avatar in the profile's color, name, "3 Spaces, 4 extensions" | 24 more button |
| | Agents (muted avatar) / "Works in a throwaway profile, erased after each session." | none |
| | a field "Profile Name" | `sm` "Create" |
| Inactive tabs | Keep Loaded / Balanced (recommended) / Save Memory, each with a description | radio rows, top-aligned |
| Tabs and windows | Keep everything in one window | toggle |
| | Open on an empty window | toggle |
| | Little window shortcut | keycaps `⌥⌘N` + toggle |
| | Peek links from pinned tabs | toggle |

**Audio and Video**

| Section | Row | Control |
|---|---|---|
| Playback | Automatic picture in picture | toggle |
| | (nested) Calls go | segmented: In the Sidebar, Floating Window |
| | Autoplay / "Applies to pages opened next." | segmented: Allow All, Block if Sound, Block All |
| Calls | Match devices to displays | toggle |
| | (nested) per display combination: title, a grid Camera / Microphone / Output (12, gap 4 12) | ghost "Forget" |

**Privacy** (note "5 of 5 types blocked")

| Section | Row | Control |
|---|---|---|
| Content blocking | Block ads and trackers | toggle |
| | (nested, each with a description) Trackers, Cookie banners, Dangerous sites, Pop-ups and social widgets, Regional ad lists | toggle each |
| Lists and exceptions (only when blocking is on) | Filter lists / "4 lists, updated today at 08:40" | `sm` "Update" |
| | per site exception: favicon, host, "Blocking turned off from the address bar" | ghost "Block Again" |
| | Never-blocked requests | mono field, 220 wide |
| Site permissions | Notifications, Camera and microphone, Location (16 icon each) | select (Ask, Never Ask) |
| | Per-site settings / "Permissions, zoom and data of 24 sites." | ghost "View" + chevron (sub-screen) |
| Protection | Always use a secure connection | toggle |
| | Ask sites not to sell my data (GPC) | toggle |
| | Prevent cross-site tracking | toggle |
| | Relock folders after | select "5 minutes" |
| Browsing data | Clear site data on quit | toggle |
| | Clear browsing data | `danger-text` "Clear..." (opens the modal, 8.4) |

**Extensions** (note "3 extensions in Personal")

| Section | Row | Control |
|---|---|---|
| Installed (header holds the profile select) | per extension: 28 tile, name + version `--text-muted`, description or "Version 2.4 available" | primary `sm` "Update" when available, toggle, 24 chevron button "Details" (sub-screen) |
| | Add Extensions | add row |
| Updates | Update extensions automatically | toggle |
| | Check for updates / "1 update available. Last checked at 09:12." | `sm` "Check" |
| Passwords | Password manager (28 tile) | `sm` "Change..." |

**Terminal** (note "Changes apply to every terminal tab")

| Section | Row | Control |
|---|---|---|
| Terminal | Terminal tabs | toggle |
| | Theme / "Follows each Space's color and keeps it legible." | select "Follow the Space" + ghost "Import..." |
| | Font | select "System (SF Mono)" + select "13 pt" |
| | live preview: mono 12, line-height 1.6, padding 12 14, radius `--radius-md`, margin 0 14 14, the terminal palette | no row |
| | Scrollback per terminal / "10 MB is about 100,000 lines." | select "10 MB" |
| | Option key | select "Left Option as Meta" |
| Behavior (only when on) | Notify when a long command finishes | toggle |
| | Keep the Mac awake during commands | segmented: No, Yes, Even with Lid Closed |
| Lid closed (only with "Even with Lid Closed") | System helper | pill `--success-text` dot "Allowed" |
| | Stop below battery level | select "20 %" |
| | Stop after | select "4 hours" |
| | Pause other apps | toggle |

**Agents** (note "Lilo ships no AI")

| Section | Row | Control |
|---|---|---|
| Conversations | Conversations with your agents | toggle |
| | (nested) Notify when an agent is done | toggle |
| | (nested) Work in a project folder | toggle, off |
| | (nested) System prompt: two choice cards (Lilo, The agent's own), each a radio + 3 lines of 12 px with 12 icons | choice cards |
| | (nested, Lilo's prompt chosen) Lilo's prompt | `sm` "Edit..." |
| Agents that use Lilo | Let agents use Lilo | toggle |
| | (nested) Ask before sending, paying, deleting or publishing | toggle |
| | (nested) Always allowed, then host rows (20 favicon) | 22 remove X |
| Apps that can use Lilo (only when on) | Claude Code (pill, `--accent-ring` dot "Acting"), Codex ("Set Up..."), Claude Desktop (`--success-text` dot "Connected"), Cursor ("Not Installed") | ghost "Remove", or `sm` "Connect" (disabled when not installed) |
| | Other agents / "Any other MCP client" | `sm` "Copy Configuration" |

**Advanced** (note "For development and testing")

| Section | Row | Control |
|---|---|---|
| Developer tools | Show Develop menu | toggle |
| | Process manager | `sm` "Open" |
| | Diagnostics | `sm` "Open" |
| | Design system | `sm` "Open" |
| | Load unpacked extension | `sm` "Choose a Folder..." |
| | Replay the tour | `sm` "Replay" |
| WebKit flags (hint "2 changed") | Changed flags | ghost "Reset All" |
| | per flag: mono 12 name, a "Changed" pill when changed | toggle |
| | a last row with the description only | |

### 10.5 Settings sub-screens

The Settings panel stays, its parent section selected. Column max 680. A breadcrumb sits above the title: the parent 12/500 `--text-secondary` (hover `--text-primary`, a link back), a 10 chevron (stroke 1.5) `--text-muted`, gap 4, margin-bottom 6. Esc goes back to the parent before closing Settings.

| Sub-screen (crumb) | Content |
|---|---|
| Search Engines (General) | Note on how keywords work. Section "Engines" (hint "Drag to Reorder"): rows with a drag handle (`--text-muted`, grab cursor), 20 favicon, name 13/500 + keyword keycap (mono, margin-left 6), URL template under it (mono 11 `--text-muted`); the default shows a "Default" pill, others a hover-only ghost "Make Default"; a 24 more button. Inline add form, then ghost "Add Engine" under the box (margin-top 10). Section "Suggestions": Search suggestions toggle |
| Keyboard Shortcuts (General) | Note "Click a shortcut, then press keys. Esc cancels, Delete removes." Toolbar (margin-top 16, gap 10): search field flex 1, ghost "Reset All". Section "Control-Tab": Tab order, segmented Recent, Sidebar Order. Sections Tabs, Navigation, Windows: rows with a keycap group at the right. Recording: the keycap group becomes a box with `0 0 0 2px var(--accent-ring), 0 0 0 5px var(--accent-tint-14)`, radius `--radius-sm`, padding 2 8, 12/500 `--accent-ink` "Type the keys". Conflict: a row on `color-mix(--attention 8%)`, gap 10, a 14 `--attention` icon, 12 `--attention-text` "`⌘D` is already used by Add to Favorites.", ghost "Cancel" then primary "Replace". Changed: a "Changed" pill after the title, hover ghost "Reset" |
| Per-Site Settings (Privacy) | Two columns, gap 20, margin-top 16. Left 230: search field; label "Sites (24)" 12/500 `--text-muted`; list rows padding 8 10, 20 favicon, host 13/500, detail 11 `--text-muted` ellipsis; list max 448 with a bottom fade. Right: 28 favicon + host 16/600 + "Changed Dec 4 at 16:20" 12 `--text-muted`; sections Permissions (Camera, Microphone, Screen Sharing, Notifications, Location: selects), Zoom (segmented minus, "110 %" min 52, plus, + ghost Reset), Data (stored data size, ghost "Clear"). Footer: `danger-text` "Reset All Settings for This Site" (margin-top 16) |
| Extension Details (Extensions) | Header card: padding 14, radius `--radius-box`, `--bg-hover` + `--separator` ring, gap 14: 44 tile radius `--radius-box`, name 16/600 + version `--text-muted`, description 12 `--text-muted`, "On" 12 `--text-muted` + toggle. Update banner: margin-top 10, padding 10 12, radius `--radius-md`, `--accent-tint-14`, `--accent-ink` icon, 12 text, primary `sm` "Review". Sections: Site access (segmented All Sites, Chosen Sites; host rows with 16 favicon + remove X; field + "Add"), Permissions (16 icon + text rows), Keyboard shortcuts (keycaps or "None"), Options (Allow in private Spaces toggle; Chrome Web Store "Open"). Footer `danger-text` "Remove Extension..." |

## 11. Pages

The template is 10.1 and 10.2. Copy stays Lilo's existing wording.

### 11.1 History

- Panel: title "History", search "Search History", nav All History, Today (count), Yesterday, Last 7 Days, Older; group "Sites": host rows; group "Terminals": cwd rows; separator; command row "Clear Browsing Data..." (Lilo's copy; fit it with layout, never shorten it).
- Header: "Today", note "42 pages, 12 sites". Group headers by part of day ("This Afternoon", "This Morning").
- Row (34): time 40 wide, 11 `--text-muted` tabular; 16 favicon; title 13/500 ellipsis; host 12 `--text-muted`; spacer; hover actions Open in New Tab, Delete from History (24 icon buttons).
- Selection: rows select with click and `⇧`/`⌘` click; the selection bar shows "2 pages selected", "Open in New Tabs", `danger` "Delete", deselect X.

### 11.2 Downloads

- Panel: title "Downloads", nav All Downloads (count); separator; command row "Open Folder".
- Header: "All Downloads" + ghost "Clear Finished". Groups: In Progress, Today, Yesterday.
- Row: auto height, padding 8 10, gap 12: file visual 32 x 38, radius `--radius-sm`, `--bg-tertiary`, `--separator` ring, with a type chip at its bottom (9/700 `--on-color`, padding 1 4, radius `--radius-2xs`, a color per type); name 13/500; detail 12 `--text-muted` margin-top 2 ("31.2 MB of 48 MB, about 20 s, example.com"); progress bar 4, margin-top 8.
- Accessory per state: downloading "Pause"; paused "Resume"; failed (detail `--danger-text` "Failed: disk full") "Retry"; file missing (visual opacity .5, name `--text-muted`, "File moved or deleted") "Download Again"; done: hover Show in Finder + more. Hover X: Cancel or Remove from List.

### 11.3 Processes

- Panel: title "Processes", search "Search Tabs", nav Tabs, Sleeping, System (counts).
- Header: "Tabs", note "15 active tabs, 2.7 GB total".
- Memory bar (3.17); legend 12 `--text-muted`, 8 px squares radius `--radius-2xs`, gap 16.
- Notice: margin 16 0 8, padding 10 12, radius `--radius-md`, `--bg-hover` + `--separator` ring, 14 icon, text, `sm` "Put to Sleep".
- Table header: 28, padding 0 10, 11/500 `--text-muted`, bottom hairline; the sorted column `--text-primary` + a 9 sort glyph. Columns: Tab (flex), Memory 72, CPU 52, right-aligned tabular.
- Row 36: 16 favicon, title 500, optional pill ("Playing Audio", "Frozen", attention "Not Responding"), `--text-muted` detail ("process shared with 2 tabs"), hover actions Show and more, then the numbers.
- Unresponsive row: `color-mix(--attention 7%)` fill, CPU in `--attention-text`, inline `sm` "Reload" + `danger-text` "Force Quit".
- Footer 12 `--text-muted`: "And 9 other tabs under 80 MB."

### 11.4 Diagnostics

- Panel: title "Diagnostics", search "Search the Log", nav Startup, Memory, Log (an error count in `--danger-text`); separator; command row "Record a Session".
- Header: "Startup" + ghost "Refresh" + secondary "Copy Report" (last).
- Stat tiles: 4 in a row, gap 12, margin-bottom 24; tile radius `--radius-box`, padding 14, `--bg-hover` + `--separator` ring; value 22/600 -0.02em tabular; label 12 `--text-muted`. Error tile: `color-mix(--danger 8%)` fill, `color-mix(--danger 25%)` ring, value `--danger-text`, link "Open Log" 12/500 `--accent-ink`.
- Waterfall: group header "Launch on Dec 5 at 09:02" + hint "The longest step is highlighted." Axis 10 `--text-muted`, ticks 0 to 500 ms, bottom hairline, grid lines every 25%. Rows 30, gap 12: label 190 wide `--text-secondary`; bar 10 tall, radius `--radius-2xs`, `--text-muted` at 55%; the longest step's bar `--accent-ring` and its label 600 `--text-primary`; duration 52 wide `--text-muted`.
- Footer box (margin-top 28): Process Manager row + `sm` "Open".

### 11.5 What's New

- A modal sheet over `--backdrop-dim`: 680 wide, radius `--radius-xl`, `--bg-elevated`, `--elev-3`, centered on the page area. No close button; Esc or the button closes it.
- Hero: 200 tall, the release art.
- Body padding 24 28 8: version 12/500 `--accent-ink` ("Lilo 0.22.0"); title 22/600 -0.02em; lede 13 `--text-muted` line-height 1.5; highlight cards (gap 12, margin-top 16): radius `--radius-box`, padding 14, `--bg-hover` + `--separator` ring; 32 icon tile radius `--radius-sm`, `--bg-elevated` + `--elev-1`, `--accent-ink` icon; title 13/600 margin-top 10; body 12 `--text-muted` line-height 1.45. Then a link line 12/500 `--text-secondary` "Everything in this update" + `--text-muted` "14 changes" + chevron.
- Footer padding 16 20 20 28: 12 `--text-muted` "Find it again in Help, What's New." at the left; `md` primary "Resume Browsing" at the right.
- Highlights come from the `changelog-draft` skill's What's New entries.

## 12. Sharing

### 12.1 Picker

- A modal over `--backdrop-dim`: 780 wide, radius `--radius-lg`, `--bg-elevated`, `--elev-3`.
- Header padding 16 16 0 20, gap 10: 20 site favicon, "<host> wants to share" 14/600, a 28 close X (label "Cancel").
- Bar padding 14 20 10, gap 12: segmented Tab, Window, Entire Screen (`role="tablist"`); a 220 search field "Search Tabs" in Tab mode only.
- List: 420 tall, scrolls, padding 4 14 14, top hairline. Section labels: the section header style, margin 16 6 6 (first 2). Grid of 3 columns, gap 14 (displays: 2 columns).
- Card: padding 6, radius `--radius-box`, gap 8, hover `--bg-hover`. Preview 16:10, radius `--radius-md`, ring `--separator`; selected `0 0 0 2px var(--accent-ring), 0 0 0 5px var(--accent-tint-14)`. "Sound Playing" badge at the preview's bottom right (6 in): 18 tall, radius `--radius-chip`, `color-mix(in srgb, black 55%, transparent)`, `--on-color` 10 px. Caption: 16 favicon, title 12/500 ellipsis, sub 11 `--text-muted`.
- Sections: Tab mode "Suggested" (3) then "Current Space, Work"; Window mode "Open Windows"; Screen mode "Displays".
- Footer padding 12 16 12 20, top hairline: toggle "Share Audio Too" + hint 11 `--text-muted` ("Only this tab's sound, never the call voices."; window and screen: "macOS will ask once. Call voices are never shared."); then `md` ghost "Cancel" and `md` primary "Share", last on the right.

### 12.2 Live sharing

- Call card (6.11) gains its share line.
- Tab rows: the call's tab shows its camera; the shared tab a 14 `--accent-ring` screen icon (tooltip "Shared").
- Shared tab in view: the page card gets an inset 2 px `--accent-ring` ring; a status capsule at the top center, 14 down: 32 tall, padding 0 4 0 12, gap 8, `--bg-elevated`, `--elev-2`, 12/500: 6 `--accent-ring` dot, "Shared with meet.example.com", a `danger` capsule "Stop" 24 tall (radius `--radius-chip`).
- Another page in view: the capsule reads "You're sharing <tab>" `--text-muted` + an `--accent-tint-14` / `--accent-ink` capsule button "Share This Tab Instead". The call's own tab in view: no capsule.
- Stop anywhere ends sharing: the line, the ring, the icon and the capsule go.

## 13. Errors

### 13.1 Shared template

Inside the page card, a centered column, max 420, text centered:

| Part | Spec |
|---|---|
| Glyph tile | 52 x 52, radius `--radius-lg`, `--bg-hover` + `--separator` ring; 26 icon `--text-secondary`; margin-bottom 16. Amber (certificate): tile `color-mix(--attention 12%)`, icon `--attention`. Red (dangerous): `color-mix(--danger 12%)`, icon `--danger-text` |
| Title | 20/600 -0.01em |
| Body | 13 `--text-muted`, margin-top 6, line-height 1.45 |
| Host | mono 11 `--text-muted`, margin-top 12; on certificate cases a 12 `--attention` lock before it |
| Actions | margin-top 20, gap 8, `md` buttons, centered as a group; secondary first, the default primary last on the right; Return triggers the default |
| Footer | margin-top 16, 12 `--text-muted`: a "Details" disclosure (10 chevron) revealing the mono code at .8 opacity, or a risk link (underlined `--text-secondary`, offset 3) |

### 13.2 The twelve cases

Actions are listed left to right; the last one is the default.

| # | Case (code) | Icon | Title | Body | Actions | Footer |
|---|---|---|---|---|---|---|
| 1 | Server not found (-1003) | magnifier | Server Not Found | Check the URL or your DNS settings. | Go Back, Try Again | (board: "Did you mean ...?", not built) |
| 2 | No Internet (-1009) | Wi-Fi | No Internet Connection | Check your Internet connection and try again. | Try Again, Show Saved Copy | (board: automatic retry note, not built) |
| 3 | Timed out (-1001) | clock | Connection Timed Out | The server took too long to respond. | Show Saved Copy, Try Again | Details: NSURLErrorDomain -1001 |
| 4 | Not secure (-1202) | lock, amber | Connection Not Secure | This site's certificate is invalid or expired. Someone could be impersonating it. | Show Certificate, Go Back | "Understand the risk?" + link "Continue Anyway" |
| 5 | Secure connection failed (-1200) | lock, amber | Secure Connection Failed | Can't establish a secure connection with this site. No exception is possible. | Go Back | Details: NSURLErrorDomain -1200 |
| 6 | Connection failed (-1004) | plug | Connection Failed | The server refused the connection. It may be down or under maintenance. | Show Saved Copy, Try Again | Details: NSURLErrorDomain -1004 |
| 7 | No saved copy (-1008) | box | No Saved Copy | This page isn't in the cache. Try again once the connection is back. | Go Back | (board: automatic retry note, not built) |
| 8 | Blocked (104) | shield, red | Page Blocked | Lilo's existing copy for a dangerous or blocked site | Go Back | "A false positive?" + link "Open Without the Blocker" (if Lilo offers it) |
| 9 | Could not load (WebKitErrorDomain 102) | warning triangle | Can't Load the Page | The server sent a response Lilo can't display. | Go Back, Try Again | Details: WebKitErrorDomain 102 |
| 10 | Page not responding | pause circle | "<host> isn't responding" | You can wait or reload it. Your other tabs work normally. | Close Tab (left, apart), Wait, Reload | "Stuck for 12 s" from 5 s, with a 12 spinner |
| 11 | Not responding again | pause circle | "<host> got stuck again" | Second time in a row. On some sites the content blocker is the cause. | Report (left, apart), Reload, Reload Without the Blocker | "Stuck for 31 s" |
| 12 | Crash recovery | restore arrow | (toast) Previous session restored after an unexpected quit. | | Report (toast action) | |

- 10 and 11 are a modal (8.4) over the page, which dims (`filter: saturate(.3)`, opacity .45): 400 wide, a 36 glyph tile radius `--radius-md` with a 20 `--attention` pause icon before the 17/600 title, body 13 `--text-muted`, counter 11 `--text-muted` margin-top 8, `md` buttons. The tab row carries the amber badge meanwhile.
- 12 is a toast (8.1), 6 s, with "Report"; no close button.
- Case 2's Show Saved Copy and case 7 exist only when Lilo has a cached copy.

## 14. Onboarding

Flow: Welcome, Usage, Import (Passwords is a sub-step of Import), Your Lilo, Agents (skipped when Usage is "For Browsing"), Arrival.

### 14.1 Welcome

- The whole window `--bg-primary` with a radial accent glow (ellipse 60% 55% at 50% 42%, `color-mix(--accent 22%)` dark, 16% light, to transparent); traffic lights.
- Centered column: the flower mark 132 (blooms once on appearance, 1.1 s spring from scale .85 rotate -12deg; a fade under Reduce motion); headline 28/600 -0.022em, margin-top 40, "Welcome home."; line 17 `--text-muted`, margin-top 10, "Shall we bring your things over?"; `md` primary "Get Started", margin-top 32; hint 12 `--text-muted`, margin-top 16: Return keycap "to start", esc keycap "to skip".
- Elements rise 8 px in sequence (120 ms apart) on `--motion-duration-overlay` spring.

### 14.2 The sheet

- Centered over the window, over `--backdrop-dim`; it keeps its place across steps: center and top edge fixed, content cross-fades (`--motion-duration-normal`), height grows downward, width changes (Your Lilo) on `--motion-duration-overlay` spring.
- 600 wide (Your Lilo 720), max-height 720, radius `--radius-xl`, `--bg-elevated`, `--elev-3`.
- Top 48, padding 0 12 0 24: progress dots (gap 6; 6 x 6 radius `--radius-chip`; todo `--border`; done `--text-muted`; current widens to 18, `--accent-ring`, `--motion-duration-normal` spring); a 28 close X "Later" (jumps to Arrival).
- Body padding 8 40 8, scrolls. Title 22/600 -0.02em line-height 1.2; subtitle 13 `--text-muted` line-height 1.5, max 470, margin-top 8.
- Footer padding 16 20 20 24, gap 8: ghost "Back" at the left, spacer, ghost "Skip" when offered, primary at the right; `md` buttons.

### 14.3 Steps

| Step | Title / subtitle | Content | Footer (left to right) |
|---|---|---|---|
| Usage | How will you use Lilo? / The welcome adapts; everything can be changed in Settings. | 3 option rows (5), gap 10, margin-top 28: For Browsing ("Your favorites, your style, the essentials"), With My Agents ("Claude, Codex or Cursor beside you"), For Developing ("All of it, plus the terminal") | Back, Continue |
| Import | Bring your favorites / Pick the browser you used; Lilo copies bookmarks and history and keeps you signed in. | Browser option rows (padding 10 14, 28 tiles radius `--radius-sm`) with what each holds ("2 profiles, 14 extensions"); label "What to import, from the Personal profile" 12/500 `--text-muted`; a 2-column checklist (rows 30, padding 0 10, radius `--radius-md`, checkbox 3.8, count 12 `--text-muted` at the right): Bookmarks, Open Tabs, History, Stay Signed In, Extensions; with Stay Signed In on, a note box (padding 10 12, radius `--radius-md`, `--bg-hover`, 12 `--text-muted`) "macOS will ask to keep your sign-ins: click Allow."; an option row "Your Passwords" opens Passwords | Back, Skip, Import |
| Passwords | Your passwords / Lilo keeps no password; add the manager you already use. | grouped box, rows padding 8 12, 28 tiles radius `--radius-sm`, title 500 + detail: iCloud Passwords ("Soon" pill), NordPass, Bitwarden, 1Password, Proton Pass, Dashlane, KeePassXC, each `sm` "Add" or a `--success-text` dot pill "Added" | Back, Done (returns to Import) |
| Your Lilo (720) | Your Lilo / A style and a place for your tabs; the window follows your choices. | Left column, gap 16: labels 12/500 `--text-muted` + segmented Theme (Auto, Light, Dark), Tabs (Left, Right, Top, Bottom), Color swatches (5); right: a live preview 268 x 168 in a well (padding 10, radius `--radius-lg`); the window behind repaints live. Then label "The essentials" (margin 24 0 8) + grouped box: Block ads and trackers (toggle, "recommended"), Open links in Lilo (`sm` "Use Lilo" or a "Done" pill) | Back, Continue ("Let's Go" when browsing) |
| Agents | Your agents / Agents work in their own Agents Space; Lilo ships no AI. | grouped box: Let agents use Lilo (title 500, toggle); when on, label "On This Mac" + box: Claude Code, Codex, Cursor (`sm` "Connect" or "Connected" pill), Other MCP client + ghost "Copy Configuration" | Back, Let's Go |

No "Smoother scrolling" step or option.

### 14.4 Arrival

- No sheet. The window is the user's.
- Tip near the command bar entry: padding 10 8 10 12, radius `--radius-box`, `--elev-2`, 12 px, max 320: a 6 `--accent-ring` dot, "Press `⌘T` to search or type an address." with keycaps, a 20 close X.
- Toast (8.1, 6 s): "Welcome to Lilo." (plus "Your agents can connect to it." when Agents are on). No OK button.
- Later tips arrive in context, the first time the user does the thing.

## 15. Mockup shortcuts, not intent

- **Placeholder content.** Letter favicons stand in for real favicons: use real ones, letters only when a site has none. Names, hosts, sizes and times are invented `example.com` data.
- **Invented copy** not in Lilo: on error pages "Did you mean ...?", the automatic retry, "page blocked by the blocker"; the onboarding import summary of imported quantities; the 0.21.0 What's New highlight text.
- **Canvas-only behaviour.** `⌘W` and `⌘T` were unbound on the canvas: bind them in the app. The downloads button disappearing after about 8 s is mockup timing: it is always visible. The meeting was renamed "Revue UI" to fit 256: real titles truncate gracefully.
- **Copy.** History's "Clear History..." was shortened from Lilo's "Clear Browsing Data...": keep Lilo's copy and solve the fit with layout or wording.
- **Settings sidebar.** The boards' Settings sidebar lacks the title and close button the page panels have: follow the code (`SectionNavPanel`).
- **Board sizes.** Heights such as 1190 or 1220 fit a whole section on the canvas. In the app, content scrolls.
- **The Agents board** puts an Agents button with an amber dot beside Reload, and the Features board an inline "Refuse" or third "Always" button: superseded by 6.10 and 8.3.

## 16. Not built yet

Proposals from the boards that are not in Lilo. Implement one only if small; otherwise leave it out and list it in the area's report. Verify first.

| Proposal | Verify first |
|---|---|
| Downloads page sections beyond All Downloads (In Progress, Sites, Open Folder) | what the downloads store can group by |
| Diagnostics "Memory" section content | what diagnostics collect today |
| Processes "Free 0.2 GB" legend | that free memory is measured, not estimated |
| History grouping of consecutive visits ("3 more pages", a 20-tall capsule) | the history query cost |
| The shortcuts preset segment (Lilo, Arc) | that an Arc preset table exists |
| Window and whole-screen sharing in Lilo's own picker | that ScreenCaptureKit allows it without the macOS picker; until then the picker offers tabs only |
| Error-page footers: "Did you mean", automatic retry | invented copy; not built |
| Filter chip (3.10) | a screen that needs it |
| Space editor as a popover (Features board) | Lilo keeps its Sidebar editor; restyle it with these tokens instead |
| Drawers inline under the address (Features copy) | drawers float with an arrow (8.3) |
| Live call share line, picture in picture docked in the sidebar, edit-favorite popover, extension pinning, Space editor materials (Plain, Glass, Grain) and time of day | restyle where they exist; do not add them |

## 17. Open points

- **Hairline.** Decisions ask for 0.5 px hairlines on Retina; no token holds it. Until one exists, lines are 1 px.
- **Command bar field.** The Components board draws a 44 tall field with a 14 px input; the Command boards 52 and 16 px. This document follows the Command boards.
