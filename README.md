# arkfm · Arch Linux TUI File Manager

A fast, keyboard-and-mouse-driven 3-pane Miller-column terminal file manager engineered in **Rust** for **Arch Linux**, featuring an inbuilt **Kitty HD Photo & Video Engine**, **Neovim-vibrant Graphite Slate** theming, and native Arch utilities.

[![Rust](https://img.shields.io/badge/Rust-000000?style=for-the-badge&logo=rust&logoColor=white)](https://www.rust-lang.org)
[![Arch Linux](https://img.shields.io/badge/Arch_Linux-1793D1?style=for-the-badge&logo=arch-linux&logoColor=white)](https://archlinux.org)
[![Ratatui](https://img.shields.io/badge/Ratatui-0.29-7AA2F7?style=for-the-badge&logo=rust&logoColor=white)](https://ratatui.rs)
[![Kitty](https://img.shields.io/badge/Kitty_Graphics-HD_Media-BB9AF7?style=for-the-badge&logo=linux&logoColor=white)](https://sw.kovidgoyal.net/kitty/graphics-protocol/)
[![License: MIT](https://img.shields.io/badge/License-MIT-9ECE6A?style=for-the-badge)](LICENSE)

---

## Table of Contents

- [Overview](#overview)
- [Features](#features)
- [Project Structure](#project-structure)
- [Installation & Dependencies](#installation--dependencies)
- [Keybindings Reference](#keybindings-reference)
- [Themes & Configuration](#themes--configuration)
- [Author & Connect](#author--connect)

---

## Overview

`arkfm` combines the speed of a native Rust TUI with modern desktop ergonomics—rounded floating modals, powerline breadcrumbs, clickable UI elements, token-level code syntax highlighting, and an inbuilt HD media viewer & video player that work directly inside your terminal without spawning external windows.

---

## Features

- **3-Pane Miller Column Layout**:
  - **Left (`15%`)**: Color-coded Places bookmarks (`Home`, `Desktop`, `Documents`, `Downloads`, `Music`, `Pictures`, `Videos`, `/etc`, `/mnt`) or Parent directory view (`b` to toggle).
  - **Center (`50%`)**: Active directory listing with semantic Neovim-style file/folder/symlink/executable/archive/media colors, permissions, human-readable sizes, timestamps, and visual multi-select (`Space`).
  - **Right (`35%`)**: Live async preview pane supporting token-level syntax-highlighted code, directory trees, archive contents, binary metadata, and aspect-ratio-preserving **Kitty Graphics Protocol** HD images.
- **Inbuilt Photo Viewer & Slideshow**:
  - Opens directly inside `arkfm` (`Enter` / double-click on any image).
  - Pre-cached PNG frame rendering and background neighbor prefetching for instant `←` / `→` (`h` / `l`) slideshow navigation, plus zoom (`+` / `-` / `0`) and pan.
- **Inbuilt Video Player**:
  - Plays videos directly inside the terminal via `ffmpeg` RGB24 frame streaming + `mpv --no-video` audio playback, with `Space` play/pause, `←` / `→` seek, and `m` mute controls.
- **Arch & Media Utilities (`x`)**:
  - Extract archives (`.tar.zst`, `.tar.gz`, `.zip`, `.7z`), open `$TERMINAL` in the current folder, inspect package owners (`pacman -Qo`), toggle executable bits (`chmod +x`), `sudoedit`, copy/cut/paste, rename, and XDG Trash (`trash-cli`).
- **Full Mouse & Keyboard Support**:
  - Single-click select, double-click open, per-pane scroll wheel, clickable header breadcrumbs, and clickable footer action pills.
- **Live Settings (`F2` / `,`), Help (`?`), & Command Palette (`:`)**:
  - 7 built-in theme presets (`Graphite Slate`, `Graphite`, `Arch Blue`, `Catppuccin Mocha`, `Gruvbox`, `Nord`, `Monochrome`), toggleable Nerd Font icons, hidden files, delete behavior, and live key rebinding saved to `~/.config/arkfm/config.toml`.

---

## Project Structure

```plaintext
arkfm/
├── Cargo.toml            # Crate manifest (ratatui, crossterm, serde, toml, chrono, libc)
├── Cargo.lock            # Deterministic dependency lockfile
├── .gitignore            # Ignores target/ and build artifacts
├── README.md             # Project documentation
└── src/
    ├── main.rs           # Event loop, terminal setup, and Kitty graphics lifecycle
    ├── app.rs            # Application state, file ops, slideshow cache, video player loop
    ├── config.rs         # TOML configuration & interactive keybinding metadata
    ├── fs_ops.rs         # Directory reading, sorting, permissions, trash/copy/move helpers
    ├── input.rs          # Keyboard & mouse event handling and modal dispatch
    ├── media.rs          # Kitty graphics protocol encoder, PNG scaler, ffmpeg/mpv bridge
    ├── preview.rs        # Async file/directory/archive/image/video preview & syntax highlighter
    ├── theme.rs          # Graphite Slate + 6 presets and semantic Neovim color mappings
    └── ui.rs             # Rounded 3-pane layout, powerline header, footer pills, and modals
```

---

## Installation & Dependencies

### Arch Linux Dependencies

```bash
sudo pacman -S --needed rust trash-cli xdg-utils ttf-jetbrains-mono-nerd ffmpeg mpv file imagemagick unzip p7zip
```

### Build & Install

```bash
git clone https://github.com/ravindran-dev/arkfm.git ~/arkfm
cd ~/arkfm
cargo build --release
install -Dm755 target/release/arkfm ~/.local/bin/arkfm
```

*(Ensure `~/.local/bin` is in your `$PATH`, or install system-wide to `/usr/local/bin/arkfm` with `sudo`.)*

---

## Keybindings Reference

| Binding | Action |
| --- | --- |
| `j` / `k` or `↓` / `↑` | Move cursor down / up |
| `l` / `Enter` or `→` | Open folder, code file, inbuilt Image Viewer, or Video Player |
| `h` / `Backspace` or `←` | Go to parent directory |
| `Tab` | Cycle focus across Left / Center / Right panes |
| `Space` | Toggle visual multi-select on item |
| `yy` / `dd` / `pp` | Copy (yank) / Cut / Paste selected or current items |
| `cw` / `D` | Rename item / Move to XDG Trash |
| `/` / `.` | Filter current directory / Toggle hidden dotfiles |
| `b` | Toggle Left pane between Places bookmarks and Parent tree |
| `x` | Open Arch & Media Utilities menu |
| `F2` / `,` | Open Settings modal (themes, behavior, keybindings) |
| `:` | Open Vim-style Command Palette (`:theme`, `:cd`, `:settings`, `:trash-empty`) |
| `?` | Open searchable Help cheatsheet |
| `q` | Quit `arkfm` |

---

## Themes & Configuration

Configuration is automatically created and persisted at `~/.config/arkfm/config.toml`. You can switch presets live inside Settings (`F2`) or via `:theme <name>`:

- `dmon` follows the active Dmon theme while ArkFM is open. Frost uses high-contrast grayscale panes with Kitty transparency.
- `graphite-slate` *(default — `#121519` obsidian canvas with Neovim-vibrant semantic colors)*
- `graphite` · `arch-blue` · `catppuccin-mocha` · `gruvbox` · `nord` · `monochrome`

---

## Author & Connect

- **GitHub**: [@ravindran-dev](https://github.com/ravindran-dev)
- **Email**: `ravindrans.dev@gmail.com`
