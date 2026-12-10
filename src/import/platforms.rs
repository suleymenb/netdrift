//! Platform names from NetBox/Nautobot (platform slug, name or network
//! driver), Ansible (`ansible_network_os`) and CSV files → netdrift vendor id.
//!
//! Lookup order: the override file, the built-in table, the last part of an
//! Ansible collection name (`cisco.ios.ios` → `ios`), then any netdrift
//! vendor id or alias (`-` and `_` are interchangeable).

use std::collections::HashMap;
use std::path::Path;

use serde::Deserialize;

use crate::vendor;

/// Built-in mappings (lower case).
const DEFAULTS: &[(&str, &str)] = &[
    // Cisco IOS / IOS-XE
    ("ios", "cisco_ios"),
    ("cisco-ios", "cisco_ios"),
    ("ios-xe", "cisco_ios"),
    ("iosxe", "cisco_ios"),
    ("cisco-ios-xe", "cisco_ios"),
    ("cisco-iosxe", "cisco_ios"),
    // NX-OS
    ("nxos", "cisco_nxos"),
    ("nx-os", "cisco_nxos"),
    ("cisco-nx-os", "cisco_nxos"),
    ("cisco-nxos", "cisco_nxos"),
    // IOS-XR
    ("iosxr", "cisco_iosxr"),
    ("ios-xr", "cisco_iosxr"),
    ("cisco-ios-xr", "cisco_iosxr"),
    ("cisco-iosxr", "cisco_iosxr"),
    // ASA
    ("asa", "cisco_asa"),
    ("cisco-asa", "cisco_asa"),
    // Arista
    ("eos", "arista_eos"),
    ("arista-eos", "arista_eos"),
    // Juniper
    ("junos", "juniper_junos"),
    ("juniper-junos", "juniper_junos"),
    // Aruba / HPE
    ("aoscx", "aruba_aoscx"),
    ("aos-cx", "aruba_aoscx"),
    ("aruba-aos-cx", "aruba_aoscx"),
    ("aruba-aoscx", "aruba_aoscx"),
    ("arubaos-cx", "aruba_aoscx"),
    ("aruba-cx", "aruba_aoscx"),
    ("aoss", "aruba_aoss"),
    ("aos-s", "aruba_aoss"),
    ("aruba-aos-s", "aruba_aoss"),
    ("arubaos-switch", "aruba_aoss"),
    ("arubaoss", "aruba_aoss"),
    ("procurve", "aruba_aoss"),
    ("hp-procurve", "aruba_aoss"),
    ("arubaos", "aruba_aos"),
    ("aruba-aos", "aruba_aos"),
    ("aruba-aos-8", "aruba_aos"),
    ("aos8", "aruba_aos"),
    ("comware", "hp_comware"),
    ("hp-comware", "hp_comware"),
    ("hpe-comware", "hp_comware"),
    ("h3c-comware", "hp_comware"),
    // Firewalls
    ("fortios", "fortinet_fortios"),
    ("fortinet-fortios", "fortinet_fortios"),
    ("fortigate", "fortinet_fortios"),
    ("panos", "paloalto_panos"),
    ("pan-os", "paloalto_panos"),
    ("paloalto-panos", "paloalto_panos"),
    ("palo-alto-panos", "paloalto_panos"),
    ("gaia", "checkpoint_gaia"),
    ("checkpoint-gaia", "checkpoint_gaia"),
    ("check-point-gaia", "checkpoint_gaia"),
    // Others
    ("vrp", "huawei_vrp"),
    ("huawei-vrp", "huawei_vrp"),
    ("ce", "huawei_vrp"), // Ansible community.network.ce (CloudEngine)
    ("routeros", "mikrotik_routeros"),
    ("mikrotik-routeros", "mikrotik_routeros"),
    ("vyos", "vyos"),
    ("os10", "dell_os10"),
    ("dell-os10", "dell_os10"),
    ("dellos10", "dell_os10"),
    ("dellemc-os10", "dell_os10"),
    ("exos", "extreme_exos"),
    ("extreme-exos", "extreme_exos"),
];

#[derive(Debug, Clone, Default)]
pub struct PlatformMap {
    overrides: HashMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OverrideFile {
    #[serde(default)]
    platforms: HashMap<String, String>,
}

impl PlatformMap {
    /// Built-in table plus a TOML file:
    ///
    /// ```toml
    /// [platforms]
    /// "ios-xe-17"   = "cisco_ios"
    /// "catalyst-9k" = "cisco_ios"
    /// ```
    pub fn with_overrides(path: &Path) -> Result<Self, String> {
        let text = super::read(path)?;
        Self::parse_overrides(&text, &path.display().to_string())
    }

    pub fn parse_overrides(text: &str, origin: &str) -> Result<Self, String> {
        let file: OverrideFile = toml::from_str(text).map_err(|e| format!("{origin}: {e}"))?;
        let mut overrides = HashMap::new();
        for (k, v) in file.platforms {
            let driver = vendor::lookup(&v).map_err(|e| format!("{origin}: \"{k}\": {e}"))?;
            overrides.insert(k.trim().to_lowercase(), driver.id().to_string());
        }
        Ok(Self { overrides })
    }

    /// Vendor id for a platform name, or `None` if unknown.
    pub fn vendor(&self, raw: &str) -> Option<String> {
        let key = raw.trim().to_lowercase();
        if key.is_empty() {
            return None;
        }
        if let Some(v) = self.overrides.get(&key) {
            return Some(v.clone());
        }
        let builtin = |k: &str| {
            DEFAULTS
                .iter()
                .find(|(name, _)| *name == k || name.replace('-', "_") == k)
                .map(|(_, v)| v.to_string())
        };
        if let Some(v) = builtin(&key) {
            return Some(v);
        }
        // Ansible collection names: cisco.ios.ios, arista.eos.eos, ...
        if let Some(last) = key.rsplit('.').next().filter(|_| key.contains('.')) {
            if let Some(v) = self.overrides.get(last).cloned().or_else(|| builtin(last)) {
                return Some(v);
            }
        }
        vendor::lookup(&key.replace('-', "_"))
            .ok()
            .map(|v| v.id().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_common_names() {
        let m = PlatformMap::default();
        for (raw, want) in [
            ("cisco-ios-xe", "cisco_ios"),
            ("Cisco_IOS", "cisco_ios"),
            ("cisco.ios.ios", "cisco_ios"),
            ("arista.eos.eos", "arista_eos"),
            ("junipernetworks.junos.junos", "juniper_junos"),
            ("arubanetworks.aoscx.aoscx", "aruba_aoscx"),
            ("cisco_xr", "cisco_iosxr"),
            ("paloalto_panos", "paloalto_panos"),
            ("fortinet", "fortinet_fortios"),
            ("dellemc.os10.os10", "dell_os10"),
            ("hp_procurve", "aruba_aoss"),
            ("community.routeros.routeros", "mikrotik_routeros"),
        ] {
            assert_eq!(m.vendor(raw).as_deref(), Some(want), "{raw}");
        }
        assert_eq!(m.vendor("sonicwall"), None);
        assert_eq!(m.vendor(""), None);
    }

    #[test]
    fn overrides_win_and_are_validated() {
        let m = PlatformMap::parse_overrides(
            "[platforms]\n\"Catalyst-9K\" = \"cisco_xe\"\n\"eos\" = \"cisco_nxos\"\n",
            "map.toml",
        )
        .expect("map");
        assert_eq!(m.vendor("catalyst-9k").as_deref(), Some("cisco_ios"));
        assert_eq!(m.vendor("eos").as_deref(), Some("cisco_nxos"));
        assert!(PlatformMap::parse_overrides("[platforms]\nx = \"nope\"\n", "m").is_err());
    }
}
