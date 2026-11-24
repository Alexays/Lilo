#!/bin/sh
# Cargo's rustc wrapper: MACOSX_DEPLOYMENT_TARGET reaches what ships, never the proc macros and build scripts run here,
# as a proc macro linked for macOS 26 fails to load in rustc (dyld: mis-aligned LINKEDIT string pool).
case " $* " in
*" --crate-type proc-macro "* | *" --crate-name build_script_"*) unset MACOSX_DEPLOYMENT_TARGET ;;
esac
exec "$@"
