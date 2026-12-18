#!/usr/bin/env sh
# Builds a distributable package for the current system (macOS, Linux or Windows) in dist/.
# On Windows, run it from Git Bash.
set -eu
cd -- "$(dirname -- "$0")"
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
ARCH=$(uname -m)
TARGET_DIR=${CARGO_TARGET_DIR:-target}
mkdir -p dist

case "$(uname -s)" in
  Darwin)
    export MACOSX_DEPLOYMENT_TARGET=11.0
    APP=dist/Caliber.app
    rm -rf "$APP"
    mkdir -p "$APP/Contents/MacOS"
    if [ "${UNIVERSAL:-0}" = 1 ]; then
      ARCH=universal
      rustup target add aarch64-apple-darwin x86_64-apple-darwin
      cargo build --release --locked --target aarch64-apple-darwin --target x86_64-apple-darwin
      lipo -create -output "$APP/Contents/MacOS/caliber" \
        "$TARGET_DIR/aarch64-apple-darwin/release/caliber" \
        "$TARGET_DIR/x86_64-apple-darwin/release/caliber"
    else
      cargo build --release --locked
      cp "$TARGET_DIR/release/caliber" "$APP/Contents/MacOS/caliber"
    fi
    sed "s/@VERSION@/$VERSION/" packaging/macos/Info.plist > "$APP/Contents/Info.plist"
    # Ad-hoc signature: required to run on Apple Silicon, but not notarized.
    codesign --force --sign - "$APP"
    OUT="dist/Caliber-macos-$ARCH.zip"
    rm -f "$OUT"
    ditto -c -k --keepParent "$APP" "$OUT"
    ;;
  Linux)
    cargo build --release --locked
    NAME="caliber-linux-$ARCH"
    rm -rf "dist/$NAME"
    mkdir -p "dist/$NAME"
    install -m 755 "$TARGET_DIR/release/caliber" packaging/linux/install.sh "dist/$NAME/"
    install -m 644 packaging/linux/caliber.desktop README.md LICENSE "dist/$NAME/"
    OUT="dist/$NAME.tar.gz"
    tar -C dist -czf "$OUT" "$NAME"
    ;;
  MINGW*|MSYS*|CYGWIN*)
    cargo build --release --locked
    NAME="caliber-windows-x86_64"
    rm -rf "dist/$NAME"
    mkdir -p "dist/$NAME"
    cp "$TARGET_DIR/release/caliber.exe" README.md LICENSE "dist/$NAME/"
    OUT="dist/$NAME.zip"
    rm -f "$OUT"
    powershell -NoProfile -Command "Compress-Archive -Path 'dist/$NAME' -DestinationPath '$OUT'"
    ;;
  *)
    echo "package.sh supports macOS, Linux and Windows (Git Bash) only." >&2
    exit 1
    ;;
esac
echo "Created $OUT"
