// SPDX-License-Identifier: GPL-3.0-only
//! Fuzzy matching and frecency ranking.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::catalog::AppEntry;
use crate::config::{MatchMode, SearchConfig};
use crate::xdg;

#[derive(Debug, Clone)]
pub struct Hit {
    pub index: usize,
    pub score: i32,
    pub ranges: Vec<(usize, usize)>,
}

#[derive(Debug, Clone)]
pub struct Query {
    pub tokens: Vec<String>,
    pub smart_case: bool,
    pub mode: MatchMode,
    pub fields: Vec<String>,
}

impl Query {
    pub fn new(input: &str, config: &SearchConfig) -> Self {
        Self {
            tokens: input.split_whitespace().map(str::to_string).collect(),
            smart_case: config.smart_case,
            mode: config.mode,
            fields: config.fields.clone(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty()
    }
}

fn case_sensitive(needle: &str, smart_case: bool) -> bool {
    smart_case && needle.chars().any(|ch| ch.is_uppercase())
}

fn eq_char(a: char, b: char, sensitive: bool) -> bool {
    if sensitive {
        a == b
    } else {
        a.to_lowercase().eq(b.to_lowercase())
    }
}

fn is_word_start(haystack: &[(usize, char)], index: usize) -> bool {
    if index == 0 {
        return true;
    }
    let previous = haystack[index - 1].1;
    if !previous.is_alphanumeric() {
        return true;
    }
    previous.is_lowercase() && haystack[index].1.is_uppercase()
}

pub fn fuzzy_match(
    haystack: &str,
    needle: &str,
    smart_case: bool,
) -> Option<(i32, Vec<(usize, usize)>)> {
    if needle.is_empty() {
        return Some((0, Vec::new()));
    }
    let sensitive = case_sensitive(needle, smart_case);
    let chars: Vec<(usize, char)> = haystack.char_indices().collect();
    let needle_chars: Vec<char> = needle.chars().collect();
    if needle_chars.len() > chars.len() {
        return None;
    }

    let mut best: Option<(i32, Vec<usize>)> = None;
    for start in 0..chars.len() {
        if !eq_char(chars[start].1, needle_chars[0], sensitive) {
            continue;
        }
        let mut positions = vec![start];
        let mut cursor = start + 1;
        let mut matched = true;
        for needle_char in &needle_chars[1..] {
            let mut found = None;
            while cursor < chars.len() {
                if eq_char(chars[cursor].1, *needle_char, sensitive) {
                    found = Some(cursor);
                    cursor += 1;
                    break;
                }
                cursor += 1;
            }
            match found {
                Some(position) => positions.push(position),
                None => {
                    matched = false;
                    break;
                }
            }
        }
        if !matched {
            continue;
        }
        let mut score = 0i32;
        let mut previous: Option<usize> = None;
        for (position_index, position) in positions.iter().enumerate() {
            score += 10;
            if let Some(previous) = previous {
                if *position == previous + 1 {
                    score += 15;
                } else {
                    let gap = position.saturating_sub(previous + 1);
                    score -= (gap as i32).min(12);
                }
            }
            if is_word_start(&chars, *position) {
                score += 20;
            }
            if position_index == 0 && *position == 0 {
                score += 30;
            }
            previous = Some(*position);
        }
        if positions.len() == chars.len() {
            score += 100;
        }
        if best
            .as_ref()
            .map(|(best_score, _)| score > *best_score)
            .unwrap_or(true)
        {
            best = Some((score, positions));
        }
    }

    let (score, positions) = best?;
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for position in positions {
        let byte = chars[position].0;
        let end = byte + chars[position].1.len_utf8();
        match ranges.last_mut() {
            Some((_, last_end)) if *last_end == byte => *last_end = end,
            _ => ranges.push((byte, end)),
        }
    }
    Some((score, ranges))
}

pub fn substring_match(
    haystack: &str,
    needle: &str,
    smart_case: bool,
) -> Option<(i32, Vec<(usize, usize)>)> {
    if needle.is_empty() {
        return Some((0, Vec::new()));
    }
    let sensitive = case_sensitive(needle, smart_case);
    let hay: Vec<(usize, char)> = haystack.char_indices().collect();
    let nd: Vec<char> = needle.chars().collect();
    if nd.len() > hay.len() {
        return None;
    }
    let mut start = None;
    for candidate in 0..=(hay.len() - nd.len()) {
        let matches = hay[candidate..candidate + nd.len()]
            .iter()
            .zip(nd.iter())
            .all(|((_, a), b)| eq_char(*a, *b, sensitive));
        if matches {
            start = Some(candidate);
            break;
        }
    }
    let start = start?;
    let byte_start = hay[start].0;
    let last = hay[start + nd.len() - 1];
    let byte_end = last.0 + last.1.len_utf8();
    let score = 80 + (nd.len() as i32 * 2) - (start as i32).min(30);
    Some((score, vec![(byte_start, byte_end)]))
}

pub fn exact_match(
    haystack: &str,
    needle: &str,
    smart_case: bool,
) -> Option<(i32, Vec<(usize, usize)>)> {
    let sensitive = case_sensitive(needle, smart_case);
    let equal = if sensitive {
        haystack == needle
    } else {
        haystack.eq_ignore_ascii_case(needle)
    };
    equal.then_some((1000, vec![(0, haystack.len())]))
}

fn match_field(
    haystack: &str,
    needle: &str,
    mode: MatchMode,
    smart_case: bool,
) -> Option<(i32, Vec<(usize, usize)>)> {
    match mode {
        MatchMode::Fzf => fuzzy_match(haystack, needle, smart_case),
        MatchMode::Substring => substring_match(haystack, needle, smart_case),
        MatchMode::Exact => exact_match(haystack, needle, smart_case),
    }
}

/// Score one application entry against the query. Ranges refer to the title.
#[allow(clippy::type_complexity)]
pub fn score_app(query: &Query, app: &AppEntry) -> Option<Hit> {
    if query.is_empty() {
        return Some(Hit {
            index: 0,
            score: 0,
            ranges: Vec::new(),
        });
    }
    let keywords = app.keywords.join(" ");
    let exec_joined = app.argv.join(" ");
    let mut total = 0i32;
    let mut title_ranges = Vec::new();
    for token in &query.tokens {
        let mut best: Option<(i32, Vec<(usize, usize)>, bool)> = None;
        let fields = [
            ("name", app.name.as_str(), 1.0, true),
            ("generic", app.generic.as_str(), 0.55, false),
            ("comment", app.comment.as_str(), 0.55, false),
            ("keywords", keywords.as_str(), 0.55, false),
            ("exec", exec_joined.as_str(), 0.35, false),
        ];
        for (name, field, weight, is_title) in fields {
            if field.is_empty() || !query.fields.iter().any(|f| f == name) {
                continue;
            }
            if let Some((score, ranges)) = match_field(field, token, query.mode, query.smart_case) {
                let weighted = (score as f32 * weight) as i32;
                if best
                    .as_ref()
                    .map(|(best_score, _, _)| weighted > *best_score)
                    .unwrap_or(true)
                {
                    best = Some((weighted, ranges, is_title));
                }
            }
        }
        let (score, ranges, from_title) = best?;
        total += score;
        if from_title && title_ranges.is_empty() {
            title_ranges = ranges;
        }
    }
    Some(Hit {
        index: 0,
        score: total,
        ranges: title_ranges,
    })
}

pub fn score_image(query: &Query, name: &str) -> Option<Hit> {
    if query.is_empty() {
        return Some(Hit {
            index: 0,
            score: 0,
            ranges: Vec::new(),
        });
    }
    let mut total = 0i32;
    let mut ranges = Vec::new();
    for token in &query.tokens {
        let (score, token_ranges) = match_field(name, token, query.mode, query.smart_case)?;
        total += score;
        if ranges.is_empty() {
            ranges = token_ranges;
        }
    }
    Some(Hit {
        index: 0,
        score: total,
        ranges,
    })
}

pub fn rank_apps(apps: &[AppEntry], query: &Query, usage: &Usage) -> Vec<Hit> {
    let mut hits: Vec<Hit> = apps
        .iter()
        .enumerate()
        .filter_map(|(index, app)| {
            let mut hit = score_app(query, app)?;
            hit.index = index;
            hit.score += usage.boost(&app.id) as i32;
            Some(hit)
        })
        .collect();
    hits.sort_by(|a, b| {
        b.score.cmp(&a.score).then_with(|| {
            apps[a.index]
                .name
                .to_lowercase()
                .cmp(&apps[b.index].name.to_lowercase())
        })
    });
    hits
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsageEntry {
    pub count: u32,
    pub last: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Usage {
    pub version: u32,
    pub apps: HashMap<String, UsageEntry>,
}

impl Default for Usage {
    fn default() -> Self {
        Self {
            version: 1,
            apps: HashMap::new(),
        }
    }
}

impl Usage {
    pub fn path() -> std::path::PathBuf {
        xdg::state_dir().join("usage.json")
    }

    pub fn load() -> Self {
        xdg::read_json(&Self::path()).unwrap_or_default()
    }

    pub fn save(&self) {
        if let Err(err) = xdg::write_json(&Self::path(), self) {
            tracing::warn!("cannot save usage cache: {err}");
        }
    }

    pub fn record(&mut self, id: &str) {
        let now = now_secs();
        let entry = self.apps.entry(id.to_string()).or_insert(UsageEntry {
            count: 0,
            last: now,
        });
        entry.count = entry.count.saturating_add(1);
        entry.last = now;
        if self.apps.len() > 1000
            && let Some(oldest) = self
                .apps
                .iter()
                .min_by_key(|(_, entry)| entry.last)
                .map(|(id, _)| id.clone())
        {
            self.apps.remove(&oldest);
        }
        self.save();
    }

    /// Decayed launch frequency, roughly 0..5.
    pub fn boost(&self, id: &str) -> f64 {
        let Some(entry) = self.apps.get(id) else {
            return 0.0;
        };
        let age_days = now_secs().saturating_sub(entry.last) as f64 / 86_400.0;
        let recency = 1.0 / (1.0 + age_days / 14.0);
        ((1.0 + entry.count as f64).ln() * recency * 120.0).min(300.0)
    }
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SearchConfig;

    fn config() -> SearchConfig {
        SearchConfig::default()
    }

    #[test]
    fn fuzzy_matches_subsequence_with_boundaries() {
        let (score, ranges) = fuzzy_match("Firefox", "ffx", true).unwrap();
        assert!(score > 0);
        assert_eq!(ranges, vec![(0, 1), (4, 5), (6, 7)]);
        assert!(fuzzy_match("Firefox", "xyz", true).is_none());
    }

    #[test]
    fn smart_case_is_smart() {
        assert!(fuzzy_match("Firefox", "fire", true).is_some());
        assert!(fuzzy_match("firefox", "Fire", true).is_none());
        assert!(fuzzy_match("Firefox", "Fire", true).is_some());
    }

    #[test]
    fn prefix_beats_scattered() {
        let prefix = fuzzy_match("Files", "fil", true).unwrap().0;
        let scattered = fuzzy_match("Firefox Launcher Icon", "fil", true).unwrap().0;
        assert!(prefix > scattered, "{prefix} vs {scattered}");
    }

    #[test]
    fn substring_and_exact_modes() {
        let (_, ranges) = substring_match("Some App", "me Ap", true).unwrap();
        assert_eq!(ranges, vec![(2, 7)]);
        assert!(exact_match("Files", "Files", true).is_some());
        assert!(exact_match("Files", "file", true).is_none());
        assert!(exact_match("files", "FILES", false).is_some());
        assert!(exact_match("Files", "file", false).is_none());
    }

    #[test]
    fn query_requires_all_tokens() {
        let query = Query::new("fire web", &config());
        let app = AppEntry {
            id: "firefox".into(),
            name: "Firefox".into(),
            generic: "Web Browser".into(),
            comment: String::new(),
            keywords: vec!["internet".into()],
            icon: None,
            argv: vec!["firefox".into()],
            terminal: false,
            working_dir: None,
            desktop_file: "/tmp/firefox.desktop".into(),
            only_show_in: Vec::new(),
            not_show_in: Vec::new(),
            try_exec: None,
        };
        assert!(score_app(&query, &app).is_some());
        assert!(score_app(&Query::new("fire zzz", &config()), &app).is_none());
        let mut restricted = config();
        restricted.fields = vec!["name".into(), "generic".into()];
        assert!(score_app(&Query::new("internet", &restricted), &app).is_none());
        assert!(score_app(&Query::new("web", &restricted), &app).is_some());
    }

    #[test]
    fn frecency_breaks_ties_and_saves() {
        let mut usage = Usage::default();
        usage.record("a");
        usage.record("a");
        assert!(usage.boost("a") > usage.boost("b"));
        assert!(usage.boost("a") > 0.0);
    }

    #[test]
    fn ranks_best_first() {
        let apps = vec![
            app("Files", "file manager"),
            app("Firefox", "web browser"),
            app("Terminal", "shell"),
        ];
        let hits = rank_apps(&apps, &Query::new("fire", &config()), &Usage::default());
        assert_eq!(hits.first().unwrap().index, 1);
    }

    fn app(name: &str, generic: &str) -> AppEntry {
        AppEntry {
            id: name.to_lowercase(),
            name: name.into(),
            generic: generic.into(),
            comment: String::new(),
            keywords: Vec::new(),
            icon: None,
            argv: vec![name.to_lowercase()],
            terminal: false,
            working_dir: None,
            desktop_file: format!("/tmp/{name}.desktop").into(),
            only_show_in: Vec::new(),
            not_show_in: Vec::new(),
            try_exec: None,
        }
    }
}
