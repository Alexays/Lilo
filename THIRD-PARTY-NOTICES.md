# Third-party notices

Lilo is MIT-licensed (see [LICENSE](LICENSE)). It bundles or depends on the
following third-party components, which keep their own licenses.

## Stitch

- Built from the Stitch commit pinned in `Cargo.toml` (https://github.com/Alexays/Stitch), linked statically into
  Lilo, with its helper programs beside it
- License: Mozilla Public License 2.0; the source of every file of that commit is at the link above
- Links V8 (BSD-3-Clause) with its components, Stylo (MPL-2.0) and the other crates its own
  `THIRD-PARTY-NOTICES.md` lists

## Chrome DevTools front end

- The `devtools-frontend.zip` of the Chromium snapshot pinned in the `Makefile` (`make devtools-frontend`
  downloads it, English only) (https://chromium.googlesource.com/devtools/devtools-frontend), bundled as
  is: pages open it as their DevTools
- License: BSD-3-Clause - Copyright 2014 The Chromium Authors; it bundles further components (CodeMirror,
  Lighthouse, Puppeteer, among others) under their own licenses, listed in its source

## libghostty-vt (Ghostty)

- Built from the Ghostty commit pinned in the `Makefile` (`make vt-build` downloads that build, `make vt-build-source` compiles it)
  (https://github.com/ghostty-org/ghostty) and linked statically into Lilo
- License: MIT - Copyright (c) 2024 Mitchell Hashimoto, Ghostty contributors
- Bundles simdutf (Apache License 2.0 or MIT), Highway (Apache License 2.0 or
  BSD-3-Clause) and uucode (MIT)

## Chrome UI bundle

`lilo-ui/` lists only build tools and type definitions in its
`package.json`. What ends up in the bundle the app ships:

- **Svelte** (https://github.com/sveltejs/svelte), its client runtime compiled
  into the bundle. License: MIT - Copyright (c) 2016-2025 Svelte Contributors
- **clsx** (https://github.com/lukeed/clsx), used by the Svelte runtime for
  `class` attributes. License: MIT - Copyright (c) Luke Edwards

## Readability.js

- File: `crates/lilo-app/src/tools/readability.js`
- Origin: Mozilla's Readability library, based on Arc90's readability.js
  (https://github.com/mozilla/readability)
- License: Apache License 2.0 - Copyright (c) 2010 Arc90 Inc. The full license
  text is referenced in the file header.

## Public Suffix List

- File: `lilo-ui/src/lib/topLevelDomains.gen.ts`, the top-level domains `make top-level-domains` reads
  from https://publicsuffix.org/list/public_suffix_list.dat
- License: Mozilla Public License 2.0 (https://mozilla.org/MPL/2.0/)

## Terminal color presets

`crates/lilo-app/src/terminal/theme.rs` carries the color values of these published
palettes, all MIT-licensed: Catppuccin, Tokyo Night, Dracula, Solarized,
Gruvbox, Nord, One Dark and GitHub's Primer colors.

## Fonts and icons

The app ships no font: its interface and terminal use the macOS system fonts.
Its icons are Lilo's own SVGs and Apple's SF Symbols, which macOS provides.
The setup's passwords step shows each password manager's own extension icon,
taken from its Chrome Web Store package by `make password-manager-icons` into
`lilo-ui/public/password-managers/`; each logo belongs to its owner and only
names that product.

The landing site (`site/`) serves **Nunito**
(https://github.com/googlefonts/nunito), `site/public/fonts/nunito-latin-wght.woff2`,
under the SIL Open Font License 1.1 - Copyright 2014 The Nunito Project Authors.
The license text is in `site/public/fonts/OFL.txt`.

## Filter lists

At runtime Lilo can download public filter lists (EasyList, EasyPrivacy, and
uBlock Origin asset lists) to power content blocking. These lists are fetched
from their official distribution points and are not redistributed with Lilo;
they remain under their own licenses (GPLv3 and others).

Lilo understands uBlock Origin and AdGuard filter syntax and resource names,
but includes none of their code.
