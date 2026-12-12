# Foto

[![License: GPL-3.0-only](https://img.shields.io/badge/license-GPL--3.0--only-blue.svg)](LICENSE)
[![Version](https://img.shields.io/badge/version-0.2.5-informational.svg)](CHANGELOG.md)
[![Wayland](https://img.shields.io/badge/Wayland-layer--shell-7aa2f7.svg)](https://wayland.freedesktop.org/)

Foto is a fast, image-aware application launcher, selector and wallpaper picker
for Wayland compositors implementing `zwlr_layer_shell_v1`, including niri,
Sway, Hyprland and river. Written in Rust, it uses a native software renderer
and KDL configuration without GTK, Qt or a GPU requirement.

Foto is maintained at [kmanisk/Foto](https://github.com/kmanisk/Foto).
This repository is the current home for source, documentation and development.

## Features

- **Application launcher:** XDG desktop entries, themed PNG/SVG icons, desktop
  actions, frecency history, fuzzy matching and incremental search.
- **Scriptable selectors:** stdin-based dmenu mode, NUL-separated input, field
  selection, original indices, password mode, custom actions and multi-select.
- **Persistent pins:** opt-in Ctrl+P pin/unpin, stable entry IDs, independent
  namespaces and pinned-first matching.
- **Wallpaper picker:** recursive image catalog, progressive thumbnails, large
  previews, per-output selection and support for wally, swaybg, awww, native
  backgrounds or custom commands.
- **Native menus:** `--desktop`, `--bookmarks` and `--web-search`, with
  configurable palette integration and application previews.
- **Web search:** 14 built-in engines, bang shortcuts, Ctrl+E engine switching
  and live autocomplete from seven providers. HTTPS requests use on-demand curl.
- **Responsive rendering:** reusable Wayland SHM buffers, partial damage,
  compositor-paced selection animation, bounded text/icon caches and selective
  font loading. Autocomplete uses adaptive debounce and a bounded session cache.
- **Configuration and input:** strict KDL validation, ten built-in themes,
  custom themes, configurable keyboard shortcuts, clipboard paste, IME,
  fractional scaling, mouse interaction and automatic window sizing.

The optional native wallpaper daemon supports persistent per-output backgrounds
and restores the last wallpaper. Launchers, selectors and web search run on
demand without a resident daemon.

## Requirements

| Component | Requirement |
|---|---|
| Session | Wayland with `zwlr_layer_shell_v1` (niri is the reference compositor) |
| Runtime | `libxkbcommon` (`libxkbcommon0` on Debian/Ubuntu) |
| Wallpapers | Optional: `wally`, `swaybg` or `awww`; the native backend has no extra dependency |
| Build | Rust 1.95 or newer, `pkg-config` |

## Installation

Build Foto from the maintained repository. Install Rust 1.95 or newer,
`pkg-config` and the libxkbcommon development package for your distribution
(`libxkbcommon` on Arch, `libxkbcommon-dev` on Debian/Ubuntu, or
`libxkbcommon-devel` on Fedora).

```bash
git clone https://github.com/kmanisk/Foto.git
cd Foto
cargo build --release --locked
install -Dm755 target/release/foto ~/.local/bin/foto
foto config init --if-missing
foto
```

Ensure `~/.local/bin` is on your `PATH`. If Foto is already managed by your
dotfiles or a package manager, use that installation path instead.
The native KDL configuration overlay is optional.

Try the other modes:

```bash
foto --desktop
foto --web-search --top
foto wallpaper
printf 'Alpha\nBeta\nGamma\n' | foto --dmenu --only-match
```

## Screenshots

| Launcher | Wallpapers | dmenu |
|---|---|---|
| ![Launcher](docs/screenshots/apps.png) | ![Wallpaper picker](docs/screenshots/wallpapers.png) | ![dmenu](docs/screenshots/dmenu.png) |

## Historical comparison: Foto and fuzzel

Historical comparison of the original Foto v0.2.5 and the fuzzel build used on the test machine:
`fuzzel 1.15.0 +cairo +png +svg(resvg)`, Arch package `1.15.0-3`,
binary `/usr/bin/fuzzel` (245,152 bytes, 327.65 KiB installed).

fuzzel is an excellent, mature, deliberately small launcher. foto is larger
because it bundles a software renderer, image decoding, a wallpaper browser and
a background daemon. They solve overlapping but different jobs.

| Capability | foto 0.2.5 | fuzzel 1.15.0 |
|---|---|---|
| Primary purpose | Image-aware launcher **and wallpaper picker** | Application launcher |
| XDG apps, icons, desktop actions, frecency | Yes | Yes |
| dmenu mode | Yes | Yes |
| Advanced dmenu fields | Yes (dmenu0, with-nth, accept-nth, match-nth, nth-delimiter, only-match) | Yes (plus no-run-if-empty, hide-before-typing) |
| Clipboard paste | Yes | Yes |
| IME (text-input-v3) | Yes | Yes |
| Fractional scaling | Yes | Yes |
| Per-output targeting | Yes (picker: Alt+O) | Yes (--output) |
| Wallpaper grid and large preview | **Yes** | No |
| Native wallpaper daemon | **Yes** (foto wall-daemon) | No |
| Wallpaper backends | wally, swaybg, awww, native, command | None |
| Configuration format | Strict KDL | INI |
| Built-in themes | Ten named themes + custom KDL with inheritance | Color keys/CLI, no named theme set |
| Configurable multi-chord key bindings | Yes | Yes |
| Fade-in/out and selection slide | Yes | No fade/slide option in --help |
| Binary size | 5.1 MiB | 240 KiB |
| Installed size | 5.21 MiB | 328 KiB |
| Runtime libraries | libxkbcommon | cairo, fcft, fontconfig, libpng, pixman, wayland, resvg |
| Direct dependency footprint | ~1.1 MiB (libxkbcommon) | ~20 MiB (resvg alone 13.2 MiB; cairo 1.8; fontconfig 1.4) |
| First-frame benchmark | ~32 ms (foto --bench-startup) | No equivalent benchmark |
| Maturity | 0.2.5, new project | 1.15.0, long-established |
| License | GPL-3.0-only | MIT |

**Choose fuzzel** when the smallest possible launcher, the widest dmenu field
handling and a long-established codebase matter most. **Choose foto** when you
want to browse wallpapers with previews, apply them per output, and use the same
KDL-configured surface for launching applications. Both can coexist; bind them
to different shortcuts.

foto does not claim to be faster than fuzzel in absolute terms: its binary is
roughly 16× larger when installed and it decodes images. The 32 ms figure is
foto's own first-frame measurement; fuzzel does not expose an equivalent
benchmark, so no direct startup comparison is made here.

**Why isn't foto 240 KiB?** fuzzel is a thin UI over shared system libraries:
resvg alone occupies 13.2 MiB on this machine, and cairo, fontconfig, fcft,
pixman and wayland are additional packages. foto embeds its renderer, text
shaper, image decoders and SVG rasterizer in the binary, so the 5.1 MiB file is
larger but the runtime dependency set is much smaller (libxkbcommon only).
Binary size and total footprint point in opposite directions; foto optimizes
the latter while keeping the image and wallpaper features.

## Quick start (niri)

Add the layer rules and key bindings from
[`contrib/niri-binds.kdl`](contrib/niri-binds.kdl):

```kdl
layer-rule {
    match namespace="foto"
    background-effect { blur true }
    geometry-corner-radius 12
}

binds {
    Mod+A { spawn "foto"; }
    Mod+D { spawn-sh "clip=$(cliphist list | foto --dmenu) && [ -n \"$clip\" ] && printf '%s' \"$clip\" | cliphist decode | wl-copy"; }
    Mod+Alt+W { spawn "foto" "wallpaper"; }
    Mod+Shift+W { spawn "foto" "wallpaper" "next"; }
}
```

Run `foto doctor` to confirm Wayland, layer-shell, catalogs, the backend and the
state/cache directories.

Other compositors (sway, Hyprland, MangoWC, river, labwc, Wayfire) and their
autostart, key-binding and blur rules are covered in
[docs/compositors.md](docs/compositors.md), with ready-to-copy files in
[`contrib/sway.conf`](contrib/sway.conf),
[`contrib/hyprland.lua`](contrib/hyprland.lua) and
[`contrib/mango.conf`](contrib/mango.conf).

## Configuration

`foto config init` writes `~/.config/foto/config.kdl` with every option and a
comment. The configuration is validated strictly; unknown keys are errors.
See [`docs/config-reference.md`](docs/config-reference.md) for the full schema and
[`assets/config.example.kdl`](assets/config.example.kdl) for the template.

A minimal example:

```kdl
font "JetBrainsMono Nerd Font" size=15
theme "tokyo-night"
terminal "kitty -e"

window {
    width 640
    height 440
    auto-height #true
    radius 14
    padding 16
}

wallpaper {
    dir "~/Pictures/wallpapers"
    backend "wally"
    preview #true
}
```

### Themes

Ten built-in palettes are available, and custom themes can extend a built-in
or another custom theme:

```bash
foto theme list
foto theme new ocean --base kanagawa
foto --theme ocean
foto theme show ocean
```

Theme files live in `~/.config/foto/themes/<name>.kdl`. The full authoring
guide, color-key table, alpha rules and sharing instructions are in
[docs/themes.md](docs/themes.md).

| Kanagawa | Rose Pine |
|---|---|
| ![Kanagawa](docs/screenshots/theme-kanagawa.png) | ![Rose Pine](docs/screenshots/theme-rose-pine.png) |

Useful commands:

```bash
foto config path       # resolved config path
foto config print      # effective configuration as KDL
foto config init       # complete commented template (--force to replace)
foto --check-config    # validate and exit
```

## Keys

Defaults; every action can be remapped in the `keybinds` block.

| Context | Binding |
|---|---|
| Any | `Esc` close, `Tab` toggle apps / wallpapers |
| Text | typing, Backspace/Delete, Ctrl+W/U/A/E, Left/Right/Home/End, Ctrl+V paste |
| List/grid | Up/Down, PageUp/PageDown (hold to repeat), mouse wheel |
| Apps | `Enter` launch, click to select, double-click to launch |
| Wallpapers | `Enter` apply, `Alt+R` random, `Ctrl+R` rescan, `Alt+O` cycle output |
| dmenu | `Enter` print selection, `Esc` cancel |

## Wallpaper backends

| Backend | Notes |
|---|---|
| `wally` (default) | Animated wallpapers, fade/wipe transitions, per-output, daemon-aware |
| `native` | Built-in daemon; static images, fill/fit/stretch/center/tile, per-output, restores last wallpaper |
| `swaybg` | Simple wlroots background setter |
| `awww` | Animated daemon backend |
| `command` | argv array with a `{}` placeholder; no shell |
| `shell-command` | `sh -c` with `FOTO_WALLPAPER` and `FOTO_OUTPUT` in the environment |

For the native daemon at login:

```kdl
spawn-at-startup "foto" "wall-daemon"
```

and add the `namespace="foto-wall"` layer rule from `contrib/niri-binds.kdl`.

## CLI

```
foto [OPTIONS]
foto --dmenu [--index] [--prompt TEXT] [--password [CHAR]]
foto --dmenu0 [--with-nth N] [--accept-nth N] [--match-nth N]
              [--nth-delimiter CHAR] [--only-match]
foto --prompt-only TEXT
foto wallpaper [set PATH|next|random|current] [--output NAME]
foto doctor [--json]
foto config path|print|init [--force|--if-missing]
foto theme list|path|show NAME
foto theme new NAME [--base THEME] [--force]
foto wall-daemon
```

Exit codes: 0 success/selection, 1 cancelled or runtime error, 2 usage or
configuration error. In `--dmenu` mode stdout contains only the selection.

### Dmenu fields

`--dmenu0` splits NUL-separated input. `--with-nth`, `--accept-nth` and
`--match-nth` select 1-based fields for display, output and matching;
`--nth-delimiter` changes the tab separator. For example:

```bash
printf 'firefox\tFirefox\tbrowser\n' | foto --dmenu0 --with-nth 2 --match-nth 2 --accept-nth 1
```

`--only-match` rejects custom text; without it, Enter on an unmatched query
returns that query like fuzzel's dmenu. `--index` prints the original input
index instead of the accepted field.

### Persistent selector pins

Enable pins for a non-sensitive, single-selection `--dmenu` catalog:

```bash
printf 'Alpha\tid-a\nBeta\tid-b\n' |
  foto --dmenu --only-match --with-nth 1 --accept-nth 2 \
    --pin-namespace example --pin-id-nth 2
```

Ctrl+P toggles the highlighted entry without closing the menu. Matching pinned
rows appear first, preserving the relative ranking within each group and the
original output values and indices. Use a stable identity field, not a display
label or list position. Each namespace persists up to 512 IDs in
`$XDG_STATE_HOME/foto/pins/NAME.json` (default `~/.local/state/foto/pins/`).
Writes are atomic; disabled selectors do not access pin storage.
No new dependencies or background services. Password, multi-select and
custom-key combinations are not supported. Keep sensitive clipboard data and
retention policies in the caller's existing backend.

## Historical Stage 1.1 performance

Measured on a CachyOS/Sway workstation, 1920×1200 at 1.35 scale, using
interleaved quiescent tests. Baseline is the previously installed cumulative
Foto build based on `eb19798`, **not the original Foto v0.2.5 or fuzzel**.
Desktop metrics use 30 runs per build; autocomplete uses 12 trials per
scenario. PSS is proportional set size, not RSS.

| Metric | Previous installed build | Stage 1.1 |
|---|---:|---:|
| Cold first frame (median) | 18.25 ms | 18.25 ms |
| Warm first frame (median) | 18.64 ms | 18.34 ms |
| Idle CPU | 0 ms | 0 ms |
| Desktop idle PSS (median) | 8.513 MiB | 8.552 MiB |
| Fast autocomplete (median) | 250.10 ms | 185.50 ms |
| Normal autocomplete (median) | 250.97 ms | 209.16 ms |
| Slow-network autocomplete (median) | 520.02 ms | 519.29 ms |
| Cached re-query (median) | 248.879 ms | 0.654 ms |
| Normal web selector active PSS (maximum) | 11.571 MiB | 8.332 MiB |
| Full web process tree active PSS (maximum) | 22.504 MiB | 19.438 MiB |

The normal web selector uses 28.0% less peak active PSS; cached repeats
need no additional request. All 104 release tests, 14 isolated routing
checks, eight desktop visual parity cases and nine live smoke checks passed.
Strict Clippy passed. See [known limits](#known-limits-stage-11) for the
accepted standalone idle-memory deviation and rejected keep-alive probe.
The figures below in the original project comparison/performance sections
are historical measurements of the original project and should not be mixed
with these later development benchmarks.

## Original Foto performance

Historical measurements from the original Foto v0.2.5 on niri 26.04,
1920×1080, release build:

| Metric | Value |
|---|---|
| First frame, apps | ~32 ms |
| First frame, wallpaper grid | ~46 ms |
| Binary | 5.1 MB stripped |
| Warm picker RSS | ~40 MB |
| Tests | 65 |
| Cold cache with 8K PNG wallpapers | 550–650 MB transient while decoding |

Thumbnail decoding is bounded and large wallpapers are decoded serially. The
native daemon keeps the decoded image in memory for instant output changes.

## Troubleshooting

- **“foto needs a wlr-layer-shell compositor”** — the session is not Wayland or
  the compositor does not implement `zwlr_layer_shell_v1`.
- **Window does not appear** — run `foto doctor`; check that `WAYLAND_DISPLAY` is
  set inside the graphical session.
- **No icons** — install an icon theme such as `adwaita-icon-theme` and set
  `icon-theme` accordingly.
- **No wallpaper applied** — check `foto doctor` for the backend; wally/swaybg
  must be on `PATH`, or use `backend "native"`.
- **Wrong output** — press `Alt+O` in the picker or pass `--output NAME`.
- **Cursor looks wrong** — foto uses the system Xcursor theme (`XCURSOR_THEME`,
  `XCURSOR_SIZE`). Install a cursor theme if the fallback is used.

## Development

```bash
export CARGO_HOME=$PWD/.cargo-home   # only needed in the read-only sandbox
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test
./scripts/build-release.sh          # refresh dist/foto
./packaging/build-packages.sh       # deb, rpm and Arch packages
```

The code is split into `config`, `catalog`, `search`, `render`, `wallpaper`
(including the native daemon) and `ui` modules. Rendering is software-only
(tiny-skia + cosmic-text).

## Project history and license

Foto was originally created by SONGOKU00mjk. Development here continues from
the original v0.2.5 (commit `c121939`), preserving its Git history and
original authorship. The original public repository (SONGOKU00mjk/Foto)
was unavailable when checked on 2026-12-13.

Foto is licensed under the **GNU General Public License v3.0 only**
(`GPL-3.0-only`). See [LICENSE](LICENSE).

## Disclaimer

Foto has been developed iteratively with AI assistance and reviewed feature
by feature on a live Wayland session. It is intended as a
practical daily driver, not as audited or production-grade software. Review the
code and back up your configuration before relying on it in critical setups.

## Known limits (Stage 1.1)

Operator-accepted memory deviation, 2026-12-01: the standalone web selector
measured 9.279 MiB median idle PSS, 0.029 MiB above the 9.25 MiB release
ceiling (original stretch target 9.05 MiB); observed range 9.158–9.329 MiB,
relative increase +0.133 MiB within the +0.15 MiB budget. The additional
clean session measured 9.166 MiB. The mock-network standalone suite also
exceeded the absolute idle ceiling (scenario medians 9.594–9.647 MiB);
this is retained as evidence, not relabeled as an absolute pass.
Normal production wrapper launch measured 7.918 MiB idle median and
8.332 MiB maximum active selector PSS, a 3.239 MiB (28.0%) reduction.
Complete wrapper process-tree active peak (including curl) fell from
22.504 to 19.438 MiB. These are measurements on the tested workstation,
not universal memory guarantees. The isolated ureq keep-alive prototype
was rejected for idle-memory regression; the on-demand curl executable
remains the production transport. The operator accepted release with the
standalone idle-memory deviation; no code or dependency changes accompany
this note.
