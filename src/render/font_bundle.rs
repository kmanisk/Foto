// SPDX-License-Identifier: GPL-3.0-only
//! Small invocation-local font database; never enumerate system font directories.
use cosmic_text::{Family, Font, FontSystem, Stretch, Style, Weight, fontdb};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

const INITIAL_FILES: usize = 5;
const EXTRA_FILES: usize = 4;
const MAX_MISSES: usize = 128;

pub(super) struct FontSources {
    paths: Vec<PathBuf>,
    primary: Option<Arc<Font>>,
    ascii_covered: bool,
    misses: Vec<char>,
    weight: Weight,
}

fn font_path(value: &str) -> Option<PathBuf> {
    let value = value.trim();
    if let Some(relative) = value.strip_prefix("~/") {
        return Some(dirs::home_dir()?.join(relative));
    }
    let path = PathBuf::from(value);
    path.is_absolute().then_some(path)
}

fn configured_paths(override_file: Option<&Path>) -> Vec<PathBuf> {
    if let Some(path) = std::env::var_os("FOTO_FONT_FILE") {
        return vec![PathBuf::from(path)];
    }
    if let Some(path) = override_file
        && path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| matches!(e, "ttf" | "otf" | "ttc"))
    {
        return vec![path.to_owned()];
    }
    override_file
        .map(Path::to_owned)
        .or_else(|| dirs::config_dir().map(|dir| dir.join("foto/font-file")))
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map(|value| {
            value
                .lines()
                .filter_map(font_path)
                .take(INITIAL_FILES)
                .collect()
        })
        .unwrap_or_default()
}

fn resolve(pattern: &str) -> Option<PathBuf> {
    let output = Command::new("fc-match")
        .args(["-f", "%{file}\n", "--", pattern])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    font_path(std::str::from_utf8(&output.stdout).ok()?.lines().next()?)
}

fn query(db: &fontdb::Database, family: Family<'_>, weight: Weight) -> Option<fontdb::ID> {
    db.query(&fontdb::Query {
        families: &[family],
        weight,
        stretch: Stretch::Normal,
        style: Style::Normal,
    })
}

fn load(db: &mut fontdb::Database, paths: &mut Vec<PathBuf>, path: &Path) -> bool {
    if paths.contains(&path.to_path_buf()) || !path.is_absolute() {
        return false;
    }
    let before = db.len();
    if db.load_font_file(path).is_err() || db.len() == before {
        return false;
    }
    paths.push(path.to_owned());
    true
}

fn locale() -> String {
    let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()))
        .unwrap_or_else(|| "en-US".to_owned());
    locale
        .split('.')
        .next()
        .unwrap_or("en-US")
        .replace('_', "-")
}

impl FontSources {
    pub(super) fn new(families: &[String], bold: bool, file: Option<&Path>) -> (FontSystem, Self) {
        Self::with_paths(families, bold, configured_paths(file))
    }

    pub(super) fn with_paths(
        families: &[String],
        bold: bool,
        configured: Vec<PathBuf>,
    ) -> (FontSystem, Self) {
        let weight = if bold { Weight::BOLD } else { Weight::NORMAL };
        let family = families.first().map(String::as_str).unwrap_or("sans-serif");
        let mut db = fontdb::Database::new();
        let mut paths = Vec::new();
        // An explicit primary avoids fontconfig cache validation on the common path.
        if let Some(path) = configured.first() {
            load(&mut db, &mut paths, path);
        }
        let matches = |db: &fontdb::Database| {
            query(db, Family::Name(family), weight)
                .and_then(|id| db.face(id))
                .is_some_and(|face| face.weight == weight && face.style == Style::Normal)
        };
        if !matches(&db)
            && let Some(path) = resolve(&format!(
                "{family}:style={}",
                if bold { "Bold" } else { "Regular" }
            ))
        {
            load(&mut db, &mut paths, &path);
        }
        // Prefer concrete small fallback faces; callers may supply distribution-
        // specific alternatives after the primary in the font-file manifest.
        let mut defaults = vec![
            PathBuf::from("/usr/share/fonts/noto/NotoSans-Regular.ttf"),
            PathBuf::from("/usr/share/fonts/noto/NotoSansMono-Regular.ttf"),
        ];
        if let Some(home) = dirs::home_dir() {
            defaults.push(home.join(".local/share/fonts/ttf/SymbolsNerdFontMono-Regular.ttf"));
        }
        defaults.push(PathBuf::from("/usr/share/fonts/TTF/DejaVuSans.ttf"));
        for path in configured.into_iter().skip(1).chain(defaults) {
            if paths.len() >= INITIAL_FILES {
                break;
            }
            load(&mut db, &mut paths, &path);
        }
        if db.is_empty()
            && let Some(path) = resolve("sans-serif")
        {
            load(&mut db, &mut paths, &path);
        }
        // Generic families must reference actual loaded faces, not absent names.
        let first = db
            .faces()
            .next()
            .and_then(|f| f.families.first())
            .map(|(n, _)| n.clone());
        if let Some(first) = first {
            db.set_sans_serif_family(
                if query(&db, Family::Name("Noto Sans"), Weight::NORMAL).is_some() {
                    "Noto Sans".to_owned()
                } else {
                    first.clone()
                },
            );
            db.set_monospace_family(
                if query(&db, Family::Name("Noto Sans Mono"), Weight::NORMAL).is_some() {
                    "Noto Sans Mono".to_owned()
                } else {
                    first.clone()
                },
            );
            db.set_serif_family(first);
        }
        let id = query(&db, Family::Name(family), weight)
            .or_else(|| query(&db, Family::SansSerif, weight))
            .or_else(|| db.faces().next().map(|f| f.id));
        let mut system = FontSystem::new_with_locale_and_db(locale(), db);
        let primary = id.and_then(|id| system.get_font(id, weight));
        let ascii_covered = primary.as_ref().is_some_and(|font| {
            let map = font.as_swash().charmap();
            (' '..='~').all(|ch| map.map(ch) != 0)
        });
        (
            system,
            Self {
                paths,
                primary,
                ascii_covered,
                misses: Vec::new(),
                weight,
            },
        )
    }

    pub(super) fn usable(&self) -> bool {
        self.primary.is_some()
    }

    /// Existing font IDs stay valid on insertion; the database mutation clears
    /// cosmic-text's font-match cache. Only genuinely absent glyphs reach
    /// fontconfig, with a strict invocation-local bound on failed requests.
    pub(super) fn ensure(&mut self, system: &mut FontSystem, text: &str) -> bool {
        if self.ascii_covered && text.is_ascii() {
            return false;
        }
        let mut changed = false;
        for ch in text.chars() {
            if ch.is_control()
                || ch == '\u{200d}'
                || ('\u{fe00}'..='\u{fe0f}').contains(&ch)
                || self.misses.contains(&ch)
                || self
                    .primary
                    .as_ref()
                    .is_some_and(|font| font.as_swash().charmap().map(ch) != 0)
            {
                continue;
            }
            // Do not instantiate the fallback faces for ordinary covered text.
            let ids: Vec<_> = system.db().faces().map(|f| f.id).collect();
            if ids.into_iter().any(|id| {
                system
                    .get_font(id, self.weight)
                    .is_some_and(|font| font.as_swash().charmap().map(ch) != 0)
            }) {
                continue;
            }
            if self.misses.len() >= MAX_MISSES || self.paths.len() >= INITIAL_FILES + EXTRA_FILES {
                continue;
            }
            // Avoid a general fontconfig lookup for common emoji when the known
            // color face is installed; verify coverage before reusing it.
            let path = if ('\u{1f300}'..='\u{1faff}').contains(&ch) {
                let path = PathBuf::from("/usr/share/fonts/noto/NotoColorEmoji.ttf");
                path.is_file().then_some(path)
            } else {
                None
            }
            .or_else(|| resolve(&format!(":charset={:x}", ch as u32)));
            if let Some(path) = path
                && load(system.db_mut(), &mut self.paths, &path)
            {
                changed = true;
            }
            // Bound subprocesses even when fontconfig returns a non-covering face.
            self.misses.push(ch);
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn malformed_font_does_not_enter_database() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("bad.ttf");
        let mut db = fontdb::Database::new();
        let mut paths = Vec::new();
        assert!(!load(&mut db, &mut paths, &path));
        std::fs::write(&path, b"bad font").expect("fixture");
        assert!(!load(&mut db, &mut paths, &path));
        assert!(db.is_empty());
        assert!(paths.is_empty());
    }

    #[test]
    fn configured_bundle_covers_trademark_and_ellipsis_without_scan() {
        let Some(home) = dirs::home_dir() else { return };
        let path = home.join(".local/share/fonts/ttf/IosevkaNerdFontMono-Regular.ttf");
        if !path.is_file() {
            return;
        }
        let (mut system, mut sources) =
            FontSources::with_paths(&["Iosevka Nerd Font Mono".into()], false, vec![path]);
        assert!(sources.usable());
        let count = system.db().len();
        assert!(sources.paths.len() <= INITIAL_FILES);
        assert!(!sources.ensure(&mut system, "Battlefield 4™ … ❯"));
        assert_eq!(system.db().len(), count);
        assert!(sources.misses.is_empty());
    }
}
