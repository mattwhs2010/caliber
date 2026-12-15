#!/usr/bin/env sh
# Installs Caliber for the current user, or under $PREFIX if set.
set -eu
cd -- "$(dirname -- "$0")"
PREFIX=${PREFIX:-"$HOME/.local"}
BIN="$PREFIX/bin/caliber"
APPS="$PREFIX/share/applications"

mkdir -p "$PREFIX/bin" "$APPS"
install -m 755 caliber "$BIN"
sed "s|@BIN@|$BIN|" caliber.desktop > "$APPS/caliber.desktop"
chmod 644 "$APPS/caliber.desktop"
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$APPS" || true
fi
echo "Installed $BIN"
