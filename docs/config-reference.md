# foto configuration reference

The configuration lives at `~/.config/foto/config.kdl` (or `$XDG_CONFIG_HOME/foto/config.kdl`,
or the path passed with `--config`). A missing file means defaults. foto never rewrites the
configuration while running.

`foto config init` writes the complete commented template (the same one used by
`contrib/install.sh`); `--force` backs up an existing file first, `--if-missing` leaves it alone.

Every node is validated. Unknown keys, wrong types and out-of-range values fail with
`path:line:column` and exit code 2 (1 for `--check-config`).

## Top level

| Key | Type | Default | Notes |
|---|---|---|---|
| `config-version` | integer | `1` | Values above 1 are rejected. |
| `font` | families + `size=` | ComicShannsMono Nerd Font Mono, JetBrainsMono Nerd Font, 15 | Several families are accepted; the first is preferred and later ones are fallbacks. |
| `theme` | string | `tokyo-night` | Built-in names, or a colors-only file at `<config-dir>/themes/<name>.kdl`. |
| `terminal` | string | `kitty -e` | Split shell-style; used for entries with `Terminal=true`. |
| `namespace` | string | `foto` | Layer-shell namespace, matched by niri layer rules. |
| `icon-theme` | string | `Adwaita` | Falls back to hicolor, then pixmaps. |
| `use-bold` | boolean | `#true` | Bold UI text. |

## window

| Key | Default | Notes |
|---|---|---|
| `width`, `height` | 640, 440 | Application launcher window, in logical pixels. |
| `position` | `"center"` | `center`, `top`, `bottom`. |
| `margin-x`, `margin-y` | 0 | Only used for top/bottom. |
| `padding` | 16 | Inner padding. |
| `radius` | 12 | Corner radius; compositor can also round the layer surface. |
| `border-width` | 2 | 0 disables the border. |
| `icon-size` | 24 | Application icon and monogram size. |
| `line-height` | 1.35 | Text line height factor. |
| `gap` | 8 | Header-to-list gap and list row gap. |
| `row-height` | 0 | 0 derives the row height from the icon and font. |
| `selection-radius` | 10 | Selected row pill radius. |
| `show-selection-counter` | `#true` | Show current / total; hiding it also skips redundant partial header damage. |
| `selection-bar` | `#true` | Accent bar on the selected row. |
| `auto-height` | `#true` | Shrink the surface to the number of results (capped by `height`). |
| `icon-background` | `#true` | Rounded tile behind application icons. |
| `animations` | `#true` | Master switch for the fade-in/out effects. |
| `prompt` | `"> "` | Prompt before the query. |
| `placeholder` | `"Type to search — Tab: wallpapers"` | Hint when the query is empty. |
| `close-on-focus-loss` | `#true` | Closing on keyboard leave. |
| `hide-before-typing` | `#false` | Hide the list until the query is non-empty. |
| `animations` | `#true` | Reserved for the fade animation. |

## colors

`background`, `background-2`, `accent`, `text`, `prompt`, `input`, `placeholder`,
`match`, `selection`, `selection-text`, `selection-match`, `border`, `counter`,
`message`, `icon-tile`.

Colors accept 6 or 8 hex digits, with or without `#`. An optional fourth pair is alpha.
`background-2` is the gradient end color. `accent` drives the selection bar, glow and the
current-wallpaper dot. `colors {}` overrides the selected theme; delete it to follow the palette.

## Custom themes

`theme "name"` first checks the built-in palettes. If no built-in matches, foto
loads `<config-dir>/themes/name.kdl`:

```kdl
// ~/.config/foto/themes/ocean.kdl
colors {
    background "001122ee"
    background-2 "003355ee"
    accent "00d4ffff"
    text "d8f3ff"
}
```

Any color key from the colors block is accepted; unspecified keys keep the
tokyo-night defaults. Add `base "kanagawa"` to inherit another built-in or
custom theme. `foto theme list`, `foto theme new NAME --base THEME`,
`foto theme show NAME` and `foto theme path` manage these files; see
[docs/themes.md](themes.md) for the full authoring guide.

## effects

| Key | Default | Notes |
|---|---|---|
| `gradient` | `#true` | Gradient between `background` and `background-2`. |
| `gradient-angle` | 135 | Degrees. |
| `fade` | `#true` | Fade the whole surface in on open and out on close. |
| `fade-ms` | 110 | 0 disables; maximum 1000. |
| `selection-glow` | `#true` | Accent halo around the selected row or cell. |
| `top-highlight` | `#true` | 1px inner light line along the top edge. |

## search

| Key | Default | Notes |
|---|---|---|
| `mode` | `"fzf"` | `fzf`, `substring`, `exact`, `smart`. |
| `smart-case` | `#true` | Uppercase in the query makes matching case-sensitive. |
| `fields` | name, generic, comment, keywords, exec | Desktop fields considered. |
| `min-fuzzy-length` | 2 | Reserved. |
| `history` | `#true` | Use the frecency cache at `~/.local/state/foto/usage.json`. |

## Native desktop and web-search modes

For `--desktop` and `--web-search`, explicit keys in the native KDL file
overlay the existing generated native profile. Missing keys preserve that
profile; malformed native configuration is reported and the profile is
retained. Applicable command-line options override the configuration.
`--show-selection-counter` and `--hide-selection-counter` override the
window counter option.

```kdl
window {
    show-selection-counter #true
}
suggestions {
    enabled #true
    debounce-mode "adaptive"
    fixed-debounce-ms 150
    adaptive-fast-ms 85
    adaptive-normal-ms 110
    adaptive-slow-ms 130
    adaptive-congestion-ms 225
    cache-enabled #true
    cache-max-entries 32
    cache-max-bytes 32768
    prefix-filter-enabled #true
    max-concurrent-requests 2
}
search-engines {
    default-engine "google"
    // position "top"
    engine "rustdocs" {
        prefix "rs"
        name "Rust Docs"
        search-url "https://docs.rs/releases/search?query={query}"
    }
}
performance {
    // font-file "~/.config/foto/font-file"
    icon-cache-max-bytes 2097152
    icon-cache-max-entries 128
    incremental-search #true
}
```

The web picker opens on the built-in and configured engines; typing uses
the default engine. Ctrl+E switches engines, and a bang prefix (for example
`!rs ownership`) routes directly. Custom engine keys and prefixes must be
unique, and HTTPS search and optional suggestion URL templates must contain
exactly one `{query}` placeholder. Suggestions use the existing on-demand
curl executable, not a linked HTTP crate. The invocation-local cache is
bounded to 32 entries and 32 KiB payload; matching prefixes can display
immediately while a fresh request is pending. Superseded responses cannot
replace the current query's suggestions. The concurrency limit is at most two.
See [the example configuration](../assets/config.example.kdl) for the
remaining options and limits.

## apps

| Key | Default | Notes |
|---|---|---|
| `filter-desktop` | `#false` | Apply `OnlyShowIn`/`NotShowIn` from desktop entries. |
| `show-actions` | `#false` | List desktop actions as extra entries ("App — Action"). |
| `activation` | `#true` | Pass `XDG_ACTIVATION_TOKEN` to launched applications. |

## keybinds

Each action takes one or more key chords. A chord is `Modifier+Key`; modifiers
are `Ctrl`, `Alt`, `Shift` and `Super`. Key names are `Return`, `KP_Enter`,
`Escape`, `Tab`, `BackSpace`, `Delete`, arrows, `Home`, `End`, `Page_Up`,
`Page_Down`, `Insert`, `space`, `F1`..`F12`, or a single character. Bindings are
matched exactly, including modifiers.

| Action | Default |
|---|---|
| `up`, `down` | Up / Ctrl+p, Down / Ctrl+n |
| `page-up`, `page-down` | Page_Up, Page_Down |
| `home`, `end` | Home, End |
| `close`, `accept`, `mode` | Escape, Return/KP_Enter, Tab |
| `random`, `rescan`, `output` | Alt+r, Ctrl+r, Alt+o |
| `paste` | Ctrl+v (Wayland clipboard) |
| `clear`, `delete-word` | Ctrl+u, Ctrl+w |
| `cursor-home`, `cursor-end` | Ctrl+a, Ctrl+e |
| `delete-backward`, `delete-forward` | BackSpace, Delete |

## wallpaper

| Key | Default | Notes |
|---|---|---|
| `dir` | `~/Pictures/wallpapers` | `~/` is expanded; environment variables are not. |
| `recursive` | `#true` | Walks subdirectories up to depth 12. |
| `extensions` | jpg jpeg png webp gif bmp | Case-insensitive. |
| `backend` | `"wally"` | `wally`, `swaybg`, `awww`, `native`, `command`. `native` uses `foto wall-daemon` and the wally block's mode/duration. |
| `width`, `height` | 960, 660 | Picker window size. |
| `grid-size` | 112 | Thumbnail cell size. |
| `columns` | 0 | 0 fits as many columns as possible. |
| `preview` | `#true` | Large preview panel for the selected image. |
| `preview-width` | 420 | Preview panel width in logical pixels. |
| `close-after-apply` | `#true` | Close the picker after a successful apply. |
| `gap` | 8 | Space between thumbnail cells. |
| `label` | `#true` | Show file names under thumbnails. |
| `label-size` | 0 | 0 derives from the font size. |
| `current-marker` | `#true` | Accent dot on the active wallpaper. |
| `command` | — | argv for `backend "command"`; must contain `{}`. |
| `shell-command` | — | `sh -c` string; path is in `$FOTO_WALLPAPER`, output in `$FOTO_OUTPUT`. |

### wally

| Key | Default |
|---|---|
| `mode` | `"fill"` (fill, fit, stretch, center, tile) |
| `transition` | `"fade"` (fade, wipe) |
| `duration` | 300 (ms, max 5000) |
| `replace` | `#true` |

When a wally daemon answers `wally --query`, foto uses `wally set -i PATH`; otherwise
it starts `wally --replace` and lets it keep the background surfaces.

### Native daemon

`backend "native"` uses `foto wall-daemon`. The launcher starts it on demand and
talks over `$XDG_RUNTIME_DIR/foto-wall.sock` (override with `FOTO_WALL_SOCKET`).
The daemon owns one background layer surface per output, supports fill, fit,
stretch, center and tile, restores the last native wallpaper on start, and
accepts a per-output target. It paints static images only; use wally for animated
GIF wallpapers and transitions.

For login restore, add `spawn-at-startup "foto" "wall-daemon"` and the
`namespace="foto-wall"` layer rule from `contrib/niri-binds.kdl`.

## Command line overrides

`--config`, `--theme`, `--namespace`, `--icon-theme`, `--width`, `--height`, `--lines`,
`--output`, `--prompt`, `--placeholder`, `--search`, `--select`, `--no-icons`,
`--lines`, `--dmenu`, `--index`, `--prompt-only`, `--check-config`,
`--bench-startup`, `--log-level`.

## Files

| Path | Purpose |
|---|---|
| `~/.local/state/foto/usage.json` | Launch counts and last-used timestamps. |
| `~/.local/state/foto/wallpaper.json` | Last applied wallpaper. |
| `~/.cache/foto/thumbs/` | Thumbnail cache (PNG, keyed by path, size, mtime). |
| `~/.cache/foto/wallpaper.log` | Backend stderr. |

## Key repeat

Arrow keys, Page Up/Down and text editing repeat after the compositor's delay/rate.
The repeat timer is owned by foto (smithay-client-toolkit), so holding an arrow walks the
list continuously instead of requiring individual presses.
