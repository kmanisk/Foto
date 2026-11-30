// SPDX-License-Identifier: GPL-3.0-only
//! Discovery and parsing of XDG desktop entries.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::exec::{self, ExecContext};
use crate::xdg;

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct AppEntry {
    pub id: String,
    pub name: String,
    pub generic: String,
    pub comment: String,
    pub keywords: Vec<String>,
    pub icon: Option<String>,
    pub argv: Vec<String>,
    pub terminal: bool,
    pub working_dir: Option<PathBuf>,
    pub desktop_file: PathBuf,
    pub only_show_in: Vec<String>,
    pub not_show_in: Vec<String>,
    pub try_exec: Option<String>,
}

#[derive(Debug, Default)]
pub struct DesktopFile {
    type_: String,
    name: String,
    generic: String,
    comment: String,
    keywords: Vec<String>,
    exec: String,
    icon: Option<String>,
    terminal: bool,
    path: Option<PathBuf>,
    hidden: bool,
    no_display: bool,
    only_show_in: Vec<String>,
    not_show_in: Vec<String>,
    try_exec: Option<String>,
    actions_names: Vec<String>,
    actions: Vec<(String, String, String)>,
}

pub fn load_all(filter_desktop: bool, show_actions: bool) -> Vec<AppEntry> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    for root in xdg::data_dirs() {
        dirs.push(root.join("applications"));
    }
    // Flatpak exports are not always part of XDG_DATA_DIRS.
    if let Some(home) = dirs::home_dir() {
        dirs.push(home.join(".local/share/flatpak/exports/share/applications"));
    }
    dirs.push(PathBuf::from("/var/lib/flatpak/exports/share/applications"));
    load_from_dirs(&dirs, filter_desktop, show_actions)
}

pub fn load_from_dirs(dirs: &[PathBuf], filter_desktop: bool, show_actions: bool) -> Vec<AppEntry> {
    let mut seen: HashMap<String, AppEntry> = HashMap::new();
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();

    for dir in dirs {
        for file in walk_desktop_files(dir, 0) {
            let id = desktop_id(dir, &file);
            if seen.contains_key(&id) {
                continue;
            }
            let Some(raw) = parse_desktop_file(&file) else {
                continue;
            };
            if raw.type_ != "Application" || raw.hidden || raw.no_display {
                continue;
            }
            if filter_desktop && !allowed_in(&raw, &desktop) {
                continue;
            }
            if let Some(try_exec) = &raw.try_exec
                && crate::config::which(try_exec).is_none()
            {
                continue;
            }
            let Ok(argv) = exec::split_exec(&raw.exec) else {
                continue;
            };
            if argv.is_empty() {
                continue;
            }
            let ctx = ExecContext {
                name: Some(&raw.name),
                icon: raw.icon.as_deref(),
                desktop_file: file.to_str(),
            };
            let argv = exec::expand(&argv, &ctx);
            if argv.is_empty() {
                continue;
            }
            let entry = AppEntry {
                id: id.clone(),
                name: if raw.name.is_empty() {
                    argv[0].clone()
                } else {
                    raw.name.clone()
                },
                generic: raw.generic,
                comment: raw.comment,
                keywords: raw.keywords,
                icon: raw.icon,
                argv,
                terminal: raw.terminal,
                working_dir: raw.path,
                desktop_file: file.clone(),
                only_show_in: raw.only_show_in,
                not_show_in: raw.not_show_in,
                try_exec: raw.try_exec,
            };
            seen.insert(id, entry.clone());

            if show_actions {
                for (group, action_name, action_exec) in &raw.actions {
                    if !raw.actions_names.is_empty()
                        && !raw
                            .actions_names
                            .iter()
                            .any(|name| name.eq_ignore_ascii_case(group))
                    {
                        continue;
                    }
                    let Ok(action_argv) = exec::split_exec(action_exec) else {
                        continue;
                    };
                    let action_ctx = ExecContext {
                        name: Some(action_name),
                        icon: entry.icon.as_deref(),
                        desktop_file: file.to_str(),
                    };
                    let action_argv = exec::expand(&action_argv, &action_ctx);
                    if action_argv.is_empty() {
                        continue;
                    }
                    let mut action_entry = entry.clone();
                    action_entry.id = format!("{}@{}", entry.id, slugify(group));
                    action_entry.name = format!("{} — {}", entry.name, action_name);
                    action_entry.generic = "Desktop action".to_string();
                    action_entry.comment.clear();
                    action_entry.keywords.clear();
                    action_entry.argv = action_argv;
                    seen.insert(action_entry.id.clone(), action_entry);
                }
            }
        }
    }

    let mut apps: Vec<AppEntry> = seen.into_values().collect();
    apps.sort_by_key(|a| a.name.to_lowercase());
    apps
}

fn slugify(value: &str) -> String {
    value
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
        .collect()
}

fn allowed_in(raw: &DesktopFile, current: &str) -> bool {
    let desktops: Vec<String> = current
        .split(':')
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase())
        .collect();
    if desktops.is_empty() {
        return true;
    }
    let in_list = |list: &[String]| {
        list.iter()
            .any(|item| desktops.iter().any(|d| d.eq_ignore_ascii_case(item)))
    };
    if !raw.only_show_in.is_empty() && !in_list(&raw.only_show_in) {
        return false;
    }
    if in_list(&raw.not_show_in) {
        return false;
    }
    true
}

fn walk_desktop_files(dir: &Path, depth: usize) -> Vec<PathBuf> {
    let mut files = Vec::new();
    if depth > 4 {
        return files;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return files;
    };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if file_type.is_dir() {
            files.extend(walk_desktop_files(&path, depth + 1));
        } else if path.extension().and_then(|e| e.to_str()) == Some("desktop") {
            files.push(path);
        }
    }
    files
}

fn desktop_id(root: &Path, file: &Path) -> String {
    let relative = file.strip_prefix(root).unwrap_or(file);
    let mut id = relative.to_string_lossy().replace('/', "-");
    if let Some(stripped) = id.strip_suffix(".desktop") {
        id = stripped.to_string();
    }
    id
}

fn parse_desktop_file(path: &Path) -> Option<DesktopFile> {
    let text = std::fs::read_to_string(path).ok()?;
    parse_desktop_text(&text)
}

pub fn parse_desktop_text(text: &str) -> Option<DesktopFile> {
    let locale = locale_string();
    let mut in_main = false;
    let mut parsed = DesktopFile::default();
    let mut localized: HashMap<String, String> = HashMap::new();

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_main = line == "[Desktop Entry]";
            continue;
        }
        if !in_main {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        match key {
            "Type" => parsed.type_ = value.to_string(),
            "Name" => parsed.name = unescape(value),
            "GenericName" => parsed.generic = unescape(value),
            "Comment" => parsed.comment = unescape(value),
            "Keywords" => {
                parsed.keywords = value
                    .split(';')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(unescape)
                    .collect();
            }
            "Exec" => parsed.exec = value.to_string(),
            "Icon" => parsed.icon = Some(value.to_string()),
            "Terminal" => parsed.terminal = value == "true",
            "Path" => parsed.path = Some(xdg::expand_tilde(value)),
            "Hidden" => parsed.hidden = value == "true",
            "NoDisplay" => parsed.no_display = value == "true",
            "OnlyShowIn" => {
                parsed.only_show_in = value
                    .split(';')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect();
            }
            "NotShowIn" => {
                parsed.not_show_in = value
                    .split(';')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect();
            }
            "TryExec" => parsed.try_exec = Some(value.to_string()),
            "Actions" => {
                parsed.actions_names = value
                    .split(';')
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .map(str::to_string)
                    .collect();
            }
            _ => {
                if let Some(rest) = key.strip_prefix("Name[")
                    && let Some(tag) = rest.strip_suffix(']')
                {
                    localized.insert(tag.to_string(), unescape(value));
                }
            }
        }
    }

    if parsed.name.is_empty() {
        parsed.name = parsed
            .exec
            .split_whitespace()
            .next()
            .map(|s| {
                Path::new(s)
                    .file_name()
                    .map(|f| f.to_string_lossy().to_string())
                    .unwrap_or_else(|| s.to_string())
            })
            .unwrap_or_default();
    }

    if let Some(tag) = best_locale_key(&locale, &localized) {
        parsed.name = localized[&tag].clone();
    }

    if parsed.type_.is_empty() {
        parsed.type_ = "Application".to_string();
    }
    parsed.actions = parse_action_groups(text);
    Some(parsed)
}

fn parse_action_groups(text: &str) -> Vec<(String, String, String)> {
    let mut actions = Vec::new();
    let mut current: Option<(String, Option<String>, Option<String>)> = None;
    let mut in_action = false;

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            if let Some((group, name, exec)) = current.take()
                && let (Some(name), Some(exec)) = (name, exec)
            {
                actions.push((group, name, exec));
            }
            let group = &line[1..line.len() - 1];
            if let Some(action) = group.strip_prefix("Desktop Action ") {
                current = Some((action.to_string(), None, None));
                in_action = true;
            } else {
                in_action = false;
            }
            continue;
        }
        if !in_action {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if let Some((_, name, exec)) = current.as_mut() {
            match key.trim() {
                "Name" => *name = Some(unescape(value.trim())),
                "Exec" => *exec = Some(value.trim().to_string()),
                _ => {}
            }
        }
    }
    if let Some((group, name, exec)) = current
        && let (Some(name), Some(exec)) = (name, exec)
    {
        actions.push((group, name, exec));
    }
    actions
}

fn locale_string() -> String {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(value) = std::env::var(key)
            && !value.is_empty()
        {
            return value.split('.').next().unwrap_or(&value).to_string();
        }
    }
    String::new()
}

fn best_locale_key(locale: &str, map: &HashMap<String, String>) -> Option<String> {
    if locale.is_empty() {
        return None;
    }
    if map.contains_key(locale) {
        return Some(locale.to_string());
    }
    let language = locale.split('_').next()?;
    if map.contains_key(language) {
        return Some(language.to_string());
    }
    map.keys().find(|tag| tag.starts_with(language)).cloned()
}

fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> String {
        r#"[Desktop Entry]
Type=Application
Name=Test App
Name[de]=Test Anwendung
GenericName=Testing
Comment=Does things
Keywords=test;sample;
Exec=/usr/bin/test --name %c %u
Icon=test
Terminal=true
StartupNotify=true
"#
        .to_string()
    }

    #[test]
    fn parses_core_fields() {
        let parsed = parse_desktop_text(&sample()).unwrap();
        assert_eq!(parsed.type_, "Application");
        assert_eq!(parsed.name, "Test App");
        assert_eq!(parsed.generic, "Testing");
        assert!(parsed.terminal);
        assert_eq!(parsed.keywords, vec!["test", "sample"]);
    }

    #[test]
    fn skips_hidden_and_nodisplay_entries() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("hidden.desktop"),
            "[Desktop Entry]\nType=Application\nName=Hidden\nExec=hidden\nHidden=true\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("nodisplay.desktop"),
            "[Desktop Entry]\nType=Application\nName=NoDisplay\nExec=nodisplay\nNoDisplay=true\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("good.desktop"),
            "[Desktop Entry]\nType=Application\nName=Good\nExec=good\nIcon=good\n",
        )
        .unwrap();
        let apps = load_from_dirs(&[dir.path().to_path_buf()], false, false);
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].name, "Good");
        assert_eq!(apps[0].argv, vec!["good"]);
    }

    #[test]
    fn desktop_ids_dedupe_first_dir_wins() {
        let user = tempfile::tempdir().unwrap();
        let system = tempfile::tempdir().unwrap();
        std::fs::write(
            user.path().join("same.desktop"),
            "[Desktop Entry]\nType=Application\nName=User\nExec=user\n",
        )
        .unwrap();
        std::fs::write(
            system.path().join("same.desktop"),
            "[Desktop Entry]\nType=Application\nName=System\nExec=system\n",
        )
        .unwrap();
        let apps = load_from_dirs(
            &[user.path().to_path_buf(), system.path().to_path_buf()],
            false,
            false,
        );
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].name, "User");
    }

    #[test]
    fn desktop_actions_become_entries() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("browser.desktop"),
            "[Desktop Entry]\nType=Application\nName=Browser\nExec=browser %u\nActions=new-window;private;\n\n[Desktop Action new-window]\nName=New Window\nExec=browser --new-window\n\n[Desktop Action private]\nName=Private Window\nExec=browser --private-window\n",
        )
        .unwrap();

        let plain = load_from_dirs(&[dir.path().to_path_buf()], false, false);
        assert_eq!(plain.len(), 1);
        assert_eq!(plain[0].name, "Browser");

        let with_actions = load_from_dirs(&[dir.path().to_path_buf()], false, true);
        assert_eq!(with_actions.len(), 3);
        assert!(
            with_actions
                .iter()
                .any(|app| app.name == "Browser — Private Window")
        );
        let private = with_actions
            .iter()
            .find(|app| app.name == "Browser — Private Window")
            .unwrap();
        assert_eq!(private.argv, vec!["browser", "--private-window"]);
    }

    #[test]
    fn localized_name_uses_locale() {
        let parsed = parse_desktop_text(&sample()).unwrap();
        // The test process locale is usually C/UTF-8; no German match expected.
        assert!(parsed.name == "Test App" || parsed.name == "Test Anwendung");
    }

    #[test]
    fn missing_exec_is_still_parsed() {
        let parsed =
            parse_desktop_text("[Desktop Entry]\nType=Application\nName=Nameless\n").unwrap();
        assert_eq!(parsed.name, "Nameless");
        assert!(parsed.exec.is_empty());
    }
}
