SHELL := /bin/bash
# Prerequisites list steps in the order they must run.
.NOTPARALLEL:

# Optional, git-ignored local overrides (e.g. code-signing identity for `make install`).
# Without a signing identity the debug app is ad-hoc signed, so macOS re-prompts for the
# WebCrypto keychain item on every rebuild. Copy Makefile.local.example to enable.
-include Makefile.local

UI_DIR := lilo-ui
BRIDGE_DIR := Lilo/Extensions/bridge-src
UI_DEPS := $(UI_DIR)/node_modules/.package-lock.json
BRIDGE_DEPS := $(BRIDGE_DIR)/node_modules/.package-lock.json
SITE_DEPS := site/node_modules/.package-lock.json
DOCS_DEPS := docs-site/node_modules/.package-lock.json
CHANGIE_VERSION := 1.26.0
CHANGIE := $(CURDIR)/build/changie-$(CHANGIE_VERSION)/changie
CHANGIE_OS := $(shell uname -s | tr '[:upper:]' '[:lower:]')
CHANGIE_ARCH := $(shell uname -m | sed -e 's/^x86_64$$/amd64/' -e 's/^aarch64$$/arm64/')
CHANGIE_ARCHIVE := changie_$(CHANGIE_VERSION)_$(CHANGIE_OS)_$(CHANGIE_ARCH).tar.gz
# Pinned so a new release's rules or project output never break validate or the xcodeproj sync check.
SWIFTLINT_VERSION := 0.65.0
SWIFTLINT_SHA256 := d6cb0aa7a2f5f1ef306fc9e37bcb54dc9a26facc8f7784ac0c3dd3eccf5c6ba6
SWIFTLINT := $(CURDIR)/build/swiftlint-$(SWIFTLINT_VERSION)/swiftlint
XCODEGEN_VERSION := 2.46.0
XCODEGEN_SHA256 := 4d9e34b62172d645eed6457cac13fc222569974098ef4ee9c3368bedf0196806
XCODEGEN := $(CURDIR)/build/xcodegen-$(XCODEGEN_VERSION)/bin/xcodegen
# What the UI and bridge builds read, and the stamps they leave once built from them.
UI_SOURCES := $(shell find $(UI_DIR)/src) $(addprefix $(UI_DIR)/,index.html package-lock.json svelte.config.js tsconfig.json vite.config.ts) \
	$(UI_DIR)/releaseNotesPlugin.ts $(wildcard .changes/v*.md) scripts/embed_chrome_ui.py scripts/generate_native_strings.py
UI_SOURCES += release-media/catalog.ts release-media/stage-native.mjs $(wildcard release-media/assets/*/*)
BRIDGE_SOURCES := $(shell find $(BRIDGE_DIR)/src $(BRIDGE_DIR)/scripts) $(addprefix $(BRIDGE_DIR)/,esbuild.mjs package-lock.json tsconfig.json)
UI_STAMP := build/.ui-build.stamp
BRIDGE_STAMP := build/.ext-bridge-build.stamp
CHROME_UI_ASSETS := Lilo/Generated/ChromeUIAssets.swift
NATIVE_STRINGS := Lilo/Generated/NativeStrings.swift
GHOSTTY_SHA := 83edd491e3024ae5e50393d62877b8897da1cccd
# GhosttyVt.xcframework built from GHOSTTY_SHA by .github/workflows/ghostty-vt.yml, whose release
# notes give the sha256 for VT_SHA256. Deferred, so the $(shell) runs only when vt-build does.
VT_URL = https://github.com/Alexays/Lilo/releases/download/ghostty-vt-$(shell printf %.12s $(GHOSTTY_SHA))/GhosttyVt.xcframework.zip
VT_SHA256 := 33b7d83fcdc8ada0ab3a377bd9f0cb0880ad40401cf12acb9bbde99d7ba606f2
GHOSTTY_DIR := build/ghostty
# Marks a libghostty-vt whose archive exports only ghostty_* (VT_LOCALIZE).
VT_STAMP := Vendor/.ghostty-vt-sha
# Lilo's WebKit fork (docs/WEBKIT_FORK.md): the zip scripts/package-webkit-fork.sh makes, published as a
# release of Alexays/WebKit. With both empty, releases run on the WebKit of macOS.
WEBKIT_FORK_URL :=
WEBKIT_FORK_SHA256 :=
WEBKIT_FORK_STAMP := Vendor/.webkit-fork-sha256
# Stitch, the engine that draws the interface (MIGRATION.md): its helper programs, C header and Swift SDK, the zip
# `make stitch-zip` makes at STITCH_COMMIT, published as a release of Alexays/Stitch. Deferred, so the $(shell) runs only when stitch-build does.
STITCH_COMMIT := b212f1ba85844ab60dc12350445ac3abf3cdd5ab
STITCH_EMBED_URL = https://github.com/Alexays/Stitch/releases/download/embed-$(shell printf %.12s $(STITCH_COMMIT))/StitchEmbed.zip
STITCH_EMBED_SHA256 :=
# Chromium's DevTools front end, which web tabs on Stitch open: the devtools-frontend.zip of a Chromium snapshot.
DEVTOOLS_FRONTEND_REVISION := 1751934
DEVTOOLS_FRONTEND_SHA256 := 8a788d2a61323e58b974b751071d781d358c64e4c6e7f1e54519c51de8cd073a
DEVTOOLS_FRONTEND_STAMP := Vendor/.devtools-frontend-sha256
# stitch-build-source's Stitch checkout, and cargo's target directory (empty: the checkout's own target/).
# Next to the main checkout's folder, so a worktree finds the same Stitch. core-build takes a Stitch lane from a
# [patch."https://github.com/Alexays/Stitch.git"] in the git-ignored .cargo/config.local.toml.
STITCH_DIR ?= $(abspath $(shell git rev-parse --path-format=absolute --git-common-dir)/../../Stitch)
STITCH_TARGET_DIR ?=
# The architectures core-build and stitch-build-source compile: this Mac's alone, in half the time and disk, except for
# the goals that ship or zip a universal app.
STITCH_UNIVERSAL_GOALS := release release-notarize release-archive xcode-build-release stitch-zip
STITCH_ARCHS ?= $(if $(filter $(STITCH_UNIVERSAL_GOALS),$(MAKECMDGOALS)),aarch64 x86_64,$(shell uname -m | sed s/arm64/aarch64/))
# The app's minimum macOS (project.yml): the library's C objects otherwise target the build machine's macOS.
STITCH_DEPLOYMENT_TARGET := $(shell sed -n 's/^ *macOS: "\(.*\)"$$/\1/p' project.yml)
# Every xcodebuild reads it from the environment as a build setting: About Lilo shows it (Info.plist).
export STITCH_COMMIT
STITCH_STAMP := Vendor/.stitch-commit
# Lilo's Rust and the engine (make core-build), linked into the app. Each worktree has its own target directory per
# STITCH_COMMIT, as two trees' builds would overwrite each other's library: set CORE_TARGET_DIR in the environment to
# move it.
CORE_LIB := Vendor/LiloCore.xcframework/Info.plist
# Its cargo profile: embed's fat LTO for what ships and is measured, dev-link's thin one for test-build.
CORE_PROFILE ?= embed
CORE_PROFILE_STAMP := build/lilo-core/profile-$(CORE_PROFILE)-$(subst $() ,-,$(STITCH_ARCHS))
ifndef CORE_TARGET_DIR
CORE_TARGET_DIR := $(HOME)/Library/Caches/lilo/target-lilo-core-$(shell printf %.9s $(STITCH_COMMIT))-$(shell printf %s '$(CURDIR)' | shasum | cut -c1-8)
endif
CORE_SOURCES := Cargo.toml Cargo.lock rust-toolchain.toml .cargo/config.toml $(wildcard .cargo/config.local.toml) $(shell /usr/bin/find crates -type f -not -path '*/examples/*' -not -path '*/tests/*')
DMGBUILD_DIR := build/dmgbuild
# The Bitwarden-compatible server ext-e2e-passwords signs into. It publishes no macOS binary: built from this source
# tarball (Rust from rustup, the toolchain its rust-toolchain.toml pins), self-contained with SQLite and OpenSSL inside.
VAULTWARDEN_VERSION := 1.37.5
VAULTWARDEN_SHA256 := 6be37dcc95b91a058ecbe614f1a7acff68ca8d23dc2c016cec18517c7173e4cc
VAULTWARDEN := build/vaultwarden-$(VAULTWARDEN_VERSION)/vaultwarden
VAULTWARDEN_SRC := build/vaultwarden-$(VAULTWARDEN_VERSION)-src
# Bitwarden talks to its server over HTTPS only: a self-signed certificate valid for 127.0.0.1 alone, which
# ext-e2e-passwords-trust has the keychain trust once.
VAULTWARDEN_CERT := build/vaultwarden-tls/cert.pem
# Inside the checkout, so a worktree's build goes with the worktree instead of staying in ~/Library.
XCODEBUILD := xcodebuild -project Lilo.xcodeproj -scheme Lilo -destination 'platform=macOS' -derivedDataPath $(CURDIR)/.derived.noindex/xcode
# They wait out real clocks (a worker's 30 s unload, a controller's first 5 s, a terminal's 5 s between
# line counts): about 125 s together. The ruleset compile takes a second alone, but WebKit starves it while
# the other test runs keep every core busy: past its 120 s bound, it only skips. The chrome's frame tests wait out
# an idle second or the 5 s release of its surfaces.
SLOW_TESTS := ChromeWindowFeatureTests/testDropZoneOpensWhenATabIsDragged \
	ChromeWindowFeatureTests/testFramesAfterAnIdleWhileDrawTheWholePage \
	ChromeWindowFeatureTests/testHoverTransitionsPlayAfterAnIdleSecond \
	ChromeWindowFeatureTests/testPopoverKeyframesPlayAfterAnIdleSecond \
	GapRouterStoreProviderTests/testAnIdleWorkerUnloadsOnChromesScheduleAndHearsLaterEvents \
	GitDiffTests/testTerminalLineCountsRunOncePerIntervalButFollowADirectoryChangeAtOnce \
	ProfileExtensionRegistryTests/testReEnabledOrReloadedWorkerHearsNeitherOnInstalledNorOnStartup \
	ProfileExtensionRegistryTests/testWorkersRestoredLateHearOnStartupOnly \
	StitchTabTests/testReloadEndsAnUnresponsiveHelperAndLoadsInANewOne \
	WebKitGapTests/testLifecycleEventsDependOnTheControllerAge \
	WebKitGapTests/testRulesetOverWebKitsRuleCapDoesNotApply \
	WebKitGapTests/testWebSocketStallsTheWorkerLoad
DEBUG_TEAM_ID := $(or $(LILO_DEBUG_TEAM_ID),$(LILO_TEAM_ID))
DEBUG_SIGNING := $(if $(DEBUG_TEAM_ID),DEVELOPMENT_TEAM=$(DEBUG_TEAM_ID) CODE_SIGN_IDENTITY="$(or $(LILO_DEBUG_CODE_SIGN_IDENTITY),Apple Development)" CODE_SIGN_STYLE=Manual)
# The test host is its own app: its camera, microphone and keychain grants and its background
# permission never touch the installed Lilo's, and a stable signature keeps them across builds.
# Asks for sudo (powermetrics) once, then takes about 5 hours with the defaults: run it overnight, Mac left alone.
## Compare the energy and memory of Lilo, Safari, Chrome and Firefox on the same local pages (ROUNDS=3 DURATION=60 SESSION=900 SCENARIOS="idle active video session" BROWSERS="lilo safari chrome firefox" OUT=build/energy-browsers)
energy-browsers:
	@scripts/energy_browsers.sh --rounds $(or $(ROUNDS),3) --duration $(or $(DURATION),60) --session $(or $(SESSION),900) $(if $(SCENARIOS),--scenarios '$(SCENARIOS)') $(if $(BROWSERS),--browsers '$(BROWSERS)') $(if $(OUT),--out $(OUT)) $(if $(APP),--app '$(abspath $(APP))')

# One run at a time per machine, whatever the worktree and whichever test host: each already fills every
# performance core, and concurrent runs' WebKit processes saturate runningboardd until the whole Mac stalls.
# The build runs before taking the lock: other worktrees build while one runs its tests.
TEST_LOCK := lockf -k $(or $(TMPDIR),/tmp/)lilo-swift-test.lock
CHECK_SUMMARY := python3 scripts/check_summary.py
# A test that never ends would hold the lock for good: past its allowance, rounded up to the minute, xcodebuild
# samples it, ends it as failed and goes on. A test that needs longer sets its own executionTimeAllowance.
TEST_TIMEOUTS := -test-timeouts-enabled YES -default-test-execution-time-allowance 120 -maximum-test-execution-time-allowance 600
TEST_CONFIG := $(XCODEBUILD) -configuration Debug LILO_BUNDLE_ID_SUFFIX=.tests $(DEBUG_SIGNING)
TEST := $(TEST_LOCK) $(TEST_CONFIG) test-without-building $(TEST_TIMEOUTS)
# CI (which sets CI) runs a failed test once more and lists it in the job summary; locally a flake fails.
TEST_RETRY := $(if $(CI),-retry-tests-on-failure -test-iterations 2)
TEST_WORKERS = $(shell sysctl -n hw.perflevel0.physicalcpu 2>/dev/null || sysctl -n hw.ncpu)

.PHONY: help site-release-import validate validate-ui swiftlint project-sync ui-build ui-watch ui-dev ui-lint ui-test e2e e2e-energy \
	swift-test swift-test-slow preload-bench terminal-bench ext-bridge-build ext-bridge-test ext-smoke ext-nightly ext-e2e-passwords ext-e2e-passwords-trust top-extensions top-manifests chrome-surface \
	chrome-contracts chrome-smoke public-suffix-list app install install-debug nightly nightly-install xcode-build xcode-build-release \
	run-ui-dev release release-notarize release-archive dmg dmg-background bridge-gen vt-build vt-build-source vt-zip webkit-fork stitch-build stitch-build-source devtools-frontend stitch-zip stitch-clean profile-open-bench tab-switch-bench space-swipe-bench bootstrap bootstrap-test ui-preview check-commits startup-bench browser-gate browser-gate-test ext-bench energy-sample energy-compare energy-browsers perf-summary perf-compare perf-summary-test check-summary-test agent-app agent-app-stop agent-app-restart agent-call agent-eval agent-eval-test \
	logs logs-stream site-dev site-dev-stop site-preview site-native-preview site-generate site-check site-fix site-test site-e2e site-release-capture site-capture-server site-capture-deps site-lock site-audit site-add-svelte site-playground-deps site-demo-icons site-deploy site-deploy-check emoji-data password-manager-icons \
	docs-dev docs-build docs-check docs-test docs-preview docs-deploy-check docs-deploy docs-translate docs-eval docs-lock \
	hooks-install hooks-test lint-commit-message lint-commits \
	changie change release-status release-version release-discord release-test release-media-stage release-media-test changelog-context changelog-draft changelog-media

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
		scripts/bootstrap.sh $(BOOTSTRAP_ARGS) "$(UI_DEPS) $(BRIDGE_DEPS)" "vt-build stitch-build devtools-frontend $(UI_STAMP) $(BRIDGE_STAMP) $(SWIFTLINT) $(XCODEGEN)" "$(SITE_DEPS) $(DOCS_DEPS) $(CHANGIE)"

## Test the bootstrap checks with stubbed tools
bootstrap-test:
	@scripts/bootstrap.test.sh

# The app embeds the UI and bridge builds, rebuilt only when their sources changed; swift-test builds the app.
# The lint and the JS tests run beside the other steps. scripts/check_summary.py keeps every check's output in a log
# and prints one line per check, then the logs of the failed ones only (JSON=1: one JSON object per check).
## Run UI, website and docs checks, Swift lint/tests, the app build, bridge and hook checks and release version checks
validate: $(UI_DEPS) $(BRIDGE_DEPS) $(SITE_DEPS) $(DOCS_DEPS) $(SWIFTLINT) $(CHANGIE)
	@logs=$$(mktemp -d); names=; pids=; \
	for group in ui-lint ui-test "site-check site-test" "docs-check docs-test" "core-test hooks-test bootstrap-test perf-summary-test check-summary-test browser-gate-test agent-eval-test ext-bridge-test swiftlint release-status"; do \
		name=$${group%% *}; names="$$names $$name"; \
		$(CHECK_SUMMARY) run $$name "$$logs" -- $(MAKE) -k --no-print-directory $$group & pids="$$pids $$!"; \
	done; \
	$(CHECK_SUMMARY) run bridge-build "$$logs" -- $(MAKE) --no-print-directory $(BRIDGE_STAMP) & bridge=$$!; \
	$(CHECK_SUMMARY) run ui-build "$$logs" -- $(MAKE) --no-print-directory $(UI_STAMP); ui=$$?; wait $$bridge; bridge=$$?; \
	names="ui-build bridge-build$$names"; \
	if [ $$ui -eq 0 ] && [ $$bridge -eq 0 ]; then \
		$(CHECK_SUMMARY) run swift-test "$$logs" -- $(MAKE) --no-print-directory swift-test; names="$$names swift-test"; \
	fi; \
	wait $$pids; \
	$(CHECK_SUMMARY) report $(if $(JSON),--json) "$$logs" $$names; status=$$?; \
	/bin/rm -rf "$$logs"; exit $$status

$(UI_STAMP): $(UI_DEPS) $(UI_SOURCES)
	@$(MAKE) --no-print-directory ui-build
	@mkdir -p $(@D) && touch $@

$(BRIDGE_STAMP): $(BRIDGE_DEPS) $(BRIDGE_SOURCES)
	@$(MAKE) --no-print-directory ext-bridge-build
	@mkdir -p $(@D) && touch $@

## Run the CI UI validation sequence (lint + test + build)
validate-ui: ui-lint ui-test ui-build

## Run Swift lint only
swiftlint: $(SWIFTLINT)
	@'$(SWIFTLINT)' lint --config .swiftlint.yml --strict

## Regenerate Lilo.xcodeproj from project.yml
project-sync: $(CHROME_UI_ASSETS) $(NATIVE_STRINGS) $(XCODEGEN)
	@'$(XCODEGEN)' generate --spec project.yml

$(SWIFTLINT):
	@set -eu; work=$$(mktemp -d); trap 'rm -rf "$$work"' EXIT; \
	curl -fLsS --retry 3 'https://github.com/realm/SwiftLint/releases/download/$(SWIFTLINT_VERSION)/portable_swiftlint.zip' -o "$$work/swiftlint.zip"; \
	echo '$(SWIFTLINT_SHA256)  '"$$work/swiftlint.zip" | shasum -a 256 -c - >/dev/null; \
	unzip -q "$$work/swiftlint.zip" swiftlint -d "$$work"; \
	mkdir -p '$(@D)'; mv "$$work/swiftlint" '$@'; touch '$@'

# The binary reads its setting presets from ../share beside it.
$(XCODEGEN):
	@set -eu; work=$$(mktemp -d); trap 'rm -rf "$$work"' EXIT; \
	curl -fLsS --retry 3 'https://github.com/yonaskolb/XcodeGen/releases/download/$(XCODEGEN_VERSION)/xcodegen.zip' -o "$$work/xcodegen.zip"; \
	echo '$(XCODEGEN_SHA256)  '"$$work/xcodegen.zip" | shasum -a 256 -c - >/dev/null; \
	unzip -q "$$work/xcodegen.zip" -d "$$work"; \
	rm -rf '$(CURDIR)/build/xcodegen-$(XCODEGEN_VERSION)'; mkdir -p build; \
	mv "$$work/xcodegen" '$(CURDIR)/build/xcodegen-$(XCODEGEN_VERSION)'; touch '$@'

$(UI_DEPS): $(UI_DIR)/package-lock.json
	@npm --prefix $(UI_DIR) ci

$(BRIDGE_DEPS): $(BRIDGE_DIR)/package-lock.json
	@npm --prefix $(BRIDGE_DIR) ci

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

## Build the embedded Svelte UI bundle and the Swift sources generated from lilo-ui
ui-build: $(UI_DEPS) release-media-stage
	@npm --prefix $(UI_DIR) run build
	@python3 scripts/embed_chrome_ui.py
	@python3 scripts/generate_native_strings.py

## Stage the installed release's media for the native bundle
release-media-stage:
	@node release-media/stage-native.mjs

release-media/node_modules/.installed: release-media/package.json release-media/package-lock.json
	@npm --prefix release-media ci --ignore-scripts --cache '$(CURDIR)/build/npm-release-media'
	@touch $@

## Test the release media tooling
release-media-test: release-media/node_modules/.installed
	@node --test release-media/*.test.mjs

## Capture and render a drafted entry's media (RELEASE=x.y.z; needs ffmpeg). A plan that fails leaves its highlight text-only
changelog-media: release-media/node_modules/.installed
	@test -n '$(RELEASE)' || { echo 'RELEASE=x.y.z is required' >&2; exit 2; }
	-@TEST_RUNNER_LILO_RELEASE_MEDIA_PLANS='$(CURDIR)/release-media/plans/$(RELEASE)' TEST_RUNNER_LILO_RELEASE_MEDIA_SHOTS='$(CURDIR)/build/release-media/shots/$(RELEASE)' \
		$(MAKE) --no-print-directory swift-test SWIFT_TEST_FILTER=LiloTests/ReleaseMediaCaptureTests TEST_WORKERS=1
	@LILO_RELEASE='$(RELEASE)' node release-media/media.mjs

## Print what the changelog-draft skill drafts an entry from (RELEASE=x.y.z; pending notes by default)
changelog-context: release-media/node_modules/.installed $(CHANGIE)
	@CHANGIE='$(CHANGIE)' LILO_RELEASE='$(RELEASE)' node release-media/draft.mjs

## Check a drafted entry and write its story, What's New copy and plans (DRAFT=file; RELEASE as above)
changelog-draft: release-media/node_modules/.installed $(CHANGIE)
	@test -n '$(DRAFT)' || { echo 'DRAFT=file is required: the changelog-draft skill writes it' >&2; exit 2; }
	@CHANGIE='$(CHANGIE)' LILO_RELEASE='$(RELEASE)' LILO_DRAFT='$(DRAFT)' node release-media/draft.mjs

# Both come out of ui-build, which the UI stamp runs on any UI source change: every Swift build depends on them, so
# none compiles a stale interface. The recipe only makes them again when deleted under an up-to-date stamp.
$(CHROME_UI_ASSETS) $(NATIVE_STRINGS): $(UI_STAMP)
	@[ -f $@ ] || $(MAKE) --no-print-directory ui-build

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

## Open the interface in a browser against a fake host, with hot reload and no Xcode (lilo-ui/preview/)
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

# Not part of e2e: it takes about three minutes and drives the app with System Events keystrokes.
## Leave a Release build idle with tabs and a hidden terminal; fail on idle git, worker or snapshot work (IDLE=45 TABS=3 TERMINAL=1)
e2e-energy:
	@scripts/energy_idle_check.sh --idle $(or $(IDLE),45) --tabs $(or $(TABS),3) $(if $(filter 0,$(TERMINAL)),--no-terminal)

## Build the app and its tests for the targets that run them
test-build: vt-build stitch-build devtools-frontend $(BRIDGE_STAMP) $(CHROME_UI_ASSETS) $(NATIVE_STRINGS)
	@$(MAKE) --no-print-directory core-build CORE_PROFILE=dev-link && $(TEST_CONFIG) build-for-testing -quiet

# RESULT_BUNDLE=path writes an .xcresult bundle (used by CI to upload results on failure).
# Test classes run in parallel app instances, one per performance core: more only adds load and timing flakes.
# SWIFT_TEST_SHARD=i/n deals the test classes, sorted by name, round-robin: neighbors like the Agent*Tests split up.
# The last shard runs LiloTests minus the other shards' classes, so a class the grep misses still runs there.
SWIFT_TEST_SHARD_I = $(word 1,$(subst /, ,$(SWIFT_TEST_SHARD)))
SWIFT_TEST_SHARD_N = $(word 2,$(subst /, ,$(SWIFT_TEST_SHARD)))
SWIFT_TEST_SHARD_CLASSES = $(shell grep -rhE '^final class [A-Za-z0-9_]+: *(XCTestCase|AgentToolTestCase)' LiloTests \
	| sed -E 's/^final class ([A-Za-z0-9_]+).*/LiloTests\/\1/' | sort \
	| awk -v i=$(SWIFT_TEST_SHARD_I) -v n=$(SWIFT_TEST_SHARD_N) 'i == n ? NR % n != 0 : NR % n == i % n')
SWIFT_TEST_SHARD_ARGS = $(if $(filter $(SWIFT_TEST_SHARD_N),$(SWIFT_TEST_SHARD_I)),-only-testing:LiloTests $(addprefix -skip-testing:,$(SWIFT_TEST_SHARD_CLASSES)),$(addprefix -only-testing:,$(SWIFT_TEST_SHARD_CLASSES)))
## Run Swift unit tests but the slow ones (SWIFT_TEST_FILTER="LiloTests/Class LiloTests/Other/testCase" narrows the run, SWIFT_TEST_SHARD=1/3 runs a third)
swift-test: test-build
	@$(TEST) $(or $(addprefix -only-testing:,$(SWIFT_TEST_FILTER)),$(if $(SWIFT_TEST_SHARD),$(SWIFT_TEST_SHARD_ARGS)),-only-testing:LiloTests) -skip-testing:LiloTests/TerminalBenchmarkTests -skip-testing:LiloTests/RealExtensionSmokeTests -skip-testing:LiloTests/PasswordManagerE2ETests \
		$(addprefix -skip-testing:LiloTests/,$(SLOW_TESTS)) -parallel-testing-enabled YES -maximum-parallel-testing-workers $(TEST_WORKERS) \
		$(TEST_RETRY) $(if $(RESULT_BUNDLE),-resultBundlePath '$(RESULT_BUNDLE)')

## Run the Swift tests that wait out real clocks, which swift-test skips
swift-test-slow: test-build
	@for t in $(SLOW_TESTS); do grep -rqE "class $${t%/*}\b" LiloTests && grep -rqE "func $${t#*/}\(" LiloTests \
		|| { echo "SLOW_TESTS names $$t, which LiloTests does not have" >&2; exit 1; }; done
	@$(TEST) $(addprefix -only-testing:LiloTests/,$(SLOW_TESTS)) -parallel-testing-enabled YES \
		$(TEST_RETRY) $(if $(RESULT_BUNDLE),-resultBundlePath '$(RESULT_BUNDLE)')

## Report Enter to first paint of a page whose server pauses, with and without a top-hit preload (OUT=build/preload-bench.txt)
preload-bench: test-build
	@out="$(abspath $(or $(OUT),build/preload-bench.txt))"; mkdir -p "$$(dirname "$$out")"; /bin/rm -f "$$out"; \
	log=$$(mktemp); TEST_RUNNER_LILO_PRELOAD_BENCH="$$out" $(TEST) -only-testing:LiloTests/TopHitPreloadBenchmarkTests > "$$log" 2>&1 \
		|| { cat "$$log"; /bin/rm -f "$$log"; exit 1; }; /bin/rm -f "$$log"; cat "$$out"

## Report what a page's runtime.connect port to its extension's worker costs (OUT=build/port-bench.txt)
port-bench: $(BRIDGE_STAMP) test-build
	@out="$(abspath $(or $(OUT),build/port-bench.txt))"; mkdir -p "$$(dirname "$$out")"; /bin/rm -f "$$out"; \
	log=$$(mktemp); TEST_RUNNER_LILO_PORT_BENCH="$$out" $(TEST) -only-testing:LiloTests/PortBenchmarkTests > "$$log" 2>&1 \
		|| { cat "$$log"; /bin/rm -f "$$log"; exit 1; }; /bin/rm -f "$$log"; cat "$$out"

## Report the median time to open a profile, first and again, and the memory an open one keeps (OUT=build/profile-open-bench.txt)
profile-open-bench: test-build
	@out="$(abspath $(or $(OUT),build/profile-open-bench.txt))"; mkdir -p "$$(dirname "$$out")"; /bin/rm -f "$$out"; \
	log=$$(mktemp); TEST_RUNNER_LILO_PROFILE_OPEN_BENCH="$$out" $(TEST) -only-testing:LiloTests/ProfileOpenBenchmarkTests > "$$log" 2>&1 \
		|| { tail -40 "$$log"; /bin/rm -f "$$log"; exit 1; }; /bin/rm -f "$$log"; cat "$$out"

## Report how long a switch to a Stitch tab takes to show its frame, and what background tabs cost (OUT=build/tab-switch-bench.txt)
tab-switch-bench: test-build
	@out="$(abspath $(or $(OUT),build/tab-switch-bench.txt))"; mkdir -p "$$(dirname "$$out")"; /bin/rm -f "$$out"; \
	log=$$(mktemp); TEST_RUNNER_LILO_TAB_SWITCH_BENCH="$$out" $(TEST) -only-testing:LiloTests/TabSwitchBenchmarkTests > "$$log" 2>&1 \
		|| { tail -40 "$$log"; /bin/rm -f "$$log"; exit 1; }; /bin/rm -f "$$log"; cat "$$out"

## Report the chrome's frame gaps during trackpad swipes between two Spaces of Stitch tabs (RUNS=20 TABS=40; OUT=build/space-swipe-bench.txt; TRACE=1 logs each frame to ChromeFrameTrace.log in the test app's caches)
space-swipe-bench: test-build
	@out="$(abspath $(or $(OUT),build/space-swipe-bench.txt))"; mkdir -p "$$(dirname "$$out")"; /bin/rm -f "$$out"; \
	log=$$(mktemp); $(if $(TRACE),TEST_RUNNER_LILO_CHROME_FRAME_TRACE=1) TEST_RUNNER_LILO_SPACE_SWIPE_BENCH="$$out" TEST_RUNNER_LILO_SPACE_SWIPE_RUNS="$(or $(RUNS),20)" TEST_RUNNER_LILO_SPACE_SWIPE_TABS="$(or $(TABS),40)" $(TEST) -only-testing:LiloTests/SpaceSwipeBenchmarkTests > "$$log" 2>&1 \
		|| { tail -40 "$$log"; /bin/rm -f "$$log"; exit 1; }; /bin/rm -f "$$log"; cat "$$out"

## Run the terminal throughput and lock-fairness benchmarks
terminal-bench: test-build
	@$(TEST) -only-testing:LiloTests/TerminalBenchmarkTests

## Build the extension bridge JS artifacts from bridge-src
ext-bridge-build: $(BRIDGE_DEPS)
	@npm --prefix $(BRIDGE_DIR) run build

## Run extension bridge unit tests
ext-bridge-test: $(BRIDGE_DEPS)
	@npm --prefix $(BRIDGE_DIR) test

## Install the most used Chrome Web Store extensions and the MV3 probe in parallel runs, and check they run and what a few do on a page (network; TOP=100 IDS=a,b SHARDS=6)
ext-smoke: vt-build stitch-build $(CORE_LIB) devtools-frontend $(BRIDGE_STAMP) $(UI_STAMP) $(CHROME_UI_ASSETS) $(NATIVE_STRINGS)
	@$(TEST_LOCK) node scripts/ext-smoke.mjs --top '$(or $(TOP),100)' --ids '$(IDS)' --shards '$(or $(SHARDS),6)'

## Unattended ext-smoke of the top 500 (TOP=1000 for every listed one); report in .derived.noindex/ext-smoke/report.txt, non-zero exit on a regression
ext-nightly:
	@$(MAKE) --no-print-directory ext-smoke TOP=$(or $(TOP),500)

## ext-smoke of the sentinel extensions in LiloTests/Extensions/smoke-sentinels.txt, as a pull request touching extension support runs it
ext-smoke-pr:
	@$(MAKE) --no-print-directory ext-smoke SHARDS=2 IDS="$$(grep -v '^#' LiloTests/Extensions/smoke-sentinels.txt | cut -d' ' -f1 | paste -sd, -)"

## Sign Bitwarden from the store into a local Vaultwarden, fill and save a login, then relaunch on a changed prelude (store download)
ext-e2e-passwords: vt-build stitch-build $(CORE_LIB) devtools-frontend $(BRIDGE_STAMP) $(UI_STAMP) $(CHROME_UI_ASSETS) $(NATIVE_STRINGS) $(VAULTWARDEN)
	@security verify-cert -q -c $(VAULTWARDEN_CERT) -p ssl -s 127.0.0.1 >/dev/null 2>&1 \
		|| { echo "make ext-e2e-passwords: no trusted, unexpired $(VAULTWARDEN_CERT): run make ext-e2e-passwords-trust once." >&2; exit 1; }
	@NODE_EXTRA_CA_CERTS='$(abspath $(VAULTWARDEN_CERT))' $(TEST_LOCK) node scripts/ext-e2e-passwords.mjs '$(abspath $(VAULTWARDEN))' '$(abspath $(VAULTWARDEN_CERT))'

# Valid 397 days, the most macOS accepts for a TLS server certificate: one about to expire is made again, and trusted again.
## Make ext-e2e-passwords' 127.0.0.1 certificate and trust it for SSL in the login keychain, once (macOS asks for your password; CI: the system keychain)
ext-e2e-passwords-trust:
	@openssl x509 -checkend 86400 -noout -in $(VAULTWARDEN_CERT) >/dev/null 2>&1 || { mkdir -p $(dir $(VAULTWARDEN_CERT)) \
		&& openssl req -x509 -newkey rsa:2048 -nodes -days 397 -subj "/CN=Lilo ext-e2e-passwords 127.0.0.1" \
			-addext "subjectAltName=IP:127.0.0.1" -addext "extendedKeyUsage=serverAuth" -addext "basicConstraints=critical,CA:FALSE" \
			-keyout $(dir $(VAULTWARDEN_CERT))key.pem -out $(VAULTWARDEN_CERT) 2>/dev/null && chmod 600 $(dir $(VAULTWARDEN_CERT))key.pem; }
	@if [ -n "$(CI)" ]; then sudo security add-trusted-cert -d -r trustRoot -p ssl -k /Library/Keychains/System.keychain $(VAULTWARDEN_CERT); \
	else security add-trusted-cert -r trustRoot -p ssl -k "$$HOME/Library/Keychains/login.keychain-db" $(VAULTWARDEN_CERT); fi

$(VAULTWARDEN):
	@command -v cargo >/dev/null || { echo "make ext-e2e-passwords builds Vaultwarden with Rust: install rustup (https://rustup.rs)." >&2; exit 1; }; \
	mkdir -p build; curl -fsSL --retry 2 -o $(VAULTWARDEN_SRC).tar.gz https://github.com/dani-garcia/vaultwarden/archive/refs/tags/$(VAULTWARDEN_VERSION).tar.gz; \
	if ! echo "$(VAULTWARDEN_SHA256)  $(VAULTWARDEN_SRC).tar.gz" | shasum -a 256 -c --status; then \
		echo "make ext-e2e-passwords: the Vaultwarden $(VAULTWARDEN_VERSION) source has sha256 $$(shasum -a 256 $(VAULTWARDEN_SRC).tar.gz | cut -d' ' -f1), not VAULTWARDEN_SHA256." >&2; \
		/bin/rm -f $(VAULTWARDEN_SRC).tar.gz; exit 1; \
	fi; \
	/bin/rm -rf $(VAULTWARDEN_SRC) && mkdir -p $(VAULTWARDEN_SRC) && tar -xzf $(VAULTWARDEN_SRC).tar.gz -C $(VAULTWARDEN_SRC) --strip-components 1 \
		&& /bin/rm -f $(VAULTWARDEN_SRC).tar.gz && (cd $(VAULTWARDEN_SRC) && cargo build --release --locked --features sqlite,vendored_openssl) \
		&& mkdir -p $(dir $(VAULTWARDEN)) && /bin/cp -f $(VAULTWARDEN_SRC)/target/release/vaultwarden $(VAULTWARDEN) && /bin/rm -rf $(VAULTWARDEN_SRC)

## Rebuild top-extensions.json from the Chrome Web Store user counts (TOP=500)
top-extensions:
	@node scripts/top-extensions.mjs $(or $(TOP),500)

## Rebuild top-manifests.json, the top extensions' manifests TopManifestTests loads (network)
top-manifests:
	@node scripts/top-manifests.mjs

## Regenerate the Chrome API surface ChromeSurfaceTests checks (from chrome-types)
chrome-surface: $(BRIDGE_DEPS)
	@node $(BRIDGE_DIR)/scripts/chrome-surface.mjs

## Record how Chrome answers test-extensions/extension-contracts, for ChromeContractTests (Chrome for Testing)
chrome-contracts:
	@node scripts/record-chrome-contracts.mjs

## Record what Chrome does with the ext-smoke extensions, the reference ext-smoke compares against (IDS=a,b for some)
chrome-smoke:
	@node scripts/record-chrome-smoke.mjs $(IDS)

## Refresh the bundled Public Suffix List behind chrome.publicSuffix
public-suffix-list:
	@node $(BRIDGE_DIR)/scripts/public-suffix-list.mjs

## Build the debug app bundle under build/debug
app: vt-build stitch-build $(CORE_LIB) devtools-frontend $(UI_STAMP) $(BRIDGE_STAMP) $(CHROME_UI_ASSETS) $(NATIVE_STRINGS)
	@scripts/build-app.sh debug

## Install the release app to /Applications/Lilo.app, replacing the DMG's copy
install: vt-build stitch-build $(CORE_LIB) devtools-frontend $(UI_STAMP) $(BRIDGE_STAMP) $(CHROME_UI_ASSETS) $(NATIVE_STRINGS)
	@scripts/build-app.sh release install

## Install the debug app to ~/Applications/Lilo.app
install-debug: vt-build stitch-build $(CORE_LIB) devtools-frontend $(UI_STAMP) $(BRIDGE_STAMP) $(CHROME_UI_ASSETS) $(NATIVE_STRINGS)
	@scripts/build-app.sh debug install

## Build Lilo Nightly (the Nightly configuration, this Mac only) under build/nightly
nightly: vt-build stitch-build $(CORE_LIB) devtools-frontend $(UI_STAMP) $(BRIDGE_STAMP) $(CHROME_UI_ASSETS) $(NATIVE_STRINGS)
	@scripts/build-app.sh nightly

## Build Lilo Nightly and install it as /Applications/Lilo Nightly.app, beside Lilo
nightly-install: vt-build stitch-build $(CORE_LIB) devtools-frontend $(UI_STAMP) $(BRIDGE_STAMP) $(CHROME_UI_ASSETS) $(NATIVE_STRINGS)
	@scripts/build-app.sh nightly install

## Run the Debug xcodebuild directly
xcode-build: vt-build stitch-build $(CORE_LIB) devtools-frontend $(BRIDGE_STAMP) $(CHROME_UI_ASSETS) $(NATIVE_STRINGS)
	@$(XCODEBUILD) -configuration Debug \
		$(DEBUG_SIGNING) build

## Run the Release xcodebuild directly
xcode-build-release: vt-build stitch-build $(CORE_LIB) devtools-frontend $(BRIDGE_STAMP) $(CHROME_UI_ASSETS) $(NATIVE_STRINGS)
	@$(XCODEBUILD) -configuration Release build

# LILO_AGENT_ALLOW_ALL lets any agent client in without asking, LILO_AGENT_CLICKS=allow|deny answers every
# question before a send, payment or deletion yes or no at once, and LILO_HEADLESS keeps the app from taking
# focus, a Dock icon or a visible window: only a Debug build reads them. agent-app sets all three so a run is
# unattended (CLICKS=deny refuses, HEADLESS=0 keeps the window).
AGENT_DATA = $(or $(LILO_APP_SUPPORT_DIR),$(HOME)/Library/Application Support/Lilo-Debug)
# A fresh Debug profile has agent control off, and the app reads that setting only at launch: it is switched on
# in the profile's database, which a first launch creates, before the app a client talks to starts.
agent-app:
	@test -d build/debug/export/Lilo.app || { echo "run make app first" >&2; exit 1; }
	@pgrep -qf "^$(CURDIR)/build/debug/export/Lilo.app/Contents/MacOS/Lilo$$" || { \
		on="INSERT OR REPLACE INTO settings(key, value) VALUES ('agentControlEnabled', 'true')"; \
		/bin/rm -f "$(AGENT_DATA)/agent.sock"; \
		sqlite3 "$(AGENT_DATA)/global.db" "$$on" 2>/dev/null || { \
			LILO_HEADLESS=$(or $(HEADLESS),1) "$(CURDIR)/build/debug/export/Lilo.app/Contents/MacOS/Lilo" >/dev/null 2>&1 & first=$$!; \
			until sqlite3 "$(AGENT_DATA)/global.db" "$$on" 2>/dev/null; do sleep 1; done; \
			kill $$first; wait $$first 2>/dev/null; /bin/rm -f "$(AGENT_DATA)/agent.sock"; }; \
		LILO_AGENT_ALLOW_ALL=1 LILO_AGENT_CLICKS=$(or $(CLICKS),allow) LILO_HEADLESS=$(or $(HEADLESS),1) "$(CURDIR)/build/debug/export/Lilo.app/Contents/MacOS/Lilo" >/dev/null 2>&1 & \
		echo $$! > "$(AGENT_DATA)/agent-app.pid"; \
		until [ -S "$(AGENT_DATA)/agent.sock" ] && sleep 3; do sleep 1; done; }

## Stop the Debug app agent-app started (never another one)
agent-app-stop:
	@pid=$$(cat "$(AGENT_DATA)/agent-app.pid" 2>/dev/null); \
	if [ -n "$$pid" ] && ps -p $$pid -o command= | grep -q "^$(CURDIR)/build/debug/export/Lilo.app/Contents/MacOS/Lilo$$"; then \
		kill $$pid; while kill -0 $$pid 2>/dev/null; do sleep 0.2; done; fi; \
		/bin/rm -f "$(AGENT_DATA)/agent-app.pid" "$(AGENT_DATA)/agent.sock"

## Start the Debug app in a click mode (CLICKS=allow|deny), replacing the one agent-app started
agent-app-restart: agent-app-stop agent-app
	@kill -0 "$$(cat "$(AGENT_DATA)/agent-app.pid" 2>/dev/null)" 2>/dev/null || { \
		echo "A Debug app that make did not start is running: quit it to run in CLICKS=$(CLICKS)" >&2; exit 1; }

## Call the debug app's agent tools from a shell, starting the app first if needed (CALLS=calls.json, see scripts/agent_call.mjs)
agent-call:
	@test -n "$(CALLS)" || { echo "CALLS=calls.json is required" >&2; exit 2; }
	@$(MAKE) --no-print-directory agent-app
	@node scripts/agent_call.mjs build/debug/export/Lilo.app/Contents/MacOS/lilo-mcp "$(CALLS)"

## Run the fixture agent tasks with Claude Code, graded in code (TOOL=lilo|playwright|chrome-devtools MODEL=sonnet PASSES=1 TASK=name)
# The gate tasks (`asks`) run against an app answering every action question no, the others against one answering yes.
agent-eval:
	@set -e; for clicks in allow deny; do \
		tasks=$$(python3 -I bench/mcp/fixtures.py tasks --tool $(or $(TOOL),lilo) --clicks $$clicks $(if $(TASK),--task $(TASK))); \
		[ -n "$$tasks" ] || continue; \
		$(if $(filter-out lilo,$(or $(TOOL),lilo)),,$(MAKE) --no-print-directory agent-app-restart CLICKS=$$clicks;) \
		LILO_MCP="$(CURDIR)/build/debug/export/Lilo.app/Contents/MacOS/lilo-mcp" python3 -I bench/mcp/fixtures.py run \
			--tool $(or $(TOOL),lilo) --model $(or $(MODEL),sonnet) --passes $(or $(PASSES),1) $$(printf -- '--task %s ' $$tasks); \
	done
	@$(if $(filter-out lilo,$(or $(TOOL),lilo)),,$(MAKE) --no-print-directory agent-app-stop)

## Test the fixture agent tasks' server and grading (no browser, no model)
agent-eval-test:
	@python3 -I bench/mcp/fixtures_test.py -q

## Build the UI bundle and create release artifacts
release: vt-build stitch-build $(CORE_LIB) devtools-frontend $(UI_STAMP) $(BRIDGE_STAMP) $(if $(WEBKIT_FORK_URL),webkit-fork)
	@scripts/build-app.sh release

## Build the UI bundle and notarize the release artifacts
release-notarize: vt-build stitch-build $(CORE_LIB) devtools-frontend $(UI_STAMP) $(BRIDGE_STAMP) $(if $(WEBKIT_FORK_URL),webkit-fork)
	@scripts/build-app.sh release notarize

# CI's release path: the UI is built or restored beforehand and the committed bridge bundles are checked
# against bridge-src on main, so neither needs npm here.
## Archive and export the release app from the UI already built (CI)
release-archive: release-media-stage vt-build stitch-build $(CORE_LIB) devtools-frontend $(CHROME_UI_ASSETS) $(NATIVE_STRINGS) $(if $(WEBKIT_FORK_URL),webkit-fork)
	@scripts/build-app.sh release

# dmgbuild writes the window layout into .DS_Store itself, so no Finder or AppleScript is involved.
## Package an exported app into build/Lilo.dmg (APP=build/release/export/Lilo.app)
dmg:
	@app="$(or $(APP),build/release/export/Lilo.app)"; \
	if [ ! -d "$$app" ]; then echo "make dmg: $$app not found; run make release first or pass APP=/path/to/Lilo.app" >&2; exit 1; fi; \
	set -e; \
	cmp -s scripts/dmg/requirements.txt $(DMGBUILD_DIR)/requirements.txt || { \
		rm -rf $(DMGBUILD_DIR) && python3 -m venv $(DMGBUILD_DIR) && \
		$(DMGBUILD_DIR)/bin/pip install -q --disable-pip-version-check --require-hashes --no-deps -r scripts/dmg/requirements.txt && \
		cp scripts/dmg/requirements.txt $(DMGBUILD_DIR)/requirements.txt; }; \
	$(DMGBUILD_DIR)/bin/dmgbuild -s scripts/dmg/settings.py -D app="$$app" "$(or $(VOLUME),Lilo)" "$(or $(DMG),build/Lilo.dmg)"

## Render scripts/dmg/background.html to the DMG background PNGs
dmg-background:
	@swift scripts/dmg/render.swift

## Regenerate tab bridge TS+Swift from bridge-schema/tab.json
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

# One cargo link unit, lilo-core and the engine, in CORE_PROFILE: one Rust std, one library exporting stitch_* and
# lilo_*. A library of another profile or other architectures makes it again. First goes every target directory of a
# Stitch commit no worktree pins any more: each holds about 14 GB.
## Build lilo-core and the engine into Vendor/LiloCore.xcframework (STITCH_ARCHS, CORE_PROFILE) when their sources changed
core-build: $(CORE_LIB)

$(CORE_PROFILE_STAMP):
	@mkdir -p build/lilo-core && /bin/rm -f build/lilo-core/profile-* && touch $@

$(CORE_LIB): $(CORE_SOURCES) $(CORE_PROFILE_STAMP)
	@$(CORE_STITCH); \
	pinned=" $$(git worktree list --porcelain | sed -n 's/^worktree //p' | while read -r tree; do \
		pin=$$(sed -n 's/^STITCH_COMMIT := \(.\{9\}\).*/\1/p' "$$tree/Makefile" 2>/dev/null); \
		[ -z "$$pin" ] || echo "$$pin $$pin-$$(printf %s "$$tree" | shasum | cut -c1-8)"; done | tr '\n' ' ')"; \
	for dir in '$(dir $(CORE_TARGET_DIR))'target-lilo-core-*; do \
		key=$${dir##*/target-lilo-core-}; [ -d "$$dir" ] || continue; case "$$pinned" in *" $$key "*) continue;; esac; \
		echo "make core-build: removing $$dir: no worktree builds Stitch $$key any more." >&2; /bin/rm -rf "$$dir"; \
	done; \
	for arch in $(STITCH_ARCHS); do \
		($(STITCH_ENV); cargo rustc -p lilo-core --profile $(CORE_PROFILE) --locked $(CORE_CONFIG) --crate-type staticlib --target $$arch-apple-darwin); \
	done; \
	lipo -create $(foreach arch,$(STITCH_ARCHS),'$(CORE_TARGET_DIR)/$(arch)-apple-darwin/$(CORE_PROFILE)/liblilo_core.a') -output build/lilo-core/liblilo_core.a; \
	/bin/rm -rf Vendor/LiloCore.xcframework; \
	xcodebuild -create-xcframework -library build/lilo-core/liblilo_core.a -headers crates/lilo-core/include -output Vendor/LiloCore.xcframework >/dev/null

RUST_ENV = $(CORE_STITCH); helpers="$$CARGO_TARGET_DIR/helpers-$(STITCH_COMMIT)"; export LILO_HELPERS="$$helpers/debug"; arch=$$(uname -m | sed s/arm64/aarch64/); $(STITCH_ENV)
.PHONY: app-rs core-test core-test-headless app-rs-deps app-rs-compare app-rs-update-test
app-rs core-test core-test-headless app-rs-deps app-rs-bundle app-rs-update-test app-rs-check stitch-archives: CORE_TARGET_DIR := $(or $(CARGO_TARGET_DIR),$(CORE_TARGET_DIR))
app-rs core-test: app-rs-deps
app-rs-deps: vt-build devtools-frontend build/chrome-ui/index.html
	@$(RUST_ENV); cargo build --target-dir "$$helpers" --locked --manifest-path "$$stitch/Cargo.toml" --config 'profile.dev.opt-level=0' --config 'profile.dev.package."*".opt-level=0' -p stitch-helper -p stitch-media -p stitch-rtc -p stitch-gpu

build/chrome-ui/index.html: $(UI_DEPS) $(UI_SOURCES)
	@$(MAKE) --no-print-directory release-media-stage
	@npm --prefix $(UI_DIR) run build

## Run the Rust browser or measure hosted views (LILO_MEASURE=switch, present, selection, anim, 1 or 20)
app-rs:
	@$(RUST_ENV); cargo run --profile core-test --locked $(CORE_CONFIG) -p lilo-app $(if $(LILO_MEASURE),--example measure)

## Test an update end to end, out of sight: a loopback feed, a throwaway key and ad hoc apps in a temporary folder
app-rs-update-test: app-rs-deps
	@$(RUST_ENV); cargo build --profile core-test --locked $(CORE_CONFIG) -p lilo-app --example update; \
	node crates/lilo-app/examples/update.mjs "$$CARGO_TARGET_DIR/core-test"

## Compare selection callback timings with installed Chrome in three pairs
app-rs-compare: $(UI_DEPS)
	@node lilo-ui/e2e/compareSelection.mjs

RUST_CHECK = $(RUST_ENV); cargo fmt --check && cargo clippy --profile core-test --locked $(CORE_CONFIG) --all-targets -q -- -D warnings
RUST_TEST = cargo test --profile core-test --locked $(CORE_CONFIG) -q

## Check Rust including the graphical browser journey
core-test:
	@$(RUST_CHECK) && $(RUST_TEST)

## Check Rust without opening windows
core-test-headless: vt-build build/chrome-ui/index.html
	@$(RUST_CHECK) && $(RUST_TEST) -p lilo-app --lib --bins && $(RUST_TEST) -p lilo-core -p lilo-store -p lilo-terminal

# The Rust Lilo as an app (docs/RELEASING.md). lilo-helpers puts Stitch's programs in the workspace: one cargo build
# compiles the engine once for all of them.
APP_RS_HELPERS := stitch-helper stitch-media stitch-rtc stitch-gpu stitch-awake
APP_RS_NAME = $(if $(NIGHTLY),Lilo Rust Nightly,Lilo)
APP_RS_APP = build/app-rs/$(APP_RS_NAME).app
APP_RS_DMG = build/app-rs/$(subst $() ,-,$(APP_RS_NAME)).dmg
# A name of its own, so that no identity set for the Swift app ever signs this one.
APP_RS_IDENTITY ?= -
.PHONY: app-rs-bundle app-rs-nightly app-rs-dmg app-rs-check app-rs-appcast app-rs-release

## Build the Rust Lilo.app into build/app-rs, signed ad hoc or by APP_RS_IDENTITY (NIGHTLY=1 for the Nightly)
app-rs-bundle: vt-build devtools-frontend build/chrome-ui/index.html
	@$(CORE_STITCH); programs=build/app-rs/programs; mkdir -p $$programs; \
	for arch in $(STITCH_ARCHS); do \
		($(STITCH_ENV); cargo build --bins --profile embed --locked $(CORE_CONFIG) --target $$arch-apple-darwin -p lilo-app -p lilo-helpers $(addprefix -p ,$(APP_RS_HELPERS))); \
	done; \
	$(foreach program,lilo-app lilo-mcp $(APP_RS_HELPERS),lipo -create $(foreach arch,$(STITCH_ARCHS),"$$CARGO_TARGET_DIR/$(arch)-apple-darwin/embed/$(program)") -output $$programs/$(program);) \
	/bin/cp -f "$$CARGO_TARGET_DIR/$(firstword $(STITCH_ARCHS))-apple-darwin/embed/icudtl.dat" $$programs/; \
	APP_RS_IDENTITY='$(APP_RS_IDENTITY)' scripts/package-app-rs.sh $$programs '$(APP_RS_APP)' $(if $(NIGHTLY),nightly)

.PHONY: stitch-archives
## Download the engine's prebuilt V8, WebRTC and ANGLE archives of both architectures (GH_TOKEN: Stitch is private)
stitch-archives:
	@$(CORE_STITCH); $(MAKE) --no-print-directory -C "$$stitch" v8-archive-fetch webrtc-archive-fetch angle-archive-fetch

## Build Lilo Rust Nightly.app, which installs beside Lilo with its own identity and data
app-rs-nightly: NIGHTLY := 1
app-rs-nightly: app-rs-bundle

## Build the Rust Lilo.app and its DMG (NIGHTLY=1 for the Nightly)
app-rs-dmg: app-rs-bundle
	@$(MAKE) --no-print-directory dmg APP='$(APP_RS_APP)' DMG='$(APP_RS_DMG)' VOLUME='$(APP_RS_NAME)'

# Run make app-rs-bundle first. Its own cargo profile is the checks': only the example is compiled here.
## Check the packaged Rust app on a throwaway folder, home and keychain: a page, DevTools, a terminal, lilo-mcp (NIGHTLY=1 for the Nightly)
app-rs-check: vt-build
	@$(RUST_ENV); cargo build --profile core-test --locked $(CORE_CONFIG) -p lilo-app --example packaged; \
	node crates/lilo-app/examples/packaged.mjs "$$CARGO_TARGET_DIR/core-test/examples/packaged" '$(APP_RS_APP)'

SPARKLE_VERSION := 2.10.0
SPARKLE_SHA256 := c2bf58aa8387266ac179357b1415d6f2635f044da8be41042af32425dae6da0c
GENERATE_APPCAST := build/sparkle-$(SPARKLE_VERSION)/bin/generate_appcast
$(GENERATE_APPCAST):
	@set -e; dir=build/sparkle-$(SPARKLE_VERSION); mkdir -p "$$dir"; \
	curl -fsSL --retry 2 -o "$$dir.tar.xz" https://github.com/sparkle-project/Sparkle/releases/download/$(SPARKLE_VERSION)/Sparkle-$(SPARKLE_VERSION).tar.xz; \
	echo "$(SPARKLE_SHA256)  $$dir.tar.xz" | shasum -a 256 -c --status || { echo "make: $$dir.tar.xz does not match SPARKLE_SHA256." >&2; exit 1; }; \
	tar -xf "$$dir.tar.xz" -C "$$dir" && /bin/rm -f "$$dir.tar.xz"

# The feed of the Swift Lilo, so its installs move to this app. Full downloads only: a delta from the Swift app saves nothing.
## Write build/app-rs/appcast/appcast.xml for the Rust DMG, signed by SPARKLE_KEY_FILE
app-rs-appcast: $(GENERATE_APPCAST)
	@[ -f "$(SPARKLE_KEY_FILE)" ] || { echo "make app-rs-appcast: set SPARKLE_KEY_FILE to the file of Sparkle's private key." >&2; exit 1; }; \
	set -e; out=build/app-rs/appcast; /bin/rm -rf $$out; mkdir -p $$out; /bin/cp -f '$(APP_RS_DMG)' $$out/Lilo.dmg; \
	version=$$(sed -n 's/^MARKETING_VERSION = //p' Xcode/Configs/Base.xcconfig); \
	$(GENERATE_APPCAST) --ed-key-file "$(SPARKLE_KEY_FILE)" --maximum-versions 1 --maximum-deltas 0 \
		--download-url-prefix "https://github.com/Alexays/Lilo/releases/download/v$$version/" $$out

## Build, sign, notarize and staple the universal Rust DMG and its appcast (APP_RS_IDENTITY, LILO_NOTARY_PROFILE, SPARKLE_KEY_FILE)
app-rs-release:
	@[ '$(APP_RS_IDENTITY)' != - ] && [ -n "$(LILO_NOTARY_PROFILE)" ] && [ -f "$(SPARKLE_KEY_FILE)" ] && [ -z "$(NIGHTLY)" ] \
		|| { echo "make app-rs-release: set APP_RS_IDENTITY, LILO_NOTARY_PROFILE and SPARKLE_KEY_FILE, without NIGHTLY." >&2; exit 1; }
	@$(MAKE) --no-print-directory app-rs-dmg STITCH_ARCHS='aarch64 x86_64'
	@codesign --sign '$(APP_RS_IDENTITY)' --timestamp '$(APP_RS_DMG)' \
		&& xcrun notarytool submit '$(APP_RS_DMG)' --wait --keychain-profile "$(LILO_NOTARY_PROFILE)" \
		&& xcrun stapler staple '$(APP_RS_DMG)' && xcrun stapler validate '$(APP_RS_DMG)' \
		&& spctl -a -vv -t open --context context:primary-signature '$(APP_RS_DMG)'
	@$(MAKE) --no-print-directory app-rs-appcast

# A no-op once the stamp names STITCH_COMMIT and every architecture of STITCH_ARCHS. It builds from source when STITCH_FROM_SOURCE=1, while no checksum is
# pinned, and when the download fails (release not published yet, no network) or does not match STITCH_EMBED_SHA256.
# The archive's library is not linked: core-build builds the engine with Lilo's Rust.
## Download Stitch's prebuilt helper programs, header and Swift SDK (Vendor/StitchEmbed) for the pinned STITCH_COMMIT
stitch-build:
	@stamp=" $$(cat $(STITCH_STAMP) 2>/dev/null) "; held=1; \
	for word in $(STITCH_COMMIT) $(STITCH_ARCHS); do case "$$stamp" in *" $$word "*) ;; *) held=;; esac; done; \
	[ -n "$$held" ] && [ -f Vendor/StitchEmbed/sdk/swift/Package.swift ] && exit 0; \
	{ [ "$(STITCH_FROM_SOURCE)" = 1 ] || [ -z "$(STITCH_EMBED_SHA256)" ]; } && exec $(MAKE) --no-print-directory stitch-build-source; \
	zip=build/StitchEmbed-$(STITCH_COMMIT).zip; mkdir -p build Vendor; \
	if ! curl -fsSL --retry 2 -o "$$zip" "$(STITCH_EMBED_URL)"; then \
		/bin/rm -f "$$zip"; \
		echo "make stitch-build: no prebuilt Stitch library at $(STITCH_EMBED_URL), building it from source instead." >&2; \
		exec $(MAKE) --no-print-directory stitch-build-source; \
	fi; \
	if ! echo "$(STITCH_EMBED_SHA256)  $$zip" | shasum -a 256 -c --status; then \
		echo "make stitch-build: $(STITCH_EMBED_URL) has sha256 $$(shasum -a 256 "$$zip" | cut -d' ' -f1), not STITCH_EMBED_SHA256, building it from source instead." >&2; \
		/bin/rm -f "$$zip"; exec $(MAKE) --no-print-directory stitch-build-source; \
	fi; \
	/bin/rm -rf Vendor/StitchEmbed && unzip -q "$$zip" -d Vendor && /bin/rm -rf "$$zip" Vendor/StitchEmbed/lib && echo $(STITCH_COMMIT) aarch64 x86_64 > $(STITCH_STAMP)

# STITCH_DIR is a Stitch checkout given to this build: a clean one is checked out at STITCH_COMMIT. Each build takes one
# of Stitch's build slots when STITCH_BUILD_SLOTS names their directory. Each program takes the name Activity Monitor
# shows for its processes: its executable's file name.
## Build Stitch's helper programs from STITCH_DIR at STITCH_COMMIT with cargo, instead of downloading them
stitch-build-source:
	@command -v cargo >/dev/null || { echo "make stitch-build-source: building Stitch needs Rust: install rustup (https://rustup.rs)." >&2; exit 1; }; \
	git -C '$(STITCH_DIR)' cat-file -e '$(STITCH_COMMIT)^{commit}' 2>/dev/null \
		|| { echo "make stitch-build-source: $(STITCH_DIR) has no commit $(STITCH_COMMIT): pass STITCH_DIR=<a Stitch checkout>." >&2; exit 1; }; \
	[ -z "$$(git -C '$(STITCH_DIR)' status --porcelain --untracked-files=no)" ] \
		|| { echo "make stitch-build-source: $(STITCH_DIR) has uncommitted changes: it must be a checkout for this build only." >&2; exit 1; }; \
	set -e; git -C '$(STITCH_DIR)' -c advice.detachedHead=false checkout --quiet --detach $(STITCH_COMMIT); \
	(cd '$(STITCH_DIR)' && rustup target list --installed | grep -qx x86_64-apple-darwin) \
		|| { echo "make stitch-build-source: run 'rustup target add aarch64-apple-darwin x86_64-apple-darwin' in $(STITCH_DIR)." >&2; exit 1; }; \
	target='$(abspath $(or $(STITCH_TARGET_DIR),$(STITCH_DIR)/target))'; stitch='$(STITCH_DIR)'; \
	slot=; [ -x '$(STITCH_DIR)/scripts/build-slot.sh' ] && slot=scripts/build-slot.sh; \
	icu=$${V8_ARCHIVE_DIR:-$$HOME/Library/Caches/stitch/v8}/icudtl-$$(sed -n 's/^ICU_DATA_SHA256 := //p' '$(STITCH_DIR)/Makefile').dat; \
	[ -f "$$icu" ] || { echo "make stitch-build-source: no ICU data $$icu: run make v8-archive-fetch in $(STITCH_DIR)." >&2; exit 1; }; \
	for arch in $(STITCH_ARCHS); do \
		(cd "$$stitch"; $(STITCH_ENV); export CARGO_TARGET_DIR="$$target"; \
			$$slot cargo build -p stitch-helper -p stitch-media -p stitch-rtc -p stitch-gpu --profile embed --locked --target $$arch-apple-darwin); \
	done; \
	/bin/rm -rf Vendor/StitchEmbed; mkdir -p Vendor/StitchEmbed/include Vendor/StitchEmbed/bin; \
	for program in 'stitch-helper:Lilo Web Content' 'stitch-media:Lilo Media' 'stitch-rtc:Lilo WebRTC' 'stitch-gpu:Lilo GPU'; do \
		lipo -create $(foreach arch,$(STITCH_ARCHS),"$$target/$(arch)-apple-darwin/embed/$${program%%:*}") \
			-output "Vendor/StitchEmbed/bin/$${program#*:}"; \
	done; \
	/bin/cp -f "$$icu" Vendor/StitchEmbed/bin/icudtl.dat; \
	/bin/cp -f '$(STITCH_DIR)/crates/stitch-embed/include/stitch.h' Vendor/StitchEmbed/include/; \
	mkdir -p Vendor/StitchEmbed/sdk && /bin/cp -RL '$(STITCH_DIR)/sdk/swift' Vendor/StitchEmbed/sdk/; \
	/bin/cp -f '$(STITCH_DIR)/LICENSE' '$(STITCH_DIR)/THIRD-PARTY-NOTICES.md' Vendor/StitchEmbed/; \
	echo $(STITCH_COMMIT) $(STITCH_ARCHS) > $(STITCH_STAMP)

# Fixed timestamps and file order, so one build always zips to the same bytes.
## Build Stitch's library from source and zip it to build/StitchEmbed.zip, the asset stitch-build downloads
stitch-zip: stitch-build-source
	@/bin/rm -f build/StitchEmbed.zip; mkdir -p build; \
	/usr/bin/find Vendor/StitchEmbed -exec touch -h -t 200001010000 {} +; \
	(cd Vendor && /usr/bin/find StitchEmbed | LC_ALL=C sort | zip -qX -9 -y ../build/StitchEmbed.zip -@); \
	shasum -a 256 build/StitchEmbed.zip

## Remove Stitch's embedding library, which the next build makes again
stitch-clean:
	@/bin/rm -rf Vendor/StitchEmbed $(STITCH_STAMP)

# libghostty-vt bundles simdutf, wuffs and compiler-rt, which the engine in LiloCore also links: prelinked into one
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

## Download the pinned WebKit fork into Vendor/WebKitFork, which scripts/build-app.sh then embeds
webkit-fork:
	@[ -n "$(WEBKIT_FORK_URL)" ] || { echo "make webkit-fork: no fork is pinned (WEBKIT_FORK_URL is empty)." >&2; exit 1; }; \
	[ "$$(cat $(WEBKIT_FORK_STAMP) 2>/dev/null)" = "$(WEBKIT_FORK_SHA256)" ] && exit 0; \
	zip=build/WebKitFork.zip; mkdir -p build Vendor; \
	curl -fsSL --retry 2 -o "$$zip" "$(WEBKIT_FORK_URL)"; \
	if ! echo "$(WEBKIT_FORK_SHA256)  $$zip" | shasum -a 256 -c --status; then \
		echo "make webkit-fork: $(WEBKIT_FORK_URL) has sha256 $$(shasum -a 256 "$$zip" | cut -d' ' -f1), not WEBKIT_FORK_SHA256." >&2; \
		/bin/rm -f "$$zip"; exit 1; \
	fi; \
	/bin/rm -rf Vendor/WebKitFork && ditto -x -k "$$zip" Vendor && /bin/rm -f "$$zip" && echo $(WEBKIT_FORK_SHA256) > $(WEBKIT_FORK_STAMP)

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

## Build every commit of BASE..HEAD with SwiftPM in a throwaway worktree (BASE=origin/main)
check-commits:
	@scripts/check_commits.sh $(BASE)

## Time launches of a Release build against a throwaway profile (RUNS=10 TABS=0; APP=path times that app, unbuilt)
startup-bench:
	@scripts/bench_startup.sh $(or $(RUNS),10) --tabs $(or $(TABS),0) $(if $(OUT),--out $(OUT)) $(if $(APP),--app '$(abspath $(APP))')

# Extensions download once into build/ext-bench; the bench takes about 5 minutes. The idle budget sits well above
# a healthy build and well below a busy loop in a worker or the bridge; MAX_IDLE_CPU= measures without one.
MAX_IDLE_CPU ?= 35,25
## Time a Release build with 20 store extensions: restore, preparation, worker starts, API latency, idle CPU; fails over the idle CPU budget % of Lilo,WebKit (RUNS=5 IDLE=60 MAX_IDLE_CPU=35,25)
ext-bench:
	@scripts/bench_extensions.sh $(or $(RUNS),5) --idle $(or $(IDLE),60) $(if $(OUT),--out $(OUT)) $(if $(MAX_IDLE_CPU),--max-idle-cpu $(MAX_IDLE_CPU))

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

## Gate the browser's speed and memory against BASE (default main) within scripts/browser_gate.tsv's limits: startup, idle, tab switch, background pages, base and head in turn with the head's tab bench, at any machine load (about 20 min, screen unlocked; RUNS=5 PAIRS=3; BASE builds in build/browser-gate/base)
browser-gate: test-build
	@base='$(abspath build/browser-gate/base)'; run='$(abspath build/browser-gate/run)'; \
	[ -d "$$base" ] || git worktree add --quiet --detach "$$base" '$(or $(BASE),main)'; \
	git -C "$$base" -c advice.detachedHead=false checkout --quiet --force --detach '$(or $(BASE),main)' \
	&& /bin/cp -f LiloTests/Stitch/TabSwitchBenchmarkTests.swift "$$base/LiloTests/Stitch/" \
	&& $(MAKE) -C "$$base" --no-print-directory test-build && "$$base/scripts/bench_startup.sh" --build-only \
	&& scripts/bench_startup.sh --build-only && /bin/rm -rf build/browser-gate/run && mkdir -p "$$run" \
	&& scripts/bench_startup.sh $(or $(RUNS),5) --no-build --out "$$run/startup" \
		--variant "base:app=$$base/.derived.noindex/bench/Build/Products/Release/Lilo.app" --variant head: >/dev/null \
	&& scripts/energy_idle_check.sh --no-build \
	&& for i in $$(seq 1 $(or $(PAIRS),3)); do \
		$(MAKE) -C "$$base" --no-print-directory tab-switch-bench OUT="$$run/tab-switch.base.$$i.txt" >/dev/null \
		&& $(MAKE) --no-print-directory tab-switch-bench OUT="$$run/tab-switch.head.$$i.txt" >/dev/null || exit 1; \
	done && python3 scripts/browser_gate.py check "$$run" scripts/browser_gate.tsv

browser-gate-test:
	@python3 scripts/browser_gate_test.py -q

## Test the quiet check summary behind validate
check-summary-test:
	@python3 scripts/check_summary_test.py -q

# --info --debug are required: os_log info/debug messages are memory-only and absent from `log show` without them.
## Dump the app log to lilo-log.txt (SINCE=15m OUT=path)
logs:
	@OUT="$${OUT:-$$PWD/lilo-log.txt}"; \
	log show --last "$${SINCE:-15m}" --info --debug --style compact --predicate 'subsystem == "fr.arouillard.lilo"' > "$$OUT" && \
	echo "$$(grep -c . "$$OUT") lines written to $$OUT"

## Follow the app log live
logs-stream:
	@log stream --level debug --style compact --predicate 'subsystem == "fr.arouillard.lilo"'

## Serve getlilo.app with Astro and live reload on localhost:8787
site-dev: $(SITE_DEPS)
	@npm --prefix site run dev

## Stop Astro when it has started its dev server in the background
site-dev-stop: $(SITE_DEPS)
	@npm --prefix site run dev -- stop

## Preview the built website with Cloudflare's headers and redirects on localhost:8788
site-preview: site-generate
	@npm --prefix site run preview -- --port $(or $(SITE_PREVIEW_PORT),8788)

## Compare the website with a disposable native Debug session (no personal profiles or preferences)
site-native-preview: app
	@task_root="$$(mktemp -d /tmp/lilo-demo-native.XXXXXX)"; \
	mkdir -p "$$task_root/home"; \
	CFFIXED_USER_HOME="$$task_root/home" LILO_APP_SUPPORT_DIR="$$task_root/support" \
	build/debug/export/Lilo.app/Contents/MacOS/Lilo & task_pid=$$!; \
	trap 'kill "$$task_pid" 2>/dev/null || true; wait "$$task_pid" 2>/dev/null || true; rm -rf "$$task_root"' EXIT INT TERM HUP; \
	wait "$$task_pid"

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

## Export the built Mac app's classic icon and Codex's app icon for the website (macOS; CODEX_ICON=path)
site-demo-icons:
	@mkdir -p site/src/assets/demo
	@sips -s format png -z 256 256 .derived.noindex/xcode/Build/Products/Debug/Lilo.app/Contents/Resources/AppIcon.icns --out site/src/assets/demo/lilo-classic.png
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
