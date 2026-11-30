// SPDX-License-Identifier: GPL-3.0-only
//! Native engine selection and URL routing. The caller owns browser dispatch.
use anyhow::{Context, Result};
use std::{
    fs::OpenOptions,
    io::Write,
    os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
    path::PathBuf,
    process::{Command, Stdio},
};

struct Engine {
    id: &'static str,
    name: &'static str,
    url: &'static str,
    aliases: &'static str,
}
const ENGINES: &[Engine] = &[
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
fn selected(text: &str) -> Option<&'static Engine> {
    ENGINES.iter().find(|e| label(e) == text)
}
fn bang(text: &str) -> Option<(&'static Engine, &str)> {
    let text = text.strip_prefix('!')?;
    let (name, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    ENGINES
        .iter()
        .find(|e| {
            e.aliases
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
    format!("{}{}", e.url, encode(q))
}
fn menu(engine: Option<&Engine>, query: &str, floating: bool) -> Result<(i32, String)> {
    let mut cmd = Command::new(std::env::current_exe()?);
    cmd.args(["--desktop", "--no-icons", "--width", "504"]);
    if !floating {
        cmd.arg("--top");
    }
    if !query.is_empty() {
        cmd.args(["--search", query]);
    }
    let rows = if let Some(e) = engine {
        cmd.args([
            "--prompt-only",
            &format!("{} ❯ ", e.name),
            "--custom-key",
            "10:Ctrl+e",
            "--mesg",
            "Enter Search | Ctrl+E Engines | ↑↓ Suggestions",
        ]);
        if crate::suggestions::supported(e.id) {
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
            &ENGINES.len().to_string(),
            "--mesg",
            "Google default | Select engine or type a query",
        ]);
        Some(ENGINES.iter().map(label).collect::<Vec<_>>().join("\n") + "\n")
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
fn execute(floating: bool) -> Result<i32> {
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
    let (code, text) = menu(None, "", floating)?;
    if code != 0 || text.is_empty() {
        return Ok(if code == 75 { 75 } else { 0 });
    }
    let mut engine = if let Some(e) = selected(&text) {
        e
    } else if let Some((e, q)) = bang(&text) {
        if !q.is_empty() {
            println!("{}", url(e, q));
            return Ok(0);
        }
        e
    } else {
        println!("{}", url(&ENGINES[0], &text));
        return Ok(0);
    };
    let mut query = String::new();
    loop {
        let (code, text) = menu(Some(engine), &query, floating)?;
        if code == 10 {
            let (c, label) = menu(None, "", floating)?;
            if c == 0 {
                if let Some(e) = selected(&label) {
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
        if let Some((e, q)) = bang(&text) {
            engine = e;
            if q.is_empty() {
                query.clear();
                continue;
            }
            println!("{}", url(e, q));
        } else {
            println!("{}", url(engine, &text));
        }
        return Ok(0);
    }
}
pub fn run(floating: bool) -> i32 {
    match execute(floating) {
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
    fn routing() {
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
        assert_eq!(bang("!yt linux gaming").unwrap().0.id, "youtube");
        assert_eq!(bang("!yt linux gaming").unwrap().1, "linux gaming");
        assert!(bang("!unknown").is_none());
        assert_eq!(selected("YouTube  !yt").unwrap().id, "youtube");
        assert_eq!(ENGINES.len(), 14);
        assert_eq!(
            url(bang("!a laptop").unwrap().0, "laptop"),
            "https://www.amazon.in/s?k=laptop"
        );
        assert_eq!(
            url(bang("!aus laptop").unwrap().0, "laptop"),
            "https://www.amazon.com/s?k=laptop"
        );
    }
}
