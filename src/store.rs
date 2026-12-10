//! File access for inventory-relative paths.
//!
//! Every path inside `inventory.toml` (golden configs, mock transcripts,
//! compliance file) is relative to the inventory's own directory. The
//! [`Store`] resolves those paths. The program ships no sample data; unit tests
//! use an in-memory store with the files in `tests/fixtures/demo/`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::error::NetdriftError;

/// Sample files for unit tests only (`tests/fixtures/demo/`).
#[cfg(test)]
const SAMPLES: &[(&str, &str)] = &[
    (
        "inventory.toml",
        include_str!("../tests/fixtures/demo/inventory.toml"),
    ),
    (
        "compliance.toml",
        include_str!("../tests/fixtures/demo/compliance.toml"),
    ),
    (
        "golden/core-rtr-01.cfg",
        include_str!("../tests/fixtures/demo/golden/core-rtr-01.cfg"),
    ),
    (
        "golden/dist-sw-01.cfg",
        include_str!("../tests/fixtures/demo/golden/dist-sw-01.cfg"),
    ),
    (
        "golden/edge-rtr-02.cfg",
        include_str!("../tests/fixtures/demo/golden/edge-rtr-02.cfg"),
    ),
    (
        "golden/leaf-sw-01.cfg",
        include_str!("../tests/fixtures/demo/golden/leaf-sw-01.cfg"),
    ),
    (
        "golden/branch-rtr-03.cfg",
        include_str!("../tests/fixtures/demo/golden/branch-rtr-03.cfg"),
    ),
    (
        "mock/core-rtr-01.txt",
        include_str!("../tests/fixtures/demo/mock/core-rtr-01.txt"),
    ),
    (
        "mock/dist-sw-01.txt",
        include_str!("../tests/fixtures/demo/mock/dist-sw-01.txt"),
    ),
    (
        "mock/edge-rtr-02.txt",
        include_str!("../tests/fixtures/demo/mock/edge-rtr-02.txt"),
    ),
    (
        "mock/leaf-sw-01.txt",
        include_str!("../tests/fixtures/demo/mock/leaf-sw-01.txt"),
    ),
    (
        "mock/branch-rtr-03.txt",
        include_str!("../tests/fixtures/demo/mock/branch-rtr-03.txt"),
    ),
];

/// The program itself ships no sample data.
#[cfg(not(test))]
const SAMPLES: &[(&str, &str)] = &[];

/// Where inventory-relative files live.
#[derive(Debug)]
pub struct Store {
    /// Directory on disk, or `None` for in-memory test data.
    base: Option<PathBuf>,
    /// In-memory writes when there is no folder (GUI "update golden").
    overlay: Mutex<HashMap<String, String>>,
}

impl Store {
    /// Files on disk, relative to `base`.
    pub fn disk(base: PathBuf) -> Self {
        Self {
            base: Some(base),
            overlay: Mutex::new(HashMap::new()),
        }
    }

    /// In-memory files (the unit-test samples; empty in the program).
    #[cfg(test)]
    pub fn embedded() -> Self {
        Self {
            base: None,
            overlay: Mutex::new(HashMap::new()),
        }
    }

    pub fn is_embedded(&self) -> bool {
        self.base.is_none()
    }

    /// The inventory's folder on disk (`None` for in-memory test data).
    pub fn base_dir(&self) -> Option<&std::path::Path> {
        self.base.as_deref()
    }

    /// Resolve an inventory path setting (key file, known_hosts) to a real
    /// path: `~` expanded, relative to the inventory folder (or the current
    /// directory for in-memory test data).
    pub fn resolve_path(&self, raw: &str) -> PathBuf {
        crate::ssh::expand_path(raw, self.base.as_deref())
    }

    /// Full path for display purposes.
    pub fn display(&self, rel: &str) -> String {
        match &self.base {
            Some(base) => pretty_path(&base.join(rel)),
            None => format!("<built-in>/{}", normalize(rel)),
        }
    }

    /// Read a file. `Ok(None)` means "does not exist"; other I/O problems are errors.
    pub fn read(&self, rel: &str) -> Result<Option<String>, NetdriftError> {
        match &self.base {
            Some(base) => {
                let path = base.join(rel);
                match std::fs::read_to_string(&path) {
                    Ok(text) => Ok(Some(text)),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                    Err(source) => Err(NetdriftError::Read {
                        path: pretty_path(&path),
                        source,
                    }),
                }
            }
            None => {
                let key = normalize(rel);
                if let Ok(overlay) = self.overlay.lock() {
                    if let Some(text) = overlay.get(&key) {
                        return Ok(Some(text.clone()));
                    }
                }
                Ok(SAMPLES
                    .iter()
                    .find(|(name, _)| *name == key)
                    .map(|(_, text)| (*text).to_string()))
            }
        }
    }

    /// Write a file, creating parent directories as needed.
    pub fn write(&self, rel: &str, content: &str) -> Result<(), NetdriftError> {
        match &self.base {
            Some(base) => {
                let path = base.join(rel);
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent).map_err(|source| NetdriftError::Write {
                        path: pretty_path(parent),
                        source,
                    })?;
                }
                std::fs::write(&path, content).map_err(|source| NetdriftError::Write {
                    path: pretty_path(&path),
                    source,
                })
            }
            None => {
                let mut overlay = self
                    .overlay
                    .lock()
                    .map_err(|_| NetdriftError::Internal("sample store lock poisoned".into()))?;
                overlay.insert(normalize(rel), content.to_string());
                Ok(())
            }
        }
    }
}

fn normalize(rel: &str) -> String {
    rel.trim_start_matches("./").replace('\\', "/")
}

/// Show paths relative to the current directory when possible.
pub fn pretty_path(path: &Path) -> String {
    if let Ok(cwd) = std::env::current_dir() {
        if let Ok(stripped) = path.strip_prefix(&cwd) {
            return stripped.display().to_string();
        }
    }
    path.display().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_samples_are_readable() {
        let store = Store::embedded();
        assert!(store.read("inventory.toml").unwrap().is_some());
        assert!(store.read("./golden/core-rtr-01.cfg").unwrap().is_some());
        assert!(store.read("golden/nope.cfg").unwrap().is_none());
    }

    #[test]
    fn embedded_writes_go_to_overlay() {
        let store = Store::embedded();
        store.write("golden/new.cfg", "hostname x\n").unwrap();
        assert_eq!(
            store.read("golden/new.cfg").unwrap().as_deref(),
            Some("hostname x\n")
        );
    }
}
