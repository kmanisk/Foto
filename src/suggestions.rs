// SPDX-License-Identifier: GPL-3.0-only
//! Bounded on-demand provider requests. Never network from the renderer event loop.
use std::{
    collections::{HashSet, VecDeque},
    io::Write,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use crate::config::{DebounceMode, SuggestionConfig};

#[derive(Default)]
pub struct AdaptiveDebounce {
    settings: SuggestionConfig,
    iki_ms: Option<u64>,
    rtt_ms: Option<u64>,
}
impl AdaptiveDebounce {
    fn ewma(old: Option<u64>, sample: u64) -> u64 {
        old.map_or(sample, |old| (old * 3 + sample) / 4)
    }
    fn typed(&mut self, interval: Duration) {
        let ms = interval.as_millis().min(1000) as u64;
        // A pause between separate bursts is not a typing cadence sample.
        if ms > 500 {
            self.iki_ms = None;
        } else {
            self.iki_ms = Some(Self::ewma(self.iki_ms, ms));
        }
    }
    fn received(&mut self, elapsed: Duration) {
        self.rtt_ms = Some(Self::ewma(
            self.rtt_ms,
            elapsed.as_millis().min(2000) as u64,
        ));
    }
    fn cadence_delay(&self) -> Duration {
        Duration::from_millis(if self.settings.mode == DebounceMode::Fixed {
            self.settings.fixed_ms
        } else {
            match self.iki_ms {
                Some(0..=80) => self.settings.fast_ms,
                Some(81..=105) => self.settings.normal_ms,
                // A 130 ms timer is too close to a measured 129 ms
                // inter-key interval. Allow bounded delivery jitter before
                // sending a partial query; retain the configured floor.
                Some(iki @ 106..=160) => self.settings.slow_ms.max(iki + 20).min(250),
                _ => self.settings.fixed_ms,
            }
        })
    }
    pub fn delay(&self, in_flight: usize) -> Duration {
        if self.settings.mode == DebounceMode::Adaptive
            && (in_flight > 0 || self.rtt_ms.is_some_and(|rtt| rtt >= 220))
        {
            Duration::from_millis(self.settings.congestion_ms)
        } else {
            self.cadence_delay()
        }
    }
}

#[cfg(test)]
const CACHE_ENTRIES: usize = 32;
#[cfg(test)]
const CACHE_BYTES: usize = 32 * 1024;
type CachedQuery = (Box<str>, Box<[Box<str>]>);

struct Cache {
    max_entries: usize,
    max_bytes: usize,
    entries: VecDeque<CachedQuery>,
    bytes: usize,
}
impl Default for Cache {
    fn default() -> Self {
        let cfg = SuggestionConfig::default();
        Self {
            max_entries: cfg.cache_entries,
            max_bytes: cfg.cache_bytes,
            entries: VecDeque::new(),
            bytes: 0,
        }
    }
}
impl Cache {
    fn get(&self, key: &str) -> Option<Vec<String>> {
        self.entries
            .iter()
            .find(|(k, _)| k.as_ref() == key)
            .map(|(_, rows)| rows.iter().map(|r| r.to_string()).collect())
    }
    fn payload(key: &str, rows: &[Box<str>]) -> usize {
        key.len() + rows.iter().map(|r| r.len()).sum::<usize>()
    }
    fn insert(&mut self, key: &str, rows: &[String]) {
        // Empty results also represent transport failures; don't cache those.
        if rows.is_empty() || self.max_entries == 0 || self.max_bytes == 0 {
            return;
        }
        let rows: Box<[Box<str>]> = rows.iter().map(|r| r.as_str().into()).collect();
        let bytes = Self::payload(key, &rows);
        if bytes > self.max_bytes {
            return;
        }
        if let Some(i) = self.entries.iter().position(|(k, _)| k.as_ref() == key)
            && let Some((k, r)) = self.entries.remove(i)
        {
            self.bytes -= Self::payload(&k, &r);
        }
        while self.entries.len() >= self.max_entries || self.bytes + bytes > self.max_bytes {
            if let Some((k, r)) = self.entries.pop_front() {
                self.bytes -= Self::payload(&k, &r);
            } else {
                break;
            }
        }
        self.bytes += bytes;
        self.entries.push_back((key.into(), rows));
    }
}

pub struct Response {
    pub generation: u64,
    pub query: String,
    pub rows: Vec<String>,
    pub elapsed: Duration,
}

pub struct State {
    pub query: String,
    pub rows: Vec<String>,
    pub changed: Instant,
    pub in_flight: usize,
    pub request_gen: u64,
    pub debounce: AdaptiveDebounce,
    pending: HashSet<String>,
    cache: Cache,
    resolved: bool,
    superseded: bool,
}
impl Default for State {
    fn default() -> Self {
        Self {
            query: String::new(),
            rows: Vec::new(),
            changed: Instant::now(),
            in_flight: 0,
            request_gen: 0,
            debounce: Default::default(),
            pending: Default::default(),
            cache: Default::default(),
            resolved: false,
            superseded: false,
        }
    }
}
impl State {
    pub fn configured(settings: SuggestionConfig) -> Self {
        Self {
            debounce: AdaptiveDebounce {
                settings,
                ..AdaptiveDebounce::default()
            },
            cache: Cache {
                max_entries: if settings.cache_enabled {
                    settings.cache_entries
                } else {
                    0
                },
                max_bytes: settings.cache_bytes,
                ..Cache::default()
            },
            ..Self::default()
        }
    }
    pub fn edit(&mut self, query: &str, now: Instant) {
        if self.query == query {
            return;
        }
        if !self.query.is_empty() && !query.is_empty() {
            self.debounce
                .typed(now.saturating_duration_since(self.changed));
        } else {
            self.debounce.iki_ms = None;
        }
        self.request_gen = self.request_gen.saturating_add(1);
        let forward = query.starts_with(&self.query);
        self.query = query.to_owned();
        self.changed = now;
        self.resolved = false;
        self.superseded |= !self.pending.is_empty();
        if !eligible(query) {
            self.rows.clear();
            self.superseded = false;
        } else if let Some(rows) = self.cache.get(query.trim()) {
            self.rows = rows;
            self.resolved = true;
            self.superseded = false;
        } else if forward && self.debounce.settings.prefix_filter {
            let q = query.trim().to_lowercase();
            self.rows.retain(|r| r.to_lowercase().starts_with(&q));
        } else {
            self.rows.clear();
        }
    }
    pub fn can_request(&self) -> bool {
        self.debounce.settings.enabled
            && !self.resolved
            && self.in_flight < self.debounce.settings.concurrency
            && eligible(&self.query)
            && !self.pending.contains(self.query.trim())
    }
    pub fn request_delay(&self) -> Duration {
        // A stale request must not penalize the latest quiet query if a
        // slot is free. Keep the normal congestion policy otherwise.
        if self.superseded && self.in_flight < self.debounce.settings.concurrency {
            self.debounce.cadence_delay()
        } else {
            self.debounce.delay(self.in_flight)
        }
    }
    pub fn deadline(&self) -> Instant {
        self.changed + self.request_delay()
    }
    pub fn begin_due(&mut self, now: Instant) -> Option<(u64, String)> {
        if now < self.deadline() {
            return None;
        }
        self.begin()
    }
    fn begin(&mut self) -> Option<(u64, String)> {
        if !self.can_request() {
            return None;
        }
        let query = self.query.trim().to_owned();
        self.pending.insert(query.clone());
        self.in_flight += 1;
        Some((self.request_gen, query))
    }
    pub fn complete(&mut self, response: Response) -> bool {
        if !self.pending.remove(&response.query) {
            return false;
        }
        self.in_flight = self.in_flight.saturating_sub(1);
        self.debounce.received(response.elapsed);
        if response.generation != self.request_gen || response.query != self.query.trim() {
            return false;
        }
        self.resolved = true;
        self.superseded = false;
        self.cache.insert(&response.query, &response.rows);
        self.rows = response.rows;
        true
    }
}
pub fn eligible(query: &str) -> bool {
    let q = query.trim();
    (2..=256).contains(&q.chars().count())
        && !q.chars().any(char::is_control)
        && !q.starts_with("http://")
        && !q.starts_with("https://")
        && !q.starts_with("!")
        && !q.starts_with("www.")
}
pub fn supported(engine: &str) -> bool {
    [
        "google",
        "youtube",
        "archwiki",
        "wikipedia",
        "duckduckgo",
        "amazon-in",
        "amazon-us",
    ]
    .contains(&engine)
}
fn endpoint(engine: &str, query: &str) -> Option<String> {
    let q = crate::web_search::encode(query);
    Some(match engine {
        "google" => {
            format!("https://suggestqueries.google.com/complete/search?client=firefox&q={q}")
        }
        "youtube" => {
            format!("https://suggestqueries.google.com/complete/search?client=firefox&ds=yt&q={q}")
        }
        "archwiki" => {
            format!("https://wiki.archlinux.org/api.php?action=opensearch&format=json&search={q}")
        }
        "wikipedia" => {
            format!("https://en.wikipedia.org/w/api.php?action=opensearch&format=json&search={q}")
        }
        "duckduckgo" => format!("https://duckduckgo.com/ac/?q={q}&type=list"),
        "amazon-in" => format!(
            "https://completion.amazon.co.uk/api/2017/suggestions?limit=8&prefix={q}&suggestion-type=KEYWORD&alias=aps&mid=A21TJRUUN4KGV&lop=en_IN"
        ),
        "amazon-us" => format!(
            "https://completion.amazon.com/api/2017/suggestions?limit=8&prefix={q}&suggestion-type=KEYWORD&alias=aps&mid=ATVPDKIKX0DER&lop=en_US"
        ),
        _ => return None,
    })
}
fn decode(engine: &str, data: &[u8]) -> Vec<String> {
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(data) else {
        return Vec::new();
    };
    let values = if matches!(engine, "amazon-in" | "amazon-us") {
        value
            .get("suggestions")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|v| v.get("value").and_then(|v| v.as_str()))
            .collect::<Vec<_>>()
    } else if engine == "duckduckgo" && value.get(0).is_some_and(|v| v.is_object()) {
        value
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.get("phrase").and_then(|v| v.as_str()))
            .collect::<Vec<_>>()
    } else {
        value
            .get(1)
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str())
            .collect::<Vec<_>>()
    };
    let mut seen = std::collections::HashSet::new();
    values
        .into_iter()
        .map(str::trim)
        .filter(|s| {
            !s.is_empty()
                && s.chars().count() <= 256
                && !s.chars().any(char::is_control)
                && seen.insert(*s)
        })
        .take(8)
        .map(str::to_owned)
        .collect()
}
pub fn fetch(engine: &str, query: &str, custom: Option<&str>) -> Vec<String> {
    if !eligible(query) {
        return Vec::new();
    }
    let Some(url) = custom
        .map(|template| template.replace("{query}", &crate::web_search::encode(query)))
        .or_else(|| endpoint(engine, query))
    else {
        return Vec::new();
    };
    // Use the existing system TLS transport, with no interpreter or resident worker.
    // Pass the encoded query through stdin, never the process command line.
    let Ok(mut child) = Command::new("curl")
        .args([
            "-q",
            "--silent",
            "--fail",
            "--proto",
            "=https",
            "--connect-timeout",
            "1.5",
            "--max-time",
            "2",
            "--max-filesize",
            "32768",
            "--user-agent",
            "Mozilla/5.0",
            "--config",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return Vec::new();
    };
    if let Some(mut pipe) = child.stdin.take() {
        let _ = writeln!(pipe, "url = \"{url}\"");
    }
    let Ok(out) = child.wait_with_output() else {
        return Vec::new();
    };
    if !out.status.success() || out.stdout.len() > 32768 {
        return Vec::new();
    }
    decode(engine, &out.stdout)
}
#[cfg(test)]
mod tests {
    use super::{decode, eligible, endpoint, fetch};
    #[test]
    fn provider_formats() {
        assert_eq!(
            decode("archwiki", br#"["linux",["Linux","Linux kernel"]]"#),
            ["Linux", "Linux kernel"]
        );
        assert_eq!(decode("wikipedia", br#"["linux",["Linux"]]"#), ["Linux"]);
        assert_eq!(
            decode(
                "duckduckgo",
                br#"[{"phrase":"linux mint"},{"phrase":"linux mint"}]"#
            ),
            ["linux mint"]
        );
        assert_eq!(
            decode(
                "amazon-in",
                br#"{"suggestions":[{"value":"laptop stand"},{"value":" "}]}"#
            ),
            ["laptop stand"]
        );
        assert!(decode("amazon-us", b"not json").is_empty());
        assert!(
            endpoint("amazon-in", "laptop & mouse")
                .unwrap()
                .contains("prefix=laptop%20%26%20mouse")
        );
        assert!(
            endpoint("amazon-in", "laptop")
                .unwrap()
                .contains("mid=A21TJRUUN4KGV")
        );
        assert!(
            endpoint("amazon-us", "laptop")
                .unwrap()
                .contains("mid=ATVPDKIKX0DER")
        );
        assert!(endpoint("reddit", "linux").is_none());
    }
    #[test]
    #[ignore = "explicit network verification"]
    fn live_providers() {
        for (engine, q) in [
            ("google", "linux"),
            ("youtube", "linux"),
            ("archwiki", "linux"),
            ("wikipedia", "linux"),
            ("duckduckgo", "linux"),
            ("amazon-in", "laptop"),
            ("amazon-us", "laptop"),
        ] {
            let rows = fetch(engine, q, None);
            println!("{engine}: {} suggestions", rows.len());
            assert!(!rows.is_empty(), "{engine}: no suggestions");
        }
    }
    #[test]
    fn cadence_and_congestion_choose_bounded_delays() {
        use super::*;
        for (iki, expected) in [(40, 85), (94, 110), (129, 149), (180, 150)] {
            let mut d = AdaptiveDebounce::default();
            for _ in 0..10 {
                d.typed(Duration::from_millis(iki));
            }
            assert_eq!(d.delay(0).as_millis(), expected);
            assert_eq!(d.delay(1).as_millis(), 225);
            d.received(Duration::from_millis(350));
            assert_eq!(d.delay(0).as_millis(), 225);
        }
    }
    #[test]
    fn slow_cadence_margin_suppresses_partial_query() {
        use super::*;
        let mut s = State::default();
        let start = Instant::now();
        s.edit("linux", start);
        s.edit("linux g", start + Duration::from_millis(129));
        s.edit("linux ga", start + Duration::from_millis(258));
        let prior_deadline = s.changed + Duration::from_millis(130);
        assert!(s.begin_due(prior_deadline).is_none());
        s.edit("linux gaming", start + Duration::from_millis(403));
        assert!(
            s.begin_due(prior_deadline + Duration::from_millis(19))
                .is_none()
        );
        let deadline = s.deadline();
        let (_, q) = s.begin_due(deadline).expect("latest quiet query");
        assert_eq!(q, "linux gaming");
        assert_eq!(s.in_flight, 1);
    }

    #[test]
    fn superseding_query_uses_free_slot_without_congestion_delay() {
        use super::*;
        let mut s = State::default();
        let start = Instant::now();
        s.edit("linux", start);
        let (generation, query) = s.begin_due(s.deadline()).expect("first");
        s.edit("linux g", start + Duration::from_millis(160));
        assert_eq!(s.debounce.delay(1), Duration::from_millis(225));
        assert!(s.request_delay() < Duration::from_millis(225));
        let (new_gen, new_query) = s.begin_due(s.deadline()).expect("second slot");
        s.edit("linux gaming", start + Duration::from_millis(300));
        assert!(!s.can_request());
        assert!(s.begin_due(s.deadline()).is_none());
        assert!(!s.complete(Response {
            generation,
            query,
            rows: vec![],
            elapsed: Duration::from_millis(350)
        }));
        assert!(s.request_delay() < Duration::from_millis(225));
        let (latest_gen, latest_query) = s.begin_due(s.deadline()).expect("freed slot");
        assert_eq!(s.in_flight, 2);
        assert!(!s.complete(Response {
            generation: new_gen,
            query: new_query,
            rows: vec!["stale".into()],
            elapsed: Duration::from_millis(350)
        }));
        assert!(s.complete(Response {
            generation: latest_gen,
            query: latest_query,
            rows: vec!["linux gaming os".into()],
            elapsed: Duration::from_millis(350)
        }));
        assert_eq!(s.rows, ["linux gaming os"]);
        assert_eq!(s.in_flight, 0);
    }

    #[test]
    fn cache_never_exceeds_entry_or_byte_budget() {
        use super::*;
        let mut c = Cache::default();
        for i in 0..100 {
            let key = i.to_string();
            c.insert(&key, &["x".repeat(2000)]);
            assert!(c.bytes <= CACHE_BYTES && c.entries.len() <= CACHE_ENTRIES);
        }
        assert!(c.get("0").is_none());
        assert!(c.get("99").is_some());
        let mut c = Cache::default();
        for i in 0..100 {
            c.insert(&i.to_string(), &["a".into()]);
        }
        assert_eq!(c.entries.len(), 32);
    }
    #[test]
    fn prefix_cache_and_superseded_response() {
        use super::*;
        let mut s = State::default();
        let now = Instant::now();
        s.edit("linux", now);
        let (generation, query) = s.begin().unwrap();
        assert!(s.complete(Response {
            generation,
            query,
            rows: vec!["linux gaming".into(), "linux mint".into()],
            elapsed: Duration::from_millis(80)
        }));
        s.edit("linux g", now + Duration::from_millis(40));
        assert_eq!(s.rows, ["linux gaming"]);
        let (generation, query) = s.begin().unwrap();
        s.edit("linux ga", now + Duration::from_millis(80));
        let (new_gen, new_query) = s.begin().unwrap();
        assert!(s.begin().is_none());
        assert!(s.complete(Response {
            generation: new_gen,
            query: new_query,
            rows: vec!["linux gaming os".into()],
            elapsed: Duration::from_millis(80)
        }));
        assert!(!s.complete(Response {
            generation,
            query,
            rows: vec!["stale".into()],
            elapsed: Duration::from_millis(350)
        }));
        assert_eq!(s.rows, ["linux gaming os"]);
        s.edit("linux", now + Duration::from_millis(120));
        assert!(!s.can_request());
        assert_eq!(s.rows, ["linux gaming", "linux mint"]);
        s.edit("linux ", now + Duration::from_millis(160));
        assert!(!s.can_request());
        assert_eq!(s.rows.len(), 2);
        s.edit("", now + Duration::from_millis(200));
        assert!(s.rows.is_empty());
        assert!(!s.can_request());
    }
    #[test]
    fn settings_enforce_disabled_mode_fixed_delay_and_cache_budget() {
        use super::*;
        let mut s = State::configured(SuggestionConfig {
            enabled: false,
            ..SuggestionConfig::default()
        });
        s.edit("linux", Instant::now());
        assert!(s.begin().is_none());
        let mut s = State::configured(SuggestionConfig {
            mode: DebounceMode::Fixed,
            fixed_ms: 120,
            concurrency: 1,
            cache_enabled: false,
            prefix_filter: false,
            ..SuggestionConfig::default()
        });
        let now = Instant::now();
        s.edit("linux", now);
        let (generation, query) = s.begin().unwrap();
        assert_eq!(s.debounce.delay(1), Duration::from_millis(120));
        assert!(s.complete(Response {
            generation,
            query,
            rows: vec!["linux gaming".into()],
            elapsed: Duration::from_millis(300)
        }));
        s.edit("linux g", now + Duration::from_millis(40));
        assert!(s.rows.is_empty());
        let _ = s.begin().unwrap();
        s.edit("linux", now + Duration::from_millis(80));
        assert!(s.rows.is_empty() && s.begin().is_none());
        assert_eq!(s.cache.entries.len(), 0);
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
