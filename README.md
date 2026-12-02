# Pop Snip

A fast, minimal, Windows-style Snipping Tool for **Pop!_OS 24.04 (COSMIC / Wayland)**, written in Rust.

![CI](https://github.com/nicklisac/pop-snip/actions/workflows/ci.yml/badge.svg)

## Features
- **Native COSMIC Look & Feel** — Reads your COSMIC theme at startup (`Dark`/`Light`, accent color, corner radii, Fira Sans font) and enables real compositor-level **frosted glass** backdrop blur (`ext_background_effect_manager_v1`) when COSMIC Frosted Windows is enabled.
- **Razor-Sharp HiDPI Overlay** — Freezes all monitors via Wayland `ext_image_copy_capture_manager_v1`, displays a fullscreen `zwlr_layer_shell_v1` overlay above COSMIC's dock and top bar, and uses `wp_viewporter` for 1:1 native physical pixel rendering on fractional scaling.
- **Remembers Floating / Tiled Position** — Clicking **`+ New`** (`Ctrl+N`) uses COSMIC's `zcosmic_toplevel_manager_v1` to minimize your existing window cleanly out of the way and restore it right where you left it.
- **Delay & Mode Controls** — `0s` / `3s` / `5s` / `10s` delay, plus `Image` / `Video` mode selector (Video recording planned for v0.2 via PipeWire ScreenCast).
- **Compact Markup Toolbar** — Dropdown pickers for Tool (`Pen`, `Highlight`, `Box`, `Arrow`), Color (Windows Fuchsia `#FC82FB` default + Red, Yellow, Green, Cyan, White) and Brush Size (`S`/`M`/`L`), plus a `Copy` / `Save` pair and `Undo` (`Ctrl+Z`).
- **Persistent Wayland Copy-Paste** — Auto-copies `image/png` on capture and after every edit via a detached `--serve-clipboard` helper (`wl-clipboard-rs`), so the image is still on your clipboard after the app closes.
- **Native Save Dialog** — `Ctrl+S` opens the COSMIC/XDG Portal file picker defaulting to `~/Pictures/Screenshots/Snip_<timestamp>.png`.

## Requirements
- **Pop!_OS 24.04 (or any COSMIC / Wayland session)** — the capture overlay uses
  `ext_image_copy_capture_manager_v1`, `zwlr_layer_shell_v1` and (optionally)
  `ext_background_effect_manager_v1`, so X11 and non-COSMIC desktops are not supported.
- Rust toolchain only if you build from source (`install.sh` handles it); prebuilt binaries need nothing.

## Install on Any Pop!_OS 24.04 (COSMIC) Machine

Prebuilt binary (no Rust toolchain needed) — grab the release asset plus the installer so you
also get the desktop entry and COSMIC window rule:
```bash
git clone https://github.com/nicklisac/pop-snip.git
cd pop-snip
wget https://github.com/nicklisac/pop-snip/releases/latest/download/pop-snip
chmod +x pop-snip
./install.sh --prebuilt
```

Or build from source:
```bash
git clone https://github.com/nicklisac/pop-snip.git
cd pop-snip
./install.sh
```

`pop-snip` itself does not need `wl-clipboard` (it uses `wl-clipboard-rs` directly). Install it
only if you want *other* tools — e.g. terminal apps that shell out to `wl-paste` — to read images
off the clipboard:
```bash
sudo apt install wl-clipboard
```

## Recommended COSMIC Setup

### 1. Always Open Floating (Even with Auto-Tile On)
`./install.sh` automatically registers `pop-snip` in `~/.config/cosmic/com.system76.CosmicSettings.WindowRules/v1/tiling_exception_custom`:
```ron
[
    (
        enabled: true,
        appid: "pop-snip",
        title: ".*",
    ),
]
```
COSMIC's compositor watches this file live, so `pop-snip` always opens floating even when Auto-Tile is enabled.

### 2. Bind to `Super + Shift + S` (or `PrintScreen`)
1. Open **COSMIC Settings → Keyboard → Keyboard shortcuts → Custom**.
2. Add a shortcut:
   - **Name:** `Pop Snip`
   - **Command:** `~/.local/bin/pop-snip --new` (use the full path if COSMIC does not expand `~`, e.g. `/home/YOU/.local/bin/pop-snip --new`)
   - **Shortcut:** `Super + Shift + S` (or `Print`)

## Usage
```bash
# Open the editor window
pop-snip

# Jump straight into the freeze-frame capture overlay
pop-snip --new

# Capture after a 3-second delay
pop-snip --new --delay 3
```

### Shortcuts
| Keys | Action |
|---|---|
| `Ctrl+N` | New snip (minimizes this window, restores it in place afterwards) |
| `Ctrl+S` | Save as PNG |
| `Ctrl+C` | Copy the current (annotated) image to the clipboard |
| `Ctrl+Z` | Undo the last annotation |
| `Esc` / right-click | Cancel the capture overlay |

## Known limitations
- **COSMIC only.** The overlay, window minimize/restore and frosted glass rely on COSMIC /
  wlroots-protocol support; X11 sessions are unsupported.
- **Rotated monitors** are not transformed yet — a rotated display renders sideways (see issue tracker).
- **`Ctrl+N` restore** needs `zcosmic_toplevel_manager_v1`; on other compositors the window may
  stay minimized after the snip.
- Clipboard persistence requires the compositor's data-control protocol.
- Video capture is not implemented; the `Video` mode is a placeholder for v0.2.

## Development
```bash
cargo build              # debug build
cargo fmt --all --check  # formatting
cargo clippy --all-targets # informational; lints change with each toolchain release
cargo test               # unit tests
```
The test marked `#[ignore]` drives the real Wayland capture path, so it only passes inside a
live COSMIC session: run it with `cargo test -- --ignored`.

## License
Distributed under the MIT License. See [LICENSE](LICENSE).
