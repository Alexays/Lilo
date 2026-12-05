# Styles

`global.css` holds the theme: every color, size and timing token, declared on `:root` and
redeclared for dark mode, Increase contrast and Reduce transparency. `utilities.css` holds the
accent and text tints and the few classes shared across components. Components use these
tokens instead of literal values. The yardstick is macOS: when in doubt, match what a
first-party app does. [docs/DESIGN.md](../../../docs/DESIGN.md) sets which size, radius and
height each element takes; this file only maps those rules to tokens.

`src/styles/tokens.test.ts` (run by `make ui-test`) fails when a component's `<style>` block or
the stylesheet `lib/tooltip.ts` injects has a literal hex/`rgb()`/`hsl()` color, a px
`border-radius` or a px `font-size`. Files that paint fixed artwork (onboarding illustrations,
theme previews, the always-dark screenshot surfaces) are allowlisted there by name.

## Type

| Token | Size | Use |
| --- | --- | --- |
| `--font-size-3xs` | 9px | Counters on an icon badge |
| `--font-size-2xs` | 10px | Text inside thumbnails only |
| `--font-size-xs` | 11px | Counts, keycaps, pills |
| `--font-size-sm` | 12px | Details, buttons, selects, segmented controls, tooltips, section headers |
| `--font-size-md` | 13px | Body text, row titles, fields, popover titles (the macOS body size) |
| `--font-size-lg` | 14px | Emphasized rows |
| `--font-size-body-lg` | 15px | Onboarding body |
| `--font-size-xl` | 16px | The sidebar panel title |
| `--font-size-2xl` | 20px | A system screen's page title |
| `--font-size-3xl` | 22px | Editor and diagnostics titles |
| `--font-size-headline` | 28px | Onboarding headlines |
| `--font-size-display` | 56px | The onboarding wordmark only |

Weights: `--font-weight-regular` (400), `-medium` (500, titles of rows and buttons),
`-semibold` (600, headings and emphasis), `-bold` (700, badges and section labels).

## Spacing

`--space-2`, `-4`, `-6`, `-8`, `-10`, `-12`, `-16`, `-20`, `-24`, `-32`: the name is the
value. Layout spacing follows the 4px grid of DESIGN.md; `-2`, `-6` and `-10` are insets
inside controls. Odd values are reserved for 1px hairlines.

## Radii

| Token | Value | Use |
| --- | --- | --- |
| `--radius-2xs` | 2px | Progress bars, thin indicators |
| `--radius-xs` | 4px | Small favicons, chips inside a row, a tooltip's keycap |
| `--radius-sm` | 6px | Controls (buttons, selects, segmented controls), icon buttons, square chips, keycaps, tooltips |
| `--radius-md` | 10px | Page, cards, highlighted rows, fields, thumbnails, banners |
| `--radius-box` | 12px | Grouped boxes of rows (Settings, drawers), app tiles and icon tiles of 32px and up |
| `--radius-lg` | 14px | Popovers, drawers, modals, containers of `md` rows |
| `--radius-xl` | 16px | Floating bars outside the popover family (the sidebar's bottom bar) |
| `--radius-chip` | 999px | Pills and round badges |

A box nested in a padded one takes its parent's radius less the padding, as
`calc(var(--radius-md) - var(--space-2))` in `UiSegmented`. The popover family keeps its own
`--float-radius-*` tokens (`tip`, `card` and `popover` alias `sm`, `md` and `lg`). Every popover
is `.float-surface.float-popover`: it opens on `--motion-duration-overlay` with the spring and
leaves with `popoverOut` (`lib/motion/restingTransitions.ts`), a fast fade.

## Controls

`--control-height-sm` (24px: `UiButton`, `UiSplitButton`, `UiSelect`, the `UiSegmented` track,
popover buttons), `--control-height-md` (28px: header icon buttons, navigation and popover rows),
`--control-height-lg` (32px: `UiTextField`, `UiSearchField`, plain list rows). Buttons, selects
and segmented controls share `--radius-sm` and `--font-size-sm`. A shortcut is the global
`.keycap` class in `utilities.css`, `.keycap.sm` (16px) in tooltips, buttons and toasts. Menus are
`.float-surface.menu` with `.menu-item` rows. Icons are 12px
(in rows and buttons), 14px (row icons) or 16px (panel headers and toolbars), drawn with a
stroke of about 1.5px on screen.

States share one recipe:

- hover `--bg-hover`, pressed `--bg-pressed`; a secondary button hovers and presses to
  `--bg-pressed`, a primary one brightens on hover and darkens on press
- disabled `opacity: var(--disabled-opacity)` and `cursor: default`
- focus `outline: var(--focus-outline)` with `outline-offset: 1px`, or `-2px` on a box that
  clips its painting; text fields instead take an `--accent-ring` border and a tinted halo

Prefer the `components/ui/Ui*` building blocks over hand-rolled controls.

## Color

Text, four steps: `--text-primary` (titles), `--text-secondary` (body),
`--text-muted` (details, placeholders, hints), `--text-faint` (inactive glyphs only, never
reading text); [DESIGN_SYSTEM.md](../../../docs/DESIGN_SYSTEM.md) gives each one's contrast. The base is a near-neutral grey (C 0.006, H 285)
and the accent is Lilo's single violet, which `--agents` and `--tile-lilo` share. Surfaces: `--bg-primary`, `--bg-secondary`, `--bg-elevated`, hover and active as
above. Lines: `--border` around controls, `--separator` between rows. Status:
`--accent`/`--accent-ink`, `--danger`/`--danger-text`, `--success`/`--success-text`,
`--warning`, `--attention`. Fixed roles: `--on-color` for text on a saturated fill (white),
`--accent-text` on the accent, `--on-pastel` for dark ink on a light fill, the
`--terminal-tile-*` set for terminal tab icons, the `--tile-*` system colors of the
browsing data chart, `--diff-added`/`--diff-removed`, `--hue-wheel`.

Tints mix a token with `transparent` (`color-mix(in srgb, var(--accent) 12%, transparent)`);
`utilities.css` names the common ones (`--accent-tint-*`, `--text-primary-tint-*`). A white or
black sheen uses the same notation with the `white`/`black` keyword. Floating surfaces
(`.float-surface`) reset the text and hover tokens to the app palette, since the sidebar tints
them per Space.

## Elevation

Four steps, nothing between them: flat (no shadow), `--elev-1` (a control, a chip, a toggle
knob, the segmented pill), `--elev-2` (a popover, a menu, a floating card) and `--elev-3` (a
modal, the command bar). Each is a hairline, a short shadow and a cast shadow, plus a 1px top
highlight in dark. Only steps 2 and 3 blur what they cover. `--shadow-control` and `--shadow-sm`
alias step 1, `--shadow-md`, `--float-shadow` and `--chrome-floating-shadow` step 2,
`--chrome-overlay-shadow` step 3. An inset ring (`inset 0 0 0 1px var(--border)`) is a border,
not an elevation.

## Motion

Durations: `--motion-duration-fast` (120ms, hover and press; `--transition-fast` is it with
`ease`), `-normal` (200ms, a toast, a switch, appearing content), `-overlay` (220ms, popovers,
modals, panels and layout morphs).
A transition takes one of these durations (`tokens.test.ts` checks it); only keyframe
animations such as spinners keep their own. Easings: `--motion-ease-standard`, `-organic`,
`-spring`, `-bounce`. Reduce motion and Low Power Mode collapse every animation and transition
globally in `global.css`. With Reduce motion a surface that appears (modal, drawer, toast,
switcher) fades in on `--motion-duration-reduced` (150 ms) instead, as
[DESIGN.md](../../../docs/DESIGN.md) asks: its fallback rule is `!important` to beat the global
one, and its Svelte transitions take 150 ms when `prefersReducedMotion()` is true.
