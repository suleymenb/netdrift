//! `inventory.toml`: the list of devices to check.
//!
//! ```toml
//! [settings]
//! concurrency = 10
//! timeout_secs = 30
//!
//! [[device]]
//! name = "core-rtr-01"
//! host = "10.10.0.1"
//! vendor = "cisco_ios"
//! golden = "golden/core-rtr-01.cfg"
//! username_env = "NETDRIFT_USER"
//! password_env = "NETDRIFT_PASS"
//! ```

use std::collections::HashSet;

use serde::Deserialize;

use crate::error::NetdriftError;
pub use crate::hostkey::HostKeyPolicy;
use crate::secrets::SecretRef;
use crate::vendor;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inventory {
    #[serde(default)]
    pub settings: Settings,
    #[serde(rename = "device", default)]
    pub devices: Vec<Device>,
    /// Jump hosts (bastions) devices can be reached through.
    #[serde(rename = "jump", default)]
    pub jumps: Vec<Jump>,
    /// Optional dynamic device source (NetBox, Nautobot, CSV, Ansible),
    /// merged with the `[[device]]` tables when the inventory is loaded.
    #[serde(default)]
    pub source: Option<crate::import::SourceConfig>,
}

/// Global knobs; every one of them has a sensible default.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Settings {
    /// Maximum number of SSH sessions open at the same time.
    pub concurrency: usize,
    /// Per-device timeout (connect + login + fetching the config).
    pub timeout_secs: u64,
    /// Compliance rules file, relative to the inventory.
    pub compliance: String,
    /// Folder with recorded sessions used by `--mock`.
    pub mock_dir: String,
    /// Unchanged lines shown around each change in the diff.
    pub context_lines: usize,
    /// OpenSSH known_hosts file (relative to the inventory, `~` expanded).
    pub known_hosts: String,
    /// What to do with unknown host keys: strict, accept-new or off.
    pub host_key_checking: HostKeyPolicy,
    /// Jump host used by devices that do not set `jump` (`jump = ""` opts out).
    pub default_jump: Option<String>,
    /// Try keys from a running SSH agent (`SSH_AUTH_SOCK`) before the password.
    pub ssh_agent: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            concurrency: 10,
            timeout_secs: 30,
            compliance: "compliance.toml".into(),
            mock_dir: "mock".into(),
            context_lines: 3,
            known_hosts: "~/.ssh/known_hosts".into(),
            host_key_checking: HostKeyPolicy::Strict,
            default_jump: None,
            ssh_agent: true,
        }
    }
}

/// One network device.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Device {
    pub name: String,
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    /// Driver id, e.g. `cisco_ios` or `arista_eos`.
    pub vendor: String,
    /// Path of the golden config, relative to the inventory.
    pub golden: String,
    /// SSH username: a secret reference (`env:`, `vault:`, ...) or a plain name.
    #[serde(default)]
    pub username: Option<String>,
    /// Environment variable with the username (default NETDRIFT_USER).
    #[serde(default)]
    pub username_env: Option<String>,
    /// SSH password as a secret reference (`env:`, `keychain:`, `vault:`, `op://`, `file:`).
    #[serde(default)]
    pub password: Option<String>,
    /// Environment variable with the password (default NETDRIFT_PASS).
    #[serde(default)]
    pub password_env: Option<String>,
    /// Private key for public-key login (relative to the inventory, `~` expanded).
    /// When set, the password becomes optional.
    #[serde(default)]
    pub key_file: Option<String>,
    /// The key's passphrase as a secret reference.
    #[serde(default)]
    pub key_passphrase: Option<String>,
    /// Environment variable with the key's passphrase.
    #[serde(default)]
    pub key_passphrase_env: Option<String>,
    /// Enable secret as a secret reference.
    #[serde(default)]
    pub enable_secret: Option<String>,
    /// Environment variable with the enable secret.
    #[serde(default)]
    pub enable_env: Option<String>,
    /// Try SSH agent keys (overrides `settings.ssh_agent`).
    #[serde(default)]
    pub ssh_agent: Option<bool>,
    /// Reach the device through this `[[jump]]` host (`""` = direct, even
    /// when `settings.default_jump` is set).
    #[serde(default)]
    pub jump: Option<String>,
    /// FortiGate with VDOMs: collect `config global` and every VDOM in `vdoms`.
    #[serde(default)]
    pub fortios_vdom_mode: bool,
    /// VDOM names collected when `fortios_vdom_mode = true`.
    #[serde(default)]
    pub vdoms: Vec<String>,
    /// Free-form labels (site, role, ...), shown in reports.
    #[serde(default)]
    pub tags: Vec<String>,
}

/// A jump host (bastion). Same login options as a device; `jump` chains
/// to another jump host in front of this one.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Jump {
    pub name: String,
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default, alias = "user")]
    pub username: Option<String>,
    #[serde(default)]
    pub username_env: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub password_env: Option<String>,
    #[serde(default)]
    pub key_file: Option<String>,
    #[serde(default)]
    pub key_passphrase: Option<String>,
    #[serde(default)]
    pub key_passphrase_env: Option<String>,
    #[serde(default)]
    pub ssh_agent: Option<bool>,
    #[serde(default)]
    pub jump: Option<String>,
}

/// How to log in, with every reference parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthSpec {
    pub username: SecretRef,
    pub password: SecretRef,
    pub key_file: Option<String>,
    pub key_passphrase: Option<SecretRef>,
    pub enable: Option<SecretRef>,
    pub agent: bool,
}

/// The login fields shared by devices and jump hosts.
struct LoginFields<'a> {
    username: &'a Option<String>,
    username_env: &'a Option<String>,
    password: &'a Option<String>,
    password_env: &'a Option<String>,
    key_file: &'a Option<String>,
    key_passphrase: &'a Option<String>,
    key_passphrase_env: &'a Option<String>,
    enable_secret: &'a Option<String>,
    enable_env: &'a Option<String>,
    ssh_agent: Option<bool>,
}

/// Exactly one of `new` (secret reference) / `old` (`*_env`), or a default.
fn pick(
    what: &str,
    new: &Option<String>,
    old: &Option<String>,
    literal_ok: bool,
) -> Result<Option<SecretRef>, String> {
    match (new, old) {
        (Some(_), Some(_)) => Err(format!("set either {what} or {what}_env, not both")),
        (Some(r), None) => SecretRef::parse(r, literal_ok)
            .map(Some)
            .map_err(|e| format!("{what}: {e}")),
        (None, Some(e)) => SecretRef::parse_env_field(e)
            .map(Some)
            .map_err(|e| format!("{what}_env: {e}")),
        (None, None) => Ok(None),
    }
}

impl LoginFields<'_> {
    fn spec(&self, settings: &Settings) -> Result<AuthSpec, String> {
        let enable = match (self.enable_secret, self.enable_env) {
            (Some(_), Some(_)) => {
                return Err("set either enable_secret or enable_env, not both".into())
            }
            (Some(r), None) => {
                Some(SecretRef::parse(r, false).map_err(|e| format!("enable_secret: {e}"))?)
            }
            (None, Some(e)) => {
                Some(SecretRef::parse_env_field(e).map_err(|e| format!("enable_env: {e}"))?)
            }
            (None, None) => None,
        };
        Ok(AuthSpec {
            username: pick("username", self.username, self.username_env, true)?
                .unwrap_or_else(|| SecretRef::Env(DEFAULT_USER_ENV.into())),
            password: pick("password", self.password, self.password_env, false)?
                .unwrap_or_else(|| SecretRef::Env(DEFAULT_PASS_ENV.into())),
            key_file: self.key_file.clone(),
            key_passphrase: pick(
                "key_passphrase",
                self.key_passphrase,
                self.key_passphrase_env,
                false,
            )?,
            enable,
            agent: self.ssh_agent.unwrap_or(settings.ssh_agent),
        })
    }
}

impl Device {
    pub fn address(&self) -> String {
        address(&self.host, self.port)
    }

    /// Login material references (no values are read here).
    pub fn auth(&self, settings: &Settings) -> Result<AuthSpec, String> {
        LoginFields {
            username: &self.username,
            username_env: &self.username_env,
            password: &self.password,
            password_env: &self.password_env,
            key_file: &self.key_file,
            key_passphrase: &self.key_passphrase,
            key_passphrase_env: &self.key_passphrase_env,
            enable_secret: &self.enable_secret,
            enable_env: &self.enable_env,
            ssh_agent: self.ssh_agent,
        }
        .spec(settings)
    }

    /// A minimal device for unit tests.
    #[cfg(test)]
    pub fn for_test(name: &str, vendor: &str) -> Self {
        Self::new(name, "192.0.2.1", vendor, &format!("golden/{name}.cfg"))
    }

    /// A device with default login settings (used by the importers).
    pub fn new(name: &str, host: &str, vendor: &str, golden: &str) -> Self {
        Device {
            name: name.into(),
            host: host.into(),
            port: 22,
            vendor: vendor.into(),
            golden: golden.into(),
            username: None,
            username_env: None,
            password: None,
            password_env: None,
            key_file: None,
            key_passphrase: None,
            key_passphrase_env: None,
            enable_secret: None,
            enable_env: None,
            ssh_agent: None,
            jump: None,
            fortios_vdom_mode: false,
            vdoms: Vec::new(),
            tags: Vec::new(),
        }
    }
}

impl Jump {
    pub fn address(&self) -> String {
        address(&self.host, self.port)
    }

    pub fn auth(&self, settings: &Settings) -> Result<AuthSpec, String> {
        LoginFields {
            username: &self.username,
            username_env: &self.username_env,
            password: &self.password,
            password_env: &self.password_env,
            key_file: &self.key_file,
            key_passphrase: &self.key_passphrase,
            key_passphrase_env: &self.key_passphrase_env,
            enable_secret: &None,
            enable_env: &None,
            ssh_agent: self.ssh_agent,
        }
        .spec(settings)
    }
}

pub fn address(host: &str, port: u16) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}") // IPv6 literal
    } else {
        format!("{host}:{port}")
    }
}

fn default_port() -> u16 {
    22
}

pub const DEFAULT_USER_ENV: &str = "NETDRIFT_USER";
pub const DEFAULT_PASS_ENV: &str = "NETDRIFT_PASS";

impl Inventory {
    /// Parse and validate an inventory. `origin` is only used in messages.
    pub fn parse(text: &str, origin: &str) -> Result<Self, NetdriftError> {
        let inventory: Inventory = toml::from_str(text).map_err(|e| NetdriftError::Parse {
            file: origin.to_string(),
            message: e.to_string(),
        })?;
        // With a [source], devices are added at load time (see
        // workspace::load), which validates afterwards.
        if inventory.source.is_none() {
            inventory.validate()?;
        }
        Ok(inventory)
    }

    pub(crate) fn validate(&self) -> Result<(), NetdriftError> {
        if self.devices.is_empty() {
            return Err(NetdriftError::Inventory(if self.source.is_some() {
                "the [source] returned no usable devices and there are no [[device]] tables".into()
            } else {
                "no devices defined (add at least one [[device]] table)".into()
            }));
        }
        if self.settings.concurrency == 0 {
            return Err(NetdriftError::Inventory(
                "settings.concurrency must be at least 1".into(),
            ));
        }
        let mut seen = HashSet::new();
        for device in &self.devices {
            if device.name.trim().is_empty() {
                return Err(NetdriftError::Inventory(
                    "a device has an empty name".into(),
                ));
            }
            if !seen.insert(device.name.as_str()) {
                return Err(NetdriftError::Inventory(format!(
                    "device name '{}' is used more than once",
                    device.name
                )));
            }
            if device.host.trim().is_empty() {
                return Err(NetdriftError::Inventory(format!(
                    "device '{}' has an empty host",
                    device.name
                )));
            }
            let driver = vendor::lookup(&device.vendor)?;
            if device.fortios_vdom_mode && driver.id() != "fortinet_fortios" {
                return Err(NetdriftError::Inventory(format!(
                    "device '{}': fortios_vdom_mode only applies to fortinet_fortios",
                    device.name
                )));
            }
            device
                .auth(&self.settings)
                .map_err(|e| NetdriftError::Inventory(format!("device '{}': {e}", device.name)))?;
            self.jump_chain(device).map_err(NetdriftError::Inventory)?;
        }
        let mut jump_names = HashSet::new();
        for jump in &self.jumps {
            if jump.name.trim().is_empty() || jump.host.trim().is_empty() {
                return Err(NetdriftError::Inventory(
                    "every [[jump]] needs a name and a host".into(),
                ));
            }
            if !jump_names.insert(jump.name.as_str()) {
                return Err(NetdriftError::Inventory(format!(
                    "jump host name '{}' is used more than once",
                    jump.name
                )));
            }
            jump.auth(&self.settings)
                .map_err(|e| NetdriftError::Inventory(format!("jump '{}': {e}", jump.name)))?;
        }
        if let Some(name) = self
            .settings
            .default_jump
            .as_deref()
            .filter(|n| !n.is_empty())
        {
            if !jump_names.contains(name) {
                return Err(NetdriftError::Inventory(format!(
                    "settings.default_jump = '{name}' but there is no [[jump]] with that name"
                )));
            }
        }
        Ok(())
    }

    /// Jump hosts in front of a device, outermost (first to connect) first.
    /// Empty when the device is reached directly.
    pub fn jump_chain(&self, device: &Device) -> Result<Vec<&Jump>, String> {
        let first = match device.jump.as_deref() {
            Some("") => return Ok(Vec::new()),
            Some(name) => Some(name),
            None => self
                .settings
                .default_jump
                .as_deref()
                .filter(|n| !n.is_empty()),
        };
        let mut chain: Vec<&Jump> = Vec::new();
        let mut next = first;
        while let Some(name) = next {
            let jump = self.jumps.iter().find(|j| j.name == name).ok_or_else(|| {
                format!(
                    "device '{}': jump '{name}' is not defined (add a [[jump]] with name = \"{name}\")",
                    device.name
                )
            })?;
            if chain.iter().any(|j| j.name == jump.name) {
                return Err(format!(
                    "device '{}': jump hosts form a loop at '{name}'",
                    device.name
                ));
            }
            chain.push(jump);
            next = jump.jump.as_deref().filter(|n| !n.is_empty());
        }
        chain.reverse();
        Ok(chain)
    }

    /// Devices matching `names` (all devices when `names` is empty).
    pub fn select(&self, names: &[String]) -> Result<Vec<Device>, NetdriftError> {
        if names.is_empty() {
            return Ok(self.devices.clone());
        }
        for name in names {
            if !self.devices.iter().any(|d| &d.name == name) {
                return Err(NetdriftError::Inventory(format!(
                    "unknown device '{name}' (known: {})",
                    self.devices
                        .iter()
                        .map(|d| d.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )));
            }
        }
        Ok(self
            .devices
            .iter()
            .filter(|d| names.contains(&d.name))
            .cloned()
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_inventory_parses() {
        let inv = Inventory::parse(
            include_str!("../tests/fixtures/demo/inventory.toml"),
            "sample",
        )
        .unwrap();
        assert_eq!(inv.devices.len(), 5);
        assert_eq!(inv.devices[0].port, 22);
    }

    #[test]
    fn duplicate_names_are_rejected() {
        let text = r#"
            [[device]]
            name = "a"
            host = "1.1.1.1"
            vendor = "cisco_ios"
            golden = "a.cfg"
            [[device]]
            name = "a"
            host = "1.1.1.2"
            vendor = "cisco_ios"
            golden = "b.cfg"
        "#;
        assert!(Inventory::parse(text, "t").is_err());
    }

    #[test]
    fn unknown_vendor_is_rejected() {
        let text = r#"
            [[device]]
            name = "a"
            host = "1.1.1.1"
            vendor = "nokia_sros"
            golden = "a.cfg"
        "#;
        let err = Inventory::parse(text, "t").unwrap_err().to_string();
        assert!(err.contains("unsupported vendor"));
    }

    const JUMPS: &str = r#"
        [settings]
        default_jump = "dc-bastion"

        [[jump]]
        name = "edge-bastion"
        host = "203.0.113.10"
        username = "netops"
        key_file = "~/.ssh/id_ed25519"

        [[jump]]
        name = "dc-bastion"
        host = "10.0.0.5"
        port = 2222
        jump = "edge-bastion"
        password = "vault:secret/bastion#password"

        [[device]]
        name = "a"
        host = "10.1.1.1"
        vendor = "cisco_ios"
        golden = "a.cfg"

        [[device]]
        name = "b"
        host = "10.1.1.2"
        vendor = "cisco_ios"
        golden = "b.cfg"
        jump = ""
        password = "keychain:netdrift/b"
        enable_env = "B_ENABLE"
    "#;

    #[test]
    fn jump_chains_resolve_outermost_first() {
        let inv = Inventory::parse(JUMPS, "t").expect("valid");
        let chain = inv.jump_chain(&inv.devices[0]).expect("chain");
        let names: Vec<&str> = chain.iter().map(|j| j.name.as_str()).collect();
        assert_eq!(names, ["edge-bastion", "dc-bastion"]);
        assert!(inv.jump_chain(&inv.devices[1]).expect("direct").is_empty());
        let spec = inv.jumps[1].auth(&inv.settings).expect("auth");
        assert_eq!(spec.password.describe(), "vault:secret/bastion#password");
        assert_eq!(spec.username, SecretRef::Env("NETDRIFT_USER".into()));
        assert_eq!(
            inv.jumps[0].auth(&inv.settings).expect("auth").username,
            SecretRef::Literal("netops".into())
        );
    }

    #[test]
    fn device_secret_references_and_legacy_env_fields() {
        let inv = Inventory::parse(JUMPS, "t").expect("valid");
        let a = inv.devices[0].auth(&inv.settings).expect("defaults");
        assert_eq!(a.password, SecretRef::Env("NETDRIFT_PASS".into()));
        assert!(a.agent);
        let b = inv.devices[1].auth(&inv.settings).expect("refs");
        assert_eq!(b.password.describe(), "keychain:netdrift/b");
        assert_eq!(b.enable, Some(SecretRef::Env("B_ENABLE".into())));
    }

    #[test]
    fn bad_jump_setups_are_rejected() {
        let missing = JUMPS.replace("default_jump = \"dc-bastion\"", "default_jump = \"nope\"");
        assert!(Inventory::parse(&missing, "t").is_err());
        let looped = JUMPS.replace(
            "name = \"edge-bastion\"\n        host",
            "name = \"edge-bastion\"\n        jump = \"dc-bastion\"\n        host",
        );
        let err = Inventory::parse(&looped, "t")
            .expect_err("loop")
            .to_string();
        assert!(err.contains("loop"), "{err}");
        let plain_password = JUMPS.replace("keychain:netdrift/b", "hunter2");
        let err = Inventory::parse(&plain_password, "t")
            .expect_err("plain")
            .to_string();
        assert!(err.contains("not a secret reference"), "{err}");
        let both = JUMPS.replace(
            "enable_env = \"B_ENABLE\"",
            "enable_env = \"X\"\n        enable_secret = \"env:Y\"",
        );
        assert!(Inventory::parse(&both, "t").is_err());
    }
}
