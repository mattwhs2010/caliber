#!/usr/bin/env sh
set -eu
SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
EXE="$SCRIPT_DIR/target/release/caliber"
if [ ! -f "$EXE" ]; then
  sh "$SCRIPT_DIR/build.sh"
fi
exec "$EXE" "$@"
