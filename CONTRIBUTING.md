# Contributing to Lilo

Thanks for wanting to make Lilo better. This guide takes you from a fresh clone to a merged pull
request. Questions are welcome in [Discussions](https://github.com/Alexays/Lilo/discussions);
everyone taking part follows the [Code of Conduct](CODE_OF_CONDUCT.md).

## Your first contribution

1. Read [ROADMAP.md](ROADMAP.md), mostly its non-goals: a pull request that implements one is
   closed. If you are unsure whether an idea fits, open a discussion first.
2. Pick an issue, or a bug you hit yourself. Small, focused changes are the easiest to review and
   merge.
3. Set up the project ([Setup](#setup)), make the change, add a test, and run `make validate`.
4. Open a pull request against `main` ([Pull requests](#pull-requests)).

[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md#where-things-live) tells you which folder holds what,
and [docs/DEBUGGING.md](docs/DEBUGGING.md) how to inspect the interface, read logs and debug
extensions.

## Requirements

| Tool | Version | Needed for |
|------|---------|------------|
| macOS | 26 or later | running Lilo |
| Xcode | 27, selected with `xcode-select` | the macOS 27 SDK and command line tools the engine builds against |
| Rust | rustup (`rust-toolchain.toml` pins the version and both macOS targets) | the app and the engine |
| Node.js | 22.23.4+ (`.nvmrc` pins 22.23.4) | the Svelte interface and the websites; all `make ui-preview` needs |
| Changie | 1.26.0 (downloaded by Make) | release notes and app versioning |
| Zig | 0.16.x (`brew install zig`) | only `make vt-build-source`, which compiles libghostty-vt instead of downloading it |

Python 3 comes with Xcode. No Apple Developer account is needed.

Lilo runs on Stitch, whose repository is private: building the app needs read access to it. Without it
you can work on the interface, the websites, the docs and the translations.

## Setup

```bash
git clone https://github.com/Alexays/Lilo.git
cd Lilo
make hooks-install     # enable commit-message checks once per clone
make bootstrap         # checks the tools above, then npm deps, libghostty-vt, DevTools, interface bundle
make run               # builds Lilo and runs it from the sources
```

`make bootstrap` runs every check first and installs nothing until they all pass, so a broken setup
fails in under a second instead of after the downloads. It says what is missing and how to fix it, and
is a no-op once everything is in place. It downloads libghostty-vt, the terminal library, prebuilt for
the pinned Ghostty commit and checked against the sha256 in the `Makefile`; `make vt-build-source` (or
`VT_FROM_SOURCE=1`) compiles it with Zig instead, which is also what happens, with a message, when the
download is not available. The first `make run` compiles the engine and takes minutes.

`make app` builds the real bundle in `build/app/Lilo.app`, and `make install` puts it in `/Applications`.

Options go in `BOOTSTRAP_ARGS`: `--with-sites` also installs the website and documentation dependencies and Changie, which `make validate` otherwise fetches on its first run (about 1.6 GB); `--json` prints one JSON object with a status per check and sends make's output to stderr, for scripts and agents.

```bash
make bootstrap BOOTSTRAP_ARGS="--with-sites --json"
```

The exit code tells what to do next: `0` ready, `1` a build step failed, `2` a tool is missing and installs without an account (Node.js, Rust, Zig), `3` a person must act (a `sudo` command, an Apple ID download, a system update, free disk space). `make bootstrap-test` checks this with stubbed tools. On a machine that is not a Mac it checks Node.js and disk, installs the JavaScript dependencies and lists the `make` targets CI runs on Linux; the app needs macOS.

### Interface only

To work on the sidebar, the command bar, settings or onboarding, Node.js is enough:

```bash
make ui-preview        # opens http://localhost:5173/preview/ with hot reload
```

[`lilo-ui/preview/`](lilo-ui/preview/main.ts) runs the interface in any browser against the fake
host the end-to-end tests use, seeded with sample Spaces, pinned tabs, folders, extensions and
settings. Query parameters pick what it shows: `?world=default|empty|onboarding`,
`&theme=light|dark` (the system's otherwise) and `&open=settings|commandbar`, for example
`/preview/?world=onboarding&theme=dark`. Commands the interface sends are in
`window.__sentCommands`. The preview never ships: the app embeds only the `index.html` build.

### Package manager

Every `package.json` (the repository root and each project) sets `packageManager` to the same
exact npm, `npm@10.9.9`, the one Node.js 22.23.4 ships with, so CI, Cloudflare's builds and your
machine install with one version. npm itself ignores the field; only Corepack (`corepack enable`)
enforces it, refusing another package manager or another npm version with an error that names the
expected one. In that case run `corepack install`, or leave Corepack off and use the npm that comes
with the Node.js version `.nvmrc` pins.

### Signing

Without signing setup, `make app` and `make install` sign ad hoc. The app runs on the Mac that built
it, but macOS asks again for camera, microphone and keychain access after each rebuild.

To sign with a stable identity (a free Apple ID's Personal Team is enough), copy
`Makefile.local.example` to `Makefile.local` and set `LILO_SIGN_IDENTITY`. The file is git-ignored
and explains how to find your identities. Release signing and notarization are in
[docs/RELEASING.md](docs/RELEASING.md).

### Dev data

`make run` never touches the data of the installed Lilo:

| Build | Bundle id | Data |
|-------|-----------|------|
| Installed (`make install`, the DMG) | `fr.arouillard.lilo` | `~/Library/Application Support/Lilo` |
| Nightly (`make nightly-install`) | `fr.arouillard.lilo.rust-nightly` | `~/Library/Application Support/Lilo-Rust-Nightly` |
| From the sources (`make run`) | none | `~/.lilo` |

`LILO_PROFILE=<path>` opens another folder, whatever the build. Tests use temporary folders.

## Development workflow

The [Makefile](Makefile) is the only command surface: `make help` lists every target. The ones
you use daily:

```bash
# Interface work
make ui-preview           # the interface in a browser with hot module reload

# App work
make run                  # Lilo from the sources, with the interface rebuilt when it changed
make core-test-headless   # rustfmt, clippy and the Rust tests that open no window

# Before opening a pull request
make validate
```

- **Generated files are build outputs.** Never hand-edit a `*.gen.*` file: `make bridge-gen`
  regenerates `tabProtocol.gen.ts`, `make emoji-data` `emojiData*.gen.ts` and
  `make top-level-domains` `topLevelDomains.gen.ts`.
- **`cargo` is fine for a narrow check** once `make bootstrap` has run:
  `cargo test -p lilo-core <name>` runs one test.

## Tests and validation

`make validate` is the gate: UI lint, type checks, tests and build; `make core-test`; the tests of the
scripts; website checks and tests; documentation site checks and tests; release-note and version sync checks.
Run it once your change is done, and confirm it passes before you open a pull request.
It prints one line per check, `ok  ui-lint 12.3s` or `FAIL ui-lint 12.3s`, then the full log of the failed
checks only and a count of the bytes printed; a green run is a dozen short lines. `make validate JSON=1` prints
one JSON object per check instead (`check`, `ok`, `dur_s`, `bytes`, and the last 20 log lines as `log_tail` when
it failed), for scripts and agents.
Editing an English page of the documentation site fails `make docs-check` until its French
translation is refreshed with `make docs-translate`, which needs Claude Code; without it, ask a
maintainer to run it on your branch. A change to `COMPATIBILITY.md` or to an agent tool definition
only makes the French reference tables stale, which warns.

| Command | Runs |
|---------|------|
| `make ui-lint` | ESLint and svelte-check over `lilo-ui/` |
| `make ui-test` | UI unit tests, including the catalog key and placeholder parity checks |
| `make e2e` | Playwright end-to-end tests of the interface, in Chromium |
| `make core-test` | rustfmt, clippy, every Rust test, and the browser journey, which opens windows |
| `make core-test-headless` | the same without the journey |
| `make hooks-test` | commit-message validation and real Git hook/range checks in temporary repositories |
| `make perf-summary-test` | tests of the performance recording summary and comparison script |
| `make agent-eval-test` | tests of the fixture agent tasks' server and grading (no browser, no model); `make agent-eval` runs them with Claude Code against a running Lilo |
| `make lint-commit-message` | checks a commit header or PR title read from stdin |
| `make lint-commits` | checks non-merge commit headers in `BASE..COMMIT_HEAD` (default `origin/main..HEAD`) |
| `make release-status` | pending release notes, changelog and app version consistency |
| `make release-test` | release preparation, build number synchronization and Discord announcement tests (CI runs them; `make validate` does not) |
| `make site-check` | Ultracite lint and formatting, Astro templates and TypeScript |
| `make site-fix` | fix website lint and formatting with Oxlint and Oxfmt |
| `make site-test` | website build, release notes, routes, links and metadata |
| `make docs-check` | documentation site links and anchors, and the French translation gate |
| `make docs-test` | documentation site build, headers, routes and metadata, and `blume audit` |

Heavier checks, run when your change touches their area:

| Command | Runs |
|---------|------|
| `make app-check` | the packaged app on a throwaway folder, home and keychain: a page, DevTools, a terminal, `lilo-mcp` |
| `make update-test` | an update end to end: a loopback feed, a throwaway key and ad hoc apps in a temporary folder |
| `make energy-sample` | CPU, wakeups and energy of the running Lilo (see [docs/ENERGY.md](docs/ENERGY.md)) |

### Where tests go

- **Rust**: a `tests` module in the file, or a `tests.rs` beside it. What needs a window goes in the
  journey, `crates/lilo-app/tests/browser.rs`, whose steps live in `tests/support/`: add a check to
  a step that shares your setup rather than a new launch.
- **Interface**: `*.test.ts` beside the Svelte source in `lilo-ui/src/`, and Playwright specs in
  `lilo-ui/e2e/`.
- **Commit hooks**: `scripts/commit_hooks.test.sh` exercises the shared validator and real Git
  commits in temporary repositories, without Node dependencies.

Test through the real entry point (the public method, the bridge message, the rendered component)
rather than carving out a helper just to reach it.

### CI

`.github/workflows/build.yml` runs on every push to `main` and every pull request:

- **Release tooling and website** (ubuntu): Changie fragments, version sync, Ultracite and Astro checks, website and documentation site checks and tests, and a Cloudflare deployment dry run of each.
- **UI** (ubuntu): `make validate-ui` and `make e2e`.
- **App** (the GitHub-hosted `xcode-27` macOS image): `make core-test-headless`. It needs a token to
  read Stitch, so it does not run on pull requests from forks: a maintainer runs it for you.
- **libghostty-vt** (`.github/workflows/ghostty-vt.yml`, by hand or when `GHOSTTY_SHA` changes on
  `main`): builds the xcframework `make vt-build` downloads and publishes it as the
  `ghostty-vt-<sha>` prerelease, whose notes give the new `VT_SHA256`.

The other jobs need no secrets and only read the repository, so pull requests from forks run them as
is. CI runs a failed Playwright test once more and lists the tests that passed only on that retry in
the run's summary; `make e2e` never retries, so a flaky test fails locally.

If your pull request fails on a test your change does not touch, say so in a comment with the failing
test's name: a maintainer reruns the job, and an issue with the failure message (the
`playwright-traces` artifacts hold the details) gets the test fixed. Don't skip
or loosen the test in your pull request.

`.github/workflows/commits.yml` checks commit messages on pushes to `main` and pull requests,
and PR titles when a pull request is opened, updated, reopened or edited. It uses the same shell
validator as the local hook and checks the PR's own commits, excluding GitHub's generated merge
commit. Title edits run only this lightweight workflow. Maintainers should require its
`Conventional Commits` status check in the rules for `main`.

## Code style

[AGENTS.md](AGENTS.md) holds the rules for everyone, human or agent. In short:

- **KISS.** The least code that solves the problem: no speculative abstraction, no single-use
  trait, no setting with one caller.
- **Surgical diffs.** Touch only what the task needs and match the surrounding style.
- **Placement.** A new file goes where the
  [placement rule](docs/ARCHITECTURE.md#placement-rule) says.
- **Design bar: Apple and Arc.** Native conventions (HIG spacing, SF Symbols, system fonts,
  standard shortcuts and menus), calm motion that respects Reduce motion, no layout jumps, AA
  contrast, every control reachable by keyboard.
- **Efficiency first.** No polling, no redundant renders, nothing at idle. A feature that costs
  CPU, memory or battery when unused is a bug.
- **One engine.** Stitch only, and direct dependencies only.
- **Comments** say what the code cannot: a constraint, a non-obvious why, a deliberate oddity.
  Never what the next line does, or what the code used to do.
- **Formatting** follows `.editorconfig` (4 spaces in Rust and shell, 2 elsewhere, while TypeScript
  and Svelte in `lilo-ui/` keep the tabs or spaces each file already uses) and
  `rustfmt`, which `make core-test` enforces with the workspace's clippy lints.

## Common tasks

### Add or change a user-facing string

Every user-facing string is translated into every supported language.

1. Add the key under the right namespace in every catalog under `lilo-ui/src/lib/i18n/locales/`
   (`en.json`, `fr.json`, `es.json`, `zh-Hans.json`, `pt-BR.json`, `ru.json`, `uk.json`, `de.json`, `ja.json`, `it.json`, `ko.json`, `zh-Hant.json`, `pl.json`, `tr.json`, `nl.json`).
2. In Svelte, use `t("namespace.key")`. In Rust, write the English string in `say("...")`
   and add an `"English": "Français"` row under the `native` namespace of every catalog.
3. `make ui-test` fails if a key is missing from any catalog.

[docs/I18N.md](docs/I18N.md) covers plurals, placeholders and adding a language.

### Answer an extension call

Stitch runs the extensions, their workers and their APIs. It asks Lilo only for what a browser knows:
tabs, windows, bookmarks, history, permissions the user grants.

1. Answer the call in `crates/lilo-app/src/addons/calls.rs`. The extension's identity and profile come
   with it from the engine: never read them from the call's arguments.
2. Update [COMPATIBILITY.md](COMPATIBILITY.md), which lists only what differs from Chrome.
3. Test it beside the source. For a manual pass, load an extension
   that uses it with **Develop > Load Unpacked Extension...**.

An API that is missing or wrong in the engine itself is fixed in Stitch.

### Add a command of the interface

Handle it in `crates/lilo-app/src/`, and add its row to [PARITY.md](PARITY.md):
`crates/lilo-app/tests/parity.rs` fails on a command the interface can send and nothing handles.

### Change the tab bridge protocol

Edit `bridge-schema/tab.json`, then run `make bridge-gen` to regenerate
`lilo-ui/src/lib/bridge/tabProtocol.gen.ts`.

## Pull requests

1. Fork the repository and branch from `main`.
2. Make focused commits, each building on its own.
   Run `make lint-commits` to check their messages; `BASE=main` selects a different base.
3. Run `make validate` and confirm it passes.
4. For a change people using Lilo will notice, run `make change`. Choose `Fixed` or `Changed`
   for a patch release, `Added` for a minor release, or `Breaking` for a major release. Write the
   summary for the person using the app and commit the generated `.changes/unreleased/*.yaml`
   file with your code. Documentation, tests and build tooling usually need no fragment.
   `CHANGELOG.md` is updated when a maintainer prepares the release. CI warns on a pull request that
   changes `crates/` or `lilo-ui/src/` without a note.
5. Open the pull request. The template asks what it does, how to test it, and for a screenshot or
   recording of any UI change.

Commit messages and pull request titles follow
[Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/):
`type(scope): description`, lowercase, imperative, no trailing period, with an optional scope
and `!` before the colon for a breaking change. Types: `feat`, `fix`, `perf`, `refactor`, `docs`, `test`, `build`, `ci`,
`chore`, `style`. Common scopes: `sidebar`, `tabs`, `spaces`, `commandbar`, `urlbar`, `settings`,
`extensions`, `agent`, `terminal`, `window`, `bridge`, `import`, `ui`.

`make hooks-install` points this clone's Git `core.hooksPath` at the tracked `.githooks/`
directory. It refuses when `core.hooksPath` is already set or `.git/hooks` holds a hook that
would stop running. The native `commit-msg` hook and CI share a shell validator for the
header's type, syntax, lowercase scope, lowercase nonempty description and absence of trailing
whitespace or a final period. Git's `Revert "..."` and `Reapply "..."` headers are accepted.
English wording and imperative style are reviewed by humans. Bodies and footers remain free-form. To check a title locally:

```bash
printf '%s\n' 'fix(sidebar): keep pinned tabs visible' | make lint-commit-message
```

Git-generated merge commits are exempt. Temporary `fixup!`, `squash!` and `amend!` commits are
allowed locally; autosquash them before merging, since CI rejects them. Local hooks can be
bypassed, so CI also checks every non-merge commit introduced by a PR and the PR title.

Code, comments, commit messages, issues and pull request descriptions are written in English.
User-facing copy and the README are translated; see
[Add or change a user-facing string](#add-or-change-a-user-facing-string) and
[README translations](docs/I18N.md#readme-translations).

## License of contributions

There is no CLA and no DCO. By opening a pull request you agree that your contribution is
licensed under the project's [MIT license](LICENSE).

## Releases

Releases are cut by maintainers, by tagging `vX.Y.Z`. The process is in
[docs/RELEASING.md](docs/RELEASING.md).
