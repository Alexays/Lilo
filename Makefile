SHELL := /bin/bash
# Prerequisites list steps in the order they must run.
.NOTPARALLEL:

# Optional, git-ignored local overrides, such as LILO_SIGN_IDENTITY: copy Makefile.local.example.
-include Makefile.local

UI_DIR := lilo-ui
UI_DEPS := $(UI_DIR)/node_modules/.package-lock.json
SITE_DEPS := site/node_modules/.package-lock.json
DOCS_DEPS := docs-site/node_modules/.package-lock.json
CHANGIE_VERSION := 1.26.0
CHANGIE := $(CURDIR)/build/changie-$(CHANGIE_VERSION)/changie
CHANGIE_OS := $(shell uname -s | tr '[:upper:]' '[:lower:]')
CHANGIE_ARCH := $(shell uname -m | sed -e 's/^x86_64$$/amd64/' -e 's/^aarch64$$/arm64/')
CHANGIE_ARCHIVE := changie_$(CHANGIE_VERSION)_$(CHANGIE_OS)_$(CHANGIE_ARCH).tar.gz
# What the UI build reads.
UI_SOURCES := $(shell find $(UI_DIR)/src) $(addprefix $(UI_DIR)/,index.html package-lock.json svelte.config.js tsconfig.json vite.config.ts) \
	$(UI_DIR)/releaseNotesPlugin.ts $(wildcard .changes/v*.md) scripts/check_ui_size.py \
	release-media/catalog.ts release-media/stage-native.mjs $(wildcard release-media/assets/*/*)
UI_BUNDLE := build/chrome-ui/index.html
GHOSTTY_SHA := 83edd491e3024ae5e50393d62877b8897da1cccd
# GhosttyVt.xcframework built from GHOSTTY_SHA by .github/workflows/ghostty-vt.yml, whose release
# notes give the sha256 for VT_SHA256. Deferred, so the $(shell) runs only when vt-build does.
VT_URL = https://github.com/Alexays/Lilo/releases/download/ghostty-vt-$(shell printf %.12s $(GHOSTTY_SHA))/GhosttyVt.xcframework.zip
VT_SHA256 := 33b7d83fcdc8ada0ab3a377bd9f0cb0880ad40401cf12acb9bbde99d7ba606f2
GHOSTTY_DIR := build/ghostty
# Marks a libghostty-vt whose archive exports only ghostty_* (VT_LOCALIZE).
VT_STAMP := Vendor/.ghostty-vt-sha
# Stitch, the engine: the commit Cargo.toml pins, which cargo builds with Lilo.
STITCH_COMMIT := 4e0457e2263d9b0575d5e0726fbb28c5a52e7520
# Chromium's DevTools front end, which web tabs open: the devtools-frontend.zip of a Chromium snapshot.
DEVTOOLS_FRONTEND_REVISION := 1751934
DEVTOOLS_FRONTEND_SHA256 := 8a788d2a61323e58b974b751071d781d358c64e4c6e7f1e54519c51de8cd073a
DEVTOOLS_FRONTEND_STAMP := Vendor/.devtools-frontend-sha256
# The architectures a package holds: this Mac's alone, in half the time and disk; make release passes both.
STITCH_ARCHS ?= $(shell uname -m | sed s/arm64/aarch64/)
# The app's minimum macOS (app.conf): the engine's C objects otherwise target the build machine's macOS.
STITCH_DEPLOYMENT_TARGET := $(shell sed -n "s/^MACOS=//p" crates/lilo-app/app.conf)
# scripts/package-app.sh writes it in Info.plist, which About Lilo shows.
export STITCH_COMMIT
# Each worktree has its own cargo target directory per STITCH_COMMIT: set CARGO_TARGET_DIR to move it.
CORE_TARGET_DIR := $(or $(CARGO_TARGET_DIR),$(CORE_TARGET_DIR),$(HOME)/Library/Caches/lilo/target-lilo-core-$(shell printf %.9s $(STITCH_COMMIT))-$(shell printf %s '$(CURDIR)' | shasum | cut -c1-8))
DMGBUILD_DIR := build/dmgbuild
CHECK_SUMMARY := python3 scripts/check_summary.py

.PHONY: help hooks-install lint-commit-message lint-commits hooks-test bootstrap bootstrap-test validate validate-ui \
	changie change release-status release-version release-discord release-test ui-build release-media-stage \
	release-media-test changelog-media changelog-context changelog-draft emoji-data password-manager-icons \
	ui-watch ui-dev ui-preview ui-lint ui-test e2e top-level-domains agent-call agent-eval agent-eval-test dmg \
	dmg-background bridge-gen devtools-frontend app-deps run update-test compare-selection core-test \
	core-test-headless app install nightly nightly-install stitch-archives app-check appcast release vt-build \
	vt-build-source vt-zip energy-sample energy-compare perf-summary perf-compare perf-summary-test \
	check-summary-test site-dev site-dev-stop site-preview site-generate site-check site-fix site-test site-e2e \
	site-release-capture site-release-import site-capture-server site-capture-deps site-lock site-add-svelte \
	site-playground-deps site-audit site-demo-icons site-deploy-check site-deploy docs-dev docs-build docs-check \
	docs-test docs-preview docs-deploy-check docs-deploy docs-translate docs-eval docs-lock

## List the targets
help:
	@awk '/^## /{d=substr($$0,4);next} d&&/^[a-z0-9-]+:/{sub(/:.*/,"");printf "  make %-20s %s\n",$$0,d} {d=""}' Makefile

## Enable the tracked Git hooks for this clone
hooks-install:
	@current=$$(git config core.hooksPath || true); \
	[ "$$current" = .githooks ] && exit 0; \
	if [ -n "$$current" ]; then echo "core.hooksPath is already $$current; chain .githooks/commit-msg from it instead" >&2; exit 1; fi; \
	for hook in "$$(git rev-parse --git-path hooks)"/*; do \
		case "$$hook" in *.sample) continue ;; esac; \
		if [ -f "$$hook" ]; then echo "$$hook would stop running; move it into .githooks first" >&2; exit 1; fi; \
	done; \
	git config --local core.hooksPath .githooks

## Validate a Conventional Commit header from stdin
lint-commit-message:
	@scripts/lint_commit_message.sh

## Validate non-merge commit headers in BASE..COMMIT_HEAD (origin/main..HEAD by default)
lint-commits:
	@scripts/lint_commits.sh "$(or $(BASE),origin/main)" "$(or $(COMMIT_HEAD),HEAD)"

## Test commit-message validation and the native Git hook
hooks-test:
	@scripts/commit_hooks.test.sh

## Check every prerequisite, then fetch and build what a fresh clone needs (BOOTSTRAP_ARGS="--with-sites --json")
bootstrap:
	@VT_URL="$(VT_URL)" VT_STAMP="$(VT_STAMP)" GHOSTTY_SHA="$(GHOSTTY_SHA)" VT_FROM_SOURCE="$(VT_FROM_SOURCE)" \
		scripts/bootstrap.sh $(BOOTSTRAP_ARGS) "$(UI_DEPS)" "vt-build devtools-frontend $(UI_BUNDLE)" "$(SITE_DEPS) $(DOCS_DEPS) $(CHANGIE)"

## Test the bootstrap checks with stubbed tools
bootstrap-test:
	@scripts/bootstrap.test.sh

# The lint, the JS tests and the script checks run beside the UI build, which the Rust checks wait for.
# scripts/check_summary.py keeps every check's output in a log and prints one line per check, then the logs of the
# failed ones only (JSON=1: one JSON object per check).
## Run every check: UI, website and docs, Rust lint and tests, scripts, release notes and versions
validate: $(UI_DEPS) $(SITE_DEPS) $(DOCS_DEPS) $(CHANGIE)
	@logs=$$(mktemp -d); names=; pids=; \
	for group in ui-lint ui-test "site-check site-test" "docs-check docs-test" "hooks-test bootstrap-test perf-summary-test check-summary-test agent-eval-test release-status"; do \
		name=$${group%% *}; names="$$names $$name"; \
		$(CHECK_SUMMARY) run $$name "$$logs" -- $(MAKE) -k --no-print-directory $$group & pids="$$pids $$!"; \
	done; \
	if $(CHECK_SUMMARY) run ui-build "$$logs" -- $(MAKE) --no-print-directory $(UI_BUNDLE); then \
		$(CHECK_SUMMARY) run core-test "$$logs" -- $(MAKE) --no-print-directory core-test; names="$$names core-test"; \
	fi; \
	wait $$pids; \
	$(CHECK_SUMMARY) report $(if $(JSON),--json) "$$logs" ui-build $$names; status=$$?; \
	/bin/rm -rf "$$logs"; exit $$status

## Run the CI UI validation sequence (lint + test + build)
validate-ui: ui-lint ui-test ui-build

$(UI_DEPS): $(UI_DIR)/package-lock.json
	@npm --prefix $(UI_DIR) ci

$(SITE_DEPS): site/package.json site/package-lock.json
	@npm --prefix site ci

# Blume builds without its dependencies' install scripts.
$(DOCS_DEPS): docs-site/package.json docs-site/package-lock.json
	@npm --prefix docs-site ci --ignore-scripts

$(CHANGIE): scripts/changie-checksums.txt
	@set -eu; work=$$(mktemp -d); trap 'rm -rf "$$work"' EXIT; \
	archive='$(CHANGIE_ARCHIVE)'; \
	checksum=$$(awk -v file="$$archive" '$$2 == file { print $$1 }' scripts/changie-checksums.txt); \
	[ -n "$$checksum" ] || { echo "Unsupported Changie archive: $$archive" >&2; exit 1; }; \
	curl -fLsS --retry 3 "https://github.com/miniscruff/changie/releases/download/v$(CHANGIE_VERSION)/$$archive" -o "$$work/$$archive"; \
	(cd "$$work" && printf '%s  %s\n' "$$checksum" "$$archive" | shasum -a 256 -c -); \
	tar -xzf "$$work/$$archive" -C "$$work" changie; \
	mkdir -p '$(@D)'; mv "$$work/changie" '$@'; touch '$@'

## Download the pinned Changie release tool and verify its checksum
changie: $(CHANGIE)

## Record a user-visible change for the next release
change: $(CHANGIE)
	@$(CHANGIE) new

## Show pending releases and check the app's versions agree
release-status: $(CHANGIE)
	@python3 scripts/release.py status --changie '$(CHANGIE)'

## Collect release notes, bump the app and build versions, and refresh the website (NO_ENTRY=1 cuts a feature release without its changelog entry)
release-version: $(CHANGIE)
	@python3 scripts/release.py version --changie '$(CHANGIE)' $(if $(NO_ENTRY),--without-entry)
	@release=$$('$(CHANGIE)' latest --remove-prefix); \
	if [ -f "site/src/content/releases/$$release.json" ]; then \
		$(MAKE) --no-print-directory site-release-capture RELEASE="$$release"; \
	fi
	@$(MAKE) --no-print-directory site-generate

## Announce a published GitHub release on Discord (needs GITHUB_EVENT_PATH and DISCORD_WEBHOOK_URL)
release-discord:
	@python3 scripts/release_discord.py

## Test release preparation, version synchronization and Discord announcements
release-test: $(CHANGIE)
	@CHANGIE='$(CHANGIE)' python3 -B -m unittest discover -s scripts -p 'release*_test.py'

## Build the interface into build/chrome-ui and check its size
ui-build: $(UI_DEPS) release-media-stage
	@npm --prefix $(UI_DIR) run build
	@python3 scripts/check_ui_size.py

$(UI_BUNDLE): $(UI_DEPS) $(UI_SOURCES)
	@$(MAKE) --no-print-directory ui-build

## Stage the installed release's media for the app
release-media-stage:
	@node release-media/stage-native.mjs

release-media/node_modules/.installed: release-media/package.json release-media/package-lock.json
	@npm --prefix release-media ci --ignore-scripts --cache '$(CURDIR)/build/npm-release-media'
	@touch $@

## Test the release media tooling
release-media-test: release-media/node_modules/.installed
	@node --test release-media/*.test.mjs

## Render a drafted entry's media (RELEASE=x.y.z; needs ffmpeg). A plan that fails leaves its highlight text-only
changelog-media: release-media/node_modules/.installed
	@test -n '$(RELEASE)' || { echo 'RELEASE=x.y.z is required' >&2; exit 2; }
	@LILO_RELEASE='$(RELEASE)' node release-media/media.mjs

## Print what the changelog-draft skill drafts an entry from (RELEASE=x.y.z; pending notes by default)
changelog-context: release-media/node_modules/.installed $(CHANGIE)
	@CHANGIE='$(CHANGIE)' LILO_RELEASE='$(RELEASE)' node release-media/draft.mjs

## Check a drafted entry and write its story, What's New copy and plans (DRAFT=file; RELEASE as above)
changelog-draft: release-media/node_modules/.installed $(CHANGIE)
	@test -n '$(DRAFT)' || { echo 'DRAFT=file is required: the changelog-draft skill writes it' >&2; exit 2; }
	@CHANGIE='$(CHANGIE)' LILO_RELEASE='$(RELEASE)' LILO_DRAFT='$(DRAFT)' node release-media/draft.mjs

## Regenerate the Space emoji picker's dataset from Unicode and CLDR (downloads them)
emoji-data:
	@python3 scripts/generate_emoji_data.py

## Regenerate the setup's password manager icons from their Chrome Web Store packages (downloads them; needs Pillow)
password-manager-icons:
	@python3 scripts/generate_password_manager_icons.py

## Rebuild the UI bundle (build/chrome-ui) on change; ui-preview reloads live in a browser
ui-watch: $(UI_DEPS)
	@npm --prefix $(UI_DIR) run watch

## Start the Vite dev server on localhost:5173
ui-dev: $(UI_DEPS)
	@npm --prefix $(UI_DIR) run dev

## Open the interface in a browser against a fake host, with hot reload and no app build (lilo-ui/preview/)
ui-preview: $(UI_DEPS)
	@npm --prefix $(UI_DIR) run dev -- --open /preview/

## Run ESLint + svelte-check + the i18n copy check
ui-lint: $(UI_DEPS)
	@npm --prefix $(UI_DIR) run lint
	@node scripts/i18n_check.mjs

## Run lightweight UI regression tests
ui-test: $(UI_DEPS)
	@npm --prefix $(UI_DIR) run test

## Run the chrome UI end-to-end tests (Playwright; E2E_ARGS narrows the run)
e2e: $(UI_DEPS)
	@npm --prefix $(UI_DIR) run test:e2e -- $(E2E_ARGS) || { echo 'If Chromium is missing, install it with: npx --prefix $(UI_DIR) playwright install chromium' >&2; exit 1; }

## Refresh the top-level domains the command bar knows, from the Public Suffix List
top-level-domains:
	@node scripts/top-level-domains.mjs

# Lilo must be running with Settings > AI agents on. lilo-mcp reaches the app whose data folder LILO_APP_SUPPORT_DIR names.
AGENT_BRIDGE = $(or $(LILO_MCP),$(CURDIR)/$(APP_BUNDLE)/Contents/MacOS/lilo-mcp)
## Call a running Lilo's agent tools from a shell (CALLS=calls.json, see scripts/agent_call.mjs; LILO_MCP=path)
agent-call:
	@test -n "$(CALLS)" || { echo "CALLS=calls.json is required" >&2; exit 2; }
	@node scripts/agent_call.mjs '$(AGENT_BRIDGE)' "$(CALLS)"

## Run the fixture agent tasks with Claude Code against a running Lilo, graded in code (TOOL=lilo|playwright|chrome-devtools MODEL=sonnet PASSES=1 TASK=name; CLICKS=deny for the tasks whose question you answer no)
agent-eval:
	@set -e; tasks=$$(python3 -I bench/mcp/fixtures.py tasks --tool $(or $(TOOL),lilo) --clicks $(or $(CLICKS),allow) $(if $(TASK),--task $(TASK))); \
	[ -n "$$tasks" ] || { echo "make agent-eval: no task for CLICKS=$(or $(CLICKS),allow)" >&2; exit 2; }; \
	LILO_MCP='$(AGENT_BRIDGE)' python3 -I bench/mcp/fixtures.py run \
		--tool $(or $(TOOL),lilo) --model $(or $(MODEL),sonnet) --passes $(or $(PASSES),1) $$(printf -- '--task %s ' $$tasks)

## Test the fixture agent tasks' server and grading (no browser, no model)
agent-eval-test:
	@python3 -I bench/mcp/fixtures_test.py -q

# dmgbuild writes the window layout into .DS_Store itself, so no Finder or AppleScript is involved.
## Build Lilo.app and its DMG, build/app/Lilo.dmg (NIGHTLY=1 for the Nightly)
dmg: app
	@set -e; \
	cmp -s scripts/dmg/requirements.txt $(DMGBUILD_DIR)/requirements.txt || { \
		rm -rf $(DMGBUILD_DIR) && python3 -m venv $(DMGBUILD_DIR) && \
		$(DMGBUILD_DIR)/bin/pip install -q --disable-pip-version-check --require-hashes --no-deps -r scripts/dmg/requirements.txt && \
		cp scripts/dmg/requirements.txt $(DMGBUILD_DIR)/requirements.txt; }; \
	$(DMGBUILD_DIR)/bin/dmgbuild -s scripts/dmg/settings.py -D app='$(APP_BUNDLE)' '$(APP_NAME)' '$(APP_DMG)'

## Render scripts/dmg/background.html to the DMG background PNGs
dmg-background:
	@swift scripts/dmg/render.swift

## Regenerate tabProtocol.gen.ts from bridge-schema/tab.json
bridge-gen:
	@node scripts/generate_bridge_protocol.mjs

# A no-op once the stamp matches DEVTOOLS_FRONTEND_SHA256. Only its English is kept: the other languages are most of its size.
## Download Chromium's DevTools front end (Vendor/devtools-frontend) for the pinned DEVTOOLS_FRONTEND_REVISION
devtools-frontend:
	@[ "$$(cat $(DEVTOOLS_FRONTEND_STAMP) 2>/dev/null)" = "$(DEVTOOLS_FRONTEND_SHA256)" ] && [ -f Vendor/devtools-frontend/devtools_app.html ] && exit 0; \
	set -e; zip=build/devtools-frontend-$(DEVTOOLS_FRONTEND_REVISION).zip; out=build/devtools-frontend; mkdir -p build Vendor; \
	curl -fsSL --retry 2 -o "$$zip" https://storage.googleapis.com/chromium-browser-snapshots/Mac_Arm/$(DEVTOOLS_FRONTEND_REVISION)/devtools-frontend.zip; \
	echo "$(DEVTOOLS_FRONTEND_SHA256)  $$zip" | shasum -a 256 -c --status \
		|| { echo "make devtools-frontend: $$zip does not match DEVTOOLS_FRONTEND_SHA256." >&2; /bin/rm -f "$$zip"; exit 1; }; \
	/bin/rm -rf Vendor/devtools-frontend "$$out" && unzip -q "$$zip" -d "$$out"; \
	/usr/bin/find "$$out" -path '*/locales/*.json' ! -name en-US.json -delete; \
	/bin/mv -f "$$out/devtools-frontend/front_end" Vendor/devtools-frontend && /bin/rm -rf "$$out" "$$zip"; \
	echo $(DEVTOOLS_FRONTEND_SHA256) > $(DEVTOOLS_FRONTEND_STAMP)

# Stitch's build inputs for $$arch, read from its source at $$stitch: the V8, WebRTC and ANGLE archives its Makefile pins
# for it (V8_ARCHIVE_SHA256, WEBRTC_ARCHIVE_SHA256, ANGLE_ARCHIVE_SHA256 and their _X86_64), which must then be in
# V8_ARCHIVE_DIR, WEBRTC_ARCHIVE_DIR and ANGLE_ARCHIVE_DIR, and ICU's data. V8_ARCHIVE_SHA256_X86_64 given to this make
# names one for a commit that pins none. Without a pin, the v8 crate's prebuilt archive, which its build script refuses
# for x86_64 on Apple silicon (it expects the arm64 checksum). The v8 crate publishes no binding for its sandbox on
# macOS: as Stitch's Makefile does, both CPUs take the one of pointer compression alone, which differs only in what
# Stitch does not read. No sccache: it serves the v8 crate from its cache without hashing the V8 archive bundled into
# it, so a changed archive would not be linked.
STITCH_ENV = v8=$$(sed -n '/^name = "v8"$$/{n;s/^version = "\(.*\)"$$/\1/p;}' "$$stitch/Cargo.lock"); \
	binding=$$(ls $${CARGO_HOME:-$$HOME/.cargo}/registry/src/*/v8-$$v8/gen/src_binding_ptrcomp_release_aarch64-apple-darwin.rs 2>/dev/null | head -1); \
	if [ -n "$$binding" ]; then export RUSTY_V8_SRC_BINDING_PATH="$$binding"; \
	else export RUSTY_V8_SRC_BINDING_URL=https://github.com/denoland/rusty_v8/releases/download/v$$v8/src_binding_ptrcomp_release_aarch64-apple-darwin.rs; fi; \
	icu=$$(sed -n 's/^ICU_DATA_SHA256 := //p' "$$stitch/Makefile"); \
	export STITCH_ICU_DATA=$${V8_ARCHIVE_DIR:-$$HOME/Library/Caches/stitch/v8}/icudtl-$$icu.dat; \
	pin=$$(sed -n "s/^V8_ARCHIVE_SHA256$$([ $$arch = x86_64 ] && echo _X86_64) := //p" "$$stitch/Makefile"); \
	[ $$arch = x86_64 ] && [ -z "$$pin" ] && pin='$(V8_ARCHIVE_SHA256_X86_64)'; \
	unset RUSTY_V8_ARCHIVE RUSTY_V8_ARCHIVE_SHA256; \
	if [ -n "$$pin" ]; then \
		archive=$${V8_ARCHIVE_DIR:-$$HOME/Library/Caches/stitch/v8}/librusty_v8-$$pin.a.gz; \
		[ -f "$$archive" ] || { echo "make: no V8 archive $$archive: run make v8-archive in a Stitch checkout at $(STITCH_COMMIT)." >&2; exit 1; }; \
		export RUSTY_V8_ARCHIVE="$$archive" RUSTY_V8_ARCHIVE_SHA256="$$pin"; \
	fi; \
	rtc=$$(sed -n "s/^WEBRTC_ARCHIVE_SHA256$$([ $$arch = x86_64 ] && echo _X86_64) := //p" "$$stitch/Makefile"); \
	export STITCH_WEBRTC_ARCHIVE=$${WEBRTC_ARCHIVE_DIR:-$$HOME/Library/Caches/stitch/webrtc}/webrtc-$$rtc.tar.gz; \
	angle=$$(sed -n "s/^ANGLE_ARCHIVE_SHA256$$([ $$arch = x86_64 ] && echo _X86_64) := //p" "$$stitch/Makefile"); \
	export STITCH_ANGLE_ARCHIVE=$${ANGLE_ARCHIVE_DIR:-$$HOME/Library/Caches/stitch/angle}/angle-$$angle.tar.gz; \
	export CARGO_BUILD_JOBS=$${CARGO_BUILD_JOBS:-4} MACOSX_DEPLOYMENT_TARGET=$(STITCH_DEPLOYMENT_TARGET) RUSTC_WRAPPER='$(abspath scripts/stitch-rustc.sh)'

# Cargo.toml's Stitch rev is STITCH_COMMIT, which the helpers come from; $$stitch is the source cargo builds the engine from.
CORE_CONFIG := $(if $(wildcard .cargo/config.local.toml),--config .cargo/config.local.toml)
CORE_STITCH = command -v cargo >/dev/null || { echo "make: Lilo's Rust needs rustup (https://rustup.rs)." >&2; exit 1; }; \
	[ "$$(grep -o 'rev = "[0-9a-f]*"' Cargo.toml | sort -u)" = 'rev = "$(STITCH_COMMIT)"' ] \
		|| { echo "make: Cargo.toml's Stitch rev is not STITCH_COMMIT ($(STITCH_COMMIT)): change them together." >&2; exit 1; }; \
	set -e; export CARGO_TARGET_DIR='$(CORE_TARGET_DIR)'; \
	stitch=$$(cargo metadata --format-version 1 --locked $(CORE_CONFIG) | grep -o '"manifest_path":"[^"]*/crates/stitch-embed/Cargo.toml"' \
		| sed 's|^"manifest_path":"||; s|/crates/stitch-embed/Cargo.toml"$$||')

RUST_ENV = $(CORE_STITCH); helpers="$$CARGO_TARGET_DIR/helpers-$(STITCH_COMMIT)"; export LILO_HELPERS="$$helpers/debug"; arch=$$(uname -m | sed s/arm64/aarch64/); $(STITCH_ENV)
# First goes every target directory of a Stitch commit no worktree pins any more: each holds about 14 GB.
app-deps: vt-build devtools-frontend $(UI_BUNDLE)
	@pinned=" $$(git worktree list --porcelain | sed -n 's/^worktree //p' | while read -r tree; do \
		pin=$$(sed -n 's/^STITCH_COMMIT := \(.\{9\}\).*/\1/p' "$$tree/Makefile" 2>/dev/null); \
		[ -z "$$pin" ] || echo "$$pin $$pin-$$(printf %s "$$tree" | shasum | cut -c1-8)"; done | tr '\n' ' ')"; \
	for dir in '$(HOME)/Library/Caches/lilo/'target-lilo-core-*; do \
		key=$${dir##*/target-lilo-core-}; [ -d "$$dir" ] || continue; case "$$pinned" in *" $$key "*) continue;; esac; \
		echo "make: removing $$dir: no worktree builds Stitch $$key any more." >&2; /bin/rm -rf "$$dir"; \
	done
	@$(RUST_ENV); cargo build --target-dir "$$helpers" --locked --manifest-path "$$stitch/Cargo.toml" --config 'profile.dev.opt-level=0' --config 'profile.dev.package."*".opt-level=0' -p stitch-helper -p stitch-media -p stitch-rtc -p stitch-gpu

## Run Lilo from the sources, or measure hosted views (LILO_MEASURE=switch, present, selection, anim, 1 or 20)
run: app-deps
	@$(RUST_ENV); cargo run --profile core-test --locked $(CORE_CONFIG) -p lilo-app $(if $(LILO_MEASURE),--example measure)

## Test an update end to end, out of sight: a loopback feed, a throwaway key and ad hoc apps in a temporary folder
update-test: app-deps
	@$(RUST_ENV); cargo build --profile core-test --locked $(CORE_CONFIG) -p lilo-app --example update; \
	node crates/lilo-app/examples/update.mjs "$$CARGO_TARGET_DIR/core-test"

## Compare selection callback timings with installed Chrome in three pairs
compare-selection: $(UI_DEPS)
	@node lilo-ui/e2e/compareSelection.mjs

RUST_CHECK = $(RUST_ENV); cargo fmt --check && cargo clippy --profile core-test --locked $(CORE_CONFIG) --all-targets -q -- -D warnings
RUST_TEST = cargo test --profile core-test --locked $(CORE_CONFIG) -q

## Check Rust including the graphical browser journey
core-test: app-deps
	@$(RUST_CHECK) && $(RUST_TEST)

## Check Rust without opening windows
core-test-headless: vt-build $(UI_BUNDLE)
	@$(RUST_CHECK) && $(RUST_TEST) -p lilo-app --lib --bins && $(RUST_TEST) -p lilo-core -p lilo-store -p lilo-terminal

# Lilo as an app (docs/RELEASING.md). lilo-helpers puts Stitch's programs in the workspace: one cargo build compiles the
# engine once for all of them.
APP_HELPERS := stitch-helper stitch-media stitch-rtc stitch-gpu stitch-awake
APP_NAME = $(if $(NIGHTLY),Lilo Rust Nightly,Lilo)
APP_BUNDLE = build/app/$(APP_NAME).app
APP_DMG = build/app/$(subst $() ,-,$(APP_NAME)).dmg
LILO_SIGN_IDENTITY ?= -

## Build Lilo.app into build/app, signed ad hoc or by LILO_SIGN_IDENTITY (NIGHTLY=1 for the Nightly)
app: vt-build devtools-frontend $(UI_BUNDLE)
	@$(CORE_STITCH); programs=build/app/programs; mkdir -p $$programs; \
	for arch in $(STITCH_ARCHS); do \
		($(STITCH_ENV); cargo build --bins --profile embed --locked $(CORE_CONFIG) --target $$arch-apple-darwin -p lilo-app -p lilo-helpers $(addprefix -p ,$(APP_HELPERS))); \
	done; \
	$(foreach program,lilo-app lilo-mcp $(APP_HELPERS),lipo -create $(foreach arch,$(STITCH_ARCHS),"$$CARGO_TARGET_DIR/$(arch)-apple-darwin/embed/$(program)") -output $$programs/$(program);) \
	/bin/cp -f "$$CARGO_TARGET_DIR/$(firstword $(STITCH_ARCHS))-apple-darwin/embed/icudtl.dat" $$programs/; \
	LILO_SIGN_IDENTITY='$(LILO_SIGN_IDENTITY)' scripts/package-app.sh $$programs '$(APP_BUNDLE)' $(if $(NIGHTLY),nightly)

## Build Lilo.app and install it as /Applications/Lilo.app, replacing the DMG's copy
install: app
	@dest='/Applications/$(APP_NAME).app'; \
	! pgrep -qf "^$$dest/Contents/MacOS/Lilo$$" || { echo "make install: quit $(APP_NAME) first." >&2; exit 1; }; \
	/bin/rm -rf "$$dest" && ditto '$(APP_BUNDLE)' "$$dest" && echo "Installed $$dest"

## Build the Nightly, which has its own identity and data
nightly: NIGHTLY := 1
nightly: app

## Build the Nightly and install it in /Applications, beside Lilo
nightly-install: NIGHTLY := 1
nightly-install: install

## Download the engine's prebuilt V8, WebRTC and ANGLE archives of both architectures (GH_TOKEN: Stitch is private)
stitch-archives:
	@$(CORE_STITCH); $(MAKE) --no-print-directory -C "$$stitch" v8-archive-fetch webrtc-archive-fetch angle-archive-fetch

# Run make app first. Its own cargo profile is the checks': only the example is compiled here.
## Check the packaged app on a throwaway folder, home and keychain: a page, DevTools, a terminal, lilo-mcp (NIGHTLY=1 for the Nightly)
app-check: vt-build
	@$(RUST_ENV); cargo build --profile core-test --locked $(CORE_CONFIG) -p lilo-app --example packaged; \
	node crates/lilo-app/examples/packaged.mjs "$$CARGO_TARGET_DIR/core-test/examples/packaged" '$(APP_BUNDLE)'

SPARKLE_VERSION := 2.10.0
SPARKLE_SHA256 := c2bf58aa8387266ac179357b1415d6f2635f044da8be41042af32425dae6da0c
GENERATE_APPCAST := build/sparkle-$(SPARKLE_VERSION)/bin/generate_appcast
$(GENERATE_APPCAST):
	@set -e; dir=build/sparkle-$(SPARKLE_VERSION); mkdir -p "$$dir"; \
	curl -fsSL --retry 2 -o "$$dir.tar.xz" https://github.com/sparkle-project/Sparkle/releases/download/$(SPARKLE_VERSION)/Sparkle-$(SPARKLE_VERSION).tar.xz; \
	echo "$(SPARKLE_SHA256)  $$dir.tar.xz" | shasum -a 256 -c --status || { echo "make: $$dir.tar.xz does not match SPARKLE_SHA256." >&2; exit 1; }; \
	tar -xf "$$dir.tar.xz" -C "$$dir" && /bin/rm -f "$$dir.tar.xz"

# Full downloads only: Lilo does not apply Sparkle's deltas.
## Write build/app/appcast/appcast.xml for the DMG, signed by SPARKLE_KEY_FILE
appcast: $(GENERATE_APPCAST)
	@[ -f "$(SPARKLE_KEY_FILE)" ] || { echo "make appcast: set SPARKLE_KEY_FILE to the file of Sparkle's private key." >&2; exit 1; }; \
	set -e; out=build/app/appcast; /bin/rm -rf $$out; mkdir -p $$out; /bin/cp -f '$(APP_DMG)' $$out/Lilo.dmg; \
	version=$$(sed -n 's/^VERSION=//p' crates/lilo-app/app.conf); \
	$(GENERATE_APPCAST) --ed-key-file "$(SPARKLE_KEY_FILE)" --maximum-versions 1 --maximum-deltas 0 \
		--download-url-prefix "https://github.com/Alexays/Lilo/releases/download/v$$version/" $$out

## Build, sign, notarize and staple the universal DMG and its appcast (LILO_SIGN_IDENTITY, LILO_NOTARY_PROFILE, SPARKLE_KEY_FILE)
release:
	@[ '$(LILO_SIGN_IDENTITY)' != - ] && [ -n "$(LILO_NOTARY_PROFILE)" ] && [ -f "$(SPARKLE_KEY_FILE)" ] && [ -z "$(NIGHTLY)" ] \
		|| { echo "make release: set LILO_SIGN_IDENTITY, LILO_NOTARY_PROFILE and SPARKLE_KEY_FILE, without NIGHTLY." >&2; exit 1; }
	@$(MAKE) --no-print-directory dmg STITCH_ARCHS='aarch64 x86_64'
	@codesign --sign '$(LILO_SIGN_IDENTITY)' --timestamp '$(APP_DMG)' \
		&& xcrun notarytool submit '$(APP_DMG)' --wait --keychain-profile "$(LILO_NOTARY_PROFILE)" \
		&& xcrun stapler staple '$(APP_DMG)' && xcrun stapler validate '$(APP_DMG)' \
		&& spctl -a -vv -t open --context context:primary-signature '$(APP_DMG)'
	@$(MAKE) --no-print-directory appcast

# libghostty-vt bundles simdutf, wuffs and compiler-rt, which the engine also links: prelinked into one
# object per architecture that exports only ghostty_*, its copies are its own and clash with none, whatever the link order.
VT_LOCALIZE = lib=$$(ls Vendor/GhosttyVt.xcframework/*/libghostty-vt.a); \
	for arch in arm64 x86_64; do \
		xcrun ld -r -arch $$arch -platform_version macos $(STITCH_DEPLOYMENT_TARGET) $(STITCH_DEPLOYMENT_TARGET) -force_load "$$lib" \
			-exported_symbol '_ghostty_*' -o build/ghostty-vt-$$arch.o \
			&& xcrun libtool -static -o build/ghostty-vt-$$arch.a build/ghostty-vt-$$arch.o || exit 1; \
	done; \
	lipo -create build/ghostty-vt-arm64.a build/ghostty-vt-x86_64.a -output "$$lib" && /bin/rm -f build/ghostty-vt-*

# A no-op once the stamp matches GHOSTTY_SHA. It builds from source when VT_FROM_SOURCE=1, and when
# the download fails (release not published yet, no network) or does not match VT_SHA256.
## Download the prebuilt libghostty-vt (Vendor/GhosttyVt.xcframework) for the pinned Ghostty commit
vt-build:
	@[ "$$(cat $(VT_STAMP) 2>/dev/null)" = "$(GHOSTTY_SHA)" ] && exit 0; \
	[ "$(VT_FROM_SOURCE)" = 1 ] && exec $(MAKE) --no-print-directory vt-build-source; \
	zip=build/GhosttyVt-$(GHOSTTY_SHA).zip; mkdir -p build Vendor; \
	if ! curl -fsSL --retry 2 -o "$$zip" "$(VT_URL)"; then \
		/bin/rm -f "$$zip"; \
		echo "make vt-build: no prebuilt libghostty-vt at $(VT_URL), building it from source instead." >&2; \
		exec $(MAKE) --no-print-directory vt-build-source; \
	fi; \
	if ! echo "$(VT_SHA256)  $$zip" | shasum -a 256 -c --status; then \
		echo "make vt-build: $(VT_URL) has sha256 $$(shasum -a 256 "$$zip" | cut -d' ' -f1), not VT_SHA256, building it from source instead." >&2; \
		/bin/rm -f "$$zip"; exec $(MAKE) --no-print-directory vt-build-source; \
	fi; \
	/bin/rm -rf Vendor/GhosttyVt.xcframework && unzip -q "$$zip" -d Vendor && /bin/rm -f "$$zip" && { $(VT_LOCALIZE); } \
		&& echo $(GHOSTTY_SHA) > $(VT_STAMP)

## Build libghostty-vt from the pinned Ghostty commit with Zig 0.16, instead of downloading it
vt-build-source:
	@if ! zig version 2>/dev/null | grep -q '^0\.16\.'; then \
		echo "Building libghostty-vt from source requires Zig 0.16.x (found: $$(zig version 2>/dev/null || echo none)). Install it with: brew install zig" >&2; exit 1; \
	fi; \
	set -e; \
	mkdir -p $(GHOSTTY_DIR) Vendor; \
	git -C $(GHOSTTY_DIR) init -q; \
	git -C $(GHOSTTY_DIR) remote add origin https://github.com/ghostty-org/ghostty.git 2>/dev/null || true; \
	git -C $(GHOSTTY_DIR) fetch -q --depth 1 origin $(GHOSTTY_SHA); \
	git -C $(GHOSTTY_DIR) checkout -q --detach FETCH_HEAD; \
	(cd $(GHOSTTY_DIR) && zig build -Demit-lib-vt -Doptimize=ReleaseFast); \
	/bin/rm -rf Vendor/GhosttyVt.xcframework; \
	/bin/cp -R $(GHOSTTY_DIR)/zig-out/lib/ghostty-vt.xcframework Vendor/GhosttyVt.xcframework; \
	$(VT_LOCALIZE); \
	echo $(GHOSTTY_SHA) > $(VT_STAMP)

# Fixed timestamps and file order, so one build always zips to the same bytes.
## Build libghostty-vt from source and zip it to build/GhosttyVt.xcframework.zip, the asset vt-build downloads
vt-zip: vt-build-source
	@/bin/rm -f build/GhosttyVt.xcframework.zip; \
	/usr/bin/find Vendor/GhosttyVt.xcframework -exec touch -h -t 200001010000 {} +; \
	(cd Vendor && /usr/bin/find GhosttyVt.xcframework | LC_ALL=C sort | zip -qX -y ../build/GhosttyVt.xcframework.zip -@); \
	shasum -a 256 build/GhosttyVt.xcframework.zip

# SUDO=1 samples with powermetrics, SUDO=0 falls back to top; GIT=1 (needs sudo) also counts git runs.
## Sample the running Lilo's CPU, wakeups and energy (DURATION=120 LABEL=run OUT=~/lilo-energy GIT=0 SUDO=1)
energy-sample:
	@$(if $(filter 0,$(SUDO)),,sudo )scripts/energy_sample.sh -d $(or $(DURATION),120) -l $(or $(LABEL),run) -o $(or $(OUT),$$HOME/lilo-energy) $(if $(filter 1,$(GIT)),--git)

## Diff two energy-sample summaries (BEFORE=before AFTER=after OUT=~/lilo-energy)
energy-compare:
	@OUT=$(or $(OUT),$$HOME/lilo-energy); scripts/energy_sample.sh compare "$$OUT/$(or $(BEFORE),before).summary.tsv" "$$OUT/$(or $(AFTER),after).summary.tsv"

## Summarize a performance recording from Help > Diagnostics (FILE=~/Downloads/Lilo-perf-....json)
perf-summary:
	@python3 scripts/perf_summary.py "$(FILE)"

## Compare two performance recordings (BEFORE=a.json AFTER=b.json)
perf-compare:
	@python3 scripts/perf_summary.py compare "$(BEFORE)" "$(AFTER)"

perf-summary-test:
	@python3 scripts/perf_summary_test.py -q

## Test the quiet check summary behind validate
check-summary-test:
	@python3 scripts/check_summary_test.py -q

## Serve getlilo.app with Astro and live reload on localhost:8787
site-dev: $(SITE_DEPS)
	@npm --prefix site run dev

## Stop Astro when it has started its dev server in the background
site-dev-stop: $(SITE_DEPS)
	@npm --prefix site run dev -- stop

## Preview the built website with Cloudflare's headers and redirects on localhost:8788
site-preview: site-generate
	@npm --prefix site run preview -- --port $(or $(SITE_PREVIEW_PORT),8788)

## Build getlilo.app with Astro, Markdown copies and FAQ metadata
site-generate: $(SITE_DEPS)
	@npm --prefix site run build

## Check website lint, formatting, Astro templates and TypeScript
site-check: $(SITE_DEPS)
	@npm --prefix site run check

## Fix website lint and formatting with Ultracite
site-fix: $(SITE_DEPS)
	@npm --prefix site run fix

## Build and test the website's release notes, routes and metadata
site-test: site-generate
	@npm --prefix site run test

## Exercise the interactive website demo with production headers (SITE_E2E_ARGS passes Playwright flags)
site-e2e: site-generate
	@npm --prefix site run test:e2e -- $(SITE_E2E_ARGS)

## Capture a prepared release's recording and posters (RELEASE=x.y.z; RECAPTURE=1 replaces archived media)
site-release-capture: $(SITE_DEPS)
	@LILO_CAPTURE_VERSION='$(RELEASE)' LILO_CAPTURE_REPLACE='$(RECAPTURE)' npm --prefix site run capture:release

## Encode reviewed native Lilo frames (FRAMES=/path/to/manifest.json; RECAPTURE=1 replaces archived media)
site-release-import: $(SITE_DEPS)
	@LILO_CAPTURE_VERSION='$(RELEASE)' LILO_CAPTURE_FRAMES='$(FRAMES)' LILO_CAPTURE_REPLACE='$(RECAPTURE)' npm --prefix site run capture:import

# Playwright owns this foreground server; it leaves the maintainer's dev server alone.
site-capture-server: $(SITE_DEPS)
	@ASTRO_DEV_BACKGROUND=0 npm --prefix site run dev -- --port 8791 --ignore-lock

## Install the release recording encoder at the website's pinned Sharp version
site-capture-deps:
	@npm --prefix site install --save-dev --save-exact sharp@0.35.5

## Update the website's dependencies and lockfile after changing package.json
site-lock:
	@npm --prefix site update

## Set up Astro's official Svelte integration
site-add-svelte: $(SITE_DEPS)
	@cd site && npm exec astro add svelte -- --yes

## Install the browser-only terminal and MCP playground libraries
site-playground-deps: $(SITE_DEPS)
	@npm --prefix site install --save-exact @xterm/xterm @xterm/addon-fit just-bash @modelcontextprotocol/client @modelcontextprotocol/server zod

## Audit the website's dependency tree
site-audit: $(SITE_DEPS)
	@npm --prefix site audit

## Export the classic icon of make app and Codex's app icon for the website (macOS; CODEX_ICON=path)
site-demo-icons:
	@mkdir -p site/src/assets/demo
	@sips -s format png -z 256 256 build/app/Lilo.app/Contents/Resources/AppIcon.icns --out site/src/assets/demo/lilo-classic.png
	@sips -s format png -z 128 128 '$(or $(CODEX_ICON),/Applications/ChatGPT.app/Contents/Resources/app.icns)' --out site/src/assets/demo/codex.png

## Check the Cloudflare deployment without publishing
site-deploy-check: site-generate
	@npm --prefix site run deploy:check

## Deploy getlilo.app to Cloudflare (requires authentication)
site-deploy: $(SITE_DEPS)
	@npm --prefix site run deploy

## Serve docs.getlilo.app with Blume and live reload
docs-dev: $(DOCS_DEPS)
	@npm --prefix docs-site run dev

## Build docs.getlilo.app: generated reference, pages and security headers in docs-site/dist/
docs-build: $(DOCS_DEPS)
	@npm --prefix docs-site run build

## Check the docs' links and anchors, and that no French page is missing or out of date
docs-check: $(DOCS_DEPS)
	@npm --prefix docs-site run check

## Build and test the docs' headers, routes and metadata, then audit the build
docs-test: docs-build
	@npm --prefix docs-site run test

## Preview the built docs with Cloudflare's headers on localhost:8789
docs-preview: docs-build
	@npm --prefix docs-site run preview -- --port $(or $(DOCS_PREVIEW_PORT),8789)

## Check the docs' Cloudflare deployment without publishing
docs-deploy-check: docs-build
	@npm --prefix docs-site run deploy:check

## Deploy docs.getlilo.app to Cloudflare (requires authentication)
docs-deploy: $(DOCS_DEPS)
	@npm --prefix docs-site run deploy

## Translate new and changed docs pages into French with Claude Code (DOCS_TRANSLATE_ARGS passes blume translate flags)
docs-translate: $(DOCS_DEPS)
	@DOCS_TRANSLATE_ARGS='$(DOCS_TRANSLATE_ARGS)' npm --prefix docs-site run translate

## Ask an agent the questions in docs-site/evals.yaml and grade its answers (Claude Code; costs model time)
docs-eval: $(DOCS_DEPS)
	@npm --prefix docs-site run generate && cd docs-site && npx blume eval --agent claude

## Update the docs' dependencies and lockfile after changing package.json
docs-lock:
	@npm --prefix docs-site update
