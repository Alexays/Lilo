#!/bin/bash
# Checks that lilo-app keeps all a Lilo folder holds, on a private copy that goes with the run.
#   LILO_HELPERS=<Stitch's programs> scripts/check-folder.sh <folder_check binary> <Lilo folder> <where to work>
# The folder is only read, and may be in use. The copy costs no space on the same APFS volume.
set -euo pipefail
umask 077
check=$(realpath "$1")
real=$(realpath "$2")
helpers=$(realpath "$LILO_HELPERS")
run=$(mktemp -d "$(realpath "$3")/folder.XXXXXX")
trap '/bin/chmod -R u+rwX "$run"; /bin/rm -rf "$run"' EXIT
trap 'exit 130' INT TERM HUP

# Live SQLite files would be torn by a copy. Lilo's stores are logs, whole at any length. Chromium and
# filter-lists-http are left out: a Chromium engine's own user data (history and logins included), which no
# code here reads, and filter lists to download again.
if /usr/bin/find "$real" -maxdepth 3 \( -name '*.db' -o -name '*.sqlite*' \) \
	-not -path "$real/Chromium/*" -not -path "$real/filter-lists-http/*" | /usr/bin/grep -q .; then
	echo "the folder holds SQLite databases, which this script does not copy" >&2
	exit 1
fi

# The state of every store: a copy is kept once nothing changed while it was made.
state() {
	(cd "$real" && /usr/bin/find . \( -path ./Chromium -o -path ./filter-lists-http -o -path '*/Stitch/cache' -o -path '*/Stitch/code' \) -prune -o -type f -print0 |
		/usr/bin/xargs -0 /usr/bin/stat -f '%i %z %Fm %N' | LC_ALL=C sort | /usr/bin/shasum)
}
for try in 1 2 3 4 5 6; do
	[ "$try" -lt 6 ] || { echo "the folder keeps changing: close Lilo or try again" >&2; exit 1; }
	/bin/chmod -R u+rwX "$run" && /bin/rm -rf "$run/copy" && mkdir "$run/copy"
	before=$(state)
	for entry in "$real"/*; do
		name=$(basename "$entry")
		case "$name" in Chromium | filter-lists-http | Lilo.lock) continue ;; esac
		# Its errors would name the user's files.
		/bin/cp -Rc "$entry" "$run/copy/$name" 2>/dev/null || { echo "a part of the folder cannot be copied" >&2; exit 1; }
	done
	[ "$before" != "$(state)" ] || break
done

# WebKit's cookies and extension storage for these profiles, of the build the folder belongs to, which nothing writes
# since the folder left WebKit.
case "$(basename "$real")" in
Lilo) webkit=$HOME/Library/WebKit/fr.arouillard.lilo ;;
Lilo-Nightly) webkit=$HOME/Library/WebKit/fr.arouillard.lilo.nightly ;;
*) webkit=$run/none ;;
esac
for profile in "$run/copy/Profiles"/*; do
	id=$(basename "$profile")
	store=WebsiteDataStore/$(echo "$id" | tr '[:upper:]' '[:lower:]')
	for part in "$store/Cookies" "$store/Origins" "WebExtensions/$id"; do
		[ -d "$webkit/$part" ] || continue
		to=$run/home/Library/WebKit/fr.arouillard.lilo/$part
		mkdir -p "$(dirname "$to")"
		/bin/cp -Rc "$webkit/$part" "$to" 2>/dev/null || { echo "a store of WebKit cannot be copied" >&2; exit 1; }
	done
done

[ ! -e "$real/Chromium" ] || echo "left out, read by neither app: the user data of a Chromium engine"
mkdir -p "$run/home" "$run/tmp" "$run/helpers"
# Stitch links its programs under other names. A file linked from elsewhere too could run under a path the sandbox denies.
/bin/cp -c "$helpers"/{stitch-helper,stitch-media,stitch-gpu,icudtl.dat} "$run/helpers"
# The one of calls is the only one that reaches the network by itself: nothing runs in its place.
: >"$run/helpers/stitch-rtc"
env -i PATH=/usr/bin:/bin HOME="$run/home" CFFIXED_USER_HOME="$run/home" TMPDIR="$run/tmp" LANG=en_US.UTF-8 \
	LILO_HELPERS="$run/helpers" LILO_FOLDER_COPY="$run/copy" LILO_FOLDER_REAL="$real" LILO_FOLDER_WEBKIT="$HOME/Library/WebKit" \
	/usr/bin/sandbox-exec -D RUN="$run" -D REAL="$real" -D WEBKIT="$HOME/Library/WebKit" -D KEYS="$HOME/Library/Keychains" \
	-D CHECK="$check" -f "$(dirname "$(realpath "$0")")/check-folder.sb" "$check"
