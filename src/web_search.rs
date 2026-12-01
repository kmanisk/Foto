// SPDX-License-Identifier: GPL-3.0-only
//! Native engine selection and URL routing. The caller owns browser dispatch.
use crate::{
    cli::Cli,
    config::{Config, Position, SearchEngines},
};
use anyhow::{Context, Result};
use std::{
    fs::OpenOptions,
    io::Write,
    os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
    path::PathBuf,
    process::{Command, Stdio},
};

#[derive(Clone, Copy)]
struct Engine<'a> {
    id: &'a str,
    name: &'a str,
    url: &'a str,
    aliases: &'a str,
}
const ENGINES: &[Engine<'static>] = &[
    Engine {
        id: "google",
        name: "Google",
        url: "https://www.google.com/search?q=",
        aliases: "g google",
    },
    Engine {
        id: "youtube",
        name: "YouTube",
        url: "https://www.youtube.com/results?search_query=",
        aliases: "yt youtube",
    },
    Engine {
        id: "archwiki",
        name: "ArchWiki",
        url: "https://wiki.archlinux.org/index.php?search=",
        aliases: "aw arch archwiki",
    },
    Engine {
        id: "github",
        name: "GitHub",
        url: "https://github.com/search?q=",
        aliases: "gh git github",
    },
    Engine {
        id: "wikipedia",
        name: "Wikipedia",
        url: "https://en.wikipedia.org/wiki/Special:Search?search=",
        aliases: "w wiki wikipedia",
    },
    Engine {
        id: "reddit",
        name: "Reddit",
        url: "https://www.reddit.com/search/?q=",
        aliases: "rd r reddit",
    },
    Engine {
        id: "stackoverflow",
        name: "StackOverflow",
        url: "https://stackoverflow.com/search?q=",
        aliases: "so stackoverflow",
    },
    Engine {
        id: "amazon-in",
        name: "Amazon.in",
        url: "https://www.amazon.in/s?k=",
        aliases: "a amz amazon ain",
    },
    Engine {
        id: "amazon-us",
        name: "Amazon.com",
        url: "https://www.amazon.com/s?k=",
        aliases: "aus amazonus",
    },
    Engine {
        id: "protondb",
        name: "ProtonDB",
        url: "https://www.protondb.com/search?q=",
        aliases: "pdb proton protondb",
    },
    Engine {
        id: "duckduckgo",
        name: "DuckDuckGo",
        url: "https://duckduckgo.com/?q=",
        aliases: "ddg duck duckduckgo",
    },
    Engine {
        id: "steamdb",
        name: "SteamDB",
        url: "https://steamdb.info/search/?a=all&q=",
        aliases: "sdb steamdb",
    },
    Engine {
        id: "fitgirl",
        name: "FitGirl Repacks",
        url: "https://fitgirl-repacks.site/?s=",
        aliases: "fg fitgirl fitgirlrepacks",
    },
    Engine {
        id: "steamrip",
        name: "SteamRIP",
        url: "https://steamrip.com/?s=",
        aliases: "sr steamrip",
    },
];

pub(crate) fn encode(text: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}
fn label(e: &Engine) -> String {
    format!(
        "{}  !{}",
        e.name,
        e.aliases.split_whitespace().next().unwrap_or("")
    )
}
fn engines(cfg: &SearchEngines) -> impl Iterator<Item = Engine<'_>> {
    ENGINES
        .iter()
        .copied()
        .chain(cfg.engines.iter().map(|e| Engine {
            id: &e.key,
            name: &e.name,
            url: &e.search_url,
            aliases: &e.prefix,
        }))
}
pub(crate) fn reserved_engine_key(key: &str) -> bool {
    ENGINES
        .iter()
        .any(|e| e.id == key || e.aliases.split_whitespace().any(|a| a == key))
}
pub(crate) fn engine_exists(cfg: &SearchEngines, key: &str) -> bool {
    engines(cfg).any(|e| e.id == key)
}
pub(crate) fn engine_name<'a>(cfg: &'a SearchEngines, key: &str) -> &'a str {
    engines(cfg)
        .find(|e| e.id == key)
        .map_or("Google", |e| e.name)
}
pub(crate) fn supports_suggestions(cfg: &SearchEngines, key: &str) -> bool {
    crate::suggestions::supported(key)
        || cfg
            .engines
            .iter()
            .any(|e| e.key == key && e.suggest_url.is_some())
}
pub(crate) fn engine_labels(cfg: &SearchEngines) -> Vec<String> {
    engines(cfg).map(|e| label(&e)).collect()
}
pub(crate) fn engine_count(cfg: &SearchEngines) -> usize {
    ENGINES.len() + cfg.engines.len()
}
pub(crate) const ENGINE_SELECTED: i32 = 11;

fn selected<'a>(cfg: &'a SearchEngines, text: &str) -> Option<Engine<'a>> {
    engines(cfg).find(|e| label(e) == text)
}
fn bang<'a, 'b>(cfg: &'a SearchEngines, text: &'b str) -> Option<(Engine<'a>, &'b str)> {
    let text = text.strip_prefix('!')?;
    let (name, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    engines(cfg)
        .find(|e| {
            e.id.eq_ignore_ascii_case(name)
                || e.aliases
                    .split_whitespace()
                    .any(|a| a.eq_ignore_ascii_case(name))
        })
        .map(|e| (e, rest.trim()))
}
fn url(e: &Engine, text: &str) -> String {
    let q = text.trim();
    if q.starts_with("https://") || q.starts_with("http://") {
        return q.to_owned();
    }
    let domain = q.split('/').next().unwrap_or("");
    if !q.chars().any(char::is_whitespace)
        && (q.starts_with("www.")
            || (domain
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
                && domain.rsplit_once('.').is_some_and(|(head, tld)| {
                    !head.is_empty()
                        && ["com", "org", "io", "net", "edu", "dev", "gov", "app"].contains(&tld)
                })))
    {
        return format!("https://{q}");
    }
    if e.url.contains("{query}") {
        e.url.replace("{query}", &encode(q))
    } else {
        format!("{}{}", e.url, encode(q))
    }
}
fn menu(
    engine: Option<&Engine>,
    query: &str,
    cfg: &SearchEngines,
    cli: &Cli,
    initial: bool,
) -> Result<(i32, String)> {
    let mut cmd = Command::new(std::env::current_exe()?);
    cmd.args(["--desktop", "--no-icons", "--width", "504"]);
    let position = if cli.top {
        Some(Position::Top)
    } else if cli.bottom {
        Some(Position::Bottom)
    } else {
        cfg.position
    };
    match position {
        Some(Position::Top) => {
            cmd.arg("--top");
        }
        Some(Position::Bottom) => {
            cmd.arg("--bottom");
        }
        _ => {}
    }
    if let Some(path) = &cli.config {
        cmd.arg("--config").arg(path);
    }
    if let Some(theme) = &cli.theme {
        cmd.args(["--theme", theme]);
    }
    if cli.hide_selection_counter {
        cmd.arg("--hide-selection-counter");
    }
    if cli.show_selection_counter {
        cmd.arg("--show-selection-counter");
    }
    if !query.is_empty() {
        cmd.args(["--search", query]);
    }
    let default = engine.unwrap_or(&ENGINES[0]);
    let rows = if initial {
        cmd.args([
            "--prompt-only",
            "Search ❯ ",
            "--suggest-engine",
            default.id,
            "--web-engine-picker",
            "--custom-key",
            "10:Ctrl+e",
            "--lines",
            &engine_count(cfg).to_string(),
            "--mesg",
            &format!("Select engine or type to search {}", default.name),
        ]);
        None
    } else if let Some(e) = engine {
        cmd.args([
            "--prompt-only",
            &format!("{} ❯ ", e.name),
            "--custom-key",
            "10:Ctrl+e",
            "--mesg",
            "Enter Search | Ctrl+E Engines | ↑↓ Suggestions",
        ]);
        if supports_suggestions(cfg, e.id) {
            cmd.args(["--suggest-engine", e.id, "--lines", "6"]);
        }
        None
    } else {
        cmd.args([
            "--dmenu",
            "--no-sort",
            "--prompt",
            "Search ❯ ",
            "--lines",
            &engine_count(cfg).to_string(),
            "--mesg",
            "Select engine or type a query",
        ]);
        Some(engine_labels(cfg).join("\n") + "\n")
    };
    let mut child = cmd
        .stdin(if rows.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .spawn()?;
    if let Some(rows) = rows
        && let Some(mut pipe) = child.stdin.take()
    {
        pipe.write_all(rows.as_bytes())?;
    }
    let out = child.wait_with_output()?;
    Ok((
        out.status.code().unwrap_or(1),
        String::from_utf8_lossy(&out.stdout).trim().to_owned(),
    ))
}
fn execute(cli: &Cli) -> Result<i32> {
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return Ok(75);
    }
    if std::env::var_os("SWAYSOCK").is_some()
        && let Ok(out) = Command::new("timeout")
            .args(["1s", "swaymsg", "-t", "get_workspaces", "-r"])
            .output()
        && serde_json::from_slice::<Vec<serde_json::Value>>(&out.stdout)
            .is_ok_and(|ws| ws.iter().any(|w| w["focused"] == true && w["name"] == "4"))
    {
        return Ok(0);
    }
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(format!("/run/user/{}", unsafe { libc::getuid() })));
    let lock = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(runtime.join("native-web-search.lock"))
        .context("web search lock")?;
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Ok(0);
    }
    let cfg = Config::default()
        .native_overrides(&crate::config::config_path(cli.config.as_deref()))
        .search_engines;
    let mut engine = engines(&cfg)
        .find(|e| e.id == cfg.default_engine.as_deref().unwrap_or("google"))
        .unwrap_or(ENGINES[0]);
    let mut query = String::new();
    let mut initial = true;
    loop {
        let (code, text) = menu(Some(&engine), &query, &cfg, cli, initial)?;
        initial = false;
        if code == ENGINE_SELECTED {
            let Some(chosen) = selected(&cfg, &text) else {
                return Ok(75);
            };
            engine = chosen;
            query.clear();
            continue;
        }
        if code == 10 {
            let (c, label) = menu(None, "", &cfg, cli, false)?;
            if c == 0 {
                if let Some(e) = selected(&cfg, &label) {
                    engine = e;
                } else {
                    return Ok(0);
                }
            } else if c != 1 && c != 2 {
                return Ok(if c == 75 { 75 } else { 0 });
            }
            query = text;
            continue;
        }
        if code != 0 || text.is_empty() {
            return Ok(if code == 75 { 75 } else { 0 });
        }
        if let Some((e, q)) = bang(&cfg, &text) {
            engine = e;
            if q.is_empty() {
                query.clear();
                continue;
            }
            println!("{}", url(&e, q));
        } else {
            println!("{}", url(&engine, &text));
        }
        return Ok(0);
    }
}
pub fn run(cli: &Cli) -> i32 {
    match execute(cli) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("foto web search: {err:#}");
            75
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn custom_engine_route_and_bang() {
        let c = Config::parse(
            std::path::Path::new("test.kdl"),
            r#"
            search-engines {
                engine "rustdocs" {
                    prefix "rs"
                    name "Rust Docs"
                    search-url "https://docs.rs/releases/search?query={query}"
                }
            }
        "#,
        )
        .unwrap();
        let cfg = &c.search_engines;
        assert_eq!(engine_count(cfg), 15);
        let (e, q) = bang(cfg, "!rs a & b").unwrap();
        assert_eq!(
            url(&e, q),
            "https://docs.rs/releases/search?query=a%20%26%20b"
        );
        assert_eq!(selected(cfg, "Rust Docs  !rs").unwrap().id, "rustdocs");
        assert!(!supports_suggestions(cfg, e.id));
    }

    #[test]
    fn routing() {
        let cfg = SearchEngines::default();
        assert_eq!(
            url(&ENGINES[0], "abcderf"),
            "https://www.google.com/search?q=abcderf"
        );
        assert_eq!(
            url(&ENGINES[0], "é & ?"),
            "https://www.google.com/search?q=%C3%A9%20%26%20%3F"
        );
        assert_eq!(
            url(&ENGINES[0], "example.org/path"),
            "https://example.org/path"
        );
        assert_eq!(bang(&cfg, "!yt linux gaming").unwrap().0.id, "youtube");
        assert_eq!(bang(&cfg, "!yt linux gaming").unwrap().1, "linux gaming");
        assert!(bang(&cfg, "!unknown").is_none());
        assert_eq!(selected(&cfg, "YouTube  !yt").unwrap().id, "youtube");
        assert_eq!(ENGINES.len(), 14);
        assert_eq!(
            url(&bang(&cfg, "!a laptop").unwrap().0, "laptop"),
            "https://www.amazon.in/s?k=laptop"
        );
        assert_eq!(
            url(&bang(&cfg, "!aus laptop").unwrap().0, "laptop"),
            "https://www.amazon.com/s?k=laptop"
        );
    }
}
