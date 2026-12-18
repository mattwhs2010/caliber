# Caliber

A small, native, privacy-focused text editor written in Rust with [egui](https://github.com/emilk/egui).

![Caliber in dark mode showing a web page with colored HTML, CSS and JavaScript in the Source Sans 3 font](docs/screenshot.png)

## Install

Copy one line and paste it into a terminal. It downloads the latest release and installs it. No administrator rights are needed, and running it again updates Caliber.

**Windows**: open **PowerShell** (press Start, type `powershell`, press Enter) and run:

```powershell
irm https://raw.githubusercontent.com/mattwhs2010/caliber/master/install.ps1 | iex
```

**macOS and Linux**: open **Terminal** and run:

```bash
curl -fsSL https://raw.githubusercontent.com/mattwhs2010/caliber/master/install.sh | sh
```

Then open **Caliber** from the Start menu, Launchpad or your application menu, or type `caliber` in a new terminal. You can read [install.ps1](install.ps1) and [install.sh](install.sh) before running them.

## Download manually

If you'd rather not use a terminal, get the latest version from the **[Releases page](https://github.com/mattwhs2010/caliber/releases/latest)**. Under **Assets**, pick the file for your computer:

| System | File |
| ------ | ---- |
| Windows 10/11 (64-bit) | `caliber-windows-x86_64.zip` |
| macOS 11 or later (Apple Silicon and Intel) | `Caliber-macos-universal.zip` |
| Linux, most PCs | `caliber-linux-x86_64.tar.gz` |
| Linux on ARM (Raspberry Pi 4/5, ARM laptops) | `caliber-linux-aarch64.tar.gz` |

Caliber is free and has no installer wizard, account or ads.

### Windows

1. Download `caliber-windows-x86_64.zip`.
2. Right-click the zip, choose **Extract All...**, and pick a folder to keep it in (for example `Documents\Caliber`).
3. Open the folder and double-click `caliber.exe`.
4. The first time, Windows may show **"Windows protected your PC"**, because the app is new and not code-signed. Click **More info**, then **Run anyway**.

Optional:
- **Start menu / taskbar:** right-click `caliber.exe` and choose **Pin to Start** or **Show more options > Pin to taskbar**.
- **Open text files with Caliber:** right-click any `.txt` file, choose **Open with > Choose another app**, then **Choose an app on your PC** and select `caliber.exe`. Tick **Always** to make it the default.

### macOS

1. Download `Caliber-macos-universal.zip`. Safari unzips it for you; otherwise double-click the zip.
2. Drag **Caliber.app** into your **Applications** folder.
3. Open Caliber. Because it is not signed with an Apple Developer ID, macOS blocks it the first time with a message that it "cannot be verified".
4. Open **System Settings > Privacy & Security**, scroll down to the message about Caliber, and click **Open Anyway**, then confirm. After this it opens normally.

### Linux

1. Download the `.tar.gz` for your machine (`x86_64` for most PCs; run `uname -m` if you are not sure).
2. In a terminal, unpack it and run the installer:

   ```bash
   cd ~/Downloads
   tar -xzf caliber-linux-x86_64.tar.gz
   cd caliber-linux-x86_64
   sh install.sh
   ```

   This installs Caliber for your user into `~/.local` and adds it to your application menu. To install for all users instead: `sudo env PREFIX=/usr/local sh install.sh`.
3. Launch **Caliber** from your application menu, or run `caliber` in a terminal (make sure `~/.local/bin` is on your `PATH`).

Requires an X11 or Wayland desktop with OpenGL. File dialogs use the XDG desktop portal, which most desktops include; otherwise install `zenity`.

### Updating and uninstalling

- **Update:** run the install command again, or download the new release and replace the old files. Your settings are kept.
- **Uninstall:**
  - Windows: delete `%LOCALAPPDATA%\Programs\Caliber` and the **Caliber** Start menu shortcut, and remove that folder from your user `Path` (Settings > System > About > Advanced system settings > Environment Variables). If you downloaded it manually, delete the folder you extracted.
  - macOS: drag **Caliber.app** to the Trash and delete `~/.local/bin/caliber`.
  - Linux: delete `~/.local/bin/caliber` and `~/.local/share/applications/caliber.desktop`.

  Settings live in the config folder listed under [Configuration](#configuration).

## Features

- Plain-text editing with word wrap, undo/redo (Ctrl+Z / Ctrl+Y), and copy/paste
- Find and replace with match highlighting, match case, whole word, and regular expressions (`$1` / `${name}` groups and `\n` / `\t` in regex replacements); Replace All is a single undo step
- New / Open / Save / Save As with native file dialogs
- Syntax colors for HTML, CSS and JavaScript (including `<script>` and `<style>` blocks), with bold keywords and tags; web links are underlined in every file. Turn colors off in View > Syntax colors
- Six free built-in fonts (View > Font): Source Sans 3, Source Serif 4 and Atkinson Hyperlegible for writing; JetBrains Mono, Fira Code and Source Code Pro for code. All are under the SIL Open Font License; see [assets/fonts](assets/fonts)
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

## Building release packages

Run `sh package.sh` on the system you are packaging for (on Windows, from Git Bash). Output goes to `dist/`:

- **Windows**: `caliber-windows-x86_64.zip`, containing `caliber.exe`.
- **macOS**: `Caliber-macos-<arch>.zip`, containing `Caliber.app`. Set `UNIVERSAL=1` for one app that runs on both Apple Silicon and Intel (needs rustup).
- **Linux**: `caliber-linux-<arch>.tar.gz`. Unpack it and run `sh install.sh` to install to `~/.local` with an application menu entry, or `sudo env PREFIX=/usr/local sh install.sh` for all users.

The GitHub Actions workflow in `.github/workflows/build.yml` tests and packages all three systems on every push. Pushing a tag such as `v0.1.0` also publishes the packages as a GitHub release.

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
