#!/bin/bash
# Assembles and signs the Rust Lilo.app from its programs. make app-rs-bundle builds them and runs this.
# Usage: scripts/package-app-rs.sh <programs directory> <app to write> [nightly]
# APP_RS_IDENTITY: the signing identity, ad hoc when empty or "-". CARGO_TARGET_DIR: where cargo built the programs.
set -euo pipefail

PROGRAMS="$1"
APP="$2"
IDENTITY="${APP_RS_IDENTITY:--}"
cd "$(dirname "$0")/.."

NAME="Lilo"
ID="fr.arouillard.lilo"
DATA="Library/Application Support/Lilo"
ICON="Lilo/Resources/AppIcon.icon"
ICON_NAME="AppIcon"
if [ "${3:-}" = nightly ]; then
    # Apart from the Swift Nightly too, whose data this engine would convert for good.
    NAME="Lilo Rust Nightly"
    ID="fr.arouillard.lilo.rust-nightly"
    DATA="Library/Application Support/Lilo-Rust-Nightly"
    ICON="Lilo/Resources/Nightly.xcassets"
    ICON_NAME="AppIcon-Nightly"
fi
setting() { sed -n "s/^$1 = //p" Xcode/Configs/Base.xcconfig; }
VERSION="$(setting MARKETING_VERSION)"
BUILD="$(setting CURRENT_PROJECT_VERSION)"
KEY="$(setting SPARKLE_PUBLIC_ED_KEY)"
MACOS="$(sed -n 's/^ *macOS: "\(.*\)"$/\1/p' project.yml)"
FEED="$(plutil -extract SUFeedURL raw Lilo/Info.plist)"

/bin/rm -rf "$APP"
RESOURCES="$APP/Contents/Resources"
mkdir -p "$APP/Contents/MacOS" "$RESOURCES"

install -m 755 "$PROGRAMS/lilo-app" "$APP/Contents/MacOS/Lilo"
for program in stitch-helper stitch-media stitch-rtc stitch-gpu stitch-awake lilo-mcp; do
    install -m 755 "$PROGRAMS/$program" "$APP/Contents/MacOS/$program"
done
strip "$APP/Contents/MacOS/"*

# Package::resource finds each folder under its last name.
for folder in build/chrome-ui Vendor/devtools-frontend Lilo/Resources/shell-integration; do
    ditto "$folder" "$RESOURCES/${folder##*/}"
done
ditto lilo-ui/public/password-managers "$RESOURCES/chrome-ui/password-managers"
# Stitch maps ICU's data from here (sdk/README.md of Stitch).
install -m 644 "$PROGRAMS/icudtl.dat" "$RESOURCES/icudtl.dat"
install -m 644 LICENSE THIRD-PARTY-NOTICES.md "$RESOURCES/"
# What the system reads of the Shortcuts actions (crates/lilo-app/build.rs), the same for every architecture.
ACTIONS="$(ls -td "$CARGO_TARGET_DIR"/*-apple-darwin/embed/build/lilo-app-*/out/Metadata.appintents | head -1)"
ditto "$ACTIONS" "$RESOURCES/Metadata.appintents"
for language in Lilo/Resources/*.lproj; do
    mkdir "$RESOURCES/${language##*/}"
    install -m 644 "$language/InfoPlist.strings" "$RESOURCES/${language##*/}/"
done

xcrun actool "$ICON" --compile "$RESOURCES" --app-icon "$ICON_NAME" --platform macosx \
    --minimum-deployment-target "$MACOS" --output-partial-info-plist /dev/null >/dev/null
[ "$ICON_NAME" = AppIcon ] || /bin/mv -f "$RESOURCES/$ICON_NAME.icns" "$RESOURCES/AppIcon.icns"

# The icons to choose from (icons.rs): full size for the Dock, small for the settings.
ditto Lilo/Resources/AppIcons "$RESOURCES/AppIcons"
SMALL="$RESOURCES/chrome-ui/app-icons"
mkdir "$SMALL"
sips -s format png -Z 128 "$RESOURCES/AppIcon.icns" --out "$SMALL/classic.png" >/dev/null
sips -Z 128 "$RESOURCES/AppIcons/"*.png --out "$SMALL" >/dev/null
for icon in "$RESOURCES/AppIcons/halloween/"*.png; do
    sips -Z 128 "$icon" --out "$SMALL/$(basename "$icon" .png)-seasonal.png" >/dev/null
done

# The daemon that keeps the machine awake with its lid closed (sdk/README.md of Stitch), once the user approves it.
AWAKE="$APP/Contents/Library/LaunchDaemons/$ID.awake.plist"
mkdir -p "${AWAKE%/*}"
plutil -create xml1 "$AWAKE"
plutil -insert Label -string "$ID.awake" "$AWAKE"
plutil -insert BundleProgram -string Contents/MacOS/stitch-awake "$AWAKE"
plutil -insert AssociatedBundleIdentifiers -json "[\"$ID\"]" "$AWAKE"
plutil -insert MachServices -json "{\"$ID.awake\":true}" "$AWAKE"
plutil -insert RunAtLoad -bool true "$AWAKE"
plutil -insert KeepAlive -json '{"SuccessfulExit":false}' "$AWAKE"

PLIST="$APP/Contents/Info.plist"
sed -e "s|\$(LILO_APP_NAME)|$NAME|; s|\$(PRODUCT_BUNDLE_IDENTIFIER)|$ID|; s|\$(MARKETING_VERSION)|$VERSION|" \
    -e "s|\$(CURRENT_PROJECT_VERSION)|$BUILD|; s|\$(STITCH_COMMIT)|$STITCH_COMMIT|; s|\$(SPARKLE_PUBLIC_ED_KEY)|$KEY|" \
    Lilo/Info.plist > "$PLIST"
# AppleScript's dictionary, with Stitch's class and method in place of the Swift app's.
sed -e 's/LiloScriptTab/StitchScriptItem/; s/handle[A-Za-z]*ScriptCommand:/runScriptCommand:/' \
    Lilo/Resources/Lilo.sdef > "$RESOURCES/Lilo.sdef"
# What only the Swift app has: its classes, Handoff and Sparkle.
for key in LSUIElement NSPrincipalClass NSUserActivityTypes SUFeedURL \
    SUAutomaticallyUpdate SUEnableAutomaticChecks SUScheduledCheckInterval SUVerifyUpdateBeforeExtraction; do
    plutil -remove "$key" "$PLIST"
done
plutil -insert CFBundleIconName -string "$ICON_NAME" "$PLIST"
if [ "$NAME" = Lilo ]; then
    # Info.plist keeps SUPublicEDKey, which the Swift app's Sparkle checks on the app it installs, and
    # SURequireSignedFeed, without which generate_appcast leaves the feed unsigned and every Lilo refuses it.
    UPDATES=",\"feed\":\"$FEED\",\"key\":\"$KEY\""
else
    # Lilo's feed would replace a Nightly with Lilo.
    UPDATES=""
    plutil -remove SUPublicEDKey "$PLIST"
    plutil -remove SURequireSignedFeed "$PLIST"
fi
printf '{"build":%s,"data":"%s"%s}\n' "$BUILD" "$DATA" "$UPDATES" > "$RESOURCES/package.json"
if grep -n '\$(' "$PLIST"; then
    echo "package-app-rs: Info.plist holds a setting this script does not fill." >&2
    exit 1
fi

# The hardened runtime even ad hoc, so that a missing entitlement shows before a release. Only V8's hosts get JIT.
sign() { codesign --force --sign "$IDENTITY" --options runtime $([ "$IDENTITY" = - ] || echo --timestamp) "$@"; }
sign --entitlements Lilo/StitchHelper.entitlements "$APP/Contents/MacOS/stitch-helper"
sign "$APP/Contents/MacOS/"{stitch-media,stitch-rtc,stitch-gpu,lilo-mcp}
sign --identifier "$ID.awake" "$APP/Contents/MacOS/stitch-awake"
sign --entitlements Lilo/Lilo.entitlements "$APP"
codesign --verify --deep --strict "$APP"
echo "$APP ($VERSION, build $BUILD, signed by ${IDENTITY/#-/nobody: ad hoc})"
