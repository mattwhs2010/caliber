#!/bin/sh
# Installs the latest Caliber release on macOS or Linux.
#
#   curl -fsSL https://raw.githubusercontent.com/mattwhs2010/caliber/master/install.sh | sh
#
# macOS: puts Caliber.app in /Applications (or ~/Applications if that is not
#        writable) and links a `caliber` command into ~/.local/bin.
# Linux: installs to ~/.local/bin with an application menu entry.
#        Set PREFIX to install elsewhere, e.g. `| sudo env PREFIX=/usr/local sh`.
# Run it again to update.
set -eu

REPO=mattwhs2010/caliber
BASE="https://github.com/$REPO/releases/latest/download"

fail() {
    echo "caliber install: $*" >&2
    exit 1
}

download() {
    if command -v curl >/dev/null 2>&1; then
        curl -fSL --progress-bar "$1" -o "$2"
    elif command -v wget >/dev/null 2>&1; then
        wget -q --show-progress -O "$2" "$1"
    else
        fail "needs curl or wget"
    fi
}

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT INT TERM

case "$(uname -s)" in
Darwin)
    FILE=Caliber-macos-universal.zip
    echo "Downloading Caliber..."
    download "$BASE/$FILE" "$TMP/$FILE"
    ditto -x -k "$TMP/$FILE" "$TMP"
    if [ -w /Applications ]; then
        APPS=/Applications
    else
        APPS="$HOME/Applications"
        mkdir -p "$APPS"
    fi
    rm -rf "$APPS/Caliber.app"
    ditto "$TMP/Caliber.app" "$APPS/Caliber.app"
    # Files fetched by curl are not quarantined, but clear it in case a proxy or
    # wrapper added it, so Gatekeeper does not block the unsigned app.
    xattr -dr com.apple.quarantine "$APPS/Caliber.app" 2>/dev/null || true
    mkdir -p "$HOME/.local/bin"
    ln -sf "$APPS/Caliber.app/Contents/MacOS/caliber" "$HOME/.local/bin/caliber"
    echo
    echo "Caliber is installed in $APPS."
    echo "  Open it from Launchpad or Spotlight, or run 'caliber' in a terminal"
    echo "  (if ~/.local/bin is on your PATH)."
    ;;
Linux)
    case "$(uname -m)" in
    x86_64 | amd64) ARCH=x86_64 ;;
    aarch64 | arm64) ARCH=aarch64 ;;
    *) fail "no Linux build for $(uname -m) yet; see https://github.com/$REPO#build-and-run" ;;
    esac
    NAME="caliber-linux-$ARCH"
    echo "Downloading Caliber..."
    download "$BASE/$NAME.tar.gz" "$TMP/$NAME.tar.gz"
    tar -xzf "$TMP/$NAME.tar.gz" -C "$TMP"
    sh "$TMP/$NAME/install.sh"
    BIN_DIR="${PREFIX:-$HOME/.local}/bin"
    echo
    echo "Caliber is installed. Open it from your application menu, or run 'caliber'."
    case ":$PATH:" in
    *":$BIN_DIR:"*) ;;
    *) echo "  Note: $BIN_DIR is not on your PATH, so the 'caliber' command needs the full path." ;;
    esac
    ;;
*)
    fail "this script is for macOS and Linux. On Windows, run in PowerShell:
  irm https://raw.githubusercontent.com/$REPO/master/install.ps1 | iex"
    ;;
esac
