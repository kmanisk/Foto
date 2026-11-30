// SPDX-License-Identifier: GPL-3.0-only
//! Local, on-demand bookmark mode. Never launches a browser itself.
use crate::{cli::{Cli, Options}, config::{Color, Config}, ui};
use anyhow::{Context, Result, anyhow, bail};
use std::{collections::HashMap, fs::{self, File, OpenOptions}, os::{fd::AsRawFd, unix::fs::OpenOptionsExt}, path::{Path, PathBuf}, process::Command, time::Instant};

pub(crate) fn read_colors(path: &Path, config: &mut Config) -> Result<()> {
    let source = fs::read_to_string(path)?;
    let mut in_colors = false;
    let mut values = HashMap::new();
    for line in source.lines().map(str::trim) {
        if line.starts_with('[') {
            in_colors = line == "[colors]";
        } else if in_colors && let Some((k, v)) = line.split_once('=') {
            let v = v.trim().trim_start_matches('#');
            if !matches!(v.len(), 6 | 8) || !v.bytes().all(|b| b.is_ascii_hexdigit()) {
                bail!("invalid theme color: {k}");
            }
            values.insert(k.trim(), Color::parse(&v[..6]).map_err(|e| anyhow!(e))?);
        }
    }
    let get = |k: &str| values.get(k).copied().ok_or_else(|| anyhow!("missing color: {k}"));
    let c = &mut config.colors;
    c.background = get("background")?;
    c.background_2 = c.background;
    c.icon_tile = c.background;
    c.text = get("text")?;
    c.input = c.text;
    c.placeholder = c.text;
    c.counter = c.text;
    c.message = c.text;
    c.matched = get("match")?;
    c.accent = c.matched;
    c.prompt = c.matched;
    c.selection = get("selection")?;
    c.selection_text = get("selection-text")?;
    c.selection_match = get("selection-match")?;
    c.border = get("border")?;
    Ok(())
}

fn authority(url: &str) -> &str {
    url.split_once("://").map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or("")).unwrap_or("")
}

fn load_rows(path: &Path, icons: &Path) -> Result<Vec<String>> {
    let source = fs::read_to_string(path)?;
    let mut rows = Vec::new();
    for line in source.lines() {
        let mut fields = line.splitn(3, '|').map(str::trim);
        let title = fields.next().unwrap_or("");
        let url = fields.next().unwrap_or("");
        let icon = fields.next().unwrap_or("web-browser");
        if title.is_empty() || !(url.starts_with("https://") || url.starts_with("http://")) {
            continue;
        }
        let icon = if !icon.is_empty() && icon.bytes().all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c)) { icon } else { "web-browser" };
        let path = icons.join(format!("{icon}.svg"));
        let icon = if path.is_file() { path.to_string_lossy().into_owned() } else { icon.to_owned() };
        let fields = [title, url, authority(url), &icon];
        if fields.iter().any(|f| f.contains(['\t','\n','\r','\0'])) { continue; }
        rows.push(fields.join("\t"));
    }
    Ok(rows)
}

pub fn url_for(text: &str) -> String {
    let text = text.trim();
    if text.is_empty() { return String::new(); }
    if text.starts_with("http://") || text.starts_with("https://") { return text.to_owned(); }
    let (host, tail) = text.split_once('/').unwrap_or((text, ""));
    let domain = host.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && host.bytes().all(|c| c.is_ascii_alphanumeric() || b".-".contains(&c))
        && host.rsplit_once('.').is_some_and(|(prefix,tld)| !prefix.is_empty() && ["com","org","io","net","edu","dev","gov","app"].contains(&tld))
        && !tail.chars().any(char::is_whitespace);
    if text.starts_with("www.") || domain { return format!("https://{text}"); }
    let mut out = String::from("https://www.google.com/search?q=");
    use std::fmt::Write;
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { out.push(b as char); }
        else { let _ = write!(out, "%{b:02X}"); }
    }
    out
}

fn lock(runtime: &Path) -> Result<Option<File>> {
    let file = OpenOptions::new().create(true).write(true).truncate(false).mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC).open(runtime.join("native-web-bookmarks.lock"))?;
    // SAFETY: the owned File remains open until the menu exits.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        return Ok(Some(file));
    }
    let err = std::io::Error::last_os_error();
    if err.kind() == std::io::ErrorKind::WouldBlock { Ok(None) } else { Err(err.into()) }
}

pub(crate) fn gaming_workspace() -> bool {
    if std::env::var_os("SWAYSOCK").is_none() { return false; }
    let Ok(out) = Command::new("swaymsg").args(["-t","get_workspaces","-r"]).output() else { return false; };
    let Ok(rows) = serde_json::from_slice::<Vec<serde_json::Value>>(&out.stdout) else { return false; };
    rows.iter().any(|w| w["focused"] == true && w["name"] == "4")
}

fn execute(cli: &Cli, started: Instant) -> Result<i32> {
    let home = dirs::home_dir().context("missing HOME")?;
    let mut config = Config::parse(Path::new("embedded-bookmarks.kdl"), include_str!("bookmarks.kdl"))
        .map_err(|e| anyhow!("{e}"))?;
    read_colors(&home.join(".local/state/theme/fuzzel.ini"), &mut config)?;
    let rows = load_rows(&home.join(".config/rofi/favorites.list"), &home.join(".local/share/icons/hicolor/scalable/apps"))?;
    if rows.is_empty() { bail!("no bookmarks"); }
    if cli.check_config { println!("config ok: native bookmarks ({} entries)", rows.len()); return Ok(0); }
    if std::env::var_os("WAYLAND_DISPLAY").is_none() { bail!("Wayland unavailable"); }
    if gaming_workspace() { return Ok(0); }
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(format!("/run/user/{}", unsafe { libc::getuid() })));
    let Some(_lock) = lock(&runtime)? else { return Ok(0); };
    let mut options = Options::from(cli);
    options.dmenu = true;
    options.with_nth = Some(1);
    options.match_nth = Some(1);
    options.accept_nth = Some(2);
    options.nth_delimiter = '\t';
    options.index = false;
    options.only_match = false;
    options.no_icons = false;
    // Existing renderer returns 1 for cancellation. Errors remain distinct.
    match ui::run(config, options, Some(rows), started) {
        Ok(1) => Ok(0),
        Ok(code) => Ok(code),
        Err(err) => Err(anyhow!("{err}")),
    }
}

pub fn run(cli: &Cli, started: Instant) -> i32 {
    match execute(cli, started) {
        Ok(code) => code,
        Err(err) => { eprintln!("foto bookmarks: {err:#}"); 75 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn urls() {
        for (input, expected) in [
            ("https://reddit.com", "https://reddit.com"),
            ("www.amazon.com", "https://www.amazon.com"),
            ("example.org/path", "https://example.org/path"),
            ("linux kernel", "https://www.google.com/search?q=linux%20kernel"),
            ("é & ?", "https://www.google.com/search?q=%C3%A9%20%26%20%3F"),
            ("", ""),
            ("foo.com bar", "https://www.google.com/search?q=foo.com%20bar"),
        ] { assert_eq!(url_for(input), expected); }
    }
    #[test]
    fn rows_and_lock() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("list");
        fs::write(&path, "Reddit | https://reddit.com/r/linux | reddit\nBad | file:///etc/passwd | bad\nTest | https://example.org | ../bad\n").unwrap();
        let rows = load_rows(&path,d.path()).unwrap();
        assert_eq!(rows, ["Reddit\thttps://reddit.com/r/linux\treddit.com\treddit","Test\thttps://example.org\texample.org\tweb-browser"]);
        let held = lock(d.path()).unwrap().unwrap();
        assert!(lock(d.path()).unwrap().is_none());
        drop(held);
        assert!(lock(d.path()).unwrap().is_some());
    }
}
