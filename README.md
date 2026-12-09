# Foto — optimized Wayland launcher fork

[![Upstream CI](https://github.com/SONGOKU00mjk/Foto/actions/workflows/ci.yml/badge.svg)](https://github.com/SONGOKU00mjk/Foto/actions/workflows/ci.yml)
[![License: GPL-3.0-only](https://img.shields.io/badge/license-GPL--3.0--only-blue.svg)](LICENSE)
[![Version](https://img.shields.io/badge/version-0.2.5-informational.svg)](CHANGELOG.md)
[![Wayland](https://img.shields.io/badge/Wayland-layer--shell-7aa2f7.svg)](https://wayland.freedesktop.org/)

**foto** is a fast, image-aware application launcher and wallpaper picker for
Wayland compositors implementing `zwlr_layer_shell_v1` (niri, sway, Hyprland,
river). It replaces fuzzel-style launchers while adding a visual wallpaper
browser, a native background daemon, KDL configuration and a deliberately small
runtime footprint: no GTK, no Qt, no GPU requirement.

## About this fork

[kmanisk/Foto](https://github.com/kmanisk/Foto) is an independently maintained
GPL-3.0-only fork of [SONGOKU00mjk/Foto](https://github.com/SONGOKU00mjk/Foto),
based on upstream v0.2.5 (commit `c121939`). Credit for the original launcher,
wallpaper picker and renderer belongs to the upstream project. This fork
focuses on low-latency, on-demand launcher and selector workflows on Sway,
while retaining the original Wayland and wallpaper features.

### What changed

- **Native menus:** `--desktop`, `--bookmarks` and `--web-search`, native
  palette/scale integration, application previews, custom selector actions,
  keyboard navigation and managed workspace protection.
- **Persistent selector pins:** opt-in Ctrl+P pin/unpin using stable entry IDs,
  independent namespaces, pinned-first matching and an inline indicator.
- **Faster rendering:** reusable Wayland SHM buffers, partial damage,
  coalesced animation frames, bounded text and icon caches, target-size icon
  decoding and lazy thumbnail work. Stage 1.1 reclaims old SHM pools on
  web-panel resize and avoids duplicate same-size configure redraws.
- **Faster startup and application search:** selective font loading instead
  of scanning all system fonts, incremental substring ranking, title-first
  smart matching, bounded typo recovery, and icon-context fallback.
- **Native web search:** 14 built-in engines, Google fallback, bang shortcuts
  and Ctrl+E engine switching. Seven providers support live autocomplete;
  HTTPS uses the existing on-demand curl executable, not a resident service
  or a linked HTTP client.
- **Stage 1.1 suggestions:** adaptive debounce, 32-entry/32 KiB bounded
  session cache, prefix filtering, stale-response fencing, two-request cap
  and deadline repair to avoid unnecessary congestion delays.
- **Configuration:** optional native KDL overlay, custom HTTPS search
  engines, configurable animations, and selection-counter visibility with
  CLI overrides. See [configuration reference](docs/config-reference.md).

No new runtime crate dependencies were added by the fork. The original
optional wallpaper daemon remains available; the native launcher and web
selector do not require a resident daemon.

### Verified Stage 1.1 performance

Measured on a CachyOS/Sway workstation, 1920×1200 at 1.35 scale, using
interleaved quiescent tests. Baseline is the previously installed cumulative
fork build based on `eb19798`, **not stock upstream Foto or fuzzel**.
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
are historical upstream measurements and should not be mixed with these
fork benchmarks.

### Build the fork

```bash
git clone https://github.com/kmanisk/Foto.git
cd Foto
cargo build --release --locked
./target/release/foto --desktop
./target/release/foto --web-search --top
```

The upstream installer and upstream release packages described below do
not include the fork changes. Build from this repository to obtain them.
For a managed installation, use the existing managed binary location
rather than overwriting system packages. Native configuration is optional;
do not replace an existing config or font manifest unnecessarily.

<p align="center"><img src="docs/screenshots/apps.png" alt="foto application launcher" width="640"></p>

## Screenshots

| Launcher | Wallpapers | dmenu |
|---|---|---|
| ![Launcher](docs/screenshots/apps.png) | ![Wallpaper picker](docs/screenshots/wallpapers.png) | ![dmenu](docs/screenshots/dmenu.png) |

## Highlights

- **Launcher** — XDG desktop entries, themed PNG/SVG icons, fuzzy matching with
  highlight ranges, smart case, per-field weights, frecency history, desktop
  actions, xdg-activation tokens and terminal entries.
- **dmenu** — `foto --dmenu` reads stdin and writes only the selection; supports
  `--dmenu0`, `--with-nth`, `--accept-nth`, `--match-nth`, `--nth-delimiter`,
  `--only-match`, `--index`, `--prompt-only`, `--password`, `--search` and
  `--select-index`.
- **Wallpapers** — recursive catalog, progressive thumbnails, large preview with
  resolution/format/size/folder, current-wallpaper marker, per-output targeting.
- **Backends** — wally (animated wallpapers, default), swaybg, awww, the native
  daemon or an argv/shell command.
- **Native daemon** — `foto wall-daemon` owns one background layer surface per
  output, supports fill/fit/stretch/center/tile, restores the last wallpaper and
  accepts per-output commands over a Unix socket.
- **Configuration** — strict KDL schema with `path:line:column` errors, ten
  built-in themes, colors-only custom themes with inheritance, every visual
  option configurable,
  and fully configurable multi-chord key bindings.
- **Comfort** — clipboard paste, IME (text-input-v3), fractional scaling,
  password mode, mouse click/double-click/scroll, selection slide animation,
  fade-in/out, auto-height and content-sized windows.
- **Small and quick** — ~5.1 MB stripped binary, ~32 ms to first frame, ~40 MB
  warm picker RSS, no GTK/Qt/Pango/Cairo.

## foto vs fuzzel

Comparison against the fuzzel installed on this machine:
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

## Requirements

| Component | Requirement |
|---|---|
| Session | Wayland with `zwlr_layer_shell_v1` (niri is the reference compositor) |
| Runtime | `libxkbcommon` (`libxkbcommon0` on Debian/Ubuntu) |
| Wallpapers | Optional: `wally`, `swaybg` or `awww`; the native backend has no extra dependency |
| Build | Rust 1.95 or newer, `pkg-config` |

The installer detects Arch, Debian/Ubuntu, Fedora/RHEL and openSUSE and installs
`libxkbcommon` through the system package manager before continuing.

## Installation

### One-line install (original upstream only)

```bash
curl -fsSL https://github.com/SONGOKU00mjk/Foto/releases/latest/download/install.sh | bash
```

This downloads the latest release, verifies its SHA-256, installs
`libxkbcommon` if needed, and writes the commented config. Pass `--user` to
avoid `/usr/local`, or `--no-deps` to skip package-manager calls:

```bash
curl -fsSL https://github.com/SONGOKU00mjk/Foto/releases/latest/download/install.sh | bash -s -- --user
```

### Clone and install (original upstream only)

```bash
git clone https://github.com/SONGOKU00mjk/Foto
cd foto
./contrib/install.sh
```

The installer:

1. detects the distribution and installs `libxkbcommon` if it is missing;
2. installs the matching `.deb`, `.rpm` or Arch package when one is available;
3. otherwise installs the prebuilt binary to `$XDG_BIN_HOME` or `~/.local/bin`
   (downloading the release and verifying its SHA-256 when `dist/foto` is absent);
4. writes the complete commented config with `foto config init`;
5. backs up an old prototype config and prints the niri setup snippet.

Options: `--build` (compile from source), `--user` (never install a system
package), `--no-deps` (skip package-manager calls).

### Packages (original upstream only)

```bash
# Debian / Ubuntu
sudo apt install ./foto_0.2.5_amd64.deb

# Fedora / RHEL
sudo dnf install ./foto-0.2.5-1.x86_64.rpm

# Arch Linux
sudo pacman -U foto-0.2.5-1-x86_64.pkg.tar.zst
```

All packages install the binary, desktop entry, icon, man page, example config
and GPL-3.0 license.

### From source

```bash
cargo build --release --locked
install -Dm755 target/release/foto ~/.local/bin/foto
foto config init
```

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

## Historical upstream performance

Measured on niri 26.04, 1920×1080, release build:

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

## License

foto is licensed under the **GNU General Public License v3.0 only**
(`GPL-3.0-only`). See [LICENSE](LICENSE).

## Disclaimer

This is a vibe-coded project: it was built iteratively with heavy AI assistance,
reviewed feature by feature on a live Wayland session. It is intended as a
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
