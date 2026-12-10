#!/bin/sh
# Stand-in for the 1Password CLI used by tests: answers `op read` for one
# recorded item and fails like the real CLI for anything else.
if [ "$1" != "read" ]; then
  echo "[ERROR] unknown command \"$1\" for \"op\"" >&2
  exit 1
fi
shift
[ "$1" = "--no-newline" ] && shift
case "$1" in
  "op://Network/core-rtr/password") printf '%s' "op-fixture-password" ;;
  *) echo "[ERROR] 2026/12/09 12:00:00 \"${1#op://Network/}\" isn't an item in the \"Network\" vault." >&2; exit 1 ;;
esac
