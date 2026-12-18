# Caliber

A small, native, privacy-focused text editor written in Rust with [egui](https://github.com/emilk/egui).

## Features

- Plain-text editing with word wrap, undo/redo (Ctrl+Z / Ctrl+Y), and copy/paste
- Find and replace with match highlighting, match case, whole word, and regular expressions (`$1` / `${name}` groups and `\n` / `\t` in regex replacements); Replace All is a single undo step
- New / Open / Save / Save As with native file dialogs
- Tabbed documents
- Unsaved-changes prompts when closing/switching/quitting
- Line/column, character/line counts, EOL, and modified-state indicator
- Optional line numbers
- Light / Dark / System theme selection (Settings menu)
- Resizable window (editor area resizes with the window)
- Config persisted locally (no telemetry, no network)

## Keyboard shortcuts

| Shortcut       | Action        |
| -------------- | ------------- |
| Ctrl+N         | New           |
| Ctrl+O         | Open          |
| Ctrl+S         | Save          |
| Ctrl+Shift+S   | Save As       |
| Ctrl+W         | Close tab     |
| Ctrl+Z / Ctrl+Y| Undo / Redo   |
| Ctrl+F         | Find          |
| Ctrl+H         | Replace (Cmd+Option+F on macOS) |
| F3 / Shift+F3  | Next / previous match (Cmd+G / Cmd+Shift+G on macOS) |
| Enter / Shift+Enter | Next / previous match, in the find field |
| Esc            | Close the find bar |
| Ctrl++ / Ctrl+-| Zoom in/out   |
| Ctrl+Q         | Quit (macOS and Linux) |

On macOS, use Command instead of Ctrl. Redo is Cmd+Shift+Z.

## Build and run

### Windows

Double-click `build.cmd` to build, or `run.cmd` to build (if needed) and launch.

> Note: `build.cmd` points at the MinGW-w64 toolchain in `C:\Users\Public\mingw64` for this machine's Rust GNU setup. If you use a different Rust toolchain, run `cargo build --release` directly.

### Linux / macOS

Install Rust from <https://rustup.rs>. On macOS you also need the Xcode command line tools (`xcode-select --install`); on Linux, a C linker (`gcc`). Then:

```bash
sh run.sh            # build if needed, then launch
sh build.sh          # build only
```

The executable is produced at `target/release/caliber` (or `target\release\caliber.exe` on Windows).

## Packages for macOS and Linux

Run `sh package.sh` on the system you are packaging for. Output goes to `dist/`:

- **macOS**: `Caliber-macos-<arch>.zip`, containing `Caliber.app`. Set `UNIVERSAL=1` for one app that runs on both Apple Silicon and Intel (needs rustup).
- **Linux**: `caliber-linux-<arch>.tar.gz`. Unpack it and run `sh install.sh` to install to `~/.local` with an application menu entry, or `sudo env PREFIX=/usr/local sh install.sh` for all users.

The GitHub Actions workflow in `.github/workflows/build.yml` tests and packages both systems on every push. Pushing a tag such as `v0.1.0` also publishes the packages as a GitHub release.

**Opening the macOS app:** it is not signed with an Apple Developer ID, so macOS blocks a downloaded copy the first time. After trying to open it, go to System Settings > Privacy & Security and choose Open Anyway.

**Linux requirements:** an X11 or Wayland desktop with OpenGL. File dialogs use the XDG desktop portal (preinstalled on most desktops), with `zenity` as the fallback.

## Usage

Launch the app, or pass a file path:

```bash
caliber path/to/file.txt
```

## Configuration

Settings are stored locally:

- Windows: `%APPDATA%\Caliber\config.toml`
- macOS: `~/Library/Application Support/Caliber/config.toml`
- Linux: `$XDG_CONFIG_HOME/caliber/config.toml` (or `~/.config/caliber/config.toml`)

## Privacy

Caliber runs offline. It has no telemetry, analytics, accounts, cloud sync, or background network requests. Document contents are not written to logs.

## License

Caliber is free and open source under the [MIT License](LICENSE).
