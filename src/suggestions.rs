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
pub fn supported(engine: &str) -> bool {
    ["google", "youtube", "archwiki", "wikipedia", "duckduckgo", "amazon-in", "amazon-us"].contains(&engine)
}
fn endpoint(engine: &str, query: &str) -> Option<String> {
    let q = crate::web_search::encode(query);
    Some(match engine {
        "google" => format!("https://suggestqueries.google.com/complete/search?client=firefox&q={q}"),
        "youtube" => format!("https://suggestqueries.google.com/complete/search?client=firefox&ds=yt&q={q}"),
        "archwiki" => format!("https://wiki.archlinux.org/api.php?action=opensearch&format=json&search={q}"),
        "wikipedia" => format!("https://en.wikipedia.org/w/api.php?action=opensearch&format=json&search={q}"),
        "duckduckgo" => format!("https://duckduckgo.com/ac/?q={q}&type=list"),
        "amazon-in" => format!("https://completion.amazon.co.uk/api/2017/suggestions?limit=8&prefix={q}&suggestion-type=KEYWORD&alias=aps&mid=A21TJRUUN4KGV&lop=en_IN"),
        "amazon-us" => format!("https://completion.amazon.com/api/2017/suggestions?limit=8&prefix={q}&suggestion-type=KEYWORD&alias=aps&mid=ATVPDKIKX0DER&lop=en_US"),
        _ => return None,
    })
}
fn decode(engine: &str, data: &[u8]) -> Vec<String> {
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(data) else { return Vec::new(); };
    let values = if matches!(engine, "amazon-in" | "amazon-us") {
        value.get("suggestions").and_then(|v| v.as_array()).into_iter().flatten().filter_map(|v| v.get("value").and_then(|v| v.as_str())).collect::<Vec<_>>()
    } else if engine == "duckduckgo" && value.get(0).is_some_and(|v| v.is_object()) {
        value.as_array().into_iter().flatten().filter_map(|v| v.get("phrase").and_then(|v| v.as_str())).collect::<Vec<_>>()
    } else {
        value.get(1).and_then(|v| v.as_array()).into_iter().flatten().filter_map(|v| v.as_str()).collect::<Vec<_>>()
    };
    let mut seen = std::collections::HashSet::new();
    values.into_iter().map(str::trim).filter(|s| !s.is_empty() && s.chars().count() <= 256
        && !s.chars().any(char::is_control) && seen.insert(*s)).take(8).map(str::to_owned).collect()
}
pub fn fetch(engine: &str, query: &str) -> Vec<String> {
    if !eligible(query) { return Vec::new(); }
    let Some(url) = endpoint(engine, query) else { return Vec::new(); };
    // Use the existing system TLS transport, with no interpreter or resident worker.
    // Pass the encoded query through stdin, never the process command line.
    let Ok(mut child) = Command::new("curl")
        .args(["-q", "--silent", "--fail", "--proto", "=https", "--connect-timeout", "1.5",
            "--max-time", "2", "--max-filesize", "32768", "--user-agent", "Mozilla/5.0", "--config", "-"])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else { return Vec::new(); };
    if let Some(mut pipe) = child.stdin.take() { let _ = writeln!(pipe, "url = \"{url}\""); }
    let Ok(out) = child.wait_with_output() else { return Vec::new(); };
    if !out.status.success() || out.stdout.len() > 32768 { return Vec::new(); }
    decode(engine, &out.stdout)
}
#[cfg(test)]
mod tests {
    use super::{eligible, decode, endpoint, fetch};
    #[test]
    fn provider_formats() {
        assert_eq!(decode("archwiki", br#"["linux",["Linux","Linux kernel"]]"#), ["Linux","Linux kernel"]);
        assert_eq!(decode("wikipedia", br#"["linux",["Linux"]]"#), ["Linux"]);
        assert_eq!(decode("duckduckgo", br#"[{"phrase":"linux mint"},{"phrase":"linux mint"}]"#), ["linux mint"]);
        assert_eq!(decode("amazon-in", br#"{"suggestions":[{"value":"laptop stand"},{"value":" "}]}"#), ["laptop stand"]);
        assert!(decode("amazon-us", b"not json").is_empty());
        assert!(endpoint("amazon-in","laptop & mouse").unwrap().contains("prefix=laptop%20%26%20mouse"));
        assert!(endpoint("amazon-in","laptop").unwrap().contains("mid=A21TJRUUN4KGV"));
        assert!(endpoint("amazon-us","laptop").unwrap().contains("mid=ATVPDKIKX0DER"));
        assert!(endpoint("reddit","linux").is_none());
    }
    #[test]
    #[ignore = "explicit network verification"]
    fn live_providers() {
        for (engine,q) in [("google","linux"),("youtube","linux"),("archwiki","linux"),("wikipedia","linux"),("duckduckgo","linux"),("amazon-in","laptop"),("amazon-us","laptop")] {
            let rows=fetch(engine,q);
            println!("{engine}: {} suggestions",rows.len());
            assert!(!rows.is_empty(),"{engine}: no suggestions");
        }
    }
    #[test]
    fn requests_only_valid_queries() {
        assert!(!eligible("a"));
        assert!(eligible("linux"));
        assert!(!eligible("https://example.com"));
        assert!(!eligible("a\nb"));
        assert!(!eligible(&"a".repeat(257)));
    }
}
