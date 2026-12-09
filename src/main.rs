// SPDX-License-Identifier: GPL-3.0-only
//! foto: a fast, image-aware Wayland launcher.

mod bookmarks;
mod catalog;
mod cli;
mod config;
mod desktop_menu;
mod pins;
mod render;
mod search;
mod state;
mod suggestions;
mod ui;
mod wallpaper;
mod web_search;
mod xdg;

use std::io::Read;
use std::path::Path;
use std::time::Instant;

use clap::Parser;
use tracing_subscriber::fmt;

use cli::{Cli, Command, ConfigAction, Options, ThemeAction, WallpaperAction, split_dmenu_input};
use config::{Config, Theme};
use wallpaper::backend;

fn main() {
    let started = Instant::now();
    let cli = Cli::parse();
    init_logging(&cli.log_level);
    if cli.web_search {
        std::process::exit(web_search::run(&cli));
    }
    if cli.desktop {
        std::process::exit(desktop_menu::run(&cli, started));
    }
    if cli.bookmarks {
        std::process::exit(bookmarks::run(&cli, started));
    }

    if matches!(cli.command, Some(Command::WallDaemon)) {
        if let Err(err) = wallpaper::daemon::run() {
            eprintln!("{err}");
            std::process::exit(1);
        }
        return;
    }

    let path = config::config_path(cli.config.as_deref());
    if let Some(Command::Theme { action }) = cli.command.clone() {
        std::process::exit(theme_action(&path, action.unwrap_or(ThemeAction::List)));
    }
    let mut config = match Config::load(&path) {
        Ok(config) => config,
        Err(err) => {
            eprintln!("{err}");
            if path == config::config_path(None) {
                eprintln!(
                    "hint: this looks like the old prototype config. Back it up and install the new schema:\n  mv {} {}.bak\n  cp <foto-checkout>/assets/config.example.kdl {}",
                    path.display(),
                    path.display(),
                    path.display()
                );
            }
            std::process::exit(if cli.check_config { 1 } else { 2 });
        }
    };

    if let Some(theme_name) = &cli.theme {
        if let Some(theme) = Theme::builtin(theme_name) {
            config.theme_name = theme_name.clone();
            config.colors = theme.colors;
        } else {
            match config::custom_theme_colors(&path, theme_name) {
                Ok(Some(colors)) => {
                    config.theme_name = theme_name.clone();
                    config.colors = colors;
                }
                Ok(None) => {
                    eprintln!(
                        "foto: unknown theme '{}' (built-in: {}; or {}/themes/{}.kdl)",
                        theme_name,
                        Theme::builtin_names().join(", "),
                        path.parent().unwrap_or(Path::new(".")).display(),
                        theme_name
                    );
                    std::process::exit(2);
                }
                Err(err) => {
                    eprintln!("{err}");
                    std::process::exit(1);
                }
            }
        }
    }
    if let Some(namespace) = &cli.namespace {
        config.namespace = namespace.clone();
    }
    if let Some(icon_theme) = &cli.icon_theme {
        config.icon_theme = icon_theme.clone();
    }

    if cli.check_config {
        println!("config ok: {}", path.display());
        return;
    }

    let mut options = Options::from(&cli);

    match cli.command.clone() {
        Some(Command::Doctor { json }) => {
            std::process::exit(doctor(&config, &path, json));
        }
        Some(Command::WallDaemon) => return,
        Some(Command::Theme { .. }) => return,
        Some(Command::Config { action }) => {
            match action.unwrap_or(ConfigAction::Print) {
                ConfigAction::Path => println!("{}", path.display()),
                ConfigAction::Print => print!("{}", config.to_kdl()),
                ConfigAction::Init { force, if_missing } => {
                    std::process::exit(init_config(&path, force, if_missing));
                }
            }
            return;
        }
        Some(Command::Wallpaper {
            action,
            dir,
            output,
        }) => {
            if let Some(dir) = dir {
                config.wallpaper.dir = xdg::expand_tilde(&dir.to_string_lossy());
            }
            if let Some(output) = output {
                options.output = Some(output);
            }
            match action {
                Some(action) => {
                    std::process::exit(wallpaper_action(
                        &config,
                        &action,
                        options.output.as_deref(),
                    ));
                }
                None => {
                    options.wallpaper = true;
                }
            }
        }
        None => {}
    }

    if options.dmenu && options.prompt_only.is_some() {
        eprintln!("foto: --dmenu and --prompt-only cannot be combined");
        std::process::exit(2);
    }
    if !options.dmenu
        && (options.with_nth.is_some()
            || options.accept_nth.is_some()
            || options.match_nth.is_some()
            || options.only_match)
    {
        eprintln!(
            "foto: --with-nth/--accept-nth/--match-nth/--only-match need --dmenu or --dmenu0"
        );
        std::process::exit(2);
    }

    let items = if options.dmenu {
        match read_stdin_lines(options.dmenu0) {
            Ok(lines) if lines.is_empty() => {
                // fuzzel exits 1 when dmenu receives no entries.
                std::process::exit(1);
            }
            Ok(lines) => Some(lines),
            Err(err) => {
                eprintln!("foto: cannot read stdin: {err}");
                std::process::exit(1);
            }
        }
    } else {
        None
    };

    match ui::run(config, options, items, started) {
        Ok(code) => std::process::exit(code),
        Err(err) => {
            eprintln!("foto: {err}");
            std::process::exit(1);
        }
    }
}

fn theme_dir(config_path: &Path) -> std::path::PathBuf {
    config_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("themes")
}

fn theme_action(config_path: &Path, action: ThemeAction) -> i32 {
    match action {
        ThemeAction::List => {
            println!("built-in:");
            for name in Theme::builtin_names() {
                println!("  {name}");
            }
            let dir = theme_dir(config_path);
            let mut custom: Vec<String> = std::fs::read_dir(&dir)
                .ok()
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .filter_map(|entry| {
                    let path = entry.path();
                    (path.extension().and_then(|ext| ext.to_str()) == Some("kdl"))
                        .then(|| path.file_stem()?.to_str().map(str::to_string))
                        .flatten()
                })
                .collect();
            custom.sort();
            if !custom.is_empty() {
                println!("custom ({}):", dir.display());
                for name in custom {
                    println!("  {name}");
                }
            }
            0
        }
        ThemeAction::Path => {
            println!("{}", theme_dir(config_path).display());
            0
        }
        ThemeAction::Show { name } => {
            let colors = if let Some(theme) = Theme::builtin(&name) {
                Some(theme.colors)
            } else {
                match config::custom_theme_colors(config_path, &name) {
                    Ok(colors) => colors,
                    Err(err) => {
                        eprintln!("{err}");
                        return 1;
                    }
                }
            };
            match colors {
                Some(colors) => {
                    print!("{}", colors.to_kdl());
                    0
                }
                None => {
                    eprintln!("foto: unknown theme '{name}' (try: foto theme list)");
                    1
                }
            }
        }
        ThemeAction::New { name, base, force } => {
            let name = name.trim();
            if name.is_empty() || name.contains('/') || name.contains('\\') || name == "." {
                eprintln!("foto: invalid theme name '{name}'");
                return 1;
            }
            let base = base.unwrap_or_else(|| "tokyo-night".to_string());
            if base == name {
                eprintln!("foto: a theme cannot base itself on '{name}'");
                return 1;
            }
            let colors = if let Some(theme) = Theme::builtin(&base) {
                Some(theme.colors)
            } else {
                match config::custom_theme_colors(config_path, &base) {
                    Ok(colors) => colors,
                    Err(err) => {
                        eprintln!("{err}");
                        return 1;
                    }
                }
            };
            let Some(colors) = colors else {
                eprintln!("foto: unknown base theme '{base}'");
                return 1;
            };
            let dir = theme_dir(config_path);
            if let Err(err) = std::fs::create_dir_all(&dir) {
                eprintln!("foto: cannot create {}: {err}", dir.display());
                return 1;
            }
            let theme_path = dir.join(format!("{name}.kdl"));
            if theme_path.exists() && !force {
                eprintln!(
                    "foto: {} already exists (use --force to replace it)",
                    theme_path.display()
                );
                return 1;
            }
            let body = format!(
                "// foto theme: {name}\n// Generated by foto theme new. Edit and select it with:\n//   theme \"{name}\"\n// or run: foto --theme {name}\n\nbase \"{base}\"\n\n{}",
                colors.to_kdl()
            );
            if let Err(err) = xdg::write_atomic(&theme_path, body.as_bytes()) {
                eprintln!("foto: cannot write {}: {err}", theme_path.display());
                return 1;
            }
            println!("wrote {}", theme_path.display());
            println!("use it with: theme \"{name}\" in {}", config_path.display());
            0
        }
    }
}

fn init_config(path: &Path, force: bool, if_missing: bool) -> i32 {
    if path.exists() && !force {
        if if_missing {
            println!("config already exists: {}", path.display());
            return 0;
        }
        eprintln!(
            "foto: {} already exists (use --force to back it up and replace it)",
            path.display()
        );
        return 1;
    }
    if force && path.exists() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        let file_name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "config.kdl".into());
        let backup = path.with_file_name(format!("{file_name}.bak.{stamp}"));
        if let Err(err) = std::fs::rename(path, &backup) {
            eprintln!("foto: cannot back up {}: {err}", path.display());
            return 1;
        }
        eprintln!("backed up {} to {}", path.display(), backup.display());
    }
    match xdg::write_atomic(path, Config::template().as_bytes()) {
        Ok(()) => {
            println!("wrote {}", path.display());
            println!("every option is documented in the file; edit and re-run with --check-config");
            0
        }
        Err(err) => {
            eprintln!("foto: cannot write {}: {err}", path.display());
            1
        }
    }
}

fn init_logging(level: &str) {
    let filter = match level {
        "error" => tracing::Level::ERROR,
        "warn" => tracing::Level::WARN,
        "info" => tracing::Level::INFO,
        "debug" => tracing::Level::DEBUG,
        "trace" => tracing::Level::TRACE,
        other => {
            eprintln!("foto: unknown log level '{other}', using warn");
            tracing::Level::WARN
        }
    };
    let _ = fmt()
        .with_max_level(filter)
        .with_writer(std::io::stderr)
        .try_init();
}

fn read_stdin_lines(nul: bool) -> std::io::Result<Vec<String>> {
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input)?;
    Ok(split_dmenu_input(&input, nul))
}

fn wallpaper_action(config: &Config, action: &WallpaperAction, output: Option<&str>) -> i32 {
    let images = catalog::scan(
        &config.wallpaper.dir,
        config.wallpaper.recursive,
        &config.wallpaper.extensions,
    );
    let state = state::WallpaperState::load();

    let selected = match action {
        WallpaperAction::Set { path } => {
            let path = xdg::expand_tilde(&path.to_string_lossy());
            Some(path)
        }
        WallpaperAction::Next => {
            if images.is_empty() {
                None
            } else {
                let current = state.path.clone().unwrap_or_default();
                let position = images
                    .iter()
                    .position(|image| image.path.to_string_lossy() == current)
                    .unwrap_or(images.len().saturating_sub(1));
                let next = (position + 1) % images.len();
                Some(images[next].path.clone())
            }
        }
        WallpaperAction::Random => {
            if images.is_empty() {
                None
            } else {
                let index = {
                    use rand::Rng;
                    rand::rng().random_range(0..images.len())
                };
                Some(images[index].path.clone())
            }
        }
        WallpaperAction::Current => {
            let current = backend::current(&config.wallpaper);
            if current.is_empty() {
                match &state.path {
                    Some(path) => println!("{path}"),
                    None => return 1,
                }
            } else {
                for (name, path) in current {
                    println!("{name} {}", path.display());
                }
            }
            return 0;
        }
    };

    let Some(path) = selected else {
        eprintln!(
            "foto: no images found in {}",
            config.wallpaper.dir.display()
        );
        return 1;
    };
    match backend::apply(config, &path, output) {
        Ok(()) => {
            state::WallpaperState::default().record(
                &path,
                config.wallpaper.backend.as_str(),
                output,
            );
            println!("wallpaper set: {}", path.display());
            0
        }
        Err(err) => {
            eprintln!("foto: {err}");
            1
        }
    }
}

fn doctor(config: &Config, path: &Path, json: bool) -> i32 {
    let apps = catalog::desktop::load_all(config.apps.filter_desktop, config.apps.show_actions);
    let images = catalog::scan(
        &config.wallpaper.dir,
        config.wallpaper.recursive,
        &config.wallpaper.extensions,
    );
    let backend_program = match config.wallpaper.backend {
        config::BackendKind::Wally => "wally",
        config::BackendKind::Swaybg => "swaybg",
        config::BackendKind::Awww => "awww",
        config::BackendKind::Native => "foto wall-daemon",
        config::BackendKind::Command => config
            .wallpaper
            .command
            .first()
            .map(String::as_str)
            .unwrap_or("command"),
    };
    let backend_found = if config.wallpaper.backend == config::BackendKind::Native {
        wallpaper::backend::native_daemon_running()
    } else {
        config::which(backend_program).is_some()
    };
    let layer_shell = layer_shell_available();
    let state_dir = xdg::state_dir();
    let cache_dir = xdg::cache_dir();
    let state_writable = xdg::ensure_dir(&state_dir)
        .and_then(|_| {
            let probe = state_dir.join(".probe");
            std::fs::write(&probe, b"ok")?;
            std::fs::remove_file(probe)
        })
        .is_ok();
    let cache_writable = xdg::ensure_dir(&cache_dir)
        .and_then(|_| {
            let probe = cache_dir.join(".probe");
            std::fs::write(&probe, b"ok")?;
            std::fs::remove_file(probe)
        })
        .is_ok();
    let config_exists = path.exists();

    if json {
        let payload = serde_json::json!({
            "config": path.display().to_string(),
            "config_exists": config_exists,
            "wayland_display": std::env::var("WAYLAND_DISPLAY").ok(),
            "desktop": std::env::var("XDG_CURRENT_DESKTOP").ok(),
            "layer_shell": layer_shell,
            "applications": apps.len(),
            "images": images.len(),
            "wallpaper_dir": config.wallpaper.dir.display().to_string(),
            "backend": config.wallpaper.backend.as_str(),
            "backend_found": backend_found,
            "state_dir": state_dir.display().to_string(),
            "state_writable": state_writable,
            "cache_dir": cache_dir.display().to_string(),
            "cache_writable": cache_writable,
            "namespace": config.namespace,
            "font": config.font_families,
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&payload).unwrap_or_default()
        );
        return 0;
    }

    println!("foto doctor");
    println!("  config          {}", path.display());
    println!("  config exists   {}", yes_no(config_exists));
    println!(
        "  wayland         {}",
        std::env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "not set".into())
    );
    println!(
        "  desktop         {}",
        std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_else(|_| "unknown".into())
    );
    println!("  layer shell     {}", yes_no(layer_shell));
    println!("  applications    {}", apps.len());
    println!(
        "  images          {} in {}",
        images.len(),
        config.wallpaper.dir.display()
    );
    println!(
        "  wallpaper       {} ({})",
        config.wallpaper.backend.as_str(),
        if backend_found { "found" } else { "MISSING" }
    );
    println!("  namespace       {}", config.namespace);
    println!(
        "  state dir       {} ({})",
        state_dir.display(),
        if state_writable {
            "writable"
        } else {
            "read-only"
        }
    );
    println!(
        "  cache dir       {} ({})",
        cache_dir.display(),
        if cache_writable {
            "writable"
        } else {
            "read-only"
        }
    );
    println!("  font            {}", config.font_families.join(", "));
    0
}

fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

struct DoctorState;

impl
    wayland_client::Dispatch<
        wayland_client::protocol::wl_registry::WlRegistry,
        wayland_client::globals::GlobalListContents,
    > for DoctorState
{
    fn event(
        _state: &mut Self,
        _proxy: &wayland_client::protocol::wl_registry::WlRegistry,
        _event: <wayland_client::protocol::wl_registry::WlRegistry as wayland_client::Proxy>::Event,
        _data: &wayland_client::globals::GlobalListContents,
        _connection: &wayland_client::Connection,
        _queue: &wayland_client::QueueHandle<Self>,
    ) {
    }
}

fn layer_shell_available() -> bool {
    use wayland_client::globals::registry_queue_init;
    let Ok(connection) = wayland_client::Connection::connect_to_env() else {
        return false;
    };
    let Ok((globals, _queue)) = registry_queue_init::<DoctorState>(&connection) else {
        return false;
    };
    globals.contents().with_list(|list| {
        list.iter()
            .any(|global| global.interface == "zwlr_layer_shell_v1")
    })
}
