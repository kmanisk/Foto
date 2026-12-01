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

// Return the single byte span without allocating a vector for unsuccessful
// fields or non-title matches. Preserve the original Unicode per-char folding.
fn substring_span(haystack: &str, needle: &str, smart_case: bool) -> Option<(i32, (usize, usize))> {
    if needle.is_empty() {
        return Some((0, (0, 0)));
    }
    let sensitive = case_sensitive(needle, smart_case);
    if haystack.is_ascii() && needle.is_ascii() {
        let needle = needle.as_bytes();
        let start = haystack.as_bytes().windows(needle.len()).position(|part| {
            if sensitive {
                part == needle
            } else {
                part.eq_ignore_ascii_case(needle)
            }
        })?;
        let score = 80 + (needle.len() as i32 * 2) - (start as i32).min(30);
        return Some((score, (start, start + needle.len())));
    }
    let count = needle.chars().count();
    for (index, (start, _)) in haystack.char_indices().enumerate() {
        let mut chars = haystack[start..].char_indices();
        let mut end = start;
        let matches = needle.chars().all(|b| {
            let Some((offset, a)) = chars.next() else {
                return false;
            };
            end = start + offset + a.len_utf8();
            eq_char(a, b, sensitive)
        });
        if matches {
            let score = 80 + (count as i32 * 2) - (index as i32).min(30);
            return Some((score, (start, end)));
        }
    }
    None
}

pub fn substring_match(
    haystack: &str,
    needle: &str,
    smart_case: bool,
) -> Option<(i32, Vec<(usize, usize)>)> {
    if needle.is_empty() {
        return Some((0, Vec::new()));
    }
    substring_span(haystack, needle, smart_case).map(|(score, span)| (score, vec![span]))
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
        MatchMode::Smart => smart_name_match(haystack, needle, smart_case),
        MatchMode::Substring => substring_match(haystack, needle, smart_case),
        MatchMode::Exact => exact_match(haystack, needle, smart_case),
    }
}

// One ASCII insertion, deletion, substitution or adjacent transposition.
// Called only for sufficiently long name tokens, not metadata or menus.
fn one_edit(a: &[u8], b: &[u8], sensitive: bool) -> bool {
    if a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let eq = |x: u8, y: u8| {
        if sensitive {
            x == y
        } else {
            x.eq_ignore_ascii_case(&y)
        }
    };
    let i = a
        .iter()
        .zip(b)
        .position(|(&x, &y)| !eq(x, y))
        .unwrap_or(a.len().min(b.len()));
    let equal = |x: &[u8], y: &[u8]| x.len() == y.len() && x.iter().zip(y).all(|(&x, &y)| eq(x, y));
    if a.len() == b.len() {
        i == a.len()
            || equal(&a[i + 1..], &b[i + 1..])
            || (i + 1 < a.len()
                && eq(a[i], b[i + 1])
                && eq(a[i + 1], b[i])
                && equal(&a[i + 2..], &b[i + 2..]))
    } else if a.len() > b.len() {
        equal(&a[i + 1..], &b[i..])
    } else {
        equal(&a[i..], &b[i + 1..])
    }
}

fn literal_name_match(
    name: &str,
    token: &str,
    smart_case: bool,
) -> Option<(i32, Vec<(usize, usize)>)> {
    let (score, (start, end)) = substring_span(name, token, smart_case)?;
    let bonus = if start == 0 && end == name.len() {
        300
    } else if start == 0 {
        200
    } else if name[..start]
        .chars()
        .next_back()
        .is_some_and(|c| !c.is_alphanumeric())
    {
        100
    } else {
        0
    };
    Some((score + bonus, vec![(start, end)]))
}

fn smart_name_match(
    name: &str,
    token: &str,
    smart_case: bool,
) -> Option<(i32, Vec<(usize, usize)>)> {
    if let Some(hit) = literal_name_match(name, token, smart_case) {
        return Some(hit);
    }
    let len = token.chars().count();
    if !(3..=64).contains(&len) {
        return None;
    }
    let sensitive = case_sensitive(token, smart_case);
    // Cheap allocation-free subsequence check before the existing scorer.
    let mut chars = name.chars();
    if token
        .chars()
        .all(|b| chars.any(|a| eq_char(a, b, sensitive)))
        && let Some((score, ranges)) = fuzzy_match(name, token, smart_case)
        && let (Some(first), Some(last)) = (ranges.first(), ranges.last())
        && name[first.0..last.1].chars().count() <= len + (len / 2).max(4)
    {
        return Some((score.min(65), ranges));
    }
    if len < 4 || !token.is_ascii() {
        return None;
    }
    for word in name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        if word.is_ascii() && one_edit(word.as_bytes(), token.as_bytes(), sensitive) {
            // Do not highlight a wrong character as an exact match.
            return Some((40, Vec::new()));
        }
    }
    None
}

fn score_name(query: &Query, name: &str, fuzzy: bool) -> Option<Hit> {
    let mut hit = Hit {
        index: 0,
        score: 0,
        ranges: Vec::new(),
    };
    for token in &query.tokens {
        let (score, ranges) = if fuzzy {
            smart_name_match(name, token, query.smart_case)
        } else {
            literal_name_match(name, token, query.smart_case)
        }?;
        hit.score += score;
        hit.ranges.extend(ranges);
    }
    hit.ranges.sort_unstable();
    // Overlapping query tokens must not produce overlapping render spans.
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (start, end) in hit.ranges {
        if let Some(last) = merged.last_mut()
            && start <= last.1
        {
            last.1 = last.1.max(end);
        } else {
            merged.push((start, end));
        }
    }
    hit.ranges = merged;
    Some(hit)
}

fn rank_smart_apps(apps: &[AppEntry], query: &Query, usage: &Usage) -> Vec<Hit> {
    for fuzzy in [false, true] {
        let mut hits: Vec<_> = apps
            .iter()
            .enumerate()
            .filter_map(|(index, app)| {
                let mut hit = score_name(query, &app.name, fuzzy)?;
                hit.index = index;
                // Usage can break close ties, not override a stronger name tier.
                hit.score += (usage.boost(&app.id) as i32).min(20);
                Some(hit)
            })
            .collect();
        if !hits.is_empty() {
            sort_hits(apps, &mut hits);
            return hits;
        }
    }
    let mut fallback = query.clone();
    fallback.mode = MatchMode::Substring;
    rank_apps(apps, &fallback, usage)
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
    // The desktop launcher searches name and generic only; do not join
    // disabled fields on every key event.
    let keywords = if query.fields.iter().any(|f| f == "keywords") {
        app.keywords.join(" ")
    } else {
        String::new()
    };
    let exec_joined = if query.fields.iter().any(|f| f == "exec") {
        app.argv.join(" ")
    } else {
        String::new()
    };
    let mut total = 0i32;
    let mut title_ranges = Vec::new();
    for token in &query.tokens {
        enum Ranges {
            Single((usize, usize)),
            Multiple(Vec<(usize, usize)>),
        }
        let mut best: Option<(i32, Ranges, bool)> = None;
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
            let matched = if query.mode == MatchMode::Substring {
                substring_span(field, token, query.smart_case)
                    .map(|(score, span)| (score, Ranges::Single(span)))
            } else {
                match_field(field, token, query.mode, query.smart_case)
                    .map(|(score, ranges)| (score, Ranges::Multiple(ranges)))
            };
            if let Some((score, ranges)) = matched {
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
            title_ranges = match ranges {
                Ranges::Single(span) => vec![span],
                Ranges::Multiple(ranges) => ranges,
            };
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

fn compare_names(a: &str, b: &str) -> std::cmp::Ordering {
    if a.is_ascii() && b.is_ascii() {
        a.bytes()
            .map(|v| v.to_ascii_lowercase())
            .cmp(b.bytes().map(|v| v.to_ascii_lowercase()))
    } else {
        // str::to_lowercase has context-sensitive Unicode behavior. Keep it
        // for non-ASCII rather than changing ordering with per-char folding.
        a.to_lowercase().cmp(&b.to_lowercase())
    }
}

/// Prefix extension in substring mode cannot introduce a match which did
/// not satisfy the previous query. Exact matching is explicitly excluded.
pub fn can_narrow(old: &str, new: &str, mode: MatchMode) -> bool {
    mode == MatchMode::Substring && !old.trim().is_empty() && new.starts_with(old)
}

pub fn rerank_apps(apps: &[AppEntry], query: &Query, usage: &Usage, hits: &mut Vec<Hit>) {
    hits.retain_mut(|previous| {
        let Some(app) = apps.get(previous.index) else {
            return false;
        };
        let Some(mut hit) = score_app(query, app) else {
            return false;
        };
        hit.index = previous.index;
        hit.score += usage.boost(&app.id) as i32;
        *previous = hit;
        true
    });
    sort_hits(apps, hits);
}

pub fn rank_apps(apps: &[AppEntry], query: &Query, usage: &Usage) -> Vec<Hit> {
    if query.mode == MatchMode::Smart && !query.is_empty() {
        return rank_smart_apps(apps, query, usage);
    }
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
    sort_hits(apps, &mut hits);
    hits
}

fn sort_hits(apps: &[AppEntry], hits: &mut [Hit]) {
    hits.sort_unstable_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| compare_names(&apps[a.index].name, &apps[b.index].name))
            // Original stable sort preserved catalog order for equal names.
            .then_with(|| a.index.cmp(&b.index))
    });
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
    fn smart_search_prefers_titles_and_recovers_typos() {
        let apps = vec![
            app("Looking Glass Client", ""),
            app("GTK Settings", "Adjust Look and Feel"),
            app("ArtCraft Launcher", "App Launcher"),
            app("Firefox", "Web Browser"),
        ];
        let config = SearchConfig {
            mode: MatchMode::Smart,
            smart_case: false,
            ..config()
        };
        for (input, expected) in [
            ("look", 0),
            ("arcraft", 2),
            ("arcraft launcher", 2),
            ("artcrfat", 2),
            ("artcrft", 2),
            ("artcraft", 2),
            ("ffx", 3),
            ("web browser", 3),
        ] {
            let hits = rank_apps(&apps, &Query::new(input, &config), &Usage::default());
            assert_eq!(
                hits.iter().map(|h| h.index).collect::<Vec<_>>(),
                [expected],
                "{input}"
            );
        }
        assert!(rank_apps(&apps, &Query::new("zzzzzzz", &config), &Usage::default()).is_empty());
        assert!(!can_narrow("ar", "arc", MatchMode::Smart));
    }

    #[test]
    fn smart_literal_prefix_beats_frecency_and_merges_highlights() {
        let apps = vec![app("ArtCraft Launcher", ""), app("Other ArtCraft", "")];
        let mut usage = Usage::default();
        usage.apps.insert(
            apps[1].id.clone(),
            UsageEntry {
                count: 100,
                last: now_secs(),
            },
        );
        let config = SearchConfig {
            mode: MatchMode::Smart,
            smart_case: false,
            ..config()
        };
        let hits = rank_apps(&apps, &Query::new("art artcraft", &config), &usage);
        assert_eq!(hits[0].index, 0);
        assert_eq!(hits[0].ranges, [(0, 8)]);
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

#[cfg(test)]
mod substring_parity_tests {
    use super::*;

    fn substring_reference(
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

    #[test]
    fn ascii_and_unicode_spans_match_reference() {
        let words = [
            "",
            "A",
            "a",
            "FIREfox",
            "Firefox",
            "Web Browser",
            "Café",
            "CAFÉ",
            "İstanbul",
            "Straße",
            "Σίσυφος",
            "αβ猫",
            "e\u{0301}",
            "👩‍💻",
            "a\u{0301}BC",
            "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxFoo",
        ];
        for hay in words {
            for needle in words {
                for smart in [false, true] {
                    assert_eq!(
                        substring_match(hay, needle, smart),
                        substring_reference(hay, needle, smart),
                        "{hay:?}, {needle:?}, {smart}"
                    );
                }
            }
        }
        // All contiguous UTF-8 substrings, including one-byte and multibyte boundaries.
        for hay in words {
            let ends: Vec<_> = hay
                .char_indices()
                .map(|(i, _)| i)
                .chain(std::iter::once(hay.len()))
                .collect();
            for &start in &ends {
                for &end in &ends {
                    if start > end {
                        continue;
                    }
                    let needle = &hay[start..end];
                    for smart in [false, true] {
                        assert_eq!(
                            substring_match(hay, needle, smart),
                            substring_reference(hay, needle, smart)
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn sort_order_preserves_original_lowercase_semantics() {
        let words = [
            "a", "A", "Z", "z", "Σ", "ΟΣ", "ος", "οσ", "İ", "i", "Café", "CAFE",
        ];
        for a in words {
            for b in words {
                assert_eq!(compare_names(a, b), a.to_lowercase().cmp(&b.to_lowercase()));
            }
        }
    }
    fn score_app_reference(query: &Query, app: &AppEntry) -> Option<Hit> {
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
            type FieldMatch = (i32, Vec<(usize, usize)>, bool);
            let mut best: Option<FieldMatch> = None;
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
                if let Some((score, ranges)) = if query.mode == MatchMode::Substring {
                    substring_reference(field, token, query.smart_case)
                } else {
                    match_field(field, token, query.mode, query.smart_case)
                } {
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

    fn rank_apps_reference(apps: &[AppEntry], query: &Query, usage: &Usage) -> Vec<Hit> {
        let mut hits: Vec<Hit> = apps
            .iter()
            .enumerate()
            .filter_map(|(index, app)| {
                let mut hit = score_app_reference(query, app)?;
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

    fn assert_same(a: &[Hit], b: &[Hit]) {
        assert_eq!(a.len(), b.len());
        for (left, right) in a.iter().zip(b) {
            assert_eq!(
                (left.index, left.score, &left.ranges),
                (right.index, right.score, &right.ranges)
            );
        }
    }
    fn fixture_apps() -> Vec<AppEntry> {
        let mut apps = crate::catalog::desktop::load_all(false, false);
        for name in [
            "Firefox",
            "firefox",
            "Café",
            "CAFÉ",
            "İstanbul",
            "Σίσυφος",
            "日本語",
            "a\u{0301}bc",
            "👩‍💻",
        ] {
            apps.push(AppEntry {
                id: name.into(),
                name: name.into(),
                generic: "Web Browser".into(),
                comment: "Example comment".into(),
                keywords: vec!["internet".into()],
                icon: None,
                argv: vec![name.into()],
                terminal: false,
                working_dir: None,
                desktop_file: "/tmp/foto-search-test.desktop".into(),
                only_show_in: Vec::new(),
                not_show_in: Vec::new(),
                try_exec: None,
            });
        }
        apps
    }
    #[test]
    fn ranking_and_incremental_match_full_catalog_on_all_edits() {
        let apps = fixture_apps();
        let usage = Usage::default();
        for smart in [false, true] {
            let mut config = SearchConfig {
                mode: MatchMode::Substring,
                smart_case: smart,
                ..SearchConfig::default()
            };
            for fields in [
                vec!["name".into(), "generic".into()],
                vec![
                    "name".into(),
                    "generic".into(),
                    "comment".into(),
                    "keywords".into(),
                    "exec".into(),
                ],
            ] {
                config.fields = fields;
                let mut old = "";
                let mut hits = Vec::new();
                for input in [
                    "",
                    "f",
                    "fi",
                    "fir",
                    "fire",
                    "fireF",
                    "Fire",
                    "Firef",
                    "Firefox",
                    "Firefox ",
                    "Firefox w",
                    "Firefox web",
                    "Firefox",
                    "c",
                    "ca",
                    "caf",
                    "café",
                    "CAFÉ",
                    "İ",
                    "İs",
                    "Σ",
                    "Σί",
                    "日",
                    "日本",
                    "a",
                    "a\u{0301}",
                    "👩",
                    "👩‍💻",
                    "",
                ] {
                    let query = Query::new(input, &config);
                    let reference = rank_apps_reference(&apps, &query, &usage);
                    let full = rank_apps(&apps, &query, &usage);
                    assert_same(&reference, &full);
                    if can_narrow(old, input, config.mode) {
                        rerank_apps(&apps, &query, &usage, &mut hits);
                    } else {
                        hits = rank_apps(&apps, &query, &usage);
                    }
                    assert_same(&full, &hits);
                    old = input;
                }
            }
        }
        assert!(!can_narrow("a", "ab", MatchMode::Exact));
        assert!(!can_narrow("abc", "ab", MatchMode::Substring));
    }

    #[test]
    #[ignore = "explicit performance measurement"]
    fn catalog_rank_microbenchmark() {
        use std::hint::black_box;
        use std::time::Instant;
        let apps = fixture_apps();
        let usage = Usage::default();
        let config = SearchConfig {
            mode: MatchMode::Substring,
            smart_case: false,
            fields: vec!["name".into(), "generic".into()],
            ..SearchConfig::default()
        };
        let queries = [
            "w", "wa", "way", "wayd", "waydr", "waydro", "waydroi", "waydroid",
        ];
        for repeat in 0..3 {
            for variant in if repeat % 2 == 0 {
                [0, 1, 2]
            } else {
                [2, 1, 0]
            } {
                let start = Instant::now();
                for _ in 0..600 {
                    let mut previous = "";
                    let mut hits = Vec::new();
                    for input in queries {
                        let query = Query::new(black_box(input), &config);
                        hits = match variant {
                            0 => rank_apps_reference(black_box(&apps), &query, &usage),
                            1 => rank_apps(black_box(&apps), &query, &usage),
                            _ if can_narrow(previous, input, config.mode) => {
                                rerank_apps(&apps, &query, &usage, &mut hits);
                                hits
                            }
                            _ => rank_apps(&apps, &query, &usage),
                        };
                        black_box(&hits);
                        previous = input;
                    }
                }
                println!(
                    "RANK_BENCH variant={variant} entries={} ms={:.3}",
                    apps.len(),
                    start.elapsed().as_secs_f64() * 1000.0
                );
            }
        }
    }
}
