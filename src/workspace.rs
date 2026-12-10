//! Locating and loading the inventory + compliance files.

use std::path::{Path, PathBuf};

use crate::compliance::Compliance;
use crate::error::NetdriftError;
use crate::inventory::Inventory;
use crate::store::{pretty_path, Store};

/// Everything a check needs, loaded once.
#[derive(Debug)]
pub struct Workspace {
    pub store: Store,
    pub inventory: Inventory,
    pub compliance: Compliance,
    /// Where the inventory came from (for display).
    pub inventory_label: String,
    /// Where the compliance rules came from (for display).
    pub compliance_label: String,
    /// What the inventory's `[source]` added (None without a source).
    pub source: Option<crate::import::SourceSummary>,
}

/// Load the workspace.
///
/// * `inventory`: explicit path, or `None` for `./inventory.toml`
///   ([`NetdriftError::NoInventory`] if there is none).
/// * `compliance`: explicit path, or `None` to use `settings.compliance`
///   relative to the inventory.
pub fn load(
    inventory: Option<&Path>,
    compliance: Option<&Path>,
) -> Result<Workspace, NetdriftError> {
    let (store, inv_name) = match inventory {
        Some(path) => store_for(path),
        None => match locate_default_inventory() {
            Some(path) => store_for(&path),
            None => return Err(NetdriftError::NoInventory),
        },
    };

    let inventory_label = store.display(&inv_name);
    let inv_text = store.read(&inv_name)?.ok_or_else(|| NetdriftError::Read {
        path: inventory_label.clone(),
        source: std::io::Error::new(std::io::ErrorKind::NotFound, "file not found"),
    })?;
    let mut inventory = Inventory::parse(&inv_text, &inventory_label)?;
    let source = match inventory.source.clone() {
        None => None,
        Some(cfg) => {
            let base = store.base_dir().ok_or_else(|| {
                NetdriftError::Inventory("[source] needs an inventory file on disk".into())
            })?;
            let summary =
                crate::import::merge_source(&mut inventory.devices, &cfg, base).map_err(|e| {
                    NetdriftError::Inventory(format!("[source] {}: {e}", cfg.describe()))
                })?;
            inventory.validate()?;
            Some(summary)
        }
    };

    let (comp_text, compliance_label) = match compliance {
        Some(path) => {
            let label = pretty_path(path);
            let text = std::fs::read_to_string(path).map_err(|source| NetdriftError::Read {
                path: label.clone(),
                source,
            })?;
            (text, label)
        }
        None => {
            let rel = inventory.settings.compliance.clone();
            let label = store.display(&rel);
            let text = store.read(&rel)?.ok_or_else(|| NetdriftError::Read {
                path: label.clone(),
                source: std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "file not found (set settings.compliance or pass --compliance)",
                ),
            })?;
            (text, label)
        }
    };
    let compliance = Compliance::parse(&comp_text, &compliance_label)?;

    Ok(Workspace {
        store,
        inventory,
        compliance,
        inventory_label,
        compliance_label,
        source,
    })
}

fn store_for(path: &Path) -> (Store, String) {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    let dir = absolute
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let name = absolute
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "inventory.toml".into());
    (Store::disk(dir), name)
}

fn locate_default_inventory() -> Option<PathBuf> {
    // Only a real inventory in the current folder; nothing else is searched.
    Some(PathBuf::from("inventory.toml")).filter(|p| p.is_file())
}
