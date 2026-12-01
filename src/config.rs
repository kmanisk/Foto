// SPDX-License-Identifier: GPL-3.0-only
//! KDL configuration: parsing, validation, defaults, themes.

pub mod theme;

pub use theme::Theme;

use std::fmt;
use std::path::{Path, PathBuf};

use kdl::{KdlDocument, KdlNode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Position {
    Center,
    Top,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendKind {
    Wally,
    Swaybg,
    Awww,
    Native,
    Command,
}

impl BackendKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Wally => "wally",
            Self::Swaybg => "swaybg",
            Self::Awww => "awww",
            Self::Native => "native",
            Self::Command => "command",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FillMode {
    Fill,
    Fit,
    Stretch,
    Center,
    Tile,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transition {
    Fade,
    Wipe,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Color(pub u8, pub u8, pub u8, pub u8);

impl Color {
    pub fn hex(self) -> String {
        format!("{:02x}{:02x}{:02x}{:02x}", self.0, self.1, self.2, self.3)
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let s = text.trim().trim_start_matches('#');
        let hex = |range: std::ops::Range<usize>| -> Result<u8, String> {
            u8::from_str_radix(&s[range], 16).map_err(|_| format!("invalid color '{text}'"))
        };
        match s.len() {
            6 => Ok(Self(hex(0..2)?, hex(2..4)?, hex(4..6)?, 255)),
            8 => Ok(Self(hex(0..2)?, hex(2..4)?, hex(4..6)?, hex(6..8)?)),
            3 => {
                let nib = |i: usize| -> Result<u8, String> {
                    let v = u8::from_str_radix(&s[i..i + 1], 16)
                        .map_err(|_| format!("invalid color '{text}'"))?;
                    Ok(v * 17)
                };
                Ok(Self(nib(0)?, nib(1)?, nib(2)?, 255))
            }
            _ => Err(format!(
                "invalid color '{text}' (expected 6 or 8 hex digits)"
            )),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Colors {
    pub background: Color,
    pub text: Color,
    pub prompt: Color,
    pub input: Color,
    pub placeholder: Color,
    pub matched: Color,
    pub selection: Color,
    pub selection_text: Color,
    pub selection_match: Color,
    pub border: Color,
    pub counter: Color,
    pub message: Color,
    pub background_2: Color,
    pub accent: Color,
    pub icon_tile: Color,
}

impl Default for Colors {
    fn default() -> Self {
        Theme::tokyo_night().colors
    }
}

impl Colors {
    pub fn to_kdl(&self) -> String {
        let entries = [
            ("background", self.background),
            ("text", self.text),
            ("prompt", self.prompt),
            ("input", self.input),
            ("placeholder", self.placeholder),
            ("match", self.matched),
            ("selection", self.selection),
            ("selection-text", self.selection_text),
            ("selection-match", self.selection_match),
            ("border", self.border),
            ("counter", self.counter),
            ("message", self.message),
            ("background-2", self.background_2),
            ("accent", self.accent),
            ("icon-tile", self.icon_tile),
        ];
        let mut out = String::from("colors {\n");
        for (name, color) in entries {
            out.push_str(&format!("    {name} \"{}\"\n", color.hex()));
        }
        out.push_str("}\n");
        out
    }
}

#[derive(Debug, Clone)]
pub struct WindowConfig {
    pub width: u32,
    pub height: u32,
    pub position: Position,
    pub margin_x: i32,
    pub margin_y: i32,
    pub padding: i32,
    pub radius: f32,
    pub border_width: f32,
    pub icon_size: f32,
    pub line_height: f32,
    pub gap: f32,
    pub row_height: f32,
    pub selection_radius: f32,
    pub selection_bar: bool,
    pub show_selection_counter: bool,
    pub animation_duration_ms: u32,
    pub auto_height: bool,
    pub icon_background: bool,
    pub close_on_focus_loss: bool,
    pub hide_before_typing: bool,
    pub animations: bool,
    pub prompt: String,
    pub placeholder: String,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            width: 640,
            height: 440,
            position: Position::Center,
            margin_x: 0,
            margin_y: 0,
            padding: 16,
            radius: 12.0,
            border_width: 2.0,
            icon_size: 24.0,
            line_height: 1.35,
            gap: 8.0,
            row_height: 0.0,
            selection_radius: 10.0,
            selection_bar: true,
            show_selection_counter: true,
            animation_duration_ms: 90,
            auto_height: true,
            icon_background: true,
            close_on_focus_loss: true,
            hide_before_typing: false,
            animations: true,
            prompt: "> ".to_string(),
            placeholder: "Type to search — Tab: wallpapers".to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchMode {
    Fzf,
    Smart,
    Substring,
    Exact,
}

#[derive(Debug, Clone)]
pub struct SearchConfig {
    pub mode: MatchMode,
    pub smart_case: bool,
    pub fields: Vec<String>,
    pub min_fuzzy_length: usize,
    pub history: bool,
}

impl Default for SearchConfig {
    fn default() -> Self {
        Self {
            mode: MatchMode::Fzf,
            smart_case: true,
            fields: vec![
                "name".into(),
                "generic".into(),
                "comment".into(),
                "keywords".into(),
                "exec".into(),
            ],
            min_fuzzy_length: 2,
            history: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct EffectsConfig {
    pub gradient: bool,
    pub gradient_angle: f32,
    pub fade: bool,
    pub fade_ms: u32,
    pub selection_glow: bool,
    pub top_highlight: bool,
}

impl Default for EffectsConfig {
    fn default() -> Self {
        Self {
            gradient: true,
            gradient_angle: 135.0,
            fade: true,
            fade_ms: 110,
            selection_glow: true,
            top_highlight: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AppsConfig {
    pub filter_desktop: bool,
    pub show_actions: bool,
    pub activation: bool,
}

impl Default for AppsConfig {
    fn default() -> Self {
        Self {
            filter_desktop: false,
            show_actions: false,
            activation: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct WallyConfig {
    pub mode: FillMode,
    pub transition: Transition,
    pub duration: u32,
    pub replace: bool,
}

impl Default for WallyConfig {
    fn default() -> Self {
        Self {
            mode: FillMode::Fill,
            transition: Transition::Fade,
            duration: 300,
            replace: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct WallpaperConfig {
    pub dir: PathBuf,
    pub recursive: bool,
    pub extensions: Vec<String>,
    pub backend: BackendKind,
    pub width: u32,
    pub height: u32,
    pub grid_size: f32,
    pub columns: u32,
    pub preview: bool,
    pub preview_width: f32,
    pub close_after_apply: bool,
    pub gap: f32,
    pub label: bool,
    pub label_size: f32,
    pub current_marker: bool,
    pub wally: WallyConfig,
    pub command: Vec<String>,
    pub shell_command: Option<String>,
}

impl Default for WallpaperConfig {
    fn default() -> Self {
        Self {
            dir: dirs::picture_dir()
                .map(|p| p.join("wallpapers"))
                .unwrap_or_else(|| PathBuf::from("~/Pictures/wallpapers")),
            recursive: true,
            extensions: ["jpg", "jpeg", "png", "webp", "gif", "bmp"]
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
            backend: BackendKind::Wally,
            width: 960,
            height: 660,
            grid_size: 112.0,
            columns: 0,
            preview: true,
            preview_width: 420.0,
            close_after_apply: true,
            gap: 8.0,
            label: true,
            label_size: 0.0,
            current_marker: true,
            wally: WallyConfig::default(),
            command: Vec::new(),
            shell_command: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct KeyChord {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub logo: bool,
    pub keysym: u32,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct Keybinds {
    pub up: Vec<KeyChord>,
    pub down: Vec<KeyChord>,
    pub page_up: Vec<KeyChord>,
    pub page_down: Vec<KeyChord>,
    pub home: Vec<KeyChord>,
    pub end: Vec<KeyChord>,
    pub close: Vec<KeyChord>,
    pub accept: Vec<KeyChord>,
    pub mode: Vec<KeyChord>,
    pub random: Vec<KeyChord>,
    pub rescan: Vec<KeyChord>,
    pub output: Vec<KeyChord>,
    pub paste: Vec<KeyChord>,
    pub clear: Vec<KeyChord>,
    pub delete_word: Vec<KeyChord>,
    pub cursor_home: Vec<KeyChord>,
    pub cursor_end: Vec<KeyChord>,
    pub delete_backward: Vec<KeyChord>,
    pub delete_forward: Vec<KeyChord>,
}

fn chord(
    ctrl: bool,
    alt: bool,
    shift: bool,
    logo: bool,
    keysym: smithay_client_toolkit::seat::keyboard::Keysym,
    name: &str,
) -> KeyChord {
    KeyChord {
        ctrl,
        alt,
        shift,
        logo,
        keysym: keysym.raw(),
        name: name.to_string(),
    }
}

impl Default for Keybinds {
    fn default() -> Self {
        use smithay_client_toolkit::seat::keyboard::Keysym as K;
        Self {
            up: vec![
                chord(false, false, false, false, K::Up, "Up"),
                chord(true, false, false, false, K::p, "p"),
            ],
            down: vec![
                chord(false, false, false, false, K::Down, "Down"),
                chord(true, false, false, false, K::n, "n"),
            ],
            page_up: vec![chord(false, false, false, false, K::Page_Up, "Page_Up")],
            page_down: vec![chord(false, false, false, false, K::Page_Down, "Page_Down")],
            home: vec![chord(false, false, false, false, K::Home, "Home")],
            end: vec![chord(false, false, false, false, K::End, "End")],
            close: vec![chord(false, false, false, false, K::Escape, "Escape")],
            accept: vec![
                chord(false, false, false, false, K::Return, "Return"),
                chord(false, false, false, false, K::KP_Enter, "KP_Enter"),
            ],
            mode: vec![chord(false, false, false, false, K::Tab, "Tab")],
            random: vec![chord(false, true, false, false, K::r, "r")],
            rescan: vec![chord(true, false, false, false, K::r, "r")],
            output: vec![chord(false, true, false, false, K::o, "o")],
            paste: vec![chord(true, false, false, false, K::v, "v")],
            clear: vec![chord(true, false, false, false, K::u, "u")],
            delete_word: vec![chord(true, false, false, false, K::w, "w")],
            cursor_home: vec![chord(true, false, false, false, K::a, "a")],
            cursor_end: vec![chord(true, false, false, false, K::e, "e")],
            delete_backward: vec![chord(false, false, false, false, K::BackSpace, "BackSpace")],
            delete_forward: vec![chord(false, false, false, false, K::Delete, "Delete")],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DebounceMode {
    Adaptive,
    Fixed,
}

#[derive(Debug, Clone, Copy)]
pub struct SuggestionConfig {
    pub enabled: bool,
    pub mode: DebounceMode,
    pub fixed_ms: u64,
    pub fast_ms: u64,
    pub normal_ms: u64,
    pub slow_ms: u64,
    pub congestion_ms: u64,
    pub cache_enabled: bool,
    pub cache_entries: usize,
    pub cache_bytes: usize,
    pub prefix_filter: bool,
    pub concurrency: usize,
}
impl Default for SuggestionConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: DebounceMode::Adaptive,
            fixed_ms: 150,
            fast_ms: 85,
            normal_ms: 110,
            slow_ms: 130,
            congestion_ms: 225,
            cache_enabled: true,
            cache_entries: 32,
            cache_bytes: 32768,
            prefix_filter: true,
            concurrency: 2,
        }
    }
}
#[derive(Debug, Clone)]
pub struct EngineConfig {
    pub key: String,
    pub prefix: String,
    pub name: String,
    pub search_url: String,
    pub suggest_url: Option<String>,
}
#[derive(Debug, Clone, Default)]
pub struct SearchEngines {
    pub default_engine: Option<String>,
    pub position: Option<Position>,
    pub engines: Vec<EngineConfig>,
}
#[derive(Debug, Clone)]
pub struct PerformanceConfig {
    pub font_file: Option<PathBuf>,
    pub icon_cache_bytes: usize,
    pub icon_cache_entries: usize,
    pub incremental_search: bool,
    pub smart_case: Option<bool>,
}
impl Default for PerformanceConfig {
    fn default() -> Self {
        Self {
            font_file: None,
            icon_cache_bytes: 2 * 1024 * 1024,
            icon_cache_entries: 128,
            incremental_search: true,
            smart_case: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    pub config_version: u32,
    pub font_families: Vec<String>,
    pub font_size: f32,
    pub theme_name: String,
    pub terminal: Vec<String>,
    pub namespace: String,
    pub icon_theme: String,
    pub use_bold: bool,
    pub window: WindowConfig,
    pub colors: Colors,
    pub search: SearchConfig,
    pub apps: AppsConfig,
    pub effects: EffectsConfig,
    pub wallpaper: WallpaperConfig,
    pub keybinds: Keybinds,
    pub suggestions: SuggestionConfig,
    pub search_engines: SearchEngines,
    pub performance: PerformanceConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            config_version: 1,
            font_families: vec![
                "ComicShannsMono Nerd Font Mono".into(),
                "JetBrainsMono Nerd Font".into(),
            ],
            font_size: 15.0,
            theme_name: "tokyo-night".into(),
            terminal: vec!["kitty".into(), "-e".into()],
            namespace: "foto".into(),
            icon_theme: "Adwaita".into(),
            use_bold: true,
            window: WindowConfig::default(),
            colors: Colors::default(),
            search: SearchConfig::default(),
            apps: AppsConfig::default(),
            effects: EffectsConfig::default(),
            wallpaper: WallpaperConfig::default(),
            keybinds: Keybinds::default(),
            suggestions: SuggestionConfig::default(),
            search_engines: SearchEngines::default(),
            performance: PerformanceConfig::default(),
        }
    }
}

#[derive(Debug)]
pub struct ConfigError {
    pub path: PathBuf,
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub message: String,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.line, self.column) {
            (Some(line), Some(column)) => {
                write!(
                    f,
                    "{}:{}:{}: {}",
                    self.path.display(),
                    line,
                    column,
                    self.message
                )
            }
            _ => write!(f, "{}: {}", self.path.display(), self.message),
        }
    }
}

impl std::error::Error for ConfigError {}

impl ConfigError {
    fn new(path: &Path, message: impl Into<String>) -> Self {
        Self {
            path: path.to_path_buf(),
            line: None,
            column: None,
            message: message.into(),
        }
    }

    fn at(path: &Path, source: &str, span: miette::SourceSpan, message: impl Into<String>) -> Self {
        let offset = span.offset().min(source.len());
        let (line, column) = line_col(source, offset);
        Self {
            path: path.to_path_buf(),
            line: Some(line),
            column: Some(column),
            message: message.into(),
        }
    }
}

fn line_col(source: &str, offset: usize) -> (usize, usize) {
    let mut line = 1;
    let mut column = 1;
    for (idx, ch) in source.char_indices() {
        if idx >= offset {
            break;
        }
        if ch == '\n' {
            line += 1;
            column = 1;
        } else {
            column += 1;
        }
    }
    (line, column)
}

pub fn config_path(explicit: Option<&Path>) -> PathBuf {
    if let Some(path) = explicit {
        return path.to_path_buf();
    }
    if let Ok(path) = std::env::var("FOTO_CONFIG")
        && !path.is_empty()
    {
        return PathBuf::from(path);
    }
    dirs::config_dir()
        .map(|p| p.join("foto/config.kdl"))
        .unwrap_or_else(|| PathBuf::from("~/.config/foto/config.kdl"))
}

impl Config {
    /// The fully commented example configuration shipped with foto.
    pub fn template() -> &'static str {
        include_str!("../assets/config.example.kdl")
    }

    /// Load the config from disk. A missing file yields defaults.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let source = match std::fs::read_to_string(path) {
            Ok(source) => source,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => return Err(ConfigError::new(path, format!("cannot read config: {err}"))),
        };
        Self::parse(path, &source)
    }

    pub fn parse(path: &Path, source: &str) -> Result<Self, ConfigError> {
        Self::parse_over(path, source, Self::default(), false)
    }

    /// Apply only the explicitly supplied keys over the embedded native profile.
    pub fn native_overrides(self, path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(source) => match Self::parse_over(path, &source, self.clone(), true) {
                Ok(config) => config,
                Err(err) => {
                    eprintln!("foto: ignoring invalid native config: {err}");
                    self
                }
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => self,
            Err(err) => {
                eprintln!("foto: cannot read {}: {err}", path.display());
                self
            }
        }
    }

    fn parse_over(
        path: &Path,
        source: &str,
        mut config: Self,
        native: bool,
    ) -> Result<Self, ConfigError> {
        let doc = KdlDocument::parse(source).map_err(|err| {
            // kdl diagnostics point at the offending range; report its start.
            let mut error = ConfigError::new(path, format!("invalid KDL: {err}"));
            if let Some(diag) = err.diagnostics.first() {
                let offset = diag.span.offset().min(source.len());
                let (line, column) = line_col(source, offset);
                error.line = Some(line);
                error.column = Some(column);
            }
            error
        })?;
        for node in doc.nodes() {
            let name = node.name().value();
            match name {
                "config-version" => {
                    config.config_version = int_arg(path, source, node, 0)?.max(0) as u32;
                    if config.config_version > 1 {
                        return Err(ConfigError::at(
                            path,
                            source,
                            node.span(),
                            format!(
                                "config-version {} is newer than this build supports (1)",
                                config.config_version
                            ),
                        ));
                    }
                }
                "font" => {
                    let mut families = Vec::new();
                    for entry in node.entries() {
                        if entry.name().is_none() {
                            if let Some(value) = entry.value().as_string() {
                                families.push(value.to_string());
                            }
                        } else if entry.name().map(|n| n.value()) == Some("size") {
                            config.font_size = float_value(path, source, node, entry)? as f32;
                        } else {
                            return Err(unknown(path, source, node, entry));
                        }
                    }
                    if families.is_empty() {
                        return Err(ConfigError::at(
                            path,
                            source,
                            node.span(),
                            "font needs at least one family name",
                        ));
                    }
                    config.font_families = families;
                }
                "font-size" => config.font_size = float_arg(path, source, node, 0)? as f32,
                "theme" => config.theme_name = string_arg(path, source, node, 0)?.to_string(),
                "terminal" => {
                    let raw = string_arg(path, source, node, 0)?;
                    config.terminal = shell_words::split(raw).map_err(|err| {
                        ConfigError::at(
                            path,
                            source,
                            node.span(),
                            format!("invalid terminal: {err}"),
                        )
                    })?;
                    if config.terminal.is_empty() {
                        return Err(ConfigError::at(
                            path,
                            source,
                            node.span(),
                            "terminal cannot be empty",
                        ));
                    }
                }
                "namespace" => config.namespace = string_arg(path, source, node, 0)?.to_string(),
                "icon-theme" => config.icon_theme = string_arg(path, source, node, 0)?.to_string(),
                "use-bold" => config.use_bold = bool_arg(path, source, node, 0)?,
                "window" => config.window = parse_window(path, source, node, config.window)?,
                "colors" => {
                    config.colors = parse_colors(path, source, node, config.colors.clone())?
                }
                "search" => config.search = parse_search(path, source, node, config.search)?,
                "apps" => config.apps = parse_apps(path, source, node)?,
                "effects" => config.effects = parse_effects(path, source, node)?,
                "keybinds" => config.keybinds = parse_keybinds(path, source, node)?,
                "wallpaper" => config.wallpaper = parse_wallpaper(path, source, node)?,
                "suggestions" => {
                    config.suggestions = parse_suggestions(path, source, node, config.suggestions)?
                }
                "search-engines" => config.search_engines = parse_engines(path, source, node)?,
                "performance" => {
                    config.performance = parse_performance(path, source, node, config.performance)?
                }
                other => {
                    return Err(ConfigError::at(
                        path,
                        source,
                        node.span(),
                        format!("unknown key '{other}'"),
                    ));
                }
            }
        }

        if !native || doc.get("theme").is_some() {
            match Theme::builtin(&config.theme_name) {
                Some(theme) => config.colors = theme.colors,
                None => match custom_theme_colors(path, &config.theme_name)? {
                    Some(colors) => config.colors = colors,
                    None => {
                        return Err(ConfigError::new(
                            path,
                            format!(
                                "unknown theme '{}' (built-in: {}; or put colors in {}/themes/{}.kdl)",
                                config.theme_name,
                                Theme::builtin_names().join(", "),
                                path.parent().unwrap_or(Path::new(".")).display(),
                                config.theme_name
                            ),
                        ));
                    }
                },
            }
        }
        // Colors in the file override the theme, so re-apply them.
        for node in doc.nodes() {
            if node.name().value() == "colors" {
                config.colors = parse_colors(path, source, node, config.colors.clone())?;
            }
        }

        if let Some(smart_case) = config.performance.smart_case {
            config.search.smart_case = smart_case;
        }
        validate(path, &config)?;
        Ok(config)
    }

    pub fn terminal_command(&self, argv: &[String]) -> Vec<String> {
        let mut out = self.terminal.clone();
        out.extend(argv.iter().cloned());
        out
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Apps,
    Wallpapers,
}

/// Load a colors-only theme from <config-dir>/themes/<name>.kdl.
pub fn custom_theme_colors(config_path: &Path, name: &str) -> Result<Option<Colors>, ConfigError> {
    custom_theme_inner(config_path, name, 0)
}

fn custom_theme_inner(
    config_path: &Path,
    name: &str,
    depth: usize,
) -> Result<Option<Colors>, ConfigError> {
    if depth > 8 {
        return Err(ConfigError::new(
            config_path,
            "theme inheritance is too deep (cycle?)",
        ));
    }
    if name.is_empty() || name.contains('/') || name.contains('\\') {
        return Ok(None);
    }
    let theme_path = config_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("themes")
        .join(format!("{name}.kdl"));
    if !theme_path.is_file() {
        return Ok(None);
    }
    let source = std::fs::read_to_string(&theme_path)
        .map_err(|err| ConfigError::new(&theme_path, format!("cannot read theme: {err}")))?;
    let doc = KdlDocument::parse(&source)
        .map_err(|err| ConfigError::new(&theme_path, format!("invalid theme KDL: {err}")))?;
    for node in doc.nodes() {
        let key = node.name().value();
        if key != "base" && key != "colors" {
            return Err(ConfigError::at(
                &theme_path,
                &source,
                node.span(),
                format!("unknown theme key '{key}' (expected base or colors)"),
            ));
        }
    }

    let base = doc
        .get("base")
        .and_then(|node| node.entries().first())
        .and_then(|entry| entry.value().as_string());
    let mut colors = match base {
        Some(base) => match Theme::builtin(base) {
            Some(theme) => theme.colors,
            None => match custom_theme_inner(config_path, base, depth + 1)? {
                Some(colors) => colors,
                None => {
                    return Err(ConfigError::new(
                        &theme_path,
                        format!("unknown base theme '{base}'"),
                    ));
                }
            },
        },
        None => Colors::default(),
    };
    match doc.get("colors") {
        Some(node) => {
            colors = parse_colors(&theme_path, &source, node, colors)?;
        }
        None if base.is_none() => {
            return Err(ConfigError::new(
                &theme_path,
                "theme files need a colors { ... } block or a base theme",
            ));
        }
        None => {}
    }
    Ok(Some(colors))
}

fn parse_window(
    path: &Path,
    source: &str,
    node: &KdlNode,
    mut window: WindowConfig,
) -> Result<WindowConfig, ConfigError> {
    let children = node.children().ok_or_else(|| {
        ConfigError::at(path, source, node.span(), "window needs a { ... } block")
    })?;
    for child in children.nodes() {
        let name = child.name().value();
        match name {
            "width" => window.width = uint(path, source, child, 0)?,
            "height" => window.height = uint(path, source, child, 0)?,
            "position" => {
                window.position = match string_arg(path, source, child, 0)? {
                    "center" => Position::Center,
                    "top" => Position::Top,
                    "bottom" => Position::Bottom,
                    other => {
                        return Err(ConfigError::at(
                            path,
                            source,
                            child.span(),
                            format!("position must be center, top or bottom (got '{other}')"),
                        ));
                    }
                }
            }
            "margin-x" => window.margin_x = int_arg(path, source, child, 0)? as i32,
            "margin-y" => window.margin_y = int_arg(path, source, child, 0)? as i32,
            "padding" => window.padding = int_arg(path, source, child, 0)? as i32,
            "radius" => window.radius = float_arg(path, source, child, 0)? as f32,
            "border-width" => window.border_width = float_arg(path, source, child, 0)? as f32,
            "icon-size" => window.icon_size = float_arg(path, source, child, 0)? as f32,
            "line-height" => window.line_height = float_arg(path, source, child, 0)? as f32,
            "gap" => window.gap = float_arg(path, source, child, 0)? as f32,
            "row-height" => window.row_height = float_arg(path, source, child, 0)? as f32,
            "selection-radius" => {
                window.selection_radius = float_arg(path, source, child, 0)? as f32
            }
            "selection-bar" => window.selection_bar = bool_arg(path, source, child, 0)?,
            "show-selection-counter" => {
                window.show_selection_counter = bool_arg(path, source, child, 0)?
            }
            "animation-duration-ms" => {
                window.animation_duration_ms = int_arg(path, source, child, 0)?.clamp(0, 500) as u32
            }
            "auto-height" => window.auto_height = bool_arg(path, source, child, 0)?,
            "icon-background" => window.icon_background = bool_arg(path, source, child, 0)?,
            "close-on-focus-loss" => window.close_on_focus_loss = bool_arg(path, source, child, 0)?,
            "hide-before-typing" => window.hide_before_typing = bool_arg(path, source, child, 0)?,
            "animations" => window.animations = bool_arg(path, source, child, 0)?,
            "prompt" => window.prompt = string_arg(path, source, child, 0)?.to_string(),
            "placeholder" => window.placeholder = string_arg(path, source, child, 0)?.to_string(),
            other => return Err(unknown_key(path, source, child, other)),
        }
    }
    Ok(window)
}

fn parse_colors(
    path: &Path,
    source: &str,
    node: &KdlNode,
    mut colors: Colors,
) -> Result<Colors, ConfigError> {
    for entry in node.entries() {
        if entry.name().is_some() {
            return Err(unknown(path, source, node, entry));
        }
    }
    let children = node.children().ok_or_else(|| {
        ConfigError::at(path, source, node.span(), "colors needs a { ... } block")
    })?;
    for child in children.nodes() {
        if !child.entries().iter().all(|e| e.name().is_none()) {
            return Err(ConfigError::at(
                path,
                source,
                child.span(),
                format!("colors.{} takes one value", child.name().value()),
            ));
        }
        let raw = string_arg(path, source, child, 0)?;
        let color =
            Color::parse(raw).map_err(|err| ConfigError::at(path, source, child.span(), err))?;
        match child.name().value() {
            "background" => colors.background = color,
            "text" => colors.text = color,
            "prompt" => colors.prompt = color,
            "input" => colors.input = color,
            "placeholder" => colors.placeholder = color,
            "match" => colors.matched = color,
            "selection" => colors.selection = color,
            "selection-text" => colors.selection_text = color,
            "selection-match" => colors.selection_match = color,
            "border" => colors.border = color,
            "counter" => colors.counter = color,
            "message" => colors.message = color,
            "background-2" => colors.background_2 = color,
            "accent" => colors.accent = color,
            "icon-tile" => colors.icon_tile = color,
            other => return Err(unknown_key(path, source, child, other)),
        }
    }
    Ok(colors)
}

fn parse_search(
    path: &Path,
    source: &str,
    node: &KdlNode,
    mut search: SearchConfig,
) -> Result<SearchConfig, ConfigError> {
    let children = node.children().ok_or_else(|| {
        ConfigError::at(path, source, node.span(), "search needs a { ... } block")
    })?;
    for child in children.nodes() {
        match child.name().value() {
            "mode" => {
                search.mode = match string_arg(path, source, child, 0)? {
                    "fzf" => MatchMode::Fzf,
                    "smart" => MatchMode::Smart,
                    "substring" => MatchMode::Substring,
                    "exact" => MatchMode::Exact,
                    other => {
                        return Err(ConfigError::at(
                            path,
                            source,
                            child.span(),
                            format!("search mode must be fzf, substring or exact (got '{other}')"),
                        ));
                    }
                }
            }
            "smart-case" => search.smart_case = bool_arg(path, source, child, 0)?,
            "fields" => {
                let mut fields = Vec::new();
                for entry in child.entries() {
                    if entry.name().is_some() {
                        return Err(unknown(path, source, child, entry));
                    }
                    fields.push(
                        entry
                            .value()
                            .as_string()
                            .ok_or_else(|| {
                                ConfigError::at(
                                    path,
                                    source,
                                    entry.span(),
                                    "fields entries must be strings",
                                )
                            })?
                            .to_string(),
                    );
                }
                if fields.is_empty() {
                    return Err(ConfigError::at(
                        path,
                        source,
                        child.span(),
                        "fields needs at least one field",
                    ));
                }
                search.fields = fields;
            }
            "min-fuzzy-length" => search.min_fuzzy_length = uint(path, source, child, 0)? as usize,
            "history" => search.history = bool_arg(path, source, child, 0)?,
            other => return Err(unknown_key(path, source, child, other)),
        }
    }
    Ok(search)
}

fn block<'a>(path: &Path, source: &str, node: &'a KdlNode) -> Result<&'a [KdlNode], ConfigError> {
    node.children()
        .map(KdlDocument::nodes)
        .ok_or_else(|| ConfigError::at(path, source, node.span(), "expected a block"))
}
fn parse_suggestions(
    path: &Path,
    source: &str,
    node: &KdlNode,
    mut cfg: SuggestionConfig,
) -> Result<SuggestionConfig, ConfigError> {
    for child in block(path, source, node)? {
        let number = |lo, hi| int_arg(path, source, child, 0).map(|n| n.clamp(lo, hi) as u64);
        let boolean = || bool_arg(path, source, child, 0);
        match child.name().value() {
            "enabled" => cfg.enabled = boolean()?,
            "debounce-mode" => {
                cfg.mode = match string_arg(path, source, child, 0)? {
                    "adaptive" => DebounceMode::Adaptive,
                    "fixed" => DebounceMode::Fixed,
                    _ => {
                        return Err(ConfigError::at(
                            path,
                            source,
                            child.span(),
                            "debounce-mode must be adaptive or fixed",
                        ));
                    }
                }
            }
            "fixed-debounce-ms" => cfg.fixed_ms = number(85, 250)?,
            "adaptive-fast-ms" => cfg.fast_ms = number(85, 250)?,
            "adaptive-normal-ms" => cfg.normal_ms = number(85, 250)?,
            "adaptive-slow-ms" => cfg.slow_ms = number(85, 250)?,
            "adaptive-congestion-ms" => cfg.congestion_ms = number(85, 250)?,
            "cache-enabled" => cfg.cache_enabled = boolean()?,
            "cache-max-entries" => cfg.cache_entries = number(1, 32)? as usize,
            "cache-max-bytes" => cfg.cache_bytes = number(1, 32768)? as usize,
            "prefix-filter-enabled" => cfg.prefix_filter = boolean()?,
            "max-concurrent-requests" => cfg.concurrency = number(1, 2)? as usize,
            other => return Err(unknown_key(path, source, child, other)),
        }
    }
    cfg.normal_ms = cfg.normal_ms.max(cfg.fast_ms);
    cfg.slow_ms = cfg.slow_ms.max(cfg.normal_ms);
    cfg.congestion_ms = cfg.congestion_ms.max(cfg.slow_ms);
    Ok(cfg)
}
fn parse_performance(
    path: &Path,
    source: &str,
    node: &KdlNode,
    mut cfg: PerformanceConfig,
) -> Result<PerformanceConfig, ConfigError> {
    for child in block(path, source, node)? {
        match child.name().value() {
            "font-file" => {
                let raw = string_arg(path, source, child, 0)?;
                cfg.font_file = if raw.is_empty() {
                    None
                } else if let Some(rel) = raw.strip_prefix("~/") {
                    dirs::home_dir().map(|home| home.join(rel))
                } else if Path::new(raw).is_absolute() {
                    Some(PathBuf::from(raw))
                } else {
                    return Err(ConfigError::at(
                        path,
                        source,
                        child.span(),
                        "font-file must be an absolute path or ~/ path",
                    ));
                };
            }
            "icon-cache-max-bytes" => {
                cfg.icon_cache_bytes =
                    int_arg(path, source, child, 0)?.clamp(0, 2 * 1024 * 1024) as usize
            }
            "icon-cache-max-entries" => {
                cfg.icon_cache_entries = int_arg(path, source, child, 0)?.clamp(0, 128) as usize
            }
            "incremental-search" => cfg.incremental_search = bool_arg(path, source, child, 0)?,
            "smart-case" => cfg.smart_case = Some(bool_arg(path, source, child, 0)?),
            other => return Err(unknown_key(path, source, child, other)),
        }
    }
    Ok(cfg)
}
fn parse_engines(path: &Path, source: &str, node: &KdlNode) -> Result<SearchEngines, ConfigError> {
    let mut cfg = SearchEngines::default();
    for child in block(path, source, node)? {
        match child.name().value() {
            "default-engine" => {
                cfg.default_engine = Some(string_arg(path, source, child, 0)?.to_owned())
            }
            "position" => {
                cfg.position = Some(match string_arg(path, source, child, 0)? {
                    "top" => Position::Top,
                    "bottom" => Position::Bottom,
                    "center" => Position::Center,
                    _ => {
                        return Err(ConfigError::at(
                            path,
                            source,
                            child.span(),
                            "position must be top, bottom or center",
                        ));
                    }
                })
            }
            "engine" => {
                let key = string_arg(path, source, child, 0)?.to_owned();
                let mut e = EngineConfig {
                    prefix: key.clone(),
                    name: key.clone(),
                    key,
                    search_url: String::new(),
                    suggest_url: None,
                };
                for field in block(path, source, child)? {
                    let value = string_arg(path, source, field, 0)?.to_owned();
                    match field.name().value() {
                        "prefix" => e.prefix = value,
                        "name" => e.name = value,
                        "search-url" => e.search_url = value,
                        "suggest-url" => e.suggest_url = Some(value),
                        other => return Err(unknown_key(path, source, field, other)),
                    }
                }
                let valid_key = |k: &str| {
                    !k.is_empty()
                        && k.len() <= 48
                        && k.bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                };
                let valid_url = |u: &str| {
                    u.starts_with("https://")
                        && u.len() <= 2048
                        && u.matches("{query}").count() == 1
                        && !u
                            .chars()
                            .any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '\\')
                };
                if !valid_key(&e.key)
                    || !valid_key(&e.prefix)
                    || e.name.is_empty()
                    || e.name.len() > 96
                    || e.name.chars().any(char::is_control)
                    || !valid_url(&e.search_url)
                    || e.suggest_url.as_deref().is_some_and(|u| !valid_url(u))
                    || crate::web_search::reserved_engine_key(&e.key)
                    || crate::web_search::reserved_engine_key(&e.prefix)
                    || cfg.engines.iter().any(|old| {
                        old.key == e.key
                            || old.key == e.prefix
                            || old.prefix == e.key
                            || old.prefix == e.prefix
                    })
                    || cfg.engines.len() >= 32
                {
                    return Err(ConfigError::at(
                        path,
                        source,
                        child.span(),
                        "invalid or duplicate custom search engine",
                    ));
                }
                cfg.engines.push(e);
            }
            other => return Err(unknown_key(path, source, child, other)),
        }
    }
    if let Some(key) = cfg.default_engine.as_deref()
        && !crate::web_search::engine_exists(&cfg, key)
    {
        return Err(ConfigError::at(
            path,
            source,
            node.span(),
            "unknown default-engine",
        ));
    }
    Ok(cfg)
}

fn parse_apps(path: &Path, source: &str, node: &KdlNode) -> Result<AppsConfig, ConfigError> {
    let mut apps = AppsConfig::default();
    let children = node
        .children()
        .ok_or_else(|| ConfigError::at(path, source, node.span(), "apps needs a { ... } block"))?;
    for child in children.nodes() {
        match child.name().value() {
            "filter-desktop" => apps.filter_desktop = bool_arg(path, source, child, 0)?,
            "show-actions" => apps.show_actions = bool_arg(path, source, child, 0)?,
            "activation" => apps.activation = bool_arg(path, source, child, 0)?,
            other => return Err(unknown_key(path, source, child, other)),
        }
    }
    Ok(apps)
}

fn parse_keybinds(path: &Path, source: &str, node: &KdlNode) -> Result<Keybinds, ConfigError> {
    let mut keybinds = Keybinds::default();
    let children = node.children().ok_or_else(|| {
        ConfigError::at(path, source, node.span(), "keybinds needs a { ... } block")
    })?;
    for child in children.nodes() {
        let list = match child.name().value() {
            "up" => &mut keybinds.up,
            "down" => &mut keybinds.down,
            "page-up" => &mut keybinds.page_up,
            "page-down" => &mut keybinds.page_down,
            "home" => &mut keybinds.home,
            "end" => &mut keybinds.end,
            "close" => &mut keybinds.close,
            "accept" => &mut keybinds.accept,
            "mode" => &mut keybinds.mode,
            "random" => &mut keybinds.random,
            "rescan" => &mut keybinds.rescan,
            "output" => &mut keybinds.output,
            "paste" => &mut keybinds.paste,
            "clear" => &mut keybinds.clear,
            "delete-word" => &mut keybinds.delete_word,
            "cursor-home" => &mut keybinds.cursor_home,
            "cursor-end" => &mut keybinds.cursor_end,
            "delete-backward" => &mut keybinds.delete_backward,
            "delete-forward" => &mut keybinds.delete_forward,
            other => return Err(unknown_key(path, source, child, other)),
        };
        list.clear();
        for entry in child.entries() {
            if entry.name().is_some() {
                return Err(unknown(path, source, child, entry));
            }
            let raw = entry.value().as_string().ok_or_else(|| {
                ConfigError::at(path, source, entry.span(), "keybind values must be strings")
            })?;
            list.push(parse_chord(path, source, entry.span(), raw)?);
        }
        if list.is_empty() {
            return Err(ConfigError::at(
                path,
                source,
                child.span(),
                format!("keybinds.{} needs at least one key", child.name().value()),
            ));
        }
    }
    Ok(keybinds)
}

pub fn parse_cli_chord(raw: &str) -> Result<KeyChord, String> {
    parse_chord(Path::new("command-line"), raw, (0, raw.len()).into(), raw)
        .map_err(|err| err.to_string())
}

fn parse_chord(
    path: &Path,
    source: &str,
    span: miette::SourceSpan,
    raw: &str,
) -> Result<KeyChord, ConfigError> {
    let mut tokens: Vec<&str> = raw.split('+').map(str::trim).collect();
    let Some(key) = tokens.pop() else {
        return Err(ConfigError::at(path, source, span, "empty key binding"));
    };
    if key.is_empty() {
        return Err(ConfigError::at(path, source, span, "empty key name"));
    }
    let (mut ctrl, mut alt, mut shift, mut logo) = (false, false, false, false);
    for token in tokens {
        match token.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => ctrl = true,
            "alt" | "meta" => alt = true,
            "shift" => shift = true,
            "super" | "logo" | "win" => logo = true,
            other => {
                return Err(ConfigError::at(
                    path,
                    source,
                    span,
                    format!("unknown modifier '{other}' (use ctrl, alt, shift or super)"),
                ));
            }
        }
    }
    let (keysym, name) = key_from_name(key).ok_or_else(|| {
        ConfigError::at(
            path,
            source,
            span,
            format!("unknown key '{key}' (use a single character or a name such as Return)"),
        )
    })?;
    Ok(KeyChord {
        ctrl,
        alt,
        shift,
        logo,
        keysym: keysym.raw(),
        name,
    })
}

fn key_from_name(name: &str) -> Option<(smithay_client_toolkit::seat::keyboard::Keysym, String)> {
    use smithay_client_toolkit::seat::keyboard::Keysym as K;
    let lower = name.to_ascii_lowercase();
    let named = match lower.as_str() {
        "return" | "enter" => Some((K::Return, "Return")),
        "kp_enter" | "kp-enter" => Some((K::KP_Enter, "KP_Enter")),
        "escape" | "esc" => Some((K::Escape, "Escape")),
        "tab" => Some((K::Tab, "Tab")),
        "backspace" => Some((K::BackSpace, "BackSpace")),
        "delete" | "del" => Some((K::Delete, "Delete")),
        "insert" => Some((K::Insert, "Insert")),
        "up" => Some((K::Up, "Up")),
        "down" => Some((K::Down, "Down")),
        "left" => Some((K::Left, "Left")),
        "right" => Some((K::Right, "Right")),
        "home" => Some((K::Home, "Home")),
        "end" => Some((K::End, "End")),
        "page_up" | "page-up" | "pageup" | "prior" => Some((K::Page_Up, "Page_Up")),
        "page_down" | "page-down" | "pagedown" | "next" => Some((K::Page_Down, "Page_Down")),
        "space" => Some((K::space, "space")),
        "menu" => Some((K::Menu, "Menu")),
        "f1" => Some((K::F1, "F1")),
        "f2" => Some((K::F2, "F2")),
        "f3" => Some((K::F3, "F3")),
        "f4" => Some((K::F4, "F4")),
        "f5" => Some((K::F5, "F5")),
        "f6" => Some((K::F6, "F6")),
        "f7" => Some((K::F7, "F7")),
        "f8" => Some((K::F8, "F8")),
        "f9" => Some((K::F9, "F9")),
        "f10" => Some((K::F10, "F10")),
        "f11" => Some((K::F11, "F11")),
        "f12" => Some((K::F12, "F12")),
        _ => None,
    };
    if let Some((keysym, canonical)) = named {
        return Some((keysym, canonical.to_string()));
    }
    let mut chars = name.chars();
    let first = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    Some((K::new(first as u32), first.to_string()))
}

fn chord_string(chord: &KeyChord) -> String {
    let mut value = String::new();
    if chord.ctrl {
        value.push_str("Ctrl+");
    }
    if chord.alt {
        value.push_str("Alt+");
    }
    if chord.shift {
        value.push_str("Shift+");
    }
    if chord.logo {
        value.push_str("Super+");
    }
    value.push_str(&chord.name);
    value
}

fn parse_effects(path: &Path, source: &str, node: &KdlNode) -> Result<EffectsConfig, ConfigError> {
    let mut effects = EffectsConfig::default();
    let children = node.children().ok_or_else(|| {
        ConfigError::at(path, source, node.span(), "effects needs a { ... } block")
    })?;
    for child in children.nodes() {
        match child.name().value() {
            "gradient" => effects.gradient = bool_arg(path, source, child, 0)?,
            "gradient-angle" => effects.gradient_angle = float_arg(path, source, child, 0)? as f32,
            "fade" => effects.fade = bool_arg(path, source, child, 0)?,
            "fade-ms" => effects.fade_ms = uint(path, source, child, 0)?,
            "selection-glow" => effects.selection_glow = bool_arg(path, source, child, 0)?,
            "top-highlight" => effects.top_highlight = bool_arg(path, source, child, 0)?,
            other => return Err(unknown_key(path, source, child, other)),
        }
    }
    Ok(effects)
}

fn parse_wallpaper(
    path: &Path,
    source: &str,
    node: &KdlNode,
) -> Result<WallpaperConfig, ConfigError> {
    let mut wallpaper = WallpaperConfig::default();
    let children = node.children().ok_or_else(|| {
        ConfigError::at(path, source, node.span(), "wallpaper needs a { ... } block")
    })?;
    for child in children.nodes() {
        match child.name().value() {
            "dir" => {
                wallpaper.dir = expand_tilde(string_arg(path, source, child, 0)?);
            }
            "recursive" => wallpaper.recursive = bool_arg(path, source, child, 0)?,
            "extensions" => {
                let mut extensions = Vec::new();
                for entry in child.entries() {
                    if entry.name().is_some() {
                        return Err(unknown(path, source, child, entry));
                    }
                    extensions.push(
                        entry
                            .value()
                            .as_string()
                            .ok_or_else(|| {
                                ConfigError::at(
                                    path,
                                    source,
                                    entry.span(),
                                    "extensions entries must be strings",
                                )
                            })?
                            .trim_start_matches('.')
                            .to_ascii_lowercase(),
                    );
                }
                if extensions.is_empty() {
                    return Err(ConfigError::at(
                        path,
                        source,
                        child.span(),
                        "extensions needs at least one entry",
                    ));
                }
                wallpaper.extensions = extensions;
            }
            "backend" => {
                wallpaper.backend = match string_arg(path, source, child, 0)? {
                    "wally" => BackendKind::Wally,
                    "swaybg" => BackendKind::Swaybg,
                    "awww" => BackendKind::Awww,
                    "native" => BackendKind::Native,
                    "command" => BackendKind::Command,
                    other => {
                        return Err(ConfigError::at(
                            path,
                            source,
                            child.span(),
                            format!(
                                "backend must be wally, swaybg, awww, native or command (got '{other}')"
                            ),
                        ));
                    }
                }
            }
            "width" => wallpaper.width = uint(path, source, child, 0)?,
            "height" => wallpaper.height = uint(path, source, child, 0)?,
            "grid-size" => wallpaper.grid_size = float_arg(path, source, child, 0)? as f32,
            "columns" => wallpaper.columns = uint(path, source, child, 0)?,
            "preview" => wallpaper.preview = bool_arg(path, source, child, 0)?,
            "preview-width" => wallpaper.preview_width = float_arg(path, source, child, 0)? as f32,
            "close-after-apply" => wallpaper.close_after_apply = bool_arg(path, source, child, 0)?,
            "gap" => wallpaper.gap = float_arg(path, source, child, 0)? as f32,
            "label" => wallpaper.label = bool_arg(path, source, child, 0)?,
            "label-size" => wallpaper.label_size = float_arg(path, source, child, 0)? as f32,
            "current-marker" => wallpaper.current_marker = bool_arg(path, source, child, 0)?,
            "command" => {
                let mut argv = Vec::new();
                for entry in child.entries() {
                    if entry.name().is_some() {
                        return Err(unknown(path, source, child, entry));
                    }
                    argv.push(
                        entry
                            .value()
                            .as_string()
                            .ok_or_else(|| {
                                ConfigError::at(
                                    path,
                                    source,
                                    entry.span(),
                                    "command entries must be strings",
                                )
                            })?
                            .to_string(),
                    );
                }
                wallpaper.command = argv;
            }
            "shell-command" => {
                wallpaper.shell_command = Some(string_arg(path, source, child, 0)?.to_string())
            }
            "wally" => {
                let wally_children = child.children().ok_or_else(|| {
                    ConfigError::at(path, source, child.span(), "wally needs a { ... } block")
                })?;
                for wally_node in wally_children.nodes() {
                    match wally_node.name().value() {
                        "mode" => {
                            wallpaper.wally.mode = match string_arg(path, source, wally_node, 0)? {
                                "fill" => FillMode::Fill,
                                "fit" => FillMode::Fit,
                                "stretch" => FillMode::Stretch,
                                "center" => FillMode::Center,
                                "tile" => FillMode::Tile,
                                other => {
                                    return Err(ConfigError::at(
                                        path,
                                        source,
                                        wally_node.span(),
                                        format!("unknown wally mode '{other}'"),
                                    ));
                                }
                            }
                        }
                        "transition" => {
                            wallpaper.wally.transition =
                                match string_arg(path, source, wally_node, 0)? {
                                    "fade" => Transition::Fade,
                                    "wipe" => Transition::Wipe,
                                    other => {
                                        return Err(ConfigError::at(
                                            path,
                                            source,
                                            wally_node.span(),
                                            format!("unknown transition '{other}'"),
                                        ));
                                    }
                                }
                        }
                        "duration" => wallpaper.wally.duration = uint(path, source, wally_node, 0)?,
                        "replace" => {
                            wallpaper.wally.replace = bool_arg(path, source, wally_node, 0)?
                        }
                        other => return Err(unknown_key(path, source, wally_node, other)),
                    }
                }
            }
            other => return Err(unknown_key(path, source, child, other)),
        }
    }
    Ok(wallpaper)
}

fn validate(path: &Path, config: &Config) -> Result<(), ConfigError> {
    let check = |condition: bool, message: &str| -> Result<(), ConfigError> {
        if condition {
            Ok(())
        } else {
            Err(ConfigError::new(path, message.to_string()))
        }
    };
    check(
        config.window.width >= 120,
        "window.width must be at least 120",
    )?;
    check(
        config.window.height >= 80,
        "window.height must be at least 80",
    )?;
    check(
        config.window.radius >= 0.0,
        "window.radius cannot be negative",
    )?;
    check(
        config.window.padding >= 0,
        "window.padding cannot be negative",
    )?;
    check(
        config.window.icon_size > 0.0,
        "window.icon-size must be positive",
    )?;
    check(config.window.gap >= 0.0, "window.gap cannot be negative")?;
    check(
        config.window.row_height >= 0.0,
        "window.row-height cannot be negative",
    )?;
    check(
        config.window.selection_radius >= 0.0,
        "window.selection-radius cannot be negative",
    )?;
    check(
        config.wallpaper.gap >= 0.0,
        "wallpaper.gap cannot be negative",
    )?;
    check(
        config.wallpaper.label_size >= 0.0,
        "wallpaper.label-size cannot be negative",
    )?;
    check(
        config.wallpaper.preview_width >= 0.0,
        "wallpaper.preview-width cannot be negative",
    )?;
    check(
        config.effects.fade_ms <= 1000,
        "effects.fade-ms must be at most 1000",
    )?;
    check(config.font_size >= 6.0, "font size is too small")?;
    check(
        config.wallpaper.width >= 240,
        "wallpaper.width must be at least 240",
    )?;
    check(
        config.wallpaper.height >= 160,
        "wallpaper.height must be at least 160",
    )?;
    check(
        config.wallpaper.grid_size >= 32.0,
        "wallpaper.grid-size must be at least 32",
    )?;
    check(
        config.wallpaper.wally.duration <= 5000,
        "wally duration must be <= 5000 ms",
    )?;
    check(
        !config.namespace.trim().is_empty(),
        "namespace cannot be empty",
    )?;
    if config.wallpaper.backend == BackendKind::Command {
        check(
            !config.wallpaper.command.is_empty(),
            "wallpaper.backend \"command\" requires a command node",
        )?;
        check(
            config
                .wallpaper
                .command
                .iter()
                .any(|arg| arg.contains("{}")),
            "wallpaper.command needs a {} placeholder for the image path",
        )?;
    }
    Ok(())
}

pub fn which(program: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .map(|dir| dir.join(program))
        .find(|candidate| candidate.is_file())
}

fn expand_tilde(raw: &str) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/")
        && let Some(home) = dirs::home_dir()
    {
        return home.join(rest);
    }
    PathBuf::from(raw)
}

fn unknown(path: &Path, source: &str, node: &KdlNode, entry: &kdl::KdlEntry) -> ConfigError {
    let name = entry.name().map(|n| n.value()).unwrap_or("value");
    ConfigError::at(
        path,
        source,
        entry.span(),
        format!("unexpected entry '{name}' on {}", node.name().value()),
    )
}

fn unknown_key(path: &Path, source: &str, node: &KdlNode, key: &str) -> ConfigError {
    ConfigError::at(
        path,
        source,
        node.span(),
        format!("unknown key '{key}' in {}", node.name().value()),
    )
}

fn string_arg<'a>(
    path: &Path,
    source: &str,
    node: &'a KdlNode,
    index: usize,
) -> Result<&'a str, ConfigError> {
    let entry = node.entries().get(index).ok_or_else(|| {
        ConfigError::at(
            path,
            source,
            node.span(),
            format!("{} needs a string value", node.name().value()),
        )
    })?;
    entry.value().as_string().ok_or_else(|| {
        ConfigError::at(
            path,
            source,
            entry.span(),
            format!("{} needs a string value", node.name().value()),
        )
    })
}

fn int_arg(path: &Path, source: &str, node: &KdlNode, index: usize) -> Result<i64, ConfigError> {
    let entry = node.entries().get(index).ok_or_else(|| {
        ConfigError::at(
            path,
            source,
            node.span(),
            format!("{} needs a number", node.name().value()),
        )
    })?;
    entry
        .value()
        .as_integer()
        .map(|value| value as i64)
        .ok_or_else(|| {
            ConfigError::at(
                path,
                source,
                entry.span(),
                format!("{} needs a whole number", node.name().value()),
            )
        })
}

fn uint(path: &Path, source: &str, node: &KdlNode, index: usize) -> Result<u32, ConfigError> {
    let value = int_arg(path, source, node, index)?;
    if value < 0 {
        return Err(ConfigError::at(
            path,
            source,
            node.span(),
            format!("{} cannot be negative", node.name().value()),
        ));
    }
    Ok(value as u32)
}

fn float_arg(path: &Path, source: &str, node: &KdlNode, index: usize) -> Result<f64, ConfigError> {
    let entry = node.entries().get(index).ok_or_else(|| {
        ConfigError::at(
            path,
            source,
            node.span(),
            format!("{} needs a number", node.name().value()),
        )
    })?;
    entry
        .value()
        .as_float()
        .or_else(|| entry.value().as_integer().map(|value| value as f64))
        .ok_or_else(|| {
            ConfigError::at(
                path,
                source,
                entry.span(),
                format!("{} needs a number", node.name().value()),
            )
        })
}

fn float_value(
    path: &Path,
    source: &str,
    node: &KdlNode,
    entry: &kdl::KdlEntry,
) -> Result<f64, ConfigError> {
    entry
        .value()
        .as_float()
        .or_else(|| entry.value().as_integer().map(|value| value as f64))
        .ok_or_else(|| {
            ConfigError::at(
                path,
                source,
                entry.span(),
                format!("{}.size needs a number", node.name().value()),
            )
        })
}

fn bool_arg(path: &Path, source: &str, node: &KdlNode, index: usize) -> Result<bool, ConfigError> {
    let entry = node.entries().get(index).ok_or_else(|| {
        ConfigError::at(
            path,
            source,
            node.span(),
            format!("{} needs #true or #false", node.name().value()),
        )
    })?;
    entry.value().as_bool().ok_or_else(|| {
        ConfigError::at(
            path,
            source,
            entry.span(),
            format!("{} needs #true or #false", node.name().value()),
        )
    })
}

impl Config {
    /// Render the effective configuration back to KDL.
    pub fn to_kdl(&self) -> String {
        let mut out = String::new();
        out.push_str("config-version 1\n\n");
        out.push_str(&format!(
            "font {} size={}\n",
            self.font_families
                .iter()
                .map(|family| kdl_string(family))
                .collect::<Vec<_>>()
                .join(" "),
            self.font_size
        ));
        out.push_str(&format!("theme {}\n", kdl_string(&self.theme_name)));
        out.push_str(&format!(
            "terminal {}\n",
            kdl_string(&self.terminal.join(" "))
        ));
        out.push_str(&format!("namespace {}\n", kdl_string(&self.namespace)));
        out.push_str(&format!("icon-theme {}\n", kdl_string(&self.icon_theme)));
        out.push_str(&format!("use-bold #{}\n\n", self.use_bold));
        out.push_str("window {\n");
        out.push_str(&format!("    width {}\n", self.window.width));
        out.push_str(&format!("    height {}\n", self.window.height));
        out.push_str(&format!(
            "    position {}\n",
            match self.window.position {
                Position::Center => "\"center\"",
                Position::Top => "\"top\"",
                Position::Bottom => "\"bottom\"",
            }
        ));
        out.push_str(&format!("    margin-x {}\n", self.window.margin_x));
        out.push_str(&format!("    margin-y {}\n", self.window.margin_y));
        out.push_str(&format!("    padding {}\n", self.window.padding));
        out.push_str(&format!("    radius {}\n", self.window.radius));
        out.push_str(&format!("    border-width {}\n", self.window.border_width));
        out.push_str(&format!("    icon-size {}\n", self.window.icon_size));
        out.push_str(&format!("    line-height {}\n", self.window.line_height));
        out.push_str(&format!("    gap {}\n", self.window.gap));
        out.push_str(&format!("    row-height {}\n", self.window.row_height));
        out.push_str(&format!(
            "    selection-radius {}\n",
            self.window.selection_radius
        ));
        out.push_str(&format!(
            "    selection-bar #{}\n",
            self.window.selection_bar
        ));
        out.push_str(&format!("    auto-height #{}\n", self.window.auto_height));
        out.push_str(&format!(
            "    icon-background #{}\n",
            self.window.icon_background
        ));
        out.push_str(&format!(
            "    close-on-focus-loss #{}\n",
            self.window.close_on_focus_loss
        ));
        out.push_str(&format!(
            "    hide-before-typing #{}\n",
            self.window.hide_before_typing
        ));
        out.push_str(&format!("    animations #{}\n", self.window.animations));
        out.push_str(&format!(
            "    show-selection-counter #{}\n",
            self.window.show_selection_counter
        ));
        out.push_str(&format!(
            "    animation-duration-ms {}\n",
            self.window.animation_duration_ms
        ));
        out.push_str(&format!("    prompt {}\n", kdl_string(&self.window.prompt)));
        out.push_str(&format!(
            "    placeholder {}\n",
            kdl_string(&self.window.placeholder)
        ));
        out.push_str("}\n\n");
        out.push_str("colors {\n");
        let colors = [
            ("background", self.colors.background),
            ("text", self.colors.text),
            ("prompt", self.colors.prompt),
            ("input", self.colors.input),
            ("placeholder", self.colors.placeholder),
            ("match", self.colors.matched),
            ("selection", self.colors.selection),
            ("selection-text", self.colors.selection_text),
            ("selection-match", self.colors.selection_match),
            ("border", self.colors.border),
            ("counter", self.colors.counter),
            ("message", self.colors.message),
            ("background-2", self.colors.background_2),
            ("accent", self.colors.accent),
            ("icon-tile", self.colors.icon_tile),
        ];
        for (name, color) in colors {
            out.push_str(&format!(
                "    {} \"{:02x}{:02x}{:02x}{:02x}\"\n",
                name, color.0, color.1, color.2, color.3
            ));
        }
        out.push_str("}\n\n");
        out.push_str("search {\n");
        out.push_str(&format!(
            "    mode \"{}\"\n",
            match self.search.mode {
                MatchMode::Fzf => "fzf",
                MatchMode::Smart => "smart",
                MatchMode::Substring => "substring",
                MatchMode::Exact => "exact",
            }
        ));
        out.push_str(&format!("    smart-case #{}\n", self.search.smart_case));
        out.push_str(&format!(
            "    fields {}\n",
            self.search
                .fields
                .iter()
                .map(|field| kdl_string(field))
                .collect::<Vec<_>>()
                .join(" ")
        ));
        out.push_str(&format!(
            "    min-fuzzy-length {}\n",
            self.search.min_fuzzy_length
        ));
        out.push_str(&format!("    history #{}\n", self.search.history));
        out.push_str("}\n\n");
        let s = &self.suggestions;
        out.push_str(&format!("suggestions {{\n    enabled #{}\n    debounce-mode \"{}\"\n    fixed-debounce-ms {}\n    adaptive-fast-ms {}\n    adaptive-normal-ms {}\n    adaptive-slow-ms {}\n    adaptive-congestion-ms {}\n    cache-enabled #{}\n    cache-max-entries {}\n    cache-max-bytes {}\n    prefix-filter-enabled #{}\n    max-concurrent-requests {}\n}}\n\n",
            s.enabled, if s.mode == DebounceMode::Adaptive {"adaptive"} else {"fixed"}, s.fixed_ms, s.fast_ms, s.normal_ms, s.slow_ms, s.congestion_ms, s.cache_enabled, s.cache_entries, s.cache_bytes, s.prefix_filter, s.concurrency));
        out.push_str("search-engines {\n");
        if let Some(key) = &self.search_engines.default_engine {
            out.push_str(&format!("    default-engine {}\n", kdl_string(key)));
        }
        if let Some(position) = self.search_engines.position {
            out.push_str(&format!(
                "    position \"{}\"\n",
                match position {
                    Position::Top => "top",
                    Position::Bottom => "bottom",
                    Position::Center => "center",
                }
            ));
        }
        for e in &self.search_engines.engines {
            out.push_str(&format!(
                "    engine {} {{\n        prefix {}\n        name {}\n        search-url {}\n",
                kdl_string(&e.key),
                kdl_string(&e.prefix),
                kdl_string(&e.name),
                kdl_string(&e.search_url)
            ));
            if let Some(url) = &e.suggest_url {
                out.push_str(&format!("        suggest-url {}\n", kdl_string(url)));
            }
            out.push_str("    }\n");
        }
        out.push_str("}\n\nperformance {\n");
        let p = &self.performance;
        if let Some(path) = &p.font_file {
            out.push_str(&format!(
                "    font-file {}\n",
                kdl_string(&path.to_string_lossy())
            ));
        }
        out.push_str(&format!("    icon-cache-max-bytes {}\n    icon-cache-max-entries {}\n    incremental-search #{}\n", p.icon_cache_bytes, p.icon_cache_entries, p.incremental_search));
        if let Some(smart) = p.smart_case {
            out.push_str(&format!("    smart-case #{smart}\n"));
        }
        out.push_str("}\n\n");
        out.push_str("apps {\n");
        out.push_str(&format!(
            "    filter-desktop #{}\n",
            self.apps.filter_desktop
        ));
        out.push_str(&format!("    show-actions #{}\n", self.apps.show_actions));
        out.push_str(&format!("    activation #{}\n", self.apps.activation));
        out.push_str("}\n\n");
        out.push_str("effects {\n");
        out.push_str(&format!("    gradient #{}\n", self.effects.gradient));
        out.push_str(&format!(
            "    gradient-angle {}\n",
            self.effects.gradient_angle
        ));
        out.push_str(&format!("    fade #{}\n", self.effects.fade));
        out.push_str(&format!("    fade-ms {}\n", self.effects.fade_ms));
        out.push_str(&format!(
            "    selection-glow #{}\n",
            self.effects.selection_glow
        ));
        out.push_str(&format!(
            "    top-highlight #{}\n",
            self.effects.top_highlight
        ));
        out.push_str("}\n\n");
        out.push_str("keybinds {\n");
        let bindings: [(&str, &Vec<KeyChord>); 19] = [
            ("up", &self.keybinds.up),
            ("down", &self.keybinds.down),
            ("page-up", &self.keybinds.page_up),
            ("page-down", &self.keybinds.page_down),
            ("home", &self.keybinds.home),
            ("end", &self.keybinds.end),
            ("close", &self.keybinds.close),
            ("accept", &self.keybinds.accept),
            ("mode", &self.keybinds.mode),
            ("random", &self.keybinds.random),
            ("rescan", &self.keybinds.rescan),
            ("output", &self.keybinds.output),
            ("paste", &self.keybinds.paste),
            ("clear", &self.keybinds.clear),
            ("delete-word", &self.keybinds.delete_word),
            ("cursor-home", &self.keybinds.cursor_home),
            ("cursor-end", &self.keybinds.cursor_end),
            ("delete-backward", &self.keybinds.delete_backward),
            ("delete-forward", &self.keybinds.delete_forward),
        ];
        for (name, list) in bindings {
            out.push_str(&format!(
                "    {} {}\n",
                name,
                list.iter()
                    .map(|chord| kdl_string(&chord_string(chord)))
                    .collect::<Vec<_>>()
                    .join(" ")
            ));
        }
        out.push_str("}\n\n");
        out.push_str("wallpaper {\n");
        out.push_str(&format!(
            "    dir {}\n",
            kdl_string(&self.wallpaper.dir.to_string_lossy())
        ));
        out.push_str(&format!("    recursive #{}\n", self.wallpaper.recursive));
        out.push_str(&format!(
            "    extensions {}\n",
            self.wallpaper
                .extensions
                .iter()
                .map(|extension| kdl_string(extension))
                .collect::<Vec<_>>()
                .join(" ")
        ));
        out.push_str(&format!(
            "    backend \"{}\"\n",
            self.wallpaper.backend.as_str()
        ));
        out.push_str(&format!("    width {}\n", self.wallpaper.width));
        out.push_str(&format!("    height {}\n", self.wallpaper.height));
        out.push_str(&format!("    grid-size {}\n", self.wallpaper.grid_size));
        out.push_str(&format!("    columns {}\n", self.wallpaper.columns));
        out.push_str(&format!("    preview #{}\n", self.wallpaper.preview));
        out.push_str(&format!(
            "    preview-width {}\n",
            self.wallpaper.preview_width
        ));
        out.push_str(&format!(
            "    close-after-apply #{}\n",
            self.wallpaper.close_after_apply
        ));
        out.push_str(&format!("    gap {}\n", self.wallpaper.gap));
        out.push_str(&format!("    label #{}\n", self.wallpaper.label));
        out.push_str(&format!("    label-size {}\n", self.wallpaper.label_size));
        out.push_str(&format!(
            "    current-marker #{}\n",
            self.wallpaper.current_marker
        ));
        out.push_str("    wally {\n");
        out.push_str(&format!(
            "        mode \"{}\"\n",
            match self.wallpaper.wally.mode {
                FillMode::Fill => "fill",
                FillMode::Fit => "fit",
                FillMode::Stretch => "stretch",
                FillMode::Center => "center",
                FillMode::Tile => "tile",
            }
        ));
        out.push_str(&format!(
            "        transition \"{}\"\n",
            match self.wallpaper.wally.transition {
                Transition::Fade => "fade",
                Transition::Wipe => "wipe",
            }
        ));
        out.push_str(&format!(
            "        duration {}\n",
            self.wallpaper.wally.duration
        ));
        out.push_str(&format!(
            "        replace #{}\n",
            self.wallpaper.wally.replace
        ));
        out.push_str("    }\n");
        if !self.wallpaper.command.is_empty() {
            out.push_str(&format!(
                "    command {}\n",
                self.wallpaper
                    .command
                    .iter()
                    .map(|arg| kdl_string(arg))
                    .collect::<Vec<_>>()
                    .join(" ")
            ));
        }
        if let Some(shell) = &self.wallpaper.shell_command {
            out.push_str(&format!("    shell-command {}\n", kdl_string(shell)));
        }
        out.push_str("}\n");
        out
    }
}

fn kdl_string(value: &str) -> String {
    let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(source: &str) -> Result<Config, ConfigError> {
        Config::parse(Path::new("/tmp/config.kdl"), source)
    }

    #[test]
    fn defaults_are_complete() {
        let config = parse("").unwrap();
        assert_eq!(config.window.width, 640);
        assert_eq!(config.window.height, 440);
        assert_eq!(config.font_size, 15.0);
        assert_eq!(config.wallpaper.backend, BackendKind::Wally);
        assert_eq!(config.colors.background, Color(0x1a, 0x1b, 0x26, 0xe6));
        assert_eq!(config.terminal, vec!["kitty", "-e"]);
    }

    #[test]
    fn parses_the_documented_schema() {
        let config = parse(
            r##"
            config-version 1
            font "JetBrainsMono Nerd Font" size=17
            theme "nord"
            terminal "alacritty -e"
            window {
                width 720
                height 520
                position "top"
                margin-y 40
                radius 16
                close-on-focus-loss #false
            }
            colors {
                background "#000000cc"
                match "ff00ffff"
            }
            search {
                mode "substring"
                fields "name" "keywords"
            }
            apps { show-actions #true }
            wallpaper {
                dir "/tmp/walls"
                recursive #false
                extensions "png" ".JPG"
                backend "command"
                command "wally" "--replace" "-i" "{}"
                close-after-apply #false
                wally { mode "fit"; duration 500 }
            }
            "##,
        )
        .unwrap();
        assert_eq!(config.font_families, vec!["JetBrainsMono Nerd Font"]);
        assert_eq!(config.font_size, 17.0);
        assert_eq!(config.theme_name, "nord");
        assert_eq!(config.terminal, vec!["alacritty", "-e"]);
        assert_eq!(config.window.width, 720);
        assert_eq!(config.window.position, Position::Top);
        assert_eq!(config.window.margin_y, 40);
        assert!(!config.window.close_on_focus_loss);
        // explicit colors win over the theme
        assert_eq!(config.colors.background, Color(0, 0, 0, 0xcc));
        assert_eq!(config.colors.matched, Color(0xff, 0, 0xff, 0xff));
        assert_eq!(config.search.mode, MatchMode::Substring);
        assert_eq!(config.search.fields, vec!["name", "keywords"]);
        assert!(config.apps.show_actions);
        assert_eq!(config.wallpaper.dir, PathBuf::from("/tmp/walls"));
        assert!(!config.wallpaper.recursive);
        assert_eq!(config.wallpaper.extensions, vec!["png", "jpg"]);
        assert_eq!(config.wallpaper.backend, BackendKind::Command);
        assert!(!config.wallpaper.close_after_apply);
        assert_eq!(config.wallpaper.wally.mode, FillMode::Fit);
        assert_eq!(config.wallpaper.wally.duration, 500);
    }

    #[test]
    fn rejects_unknown_top_level_key_with_location() {
        let error = parse("window {\n  width 640\n}\nnope 1\n").unwrap_err();
        assert!(
            error.message.contains("unknown key 'nope'"),
            "{}",
            error.message
        );
        assert_eq!(error.line, Some(4));
        assert_eq!(error.column, Some(1));
    }

    #[test]
    fn rejects_unknown_window_key() {
        let error = parse("window { widht 640 }").unwrap_err();
        assert!(error.message.contains("unknown key 'widht'"));
        assert_eq!(error.line, Some(1));
    }

    #[test]
    fn rejects_bad_types_and_ranges() {
        assert!(parse("window { width \"640\" }").is_err());
        assert!(parse("window { radius -1 }").is_err());
        assert!(parse("wallpaper { backend \"nope\" }").is_err());
        assert!(parse("colors { background \"zzz\" }").is_err());
        assert!(parse("search { mode \"nope\" }").is_err());
    }

    #[test]
    fn command_backend_requires_placeholder() {
        let error =
            parse("wallpaper { backend \"command\"; command \"wally\" \"-i\" }").unwrap_err();
        assert!(error.message.contains("placeholder"), "{}", error.message);
    }

    #[test]
    fn color_forms() {
        assert_eq!(
            Color::parse("1a1b26").unwrap(),
            Color(0x1a, 0x1b, 0x26, 255)
        );
        assert_eq!(
            Color::parse("#1a1b26e6").unwrap(),
            Color(0x1a, 0x1b, 0x26, 0xe6)
        );
        assert_eq!(Color::parse("#abc").unwrap(), Color(0xaa, 0xbb, 0xcc, 255));
        assert!(Color::parse("12345").is_err());
        assert!(Color::parse("gggggg").is_err());
    }

    #[test]
    fn theme_palettes_exist() {
        for name in Theme::builtin_names() {
            assert!(Theme::builtin(name).is_some(), "{name}");
        }
    }

    #[test]
    fn custom_theme_can_extend_a_builtin() {
        let dir = tempfile::tempdir().unwrap();
        let themes = dir.path().join("themes");
        std::fs::create_dir_all(&themes).unwrap();
        std::fs::write(
            themes.join("child.kdl"),
            "base \"nord\"\ncolors {\n  background \"001122ff\"\n}\n",
        )
        .unwrap();
        let config_path = dir.path().join("config.kdl");
        let config = Config::parse(&config_path, "theme \"child\"\n").unwrap();
        assert_eq!(config.colors.background, Color(0, 0x11, 0x22, 0xff));
        assert_eq!(
            config.colors.text,
            Theme::builtin("nord").unwrap().colors.text
        );
    }

    #[test]
    fn custom_theme_file_is_loaded() {
        let dir = tempfile::tempdir().unwrap();
        let themes = dir.path().join("themes");
        std::fs::create_dir_all(&themes).unwrap();
        std::fs::write(
            themes.join("ocean.kdl"),
            "colors {\n  background \"001122ff\"\n  accent \"00ffffff\"\n}\n",
        )
        .unwrap();
        let config_path = dir.path().join("config.kdl");
        let config = Config::parse(&config_path, "theme \"ocean\"\n").unwrap();
        assert_eq!(config.colors.background, Color(0, 0x11, 0x22, 0xff));
        assert_eq!(config.colors.accent, Color(0, 0xff, 0xff, 0xff));
        assert_eq!(config.theme_name, "ocean");
    }

    #[test]
    fn parses_keybinds_and_rejects_bad_modifiers() {
        let config = parse(
            "keybinds {\n  close \"Escape\" \"q\"\n  up \"Up\" \"Ctrl+p\"\n  accept \"Return\"\n}\n",
        )
        .unwrap();
        assert_eq!(config.keybinds.close.len(), 2);
        assert_eq!(config.keybinds.close[0].name, "Escape");
        assert_eq!(config.keybinds.close[1].name, "q");
        assert_eq!(config.keybinds.up[1].name, "p");
        assert!(config.keybinds.up[1].ctrl);
        assert_eq!(config.keybinds.accept[0].name, "Return");

        let error = parse("keybinds { close \"Hyper+q\" }").unwrap_err();
        assert!(
            error.message.contains("unknown modifier"),
            "{}",
            error.message
        );
    }

    #[test]
    fn kdl_printer_round_trips() {
        let config = Config::default();
        let printed = config.to_kdl();
        let reparsed = parse(&printed).expect(&printed);
        assert_eq!(reparsed.window.width, config.window.width);
        assert_eq!(reparsed.colors.background, config.colors.background);
        assert_eq!(reparsed.wallpaper.backend, config.wallpaper.backend);
        assert_eq!(reparsed.font_families, config.font_families);
    }

    #[test]
    fn native_polish_clamps_and_preserves_profile() {
        let path = Path::new("/tmp/config.kdl");
        let mut base = Config::default();
        base.window.width = 336;
        base.search.mode = MatchMode::Smart;
        let c = Config::parse_over(
            path,
            r#"
            window { show-selection-counter #false; animation-duration-ms 9999 }
            suggestions {
                debounce-mode "fixed"
                fixed-debounce-ms 1
                max-concurrent-requests 9
                cache-max-entries 999
                cache-max-bytes 999999
            }
            performance {
                icon-cache-max-bytes -100
                icon-cache-max-entries 999
                incremental-search #false
                smart-case #false
            }
        "#,
            base,
            true,
        )
        .unwrap();
        assert_eq!(c.window.width, 336);
        assert_eq!(c.search.mode, MatchMode::Smart);
        assert!(!c.window.show_selection_counter);
        assert_eq!(c.window.animation_duration_ms, 500);
        assert_eq!(c.suggestions.mode, DebounceMode::Fixed);
        assert_eq!(c.suggestions.fixed_ms, 85);
        assert_eq!(c.suggestions.concurrency, 2);
        assert_eq!(c.suggestions.cache_entries, 32);
        assert_eq!(c.suggestions.cache_bytes, 32768);
        assert_eq!(c.performance.icon_cache_bytes, 0);
        assert_eq!(c.performance.icon_cache_entries, 128);
        assert!(!c.performance.incremental_search);
        assert!(!c.search.smart_case);
        let roundtrip = parse(&c.to_kdl()).unwrap();
        assert!(!roundtrip.window.show_selection_counter);
        assert_eq!(roundtrip.suggestions.fixed_ms, 85);
    }

    #[test]
    fn malformed_native_override_falls_back_as_a_unit() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("config.kdl");
        let mut base = Config::default();
        base.window.width = 336;
        std::fs::write(&path, "window { show-selection-counter #false; unknown 1 }").unwrap();
        let got = base.clone().native_overrides(&path);
        assert!(got.window.show_selection_counter);
        assert_eq!(got.window.width, 336);
        assert_eq!(
            base.native_overrides(&d.path().join("missing.kdl"))
                .window
                .width,
            336
        );
    }

    #[test]
    fn custom_engine_templates_validate_and_roundtrip() {
        let c = parse(
            r#"
            search-engines {
                default-engine "rustdocs"
                position "bottom"
                engine "rustdocs" {
                    prefix "rs"
                    name "Rust Docs"
                    search-url "https://docs.rs/releases/search?query={query}"
                }
            }
        "#,
        )
        .unwrap();
        assert_eq!(c.search_engines.default_engine.as_deref(), Some("rustdocs"));
        assert_eq!(c.search_engines.position, Some(Position::Bottom));
        assert_eq!(
            parse(&c.to_kdl()).unwrap().search_engines.engines[0].prefix,
            "rs"
        );
        assert!(parse(r#"search-engines { default-engine "missing" }"#).is_err());
        assert!(
            parse(
                r#"search-engines { engine "g" { search-url "https://example.org/?q={query}" } }"#
            )
            .is_err()
        );
        assert!(
            parse(r#"search-engines { engine "custom" { search-url "file:///etc/{query}" } }"#)
                .is_err()
        );
    }

    #[test]
    fn missing_file_is_default() {
        let config = Config::load(Path::new("/definitely/not/here.kdl")).unwrap();
        assert_eq!(config.namespace, "foto");
    }
}
