// SPDX-License-Identifier: GPL-3.0-only
//! Bounded on-demand provider requests. Never network from the renderer event loop.
use std::{io::Write, process::{Command, Stdio}, time::Instant};

pub struct State {
    pub query: String,
    pub rows: Vec<String>,
    pub changed: Instant,
    pub timer: bool,
    pub in_flight: usize,
    pub pending: std::collections::HashSet<String>,
    pub cache: std::collections::VecDeque<(String, Vec<String>)>,
}
impl Default for State {
    fn default() -> Self {
        Self { query: String::new(), rows: Vec::new(), changed: Instant::now(),
            timer: false, in_flight: 0, pending: Default::default(), cache: Default::default() }
    }
}
pub fn eligible(query: &str) -> bool {
    let q = query.trim();
    (2..=256).contains(&q.chars().count()) && !q.chars().any(char::is_control)
        && !q.starts_with("http://") && !q.starts_with("https://") && !q.starts_with("!") && !q.starts_with("www.")
}
pub fn fetch(engine: &str, query: &str) -> Vec<String> {
    if !eligible(query) || !["google", "youtube", "archwiki", "wikipedia", "duckduckgo"].contains(&engine) {
        return Vec::new();
    }
    let Some(home) = dirs::home_dir() else { return Vec::new(); };
    let helper = home.join(".local/lib/fuzzel_websearch.py");
    // Bounded lifetime even if DNS or TLS stalls. Query travels via stdin, not argv.
    let Ok(mut child) = Command::new("/usr/bin/timeout")
        .args(["--kill-after=1s", "2s", "/usr/bin/python3"])
        .arg(helper).args(["--suggestions-json", engine])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else {
        return Vec::new();
    };
    if let Some(mut pipe) = child.stdin.take() { let _ = pipe.write_all(query.as_bytes()); }
    let Ok(out) = child.wait_with_output() else { return Vec::new(); };
    if !out.status.success() || out.stdout.len() > 32768 { return Vec::new(); }
    let Ok(rows) = serde_json::from_slice::<Vec<String>>(&out.stdout) else { return Vec::new(); };
    let mut seen = std::collections::HashSet::new();
    rows.into_iter().filter(|s| !s.trim().is_empty() && s.chars().count() <= 256
        && !s.chars().any(char::is_control) && seen.insert(s.clone())).take(8).collect()
}
#[cfg(test)]
mod tests {
    use super::eligible;
    #[test]
    fn requests_only_valid_queries() {
        assert!(!eligible("a"));
        assert!(eligible("linux"));
        assert!(!eligible("https://example.com"));
        assert!(!eligible("a\nb"));
        assert!(!eligible(&"a".repeat(257)));
    }
}
