//! Building an inventory from somewhere else: NetBox, Nautobot, a CSV file
//! or an Ansible inventory. Used by `netdrift inventory import`, by the
//! dashboard's Import dialog and by a dynamic `[source]` in inventory.toml.
//!
//! Every importer returns the same thing: devices with a known vendor, and a
//! list of skipped entries with the reason (unknown platform, no IP, ...).

pub mod ansible;
pub mod csvfile;
pub mod netbox;
pub mod platforms;

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::inventory::Device;
use crate::secrets::{Resolver, SecretRef};

pub use platforms::PlatformMap;

/// One device ready to become a `[[device]]` table.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Imported {
    pub name: String,
    pub host: String,
    pub port: Option<u16>,
    /// netdrift vendor id.
    pub vendor: String,
    pub tags: Vec<String>,
    /// Optional extras (CSV only): golden, jump, username, password, enable_secret.
    pub extra: BTreeMap<String, String>,
}

/// An entry that was not imported, and why.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Skipped {
    pub name: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ImportReport {
    /// Human description of the source (`NetBox https://netbox.example.net`).
    pub source: String,
    pub devices: Vec<Imported>,
    pub skipped: Vec<Skipped>,
    /// Things worth knowing that are not errors (ignored CSV columns, ...).
    pub notes: Vec<String>,
}

impl ImportReport {
    pub fn new(source: impl Into<String>) -> Self {
        Self {
            source: source.into(),
            ..Self::default()
        }
    }

    /// Add a device unless the name is empty or already taken.
    pub fn push(&mut self, device: Imported) {
        if device.name.trim().is_empty() {
            self.skip("(unnamed)", format!("no name (host {})", device.host));
        } else if self.devices.iter().any(|d| d.name == device.name) {
            let name = device.name.clone();
            self.skip(&name, "duplicate name, the first one was kept");
        } else {
            self.devices.push(device);
        }
    }

    pub fn skip(&mut self, name: &str, reason: impl Into<String>) {
        self.skipped.push(Skipped {
            name: name.to_string(),
            reason: reason.into(),
        });
    }

    fn sort(&mut self) {
        self.devices.sort_by(|a, b| a.name.cmp(&b.name));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    Netbox,
    Nautobot,
    Csv,
    Ansible,
}

impl SourceKind {
    pub fn label(self) -> &'static str {
        match self {
            SourceKind::Netbox => "NetBox",
            SourceKind::Nautobot => "Nautobot",
            SourceKind::Csv => "CSV",
            SourceKind::Ansible => "Ansible inventory",
        }
    }

    pub fn is_api(self) -> bool {
        matches!(self, SourceKind::Netbox | SourceKind::Nautobot)
    }

    pub const ALL: [SourceKind; 4] = [
        SourceKind::Netbox,
        SourceKind::Nautobot,
        SourceKind::Csv,
        SourceKind::Ansible,
    ];
}

/// Where to import from. The same fields are accepted as `[source]` in an
/// inventory file and filled in by the CLI flags / dashboard dialog.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SourceConfig {
    #[serde(rename = "type")]
    pub kind: SourceKind,
    /// NetBox / Nautobot base URL (`https://netbox.example.net`).
    #[serde(default)]
    pub url: Option<String>,
    /// API token as a secret reference (`env:NETBOX_TOKEN`, `vault:...`).
    /// Default: env:NETBOX_TOKEN / env:NAUTOBOT_TOKEN.
    #[serde(default)]
    pub token: Option<String>,
    /// CSV or Ansible inventory file.
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub site: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Device status filter (NetBox/Nautobot), default `active`. `""` = any.
    #[serde(default)]
    pub status: Option<String>,
    /// TOML file with extra `[platforms] "slug" = "vendor_id"` mappings.
    #[serde(default)]
    pub platform_map: Option<String>,
    /// Golden configs go to `<golden_dir>/<name>.cfg` (default `golden`).
    #[serde(default)]
    pub golden_dir: Option<String>,
    /// Extra CA certificates (PEM) for the API's HTTPS certificate.
    #[serde(default)]
    pub ca_file: Option<String>,
    /// A recorded API response (JSON) to read instead of calling the API:
    /// for demos and tests without a NetBox/Nautobot.
    #[serde(default)]
    pub fixture: Option<String>,
}

impl SourceConfig {
    pub fn new(kind: SourceKind) -> Self {
        Self {
            kind,
            url: None,
            token: None,
            file: None,
            site: None,
            role: None,
            tags: Vec::new(),
            status: None,
            platform_map: None,
            golden_dir: None,
            ca_file: None,
            fixture: None,
        }
    }

    pub fn describe(&self) -> String {
        let what = self
            .fixture
            .as_deref()
            .map(|f| format!("recorded response {f}"))
            .or_else(|| self.url.clone())
            .or_else(|| self.file.clone())
            .unwrap_or_default();
        format!("{} {what}", self.kind.label()).trim().to_string()
    }

    pub fn status_filter(&self) -> Option<&str> {
        match self.status.as_deref() {
            None => Some("active"),
            Some("") => None,
            Some(s) => Some(s),
        }
    }

    pub fn token_ref(&self) -> Result<SecretRef, String> {
        match &self.token {
            Some(raw) => SecretRef::parse(raw, false),
            None => Ok(SecretRef::Env(
                match self.kind {
                    SourceKind::Nautobot => "NAUTOBOT_TOKEN",
                    _ => "NETBOX_TOKEN",
                }
                .into(),
            )),
        }
    }
}

/// Run an import. `base` is the folder relative paths are resolved against.
pub fn run(cfg: &SourceConfig, base: &Path, resolver: &Resolver) -> Result<ImportReport, String> {
    let map = match &cfg.platform_map {
        Some(p) => PlatformMap::with_overrides(&resolve(base, p))?,
        None => PlatformMap::default(),
    };
    let mut report = match cfg.kind {
        SourceKind::Netbox | SourceKind::Nautobot => {
            let api = netbox::Api::from_config(cfg, base, resolver)?;
            netbox::import(&api, cfg, &map)?
        }
        SourceKind::Csv => {
            let file = need_file(cfg, base)?;
            let text = read(&file)?;
            csvfile::import(&text, &file.display().to_string(), &map)?
        }
        SourceKind::Ansible => {
            let file = need_file(cfg, base)?;
            let text = read(&file)?;
            ansible::import(&text, &file, &map)?
        }
    };
    report.source = cfg.describe();
    report.sort();
    Ok(report)
}

fn need_file(cfg: &SourceConfig, base: &Path) -> Result<PathBuf, String> {
    cfg.file
        .as_deref()
        .map(|f| resolve(base, f))
        .ok_or_else(|| format!("{} import needs a file", cfg.kind.label()))
}

pub(crate) fn resolve(base: &Path, raw: &str) -> PathBuf {
    crate::ssh::expand_path(raw, Some(base))
}

pub(crate) fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("could not read {}: {e}", path.display()))
}

pub(crate) const HTTP_TIMEOUT: Duration = Duration::from_secs(30);

/// `Core Switches` → `core-switches` (for tags).
pub(crate) fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.trim().chars() {
        if c.is_alphanumeric() || c == '_' || c == '.' {
            out.extend(c.to_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

/// Safe file name for a golden config.
fn file_stem(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Today's date (UTC) as YYYY-MM-DD.
fn today() -> String {
    let days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() / 86_400)
        .unwrap_or(0) as i64;
    let (y, m, d) = crate::gui::history::civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

fn q(s: &str) -> String {
    toml::Value::String(s.to_string()).to_string()
}

/// The `[[device]]` entries a report turns into (same as the file).
pub fn to_devices(report: &ImportReport, golden_dir: &str) -> Vec<Device> {
    report
        .devices
        .iter()
        .map(|d| {
            let golden = d
                .extra
                .get("golden")
                .cloned()
                .unwrap_or_else(|| format!("{golden_dir}/{}.cfg", file_stem(&d.name)));
            let mut dev = Device::new(&d.name, &d.host, &d.vendor, &golden);
            dev.port = d.port.unwrap_or(22);
            dev.tags = d.tags.clone();
            dev.jump = d.extra.get("jump").cloned();
            dev.username = d.extra.get("username").cloned();
            dev.password = d.extra.get("password").cloned();
            dev.enable_secret = d.extra.get("enable_secret").cloned();
            dev
        })
        .collect()
}

/// Render an inventory.toml for the report.
pub fn render(report: &ImportReport, golden_dir: &str) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "# netdrift inventory imported from {} on {}\n",
        report.source,
        today()
    ));
    out.push_str(
        "# Edit freely, or run the import again to refresh it.\n\
         # Credentials are not imported: every device uses env:NETDRIFT_USER /\n\
         # env:NETDRIFT_PASS unless it sets username/password (see the README,\n\
         # \"Secret references\"). Golden configs do not exist yet: create them with\n\
         #   netdrift update-golden -i <this file>\n\n",
    );
    out.push_str(
        "[settings]\n\
         concurrency       = 10\n\
         timeout_secs      = 30\n\
         compliance        = \"compliance.toml\"\n\
         mock_dir          = \"mock\"\n\
         context_lines     = 3\n\
         known_hosts       = \"~/.ssh/known_hosts\"\n\
         host_key_checking = \"strict\"\n",
    );
    let devices = to_devices(report, golden_dir);
    let mut jumps: Vec<&str> = devices.iter().filter_map(|d| d.jump.as_deref()).collect();
    jumps.sort_unstable();
    jumps.dedup();
    for j in jumps.iter().filter(|j| !j.is_empty()) {
        out.push_str(&format!(
            "\n# FILL IN: imported devices use jump host {}; set its address and login.\n\
             [[jump]]\nname = {}\nhost = \"CHANGE-ME\"\n",
            q(j),
            q(j)
        ));
    }
    for d in devices {
        out.push_str("\n[[device]]\n");
        out.push_str(&format!("name   = {}\n", q(&d.name)));
        out.push_str(&format!("host   = {}\n", q(&d.host)));
        if d.port != 22 {
            out.push_str(&format!("port   = {}\n", d.port));
        }
        out.push_str(&format!("vendor = {}\n", q(&d.vendor)));
        out.push_str(&format!("golden = {}\n", q(&d.golden)));
        for (key, value) in [
            ("jump", &d.jump),
            ("username", &d.username),
            ("password", &d.password),
            ("enable_secret", &d.enable_secret),
        ] {
            if let Some(v) = value {
                out.push_str(&format!("{key} = {}\n", q(v)));
            }
        }
        if !d.tags.is_empty() {
            let tags: Vec<String> = d.tags.iter().map(|t| q(t)).collect();
            out.push_str(&format!("tags   = [{}]\n", tags.join(", ")));
        }
    }
    for n in &report.notes {
        out.push_str(&format!("\n# Note: {n}\n"));
    }
    if !report.skipped.is_empty() {
        out.push_str(&format!(
            "\n# Skipped {} entr{}:\n",
            report.skipped.len(),
            if report.skipped.len() == 1 {
                "y"
            } else {
                "ies"
            }
        ));
        for s in &report.skipped {
            out.push_str(&format!("#   {}: {}\n", s.name, s.reason));
        }
    }
    out
}

pub const STARTER_COMPLIANCE: &str = "\
# netdrift compliance rules (see the README, \"compliance.toml\").
# Example:
# [[rule]]
# name     = \"SSH version 2\"
# required = '^ip ssh version 2$'
# vendors  = [\"cisco_ios\"]
";

/// Write the inventory (and a starter compliance.toml next to it if there is
/// none). Refuses to overwrite an existing inventory unless `force`.
pub fn write(
    report: &ImportReport,
    output: &Path,
    golden_dir: &str,
    force: bool,
) -> Result<Vec<PathBuf>, String> {
    if report.devices.is_empty() {
        return Err("nothing to write: no device could be imported".into());
    }
    if output.exists() && !force {
        return Err(format!(
            "{} already exists (use --force to overwrite)",
            output.display()
        ));
    }
    let text = render(report, golden_dir);
    // Make sure what we write loads again.
    crate::inventory::Inventory::parse(&text, "imported inventory")
        .map_err(|e| format!("internal error, the generated inventory is invalid: {e}"))?;
    if let Some(dir) = output.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    }
    std::fs::write(output, text)
        .map_err(|e| format!("could not write {}: {e}", output.display()))?;
    let mut written = vec![output.to_path_buf()];
    let rules = output
        .parent()
        .unwrap_or(Path::new("."))
        .join("compliance.toml");
    if !rules.exists() {
        std::fs::write(&rules, STARTER_COMPLIANCE)
            .map_err(|e| format!("could not write {}: {e}", rules.display()))?;
        written.push(rules);
    }
    Ok(written)
}

/// Result of applying an inventory's `[source]`.
#[derive(Debug, Clone, Default)]
pub struct SourceSummary {
    pub description: String,
    pub added: usize,
    /// Static `[[device]]` entries that replaced a device from the source.
    pub overridden: usize,
    pub skipped: Vec<Skipped>,
}

impl SourceSummary {
    /// `note: [source] NetBox https://…: 42 devices added, 3 skipped (…)`
    pub fn line(&self) -> String {
        let mut s = format!(
            "note: [source] {}: {} device(s) added",
            self.description, self.added
        );
        if self.overridden > 0 {
            s.push_str(&format!(
                ", {} replaced by [[device]] tables",
                self.overridden
            ));
        }
        if !self.skipped.is_empty() {
            let names: Vec<String> = self
                .skipped
                .iter()
                .map(|k| format!("{}: {}", k.name, k.reason))
                .collect();
            s.push_str(&format!(
                ", {} skipped: {}",
                self.skipped.len(),
                names.join("; ")
            ));
        }
        s
    }
}

/// Add the devices from `[source]` to the static ones; a static device with
/// the same name wins (so single devices can be adjusted by hand).
pub fn merge_source(
    devices: &mut Vec<Device>,
    cfg: &SourceConfig,
    base: &Path,
) -> Result<SourceSummary, String> {
    let resolver = Resolver::new(Some(base.to_path_buf()));
    let report = run(cfg, base, &resolver)?;
    let golden_dir = cfg.golden_dir.as_deref().unwrap_or("golden");
    let names: HashSet<String> = devices.iter().map(|d| d.name.clone()).collect();
    let mut summary = SourceSummary {
        description: cfg.describe(),
        skipped: report.skipped.clone(),
        ..Default::default()
    };
    for d in to_devices(&report, golden_dir) {
        if names.contains(&d.name) {
            summary.overridden += 1;
        } else {
            devices.push(d);
            summary.added += 1;
        }
    }
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report() -> ImportReport {
        let mut r = ImportReport::new("CSV devices.csv");
        r.push(Imported {
            name: "core-1".into(),
            host: "10.0.0.1".into(),
            port: Some(2222),
            vendor: "cisco_ios".into(),
            tags: vec!["dc1".into(), "core".into()],
            extra: BTreeMap::from([("password".to_string(), "vault:secret/net#pw".to_string())]),
        });
        r.push(Imported {
            name: "core-1".into(),
            host: "10.0.0.2".into(),
            port: None,
            vendor: "arista_eos".into(),
            tags: vec![],
            extra: BTreeMap::new(),
        });
        r.skip("fw-9", "unknown platform 'sonicwall'");
        r
    }

    #[test]
    fn rendered_inventory_loads_and_lists_skipped() {
        let r = report();
        assert_eq!(r.devices.len(), 1);
        assert_eq!(r.skipped.len(), 2, "duplicate + unknown platform");
        let text = render(&r, "golden");
        let inv = crate::inventory::Inventory::parse(&text, "t").expect("valid");
        assert_eq!(inv.devices[0].port, 2222);
        assert_eq!(inv.devices[0].golden, "golden/core-1.cfg");
        assert_eq!(
            inv.devices[0].password.as_deref(),
            Some("vault:secret/net#pw")
        );
        assert!(text.contains("#   fw-9: unknown platform 'sonicwall'"));
    }

    #[test]
    fn write_refuses_to_overwrite_and_adds_starter_rules() {
        let dir = tempfile::tempdir().expect("tempdir");
        let out = dir.path().join("inv/inventory.toml");
        let written = write(&report(), &out, "golden", false).expect("write");
        assert_eq!(written.len(), 2);
        assert!(write(&report(), &out, "golden", false).is_err());
        assert!(write(&report(), &out, "golden", true).is_ok());
        let ws = crate::workspace::load(Some(&out), None).expect("loads");
        assert_eq!(ws.inventory.devices.len(), 1);
    }

    #[test]
    fn slugs() {
        assert_eq!(slug("Core Switches"), "core-switches");
        assert_eq!(slug(" DC 1 / Row A "), "dc-1-row-a");
    }
}

#[cfg(test)]
mod source_tests {
    use std::path::Path;

    #[test]
    fn dynamic_source_demo_loads_and_static_devices_win() {
        let inv =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/demo/import/inventory.toml");
        let ws = crate::workspace::load(Some(&inv), None).expect("workspace");
        let names: Vec<&str> = ws
            .inventory
            .devices
            .iter()
            .map(|d| d.name.as_str())
            .collect();
        assert_eq!(names, ["leaf-sw-01", "core-rtr-01", "dist-sw-01"]);
        let leaf = &ws.inventory.devices[0];
        assert!(
            leaf.tags.contains(&"pinned".to_string()),
            "the [[device]] table wins"
        );
        let src = ws.source.as_ref().expect("source summary");
        assert_eq!((src.added, src.overridden, src.skipped.len()), (2, 1, 3));
        assert!(src.line().contains("fw-sonic-01: unknown platform"));
    }

    #[test]
    fn a_failing_source_fails_the_load_with_its_name() {
        let dir = tempfile::tempdir().expect("tempdir");
        let inv = dir.path().join("inventory.toml");
        std::fs::write(&inv, "[source]\ntype = \"csv\"\nfile = \"missing.csv\"\n").expect("write");
        std::fs::write(dir.path().join("compliance.toml"), "").expect("write");
        let err = crate::workspace::load(Some(&inv), None)
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("[source] CSV missing.csv") && err.contains("could not read"),
            "{err}"
        );
    }

    #[test]
    fn dialog_form_rejects_literal_tokens_without_echoing_them() {
        let mut form = crate::gui::state::ImportForm::new("out.toml".into());
        form.url = "https://netbox.example.net".into();
        form.token = "0123456789abcdef0123".into();
        let err = form.config(Path::new("/tmp")).unwrap_err();
        assert!(err.contains("not the token itself") && !err.contains("0123456789"));
        form.token = "vault:secret/netbox#token".into();
        let cfg = form.config(Path::new("/tmp")).expect("config");
        assert_eq!(cfg.token.as_deref(), Some("vault:secret/netbox#token"));
        assert_eq!(cfg.status.as_deref(), Some("active"));
        form.kind = super::SourceKind::Csv;
        assert!(form.config(Path::new("/tmp")).is_err(), "csv needs a file");
    }
}
