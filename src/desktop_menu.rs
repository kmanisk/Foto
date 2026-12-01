// SPDX-License-Identifier: GPL-3.0-only
//! On-demand desktop selectors with the shared generated palette.
use crate::{
    bookmarks,
    cli::{Cli, Options, split_dmenu_input},
    config::Config,
    ui,
};
use anyhow::{Context, Result, anyhow, bail};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Seek, Write},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::fs::OpenOptionsExt,
    },
    path::{Path, PathBuf},
    time::Instant,
};

fn app_lock(runtime: &Path) -> Result<Option<File>> {
    let mut file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(runtime.join("foto-desktop-apps.lock"))?;
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        file.set_len(0)?;
        writeln!(file, "{}", std::process::id())?;
        return Ok(Some(file));
    }
    let err = std::io::Error::last_os_error();
    if err.kind() != std::io::ErrorKind::WouldBlock {
        return Err(err.into());
    }
    // Toggle only the exact existing launcher, never another Foto menu.
    let mut pid = String::new();
    file.rewind()?;
    file.read_to_string(&mut pid)?;
    if let Ok(pid) = pid.trim().parse::<i32>()
        && pid > 1
    {
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
        if fd >= 0 {
            let fd = unsafe { OwnedFd::from_raw_fd(fd as i32) };
            let proc = PathBuf::from(format!("/proc/{pid}"));
            if fs::read_link(proc.join("exe")).ok() == std::env::current_exe().ok()
                && fs::read(proc.join("cmdline")).ok().is_some_and(|args| {
                    let args: Vec<_> = args.split(|&b| b == 0).filter(|a| !a.is_empty()).collect();
                    args.len() == 2 && args[1] == b"--desktop"
                })
            {
                unsafe {
                    libc::syscall(
                        libc::SYS_pidfd_send_signal,
                        fd.as_raw_fd(),
                        libc::SIGTERM,
                        std::ptr::null::<libc::siginfo_t>(),
                        0,
                    );
                }
            }
        }
    }
    Ok(None)
}

fn execute(cli: &Cli, started: Instant) -> Result<i32> {
    let home = dirs::home_dir().context("missing HOME")?;
    let mut config = Config::parse(
        Path::new("embedded-desktop-menu.kdl"),
        include_str!("desktop_menu.kdl"),
    )
    .map_err(|e| anyhow!("{e}"))?;
    bookmarks::read_colors(&home.join(".local/state/theme/fuzzel.ini"), &mut config)?;
    // Use generated scale metrics, not a second theme/scale owner.
    if let Ok(s) = fs::read_to_string(home.join(".config/fuzzel/scale.conf")) {
        for line in s.lines().map(str::trim) {
            if let Some((key, value)) = line.split_once('=') {
                match key {
                    "font" => {
                        if let Some((_, size)) = value.rsplit_once(":size=")
                            && let Ok(pt) = size.parse::<f32>()
                            && (6.0..=40.0).contains(&pt)
                        {
                            let ratio = pt / 13.0;
                            config.font_size = pt * 4.0 / 3.0;
                            config.window.width = (336.0 * ratio).round() as u32;
                            config.window.height = (300.0 * ratio).round() as u32;
                            config.window.icon_size = 18.0 * ratio;
                            config.window.row_height = 25.0 * ratio;
                        }
                    }
                    "horizontal-pad" => {
                        if let Ok(n) = value.parse::<i32>() {
                            config.window.padding = n.clamp(1, 30);
                        }
                    }
                    "width" => {
                        if let Ok(n) = value.parse::<f32>() {
                            config.window.border_width = n.clamp(0.0, 4.0);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    let mut options = Options::from(cli);
    if !options.custom_keys.is_empty() && !options.dmenu && options.prompt_only.is_none() {
        bail!("custom keys require a selector");
    }
    if options.multi_select && !options.only_match {
        bail!("multi-select requires --only-match");
    }
    let app_mode = !options.dmenu && options.prompt_only.is_none();
    if app_mode {
        config.search.mode = crate::config::MatchMode::Smart;
    }
    config = config.native_overrides(&crate::config::config_path(cli.config.as_deref()));
    if cli.top {
        config.window.position = crate::config::Position::Top;
        config.window.margin_y = 32;
    }
    if cli.bottom {
        config.window.position = crate::config::Position::Bottom;
        config.window.margin_y = 5;
    }
    if let Some(theme) = &cli.theme {
        if let Some(t) = crate::config::Theme::builtin(theme) {
            config.theme_name = theme.clone();
            config.colors = t.colors;
        } else if let Some(colors) = crate::config::custom_theme_colors(
            &crate::config::config_path(cli.config.as_deref()),
            theme,
        )
        .map_err(|e| anyhow!("{e}"))?
        {
            config.theme_name = theme.clone();
            config.colors = colors;
        } else {
            bail!("unknown theme {theme}");
        }
    }
    if let Some(theme) = &cli.icon_theme {
        config.icon_theme = theme.clone();
    }
    config.namespace = if app_mode {
        "foto-desktop-apps"
    } else {
        "foto-desktop-menu"
    }
    .into();
    if !app_mode {
        // Reserve the suggestion viewport once: never resize per keystroke/result.
        config.window.auto_height = options.suggest_engine.is_none() || options.web_engine_picker;
        config.window.height = if options.suggest_engine.is_some() {
            (config.window.row_height * options.lines.unwrap_or(6) as f32 + 72.0).ceil() as u32
        } else {
            (config.window.row_height * options.lines.unwrap_or(10) as f32 + 80.0).ceil() as u32
        };
        config.window.close_on_focus_loss = false;
    }
    if cli.check_config {
        println!("config ok: native desktop menu");
        return Ok(0);
    }
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        bail!("Wayland unavailable");
    }
    if bookmarks::gaming_workspace() {
        return Ok(0);
    }
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(format!("/run/user/{}", unsafe { libc::getuid() })));
    let _guard = if app_mode {
        let Some(lock) = app_lock(&runtime)? else {
            return Ok(0);
        };
        Some(lock)
    } else {
        None
    };
    let items = if options.dmenu {
        let mut input = String::new();
        std::io::stdin().read_to_string(&mut input)?;
        let rows = split_dmenu_input(&input, options.dmenu0);
        if rows.is_empty() {
            return Ok(1);
        }
        Some(rows)
    } else {
        None
    };
    if app_mode {
        options.lines = Some(10);
    }
    ui::run(config, options, items, started).map_err(|e| anyhow!("{e}"))
}

pub fn run(cli: &Cli, started: Instant) -> i32 {
    match execute(cli, started) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("foto desktop: {err:#}");
            75
        }
    }
}
