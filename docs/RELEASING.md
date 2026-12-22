# Releasing

How a Lilo release is cut, from version bump to published DMG. Maintainer-only; day-to-day contribution flow is in [CONTRIBUTING.md](../CONTRIBUTING.md).

## Preconditions

- `main` is green in CI and `make validate` passes locally.
- The `release` environment secrets listed below are configured (first release only).

## Version bump

Contributors record user-visible changes with `make change`. Changie stores each note in
`.changes/unreleased/` and each prepared release in `.changes/vX.Y.Z.md`. Make downloads a pinned
native binary and verifies its SHA-256 checksum. Release tooling uses Python's standard library.
To prepare a release:

```bash
make release-status
make release-version
make validate
```

`make release-status` previews the next release and checks the changelog and app versions without
writing files. `Fixed` and `Changed` notes select a patch bump, `Added` selects minor, and `Breaking`
selects major. When notes request different bumps, the largest wins.

### Changelog entries

A release's changelog entry is drafted, reviewed and merged like code. It is drafted locally with
Claude Code: the `changelog-draft` skill in `.claude/skills/` reads `make changelog-context`, writes a
draft, and `make changelog-draft DRAFT=<file>` checks it and turns the pending notes into a website story in `site/src/content/releases/<version>.json`, What's New
highlights in `lilo-ui/src/components/whatsnew/releaseHighlights.json`, and their copy in every
language catalog. Merge it before `make release-version` so the app ships with its highlights: the
website keeps the entry out of sight until its release is published. Review it for what only a
person can judge. The tool checks that every note has a place and quotes it exactly, not that the
story is the right one.

`make release-status` warns when a feature release has no entry, and `make release-version` refuses to
cut it: draft the entry first. To ship without one, run `make release-version NO_ENTRY=1`; What's New
then shows the complete notes. A missing entry can be drafted after the release with `RELEASE=x.y.z`; merging it
publishes the entry on the website, through the usual deployment of `main`. A release of fixes alone
has no entry.

`make changelog-media RELEASE=x.y.z` renders the media of the entry's highlights from their plans and shots. A
highlight without media stays text-only, and the [release media guide](../release-media/README.md) explains how to
write its plan.

`make release-version` collects the pending notes into a release file, consumes the fragments, and
regenerates `CHANGELOG.md`. It updates `VERSION` in `crates/lilo-app/app.conf` and the version of the
interface's package and lockfile. `make site-generate` then builds the Astro website,
including its changelog page and app metadata, in the git-ignored `site/dist/` directory.
It increments `BUILD` in the same file once for each release it collects, or when the app version
differs from Changie's latest release. Installed copies compare this build number, so every release needs a
larger one. It reads and checks every file before consuming the fragments, and running it again
without new fragments leaves both versions alone. `scripts/package-app.sh` puts both in the app's Info.plist and in what the app reads of itself.

For a release with visual highlights, add its translated story to
`site/src/content/releases/<version>.json`. Each highlight names the release notes
it describes. A story may omit its `capture` and show no recording. Otherwise
`make release-version` runs the story's capture scenario when its media is missing, then builds the website. Demo stories record local sample pages
in English and French and both appearances. Native stories use reviewed frames
from installed Lilo; `make site-release-import` encodes their WebP and poster.
The pilot uses a real native Peek capture on public pages. Optional actions appear
with the feature text. Review the recordings and copy with the prepared notes, and commit the
versioned assets and their `capture.json` source record together. Existing captures
are preserved; normal website builds and `make validate` do not recapture them.
See [the website guide](../site/README.md#release-stories-and-recordings) for
capture and replacement commands.

Review the generated notes and version changes, then commit them together. The initial
`.changes/v0.1.5.md` contains all earlier published entries, with their dates and compare links.
Edit a prepared release's file and run `make release-version` to regenerate the changelog.

### In-app highlights

The app bundles the prepared notes matching its version during `make ui-build` and
shows them once after an update. **Help > What’s New** reopens them. New installations finish
onboarding without an additional update introduction.

Every highlight shows a visual: the drawing its `illustration` names in `WhatsNewArt.svelte`, which a
captured film replaces. `make changelog-draft` refuses a highlight without a drawn illustration.

To add visual highlights, add the exact version to
`lilo-ui/src/components/whatsnew/releaseHighlights.json`. Its headline, introduction and up to
three highlights reference keys under `whatsNew.releases` in **every** shared language
catalog. Use a benefit-led heading and one or two sentences per highlight. The static local
illustrations live in `WhatsNewArt.svelte`; a new illustration also needs a recognized identifier
in `releaseNotes.ts`. Keep illustrations decorative and communicate the change in the copy.
A highlight can show a film, a loop or an image instead: give it an `id` and a `media` kind, and
add its files under [`release-media/assets/`](../release-media/README.md).

Without an entry for that version, the sheet opens the complete notes in a compact maintenance
layout. An older version's highlights are never reused. The complete notes retain their original
English text, labelled as such in the other languages. The sheet reads its bundled `release-notes.json` on
opening; it makes no request to the public website or update feed.

Run `make ui-preview`, then open `/preview/?open=whatsnew` to inspect the installed release.
Add `&theme=dark` or `&tabs=top` to check another appearance or tab layout.

## Tag and push

```bash
git tag vX.Y.Z
git push origin main vX.Y.Z
```

Pushing a `v*` tag triggers `.github/workflows/release.yml`.

## What CI does

The release workflow runs only in `Alexays/Lilo` (never in forks), on the GitHub-hosted `xcode-27` image (macOS 27, Xcode 27; `macos-26` has no Xcode 27):

1. Checks the tag is a prepared release: its `.changes/vX.Y.Z.md` exists, `VERSION` matches it, `make release-status` passes, and `main` already has the tagged commit.
2. Builds the UI with `npm ci --ignore-scripts`. The checkout keeps no token.
3. Fetches the engine: Stitch at `STITCH_COMMIT` and its V8, WebRTC and ANGLE archives of both architectures (`make stitch-archives`, each checked against the checksum Stitch pins). Stitch is private, so this step alone gets `STITCH_TOKEN`.
4. Runs `make app` for both architectures, ad hoc: everything compiles before a signing secret is in reach.
5. Imports the Developer ID certificate into a temporary keychain, then runs `make dmg` with it: the programs are not compiled again, the app is assembled and signed with the hardened runtime and a secure timestamp, and the pinned [dmgbuild](https://github.com/dmgbuild/dmgbuild) packages it with the installer window from `scripts/dmg/` (`settings.py` and the committed background, regenerated from `background.html` by `make dmg-background`).
6. Signs the DMG and notarizes it, a single submission whose ticket also covers the app inside, and staples the DMG. The app itself is not stapled: a copy taken out of the DMG and first opened offline relies on Gatekeeper's online check, and updates download the stapled DMG. The job then checks the staple and has Gatekeeper (`spctl`) assess the DMG and the app on its read-only mount, so a release users would be refused never reaches the draft.
7. Runs `make appcast`: Sparkle's `generate_appcast` (checked against a pinned sha256) writes `appcast.xml`, signed with `SPARKLE_ED_PRIVATE_KEY`. It lists only the new version, without deltas, which Lilo does not apply. Every Lilo requires a valid EdDSA signature of both the feed and the DMG.
8. Creates a **draft** GitHub release with the DMG, the appcast and `Lilo-symbols.zip` (the programs with their symbols, for crash reports) attached, its notes taken from the tag's `.changes/vX.Y.Z.md`. Installed copies read the appcast from the latest published release, so they see the update once the draft is published.

## Secrets

They are secrets of the `release` environment, which only `v*` tags may deploy to, so no workflow pushed on another branch can read them.

| Secret | Contents |
|--------|----------|
| `APPLE_CERT` | base64-encoded `.p12` Developer ID Application certificate |
| `APPLE_CERT_PASSWORD` | password for the `.p12` |
| `APPLE_NOTARY_TEAM_ID` | Apple Developer team ID |
| `APPLE_NOTARY_APPLE_ID` | Apple ID for notarytool |
| `APPLE_NOTARY_PASSWORD` | app-specific password for notarytool |
| `SPARKLE_ED_PRIVATE_KEY` | Sparkle EdDSA private key that signs `appcast.xml` |
| `STITCH_TOKEN` | fine-grained token with `contents: read` on `Alexays/Stitch`, the engine's private repository |
| `HOMEBREW_TAP_TOKEN` | fine-grained token with `contents: write` on `Alexays/homebrew-tap`, used by `homebrew.yml` |
| `DISCORD_WEBHOOK_URL` | incoming webhook URL for Lilo's Discord release channel, used by `discord.yml` |

### Discord announcements (once)

In the Discord channel that should receive release notes, open **Edit Channel > Integrations >
Webhooks**, create a webhook named **Lilo Releases**, and copy its URL. In `Alexays/Lilo`, add it as
the `DISCORD_WEBHOOK_URL` Actions secret under **Settings > Environments > release**.

Publishing a stable `vX.Y.Z` GitHub release runs `.github/workflows/discord.yml`. It posts the published
release's notes and a link to that release, so edits made to the draft are included. GitHub's
reference-style compare links are converted for Discord. Notes longer than Discord's 4,096-character
embed limit end with a link to the full changelog. Mentions in release notes do not ping members.
Drafts, prereleases and the `ghostty-vt-*` tooling releases are skipped.

The job fails if the secret is missing or Discord rejects the message. Rerunning it sends another
announcement; editing the GitHub release does not send one. `make release-test` checks the formatting,
release filtering and error handling without contacting Discord.

### Sparkle key (once)

The update feed and its signatures are in Sparkle's format. `make appcast` downloads Sparkle's tools at a pinned version into `build/`; run `bin/generate_keys`: it stores the private key in your login keychain and prints the public key. Put the public key in `UPDATE_KEY` (`crates/lilo-app/app.conf`) and commit it; export the private key with `bin/generate_keys -x sparkle.key` and store its contents as the `SPARKLE_ED_PRIVATE_KEY` secret.

## Packages

```bash
make app              # build/app/Lilo.app
make nightly          # build/app/Lilo Rust Nightly.app
make dmg              # build/app/Lilo.dmg, or Lilo-Rust-Nightly.dmg with NIGHTLY=1
make update-test      # an update from a loopback feed, in a temporary folder
make app-check        # the packaged app on a throwaway folder, home and keychain
make release          # the universal DMG, signed, notarized and stapled, and its appcast
```

One `cargo build` in the `embed` profile makes `lilo-app`, `lilo-mcp` and Stitch's four programs, for this Mac's
architecture except in `make release`. `scripts/package-app.sh` then assembles and signs the app from them, the
interface, the DevTools front end and `crates/lilo-app/resources/`. The Shortcuts actions come from
`crates/lilo-app/intents.json`, compiled by Xcode's tools. `Contents/Resources/package.json` tells the app its
build, its data folder and its update feed; without that file, `lilo-app` runs from the source tree on `~/.lilo`.

| | Lilo | Nightly |
| --- | --- | --- |
| Identifier | `fr.arouillard.lilo` | `fr.arouillard.lilo.rust-nightly` |
| Data, in `~/Library/Application Support` | `Lilo` | `Lilo-Rust-Nightly` |
| Updates | the appcast of the releases, at launch and at most hourly, installed on request or on quit | none |

`Lilo.app` opens the installed Lilo's data, and a newer engine converts its site storage for good: to try a build, use
the Nightly, or set `LILO_PROFILE` to another folder.

Signing is ad hoc unless `LILO_SIGN_IDENTITY` names an identity. The hardened runtime is on either way. `make release`
also needs `LILO_NOTARY_PROFILE`, a `notarytool` keychain profile, and `SPARKLE_KEY_FILE`, the file of the
[update key](#sparkle-key-once).

An installed copy takes the update when its build number is larger and the same team signed it.

## Publish checklist

1. Publish the draft release. CI already checked its DMG with `stapler` and `spctl`.
2. Publishing runs `.github/workflows/homebrew.yml`, which bumps the `lilo` cask of the
   `alexays/tap` Homebrew tap to the new version and the DMG's sha256, so
   `brew install --cask alexays/tap/lilo` and `brew upgrade` pick it up.
3. Publishing also runs `.github/workflows/discord.yml`, which announces the release and its notes
   in the Discord channel configured by `DISCORD_WEBHOOK_URL`.

## Rollback

A published release reaches every copy within the hour (Lilo looks at launch, then at most hourly) and installs on its next quit. If it is broken:

1. Set the release back to draft: `gh release edit vX.Y.Z --draft`. `releases/latest/download/appcast.xml` then serves the previous release's appcast, so copies that have not updated yet stay on it. A draft's assets are not public, so the Homebrew cask, still bumped to the broken version, fails to install until the fix ships.
2. Lilo never downgrades: copies already updated keep the broken version until a newer one ships. Fix the problem and release a new patch version, never the same tag again.
