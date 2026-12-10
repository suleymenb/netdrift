//! "Save to inventory.toml" from the Settings page. Uses a format-preserving
//! TOML editor, so comments, ordering and layout of the file are kept; only
//! the changed values are replaced (their trailing comments stay too).

use std::path::Path;

use toml_edit::{value, DocumentMut, Item, Table, Value};

use super::state::SettingsEdit;
use crate::inventory::Inventory;

fn set_int(table: &mut Table, key: &str, n: i64) {
    match table.get_mut(key).and_then(Item::as_value_mut) {
        Some(v) => {
            let decor = v.decor().clone();
            *v = Value::from(n);
            *v.decor_mut() = decor;
        }
        None => {
            table.insert(key, value(n));
        }
    }
}

/// Apply `edit` to the TOML text. The result is validated as an inventory
/// before it is returned, so a bad edit never reaches the disk.
pub fn apply(text: &str, edit: &SettingsEdit) -> Result<String, String> {
    let mut doc: DocumentMut = text
        .parse()
        .map_err(|e: toml_edit::TomlError| e.to_string())?;
    if doc.get("settings").is_none() {
        // A new [settings] table goes to the top, before the devices.
        let mut t = Table::new();
        t.set_position(0);
        doc.insert("settings", Item::Table(t));
    }
    let table = doc
        .get_mut("settings")
        .and_then(Item::as_table_mut)
        .ok_or("[settings] is not a table")?;
    if let Some(n) = edit.concurrency {
        set_int(table, "concurrency", n as i64);
    }
    if let Some(n) = edit.timeout_secs {
        set_int(table, "timeout_secs", n as i64);
    }
    if let Some(n) = edit.context_lines {
        set_int(table, "context_lines", n as i64);
    }
    let out = doc.to_string();
    Inventory::parse(&out, "edited inventory").map_err(|e| e.to_string())?;
    Ok(out)
}

pub fn save(path: &Path, edit: &SettingsEdit) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let out = apply(&text, edit)?;
    std::fs::write(path, out).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const INV: &str = r#"# my network
[settings]
concurrency   = 10                 # parallel SSH sessions
timeout_secs  = 30                 # per device

# the core
[[device]]
name   = "r1"   # keep me
host   = "10.0.0.1"
vendor = "cisco_ios"
golden = "golden/r1.cfg"
"#;

    #[test]
    fn values_change_and_comments_stay() {
        let edit = SettingsEdit {
            concurrency: Some(25),
            timeout_secs: None,
            context_lines: Some(5),
        };
        let out = apply(INV, &edit).unwrap();
        assert!(
            out.contains("concurrency   = 25                 # parallel SSH sessions"),
            "{out}"
        );
        assert!(out.contains("timeout_secs  = 30                 # per device"));
        assert!(
            out.contains("context_lines = 5") || out.contains("context_lines=5"),
            "{out}"
        );
        assert!(out.starts_with("# my network\n"));
        assert!(out.contains("# the core\n[[device]]"));
        assert!(out.contains("name   = \"r1\"   # keep me"));
    }

    #[test]
    fn missing_settings_table_is_created() {
        let text = "[[device]]\nname=\"a\"\nhost=\"h\"\nvendor=\"cisco_ios\"\ngolden=\"g\"\n";
        let edit = SettingsEdit {
            concurrency: Some(4),
            ..SettingsEdit::default()
        };
        let out = apply(text, &edit).unwrap();
        let inv = Inventory::parse(&out, "t").unwrap();
        assert_eq!(inv.settings.concurrency, 4);
        assert_eq!(inv.devices.len(), 1);
    }

    #[test]
    fn invalid_values_are_refused() {
        let edit = SettingsEdit {
            concurrency: Some(0),
            ..SettingsEdit::default()
        };
        assert!(apply(INV, &edit).unwrap_err().contains("concurrency"));
    }
}
