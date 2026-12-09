// SPDX-License-Identifier: GPL-3.0-only
//! Command-line interface.

use std::path::PathBuf;

use clap::{Parser, Subcommand};

#[derive(Debug, Clone, Parser)]
#[command(
    name = "foto",
    version,
    about = "A fast, image-aware Wayland launcher",
    long_about = "foto is an application launcher and wallpaper picker for wlr-layer-shell compositors (niri, sway, Hyprland). It is configured in KDL at ~/.config/foto/config.kdl."
)]
pub struct Cli {
    /// Load configuration from PATH instead of the XDG default.
    #[arg(long, global = true, value_name = "PATH")]
    pub config: Option<PathBuf>,

    /// Use the local on-demand desktop palette and compact launcher.
    #[arg(long, conflicts_with_all = ["bookmarks", "command"])]
    pub desktop: bool,

    /// Native web search engine selector; prints the chosen URL.
    #[arg(long, conflicts_with_all = ["desktop", "bookmarks", "dmenu", "dmenu0", "prompt_only", "command"])]
    pub web_search: bool,

    /// Additional explicit selector action, CODE:Ctrl+Key (codes 10 through 19).
    #[arg(long = "custom-key", value_parser = parse_custom_key)]
    pub custom_keys: Vec<(i32, crate::config::KeyChord)>,

    /// Persist Ctrl+P pins for a named, non-sensitive dmenu catalog.
    #[arg(long, value_parser = crate::pins::parse_namespace, requires_all = ["dmenu", "pin_id_nth"], conflicts_with_all = ["password", "multi_select", "custom_keys", "prompt_only"])]
    pub pin_namespace: Option<String>,

    /// Stable, non-secret identity field (1-based); independent of display and output.
    #[arg(long, value_parser = parse_nth, requires = "pin_namespace")]
    pub pin_id_nth: Option<usize>,

    /// Toggle multiple rows with Space or Ctrl+Space; accept original rows in order.
    #[arg(long, requires = "dmenu")]
    pub multi_select: bool,

    /// Disable all pointer actions, for sensitive menus.
    #[arg(long)]
    pub no_mouse: bool,

    /// Place a desktop prompt near the top edge.
    #[arg(long, conflicts_with = "bottom")]
    pub top: bool,

    /// Place the menu above the bottom edge.
    #[arg(long)]
    pub bottom: bool,

    /// Live autocomplete for an explicitly chosen web search engine.
    #[arg(long, requires_all = ["desktop", "prompt_only"], conflicts_with = "password")]
    pub suggest_engine: Option<String>,

    /// Internal combined engine list and default Google search prompt.
    #[arg(long, hide = true, requires = "suggest_engine", conflicts_with_all = ["search", "password"])]
    pub web_engine_picker: bool,

    /// Preserve input ordering in dmenu.
    #[arg(long)]
    pub no_sort: bool,

    /// Browse local desktop bookmarks and print a URL (local integration).
    #[arg(long, conflicts_with_all = ["dmenu", "dmenu0", "prompt_only", "command"])]
    pub bookmarks: bool,

    /// Read entries from stdin and print the selection (fuzzel compatible).
    #[arg(long)]
    pub dmenu: bool,

    /// Like --dmenu but input is NUL separated instead of newline separated.
    #[arg(long = "dmenu0", conflicts_with = "dmenu")]
    pub dmenu0: bool,

    /// With --dmenu, print the zero-based index instead of the line.
    #[arg(long)]
    pub index: bool,

    /// Dmenu: display this 1-based field instead of the whole line.
    #[arg(long = "with-nth", value_name = "N", value_parser = parse_nth)]
    pub with_nth: Option<usize>,

    /// Dmenu: print this 1-based field instead of the whole line.
    #[arg(long = "accept-nth", value_name = "N", value_parser = parse_nth)]
    pub accept_nth: Option<usize>,

    /// Dmenu: match against this 1-based field instead of the whole line.
    #[arg(long = "match-nth", value_name = "N", value_parser = parse_nth)]
    pub match_nth: Option<usize>,

    /// Dmenu: field delimiter for --with-nth/--accept-nth/--match-nth.
    #[arg(long = "nth-delimiter", value_name = "CHAR", default_value = "\t", value_parser = parse_delimiter)]
    pub nth_delimiter: char,

    /// Dmenu: only accept one of the input lines; do not return custom text.
    #[arg(long = "only-match")]
    pub only_match: bool,

    /// Prompt string (default "> ").
    #[arg(long, value_name = "TEXT")]
    pub prompt: Option<String>,

    /// Text-input dialog: print the typed text without reading stdin.
    #[arg(long = "prompt-only", value_name = "TEXT", conflicts_with = "dmenu")]
    pub prompt_only: Option<String>,

    /// Placeholder shown when the query is empty.
    #[arg(long, value_name = "TEXT")]
    pub placeholder: Option<String>,

    /// Visible lines in list mode.
    #[arg(long, value_name = "N")]
    pub lines: Option<u32>,

    /// Window width in pixels (overrides the config).
    #[arg(long, value_name = "PX")]
    pub width: Option<u32>,

    /// Window height in pixels (overrides the config).
    #[arg(long, value_name = "PX")]
    pub height: Option<u32>,

    /// Output (monitor) name to appear on.
    #[arg(long, value_name = "NAME")]
    pub output: Option<String>,

    /// Layer-shell namespace (default from config).
    #[arg(long, value_name = "NAME", global = true)]
    pub namespace: Option<String>,

    /// Do not render application icons.
    #[arg(long = "no-icons")]
    pub no_icons: bool,

    /// Hide the list selection counter.
    #[arg(long, conflicts_with = "show_selection_counter")]
    pub hide_selection_counter: bool,

    /// Show the list selection counter even if disabled by config.
    #[arg(long)]
    pub show_selection_counter: bool,

    /// Icon theme name to use.
    #[arg(long = "icon-theme", value_name = "NAME")]
    pub icon_theme: Option<String>,

    /// Select the first entry matching TEXT at startup.
    #[arg(long, value_name = "TEXT")]
    pub select: Option<String>,

    /// Select the entry at this zero-based index at startup.
    #[arg(long = "select-index", value_name = "N")]
    pub select_index: Option<usize>,

    /// Mask the query (password mode). The optional value is the mask character.
    #[arg(long, value_name = "CHAR", num_args = 0..=1, default_missing_value = "*")]
    pub password: Option<String>,

    /// Pre-fill the search input with TEXT.
    #[arg(long, value_name = "TEXT")]
    pub search: Option<String>,

    /// Accepted for fuzzel compatibility; the first match is always selected.
    #[arg(long = "auto-select")]
    pub auto_select: bool,

    /// Message shown above the list (same as fuzzel).
    #[arg(long, value_name = "TEXT")]
    pub mesg: Option<String>,

    /// Theme name to apply (overrides the config).
    #[arg(long, value_name = "NAME", global = true)]
    pub theme: Option<String>,

    /// Validate the configuration and exit (0 ok, 1 invalid).
    #[arg(long = "check-config")]
    pub check_config: bool,

    /// Render the first frame, print the latency and exit.
    #[arg(long = "bench-startup", global = true)]
    pub bench_startup: bool,

    /// Log level: error, warn, info, debug, trace.
    #[arg(long, default_value = "warn", value_name = "LEVEL", global = true)]
    pub log_level: String,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, Clone, Subcommand)]
pub enum Command {
    /// Check the environment and print a report.
    Doctor {
        /// Machine-readable JSON output.
        #[arg(long)]
        json: bool,
    },
    /// Inspect the configuration.
    Config {
        #[command(subcommand)]
        action: Option<ConfigAction>,
    },
    /// List, create or inspect color themes.
    Theme {
        #[command(subcommand)]
        action: Option<ThemeAction>,
    },
    /// Internal: run the native wallpaper background daemon.
    #[command(hide = true)]
    WallDaemon,
    /// Browse wallpapers or apply one without opening the picker.
    Wallpaper {
        #[command(subcommand)]
        action: Option<WallpaperAction>,
        /// Wallpaper directory (overrides the config).
        #[arg(long, value_name = "DIR")]
        dir: Option<PathBuf>,
        /// Output name for the apply operation.
        #[arg(long, value_name = "NAME")]
        output: Option<String>,
    },
}

#[derive(Debug, Clone, Subcommand)]
pub enum ThemeAction {
    /// List built-in and custom themes.
    List,
    /// Print the directory used for custom themes.
    Path,
    /// Print the resolved colors of a theme.
    Show { name: String },
    /// Create a commented theme scaffold.
    New {
        name: String,
        /// Base palette to extend (default tokyo-night).
        #[arg(long)]
        base: Option<String>,
        /// Replace an existing theme file.
        #[arg(long)]
        force: bool,
    },
}

#[derive(Debug, Clone, Subcommand)]
pub enum ConfigAction {
    /// Print the configuration file path.
    Path,
    /// Print the effective configuration.
    Print,
    /// Write the fully commented example configuration.
    Init {
        /// Back up an existing file and replace it.
        #[arg(long)]
        force: bool,
        /// Do nothing when the file already exists.
        #[arg(long = "if-missing")]
        if_missing: bool,
    },
}

#[derive(Debug, Clone, Subcommand)]
pub enum WallpaperAction {
    /// Apply a specific image immediately.
    Set { path: PathBuf },
    /// Apply the next image in the configured directory.
    Next,
    /// Apply a random image.
    Random,
    /// Print the current wallpaper path and exit.
    Current,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub suggest_engine: Option<String>,
    pub web_engine_picker: bool,
    pub custom_keys: Vec<(i32, crate::config::KeyChord)>,
    pub pin_namespace: Option<String>,
    pub pin_id_nth: Option<usize>,
    pub multi_select: bool,
    pub no_mouse: bool,
    pub native_bookmarks: bool,
    pub desktop: bool,
    pub no_sort: bool,
    pub dmenu: bool,
    pub dmenu0: bool,
    pub index: bool,
    pub with_nth: Option<usize>,
    pub accept_nth: Option<usize>,
    pub match_nth: Option<usize>,
    pub nth_delimiter: char,
    pub only_match: bool,
    pub prompt: Option<String>,
    pub prompt_only: Option<String>,
    pub placeholder: Option<String>,
    pub lines: Option<u32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub output: Option<String>,
    pub no_icons: bool,
    pub selection_counter: Option<bool>,
    pub select: Option<String>,
    pub select_index: Option<usize>,
    pub password: Option<char>,
    pub search: Option<String>,
    pub auto_select: bool,
    pub mesg: Option<String>,
    pub bench_startup: bool,
    pub wallpaper: bool,
}

impl From<&Cli> for Options {
    fn from(cli: &Cli) -> Self {
        Self {
            suggest_engine: cli.suggest_engine.clone(),
            web_engine_picker: cli.web_engine_picker,
            custom_keys: cli.custom_keys.clone(),
            pin_namespace: cli.pin_namespace.clone(),
            pin_id_nth: cli.pin_id_nth,
            multi_select: cli.multi_select,
            no_mouse: cli.no_mouse,
            native_bookmarks: cli.bookmarks,
            desktop: cli.desktop,
            no_sort: cli.no_sort,
            dmenu: cli.dmenu || cli.dmenu0,
            dmenu0: cli.dmenu0,
            index: cli.index,
            with_nth: cli.with_nth,
            accept_nth: cli.accept_nth,
            match_nth: cli.match_nth,
            nth_delimiter: cli.nth_delimiter,
            only_match: cli.only_match,
            prompt: cli.prompt.clone(),
            prompt_only: cli.prompt_only.clone(),
            placeholder: cli.placeholder.clone(),
            lines: cli.lines,
            width: cli.width,
            height: cli.height,
            output: cli.output.clone(),
            no_icons: cli.no_icons,
            selection_counter: if cli.hide_selection_counter {
                Some(false)
            } else if cli.show_selection_counter {
                Some(true)
            } else {
                None
            },
            select: cli.select.clone(),
            select_index: cli.select_index,
            password: cli.password.as_ref().and_then(|mask| mask.chars().next()),
            search: cli.search.clone(),
            auto_select: cli.auto_select,
            mesg: cli.mesg.clone(),
            bench_startup: cli.bench_startup,
            wallpaper: false,
        }
    }
}

fn parse_custom_key(value: &str) -> Result<(i32, crate::config::KeyChord), String> {
    let (code, chord) = value.split_once(':').ok_or("expected CODE:KEY")?;
    let code = code.parse::<i32>().map_err(|_| "invalid action code")?;
    if !(10..=19).contains(&code) {
        return Err("action code must be 10–19".into());
    }
    let chord = crate::config::parse_cli_chord(chord)?;
    if !(chord.ctrl || chord.alt || chord.shift || chord.logo) {
        return Err("custom actions require a modifier".into());
    }
    Ok((code, chord))
}

fn parse_nth(value: &str) -> Result<usize, String> {
    let nth: usize = value
        .parse()
        .map_err(|_| format!("'{value}' is not a positive integer"))?;
    if nth == 0 {
        return Err("field numbers are 1-based".to_string());
    }
    Ok(nth)
}

fn parse_delimiter(value: &str) -> Result<char, String> {
    let value = match value {
        "\\t" => "\t",
        "\\0" => "\0",
        other => other,
    };
    let mut chars = value.chars();
    match (chars.next(), chars.next()) {
        (Some(delimiter), None) => Ok(delimiter),
        _ => Err("the delimiter must be exactly one character".to_string()),
    }
}

pub fn nth_field(line: &str, nth: Option<usize>, delimiter: char) -> &str {
    nth.and_then(|nth| line.split(delimiter).nth(nth.saturating_sub(1)))
        .unwrap_or(line)
}

pub fn dmenu_output(
    options: &Options,
    line: Option<&str>,
    index: usize,
    query: &str,
) -> Option<String> {
    match line {
        Some(_line) if options.index => Some(index.to_string()),
        Some(line) => Some(options.dmenu_accept(line).to_string()),
        None if !options.only_match && !query.is_empty() => Some(query.to_string()),
        None => None,
    }
}

pub fn split_dmenu_input(input: &str, nul: bool) -> Vec<String> {
    if nul {
        input
            .split('\0')
            .map(str::to_string)
            .filter(|item| !item.is_empty())
            .collect()
    } else {
        input
            .lines()
            .map(|line| line.trim_end_matches('\r').to_string())
            .filter(|line| !line.is_empty())
            .collect()
    }
}

impl Options {
    pub fn dmenu_display<'a>(&self, line: &'a str) -> &'a str {
        let line = if self.desktop && !self.dmenu0 {
            line.split_once('\0').map_or(line, |(label, _)| label)
        } else {
            line
        };
        nth_field(line, self.with_nth, self.nth_delimiter)
    }

    pub fn dmenu_match<'a>(&self, line: &'a str) -> &'a str {
        let line = if self.desktop && !self.dmenu0 {
            line.split_once('\0').map_or(line, |(label, _)| label)
        } else {
            line
        };
        nth_field(line, self.match_nth, self.nth_delimiter)
    }

    pub fn dmenu_accept<'a>(&self, line: &'a str) -> &'a str {
        let line = if self.desktop && !self.dmenu0 {
            line.split_once('\0').map_or(line, |(label, _)| label)
        } else {
            line
        };
        nth_field(line, self.accept_nth, self.nth_delimiter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nth_field_is_one_based_and_falls_back_to_the_line() {
        assert_eq!(nth_field("a\tb\tc", Some(1), '\t'), "a");
        assert_eq!(nth_field("a\tb\tc", Some(3), '\t'), "c");
        assert_eq!(nth_field("a\tb\tc", Some(9), '\t'), "a\tb\tc");
        assert_eq!(nth_field("a,b", Some(2), ','), "b");
    }

    #[test]
    fn nth_parser_rejects_zero() {
        assert!(parse_nth("0").is_err());
        assert_eq!(parse_nth("2"), Ok(2));
    }

    #[test]
    fn dmenu_input_splits_newlines_and_nuls() {
        assert_eq!(split_dmenu_input("a\nb\r\nc\n", false), ["a", "b", "c"]);
        assert_eq!(split_dmenu_input("a\0b\0c\0", true), ["a", "b", "c"]);
        assert_eq!(split_dmenu_input("", true), Vec::<String>::new());
    }

    #[test]
    fn dmenu_output_uses_accept_field_or_custom_text() {
        let cli = Cli::try_parse_from(["foto", "--dmenu", "--accept-nth", "2"]).unwrap();
        let options = Options::from(&cli);
        assert_eq!(
            dmenu_output(&options, Some("firefox\tFirefox"), 4, ""),
            Some("Firefox".to_string())
        );
        assert_eq!(
            dmenu_output(&options, None, 0, "custom"),
            Some("custom".to_string())
        );
        let cli = Cli::try_parse_from(["foto", "--dmenu", "--only-match"]).unwrap();
        let options = Options::from(&cli);
        assert_eq!(dmenu_output(&options, None, 0, "custom"), None);
    }

    #[test]
    fn dmenu_fields_parse_from_cli() {
        let cli = Cli::try_parse_from([
            "foto",
            "--dmenu0",
            "--with-nth",
            "2",
            "--accept-nth",
            "1",
            "--match-nth",
            "3",
            "--nth-delimiter",
            "|",
            "--only-match",
        ])
        .unwrap();
        let options = Options::from(&cli);
        assert!(options.dmenu);
        assert!(options.dmenu0);
        assert_eq!(options.with_nth, Some(2));
        assert_eq!(options.accept_nth, Some(1));
        assert_eq!(options.match_nth, Some(3));
        assert_eq!(options.nth_delimiter, '|');
        assert!(options.only_match);
    }
}
