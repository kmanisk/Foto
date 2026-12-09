// SPDX-License-Identifier: GPL-3.0-only
//! Opt-in, namespace-scoped pins for selectors with stable non-secret row IDs.
use std::collections::BTreeSet;
use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const MAX_PINS: usize = 512;
const MAX_ID_BYTES: usize = 256;
const MAX_FILE_BYTES: u64 = 1024 * 1024;

pub fn parse_namespace(value: &str) -> Result<String, String> {
    if !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        Ok(value.to_owned())
    } else {
        Err("pin namespace must contain 1–64 ASCII letters, digits, '-' or '_'".into())
    }
}

fn valid_id(value: &str) -> bool {
    !value.is_empty() && value.len() <= MAX_ID_BYTES && !value.chars().any(char::is_control)
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn load(path: &Path) -> io::Result<BTreeSet<String>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(err) => return Err(err),
    };
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(invalid("pin store is too large"));
    }
    let ids: BTreeSet<String> = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
    if ids.len() > MAX_PINS || ids.iter().any(|id| !valid_id(id)) {
        return Err(invalid("invalid pin store"));
    }
    Ok(ids)
}

/// Keeps only a compact membership bitmap on the rendering/search path.
/// The row ID is never the display text or the transient ranking position.
pub struct Pins {
    path: PathBuf,
    field: usize,
    delimiter: char,
    flags: Vec<bool>,
    any: bool,
}

impl Pins {
    pub fn open(
        namespace: &str,
        field: usize,
        delimiter: char,
        rows: &[String],
    ) -> io::Result<Self> {
        let namespace = parse_namespace(namespace).map_err(io::Error::other)?;
        Self::at(
            crate::xdg::state_dir()
                .join("pins")
                .join(format!("{namespace}.json")),
            field,
            delimiter,
            rows,
        )
    }

    fn at(path: PathBuf, field: usize, delimiter: char, rows: &[String]) -> io::Result<Self> {
        if field == 0 {
            return Err(invalid("pin identity field must be 1-based"));
        }
        let ids = load(&path)?;
        let mut state = Self {
            path,
            field,
            delimiter,
            flags: Vec::new(),
            any: false,
        };
        state.update(rows, &ids);
        Ok(state)
    }

    fn id<'a>(&self, row: &'a str) -> Option<&'a str> {
        // Missing fields must never fall back to the whole row.
        row.split(self.delimiter)
            .nth(self.field - 1)
            .filter(|id| valid_id(id))
    }

    fn update(&mut self, rows: &[String], ids: &BTreeSet<String>) {
        if ids.is_empty() {
            self.flags.clear();
            self.any = false;
            return;
        }
        self.flags = rows
            .iter()
            .map(|row| self.id(row).is_some_and(|id| ids.contains(id)))
            .collect();
        self.any = self.flags.iter().any(|&flag| flag);
    }

    pub fn contains(&self, index: usize) -> bool {
        self.flags.get(index).copied().unwrap_or(false)
    }

    /// Stable partition: pinned matching rows first; preserve all ranking and
    /// original indices within each group.
    pub fn prioritize(&self, hits: &mut [crate::search::Hit]) {
        if self.any {
            hits.sort_by_key(|hit| !self.contains(hit.index));
        }
    }

    pub fn toggle(&mut self, rows: &[String], index: usize) -> io::Result<()> {
        let id = rows
            .get(index)
            .and_then(|row| self.id(row))
            .ok_or_else(|| invalid("row has no valid stable pin ID"))?;
        let dir = self
            .path
            .parent()
            .ok_or_else(|| invalid("invalid pin path"))?;
        DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        // Lock only the explicit mutation, not startup, search or rendering.
        // Reload under the lock so concurrent invocations cannot lose updates.
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(self.path.with_extension("lock"))?;
        lock.try_lock().map_err(io::Error::other)?;
        let mut ids = load(&self.path)?;
        if !ids.remove(id) {
            if ids.len() >= MAX_PINS {
                return Err(invalid("pin limit reached"));
            }
            ids.insert(id.to_owned());
        }
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(tmp.as_file_mut(), &ids).map_err(io::Error::other)?;
        tmp.as_file_mut().write_all(b"\n")?;
        tmp.as_file().sync_all()?;
        tmp.persist(&self.path).map_err(|err| err.error)?;
        // File content is synced and rename is atomic. Directory fsync is best
        // effort: a failure cannot undo the already-committed rename.
        let _ = File::open(dir).and_then(|dir| dir.sync_all());
        self.update(rows, &ids);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    fn rows() -> Vec<String> {
        ["alpha\ta", "beta\tb", "renamed\ta", "missing", "emoji\t👩‍💻"]
            .map(str::to_owned)
            .to_vec()
    }

    #[test]
    fn stable_ids_persist_and_aliases_share_membership() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("themes.json");
        let rows = rows();
        let mut a = Pins::at(path.clone(), 2, '\t', &rows).unwrap();
        assert!(!path.exists());
        a.toggle(&rows, 0).unwrap();
        assert!(a.contains(0) && a.contains(2) && !a.contains(1));
        let reordered = vec![rows[1].clone(), rows[2].clone(), rows[4].clone()];
        let mut b = Pins::at(path.clone(), 2, '\t', &reordered).unwrap();
        assert!(b.contains(1) && !b.contains(0));
        b.toggle(&reordered, 2).unwrap();
        a.toggle(&rows, 0).unwrap();
        let c = Pins::at(path, 2, '\t', &rows).unwrap();
        assert!(!c.contains(0) && c.contains(4));
    }

    #[test]
    fn ranking_is_stable_and_source_indices_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let rows = rows();
        let mut pins = Pins::at(dir.path().join("test.json"), 2, '\t', &rows).unwrap();
        pins.toggle(&rows, 0).unwrap();
        let mut hits: Vec<_> = [4, 2, 1, 0]
            .into_iter()
            .map(|index| crate::search::Hit {
                index,
                score: 1,
                ranges: vec![],
            })
            .collect();
        pins.prioritize(&mut hits);
        assert_eq!(
            hits.iter().map(|h| h.index).collect::<Vec<_>>(),
            [2, 0, 4, 1]
        );
    }

    #[test]
    fn invalid_ids_namespaces_and_corrupt_stores_fail_closed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.json");
        let rows = rows();
        assert!(parse_namespace("../oops").is_err());
        assert!(parse_namespace("themes").is_ok());
        let mut pins = Pins::at(path.clone(), 2, '\t', &rows).unwrap();
        assert!(pins.toggle(&rows, 3).is_err());
        assert!(!path.exists());
        fs::write(&path, b"invalid json").unwrap();
        assert!(pins.toggle(&rows, 0).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"invalid json");
    }

    #[test]
    fn namespaces_are_independent_and_locked_mutations_fail_without_writes() {
        let dir = tempfile::tempdir().unwrap();
        let rows = rows();
        let path = dir.path().join("a.json");
        let mut a = Pins::at(path.clone(), 2, '\t', &rows).unwrap();
        let b = Pins::at(dir.path().join("b.json"), 2, '\t', &rows).unwrap();
        let lock = File::create(path.with_extension("lock")).unwrap();
        lock.try_lock().unwrap();
        assert!(a.toggle(&rows, 0).is_err());
        assert!(!path.exists());
        drop(lock);
        a.toggle(&rows, 0).unwrap();
        assert!(!b.contains(0));
    }
}
