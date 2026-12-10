//! CSV import. The first row names the columns (any order, case-insensitive):
//!
//! | column | required | meaning |
//! |---|---|---|
//! | `name` | yes | device name |
//! | `host` (or `ip`, `address`) | yes | IP address or DNS name |
//! | `vendor` (or `platform`) | yes | netdrift vendor id, Netmiko name or platform slug |
//! | `port` | no | SSH port (default 22) |
//! | `tags` | no | separated by `;`, `,`, `|` or spaces |
//! | `golden` | no | golden config path (default `golden/<name>.cfg`) |
//! | `jump` | no | jump host name |
//! | `username` | no | user name or secret reference |
//! | `password`, `enable_secret` | no | secret reference only (`env:`, `vault:`, ...) |
//!
//! Lines starting with `#` are comments. Other columns are ignored (and
//! listed in the report).

use std::collections::BTreeMap;

use super::{ImportReport, Imported, PlatformMap};
use crate::secrets::SecretRef;

const KNOWN: &[&str] = &[
    "name",
    "host",
    "ip",
    "address",
    "vendor",
    "platform",
    "port",
    "tags",
    "golden",
    "jump",
    "username",
    "password",
    "enable_secret",
];

pub fn import(text: &str, origin: &str, map: &PlatformMap) -> Result<ImportReport, String> {
    let mut reader = csv::ReaderBuilder::new()
        .comment(Some(b'#'))
        .trim(csv::Trim::All)
        .flexible(true)
        .from_reader(text.as_bytes());
    let headers: Vec<String> = reader
        .headers()
        .map_err(|e| format!("{origin}: {e}"))?
        .iter()
        .map(|h| h.trim().to_lowercase().replace([' ', '-'], "_"))
        .collect();
    let col = |names: &[&str]| headers.iter().position(|h| names.contains(&h.as_str()));
    let name_col = col(&["name"]).ok_or_else(|| format!("{origin}: no \"name\" column"))?;
    let host_col =
        col(&["host", "ip", "address"]).ok_or_else(|| format!("{origin}: no \"host\" column"))?;
    let vendor_col = col(&["vendor", "platform"])
        .ok_or_else(|| format!("{origin}: no \"vendor\" (or \"platform\") column"))?;

    let mut report = ImportReport::new(format!("CSV {origin}"));
    let ignored: Vec<&str> = headers
        .iter()
        .filter(|h| !h.is_empty() && !KNOWN.contains(&h.as_str()))
        .map(String::as_str)
        .collect();
    if !ignored.is_empty() {
        report
            .notes
            .push(format!("ignored columns: {}", ignored.join(", ")));
    }

    for (i, row) in reader.records().enumerate() {
        let line = i + 2;
        let row = match row {
            Ok(r) => r,
            Err(e) => {
                report.skip(&format!("line {line}"), e.to_string());
                continue;
            }
        };
        let get = |c: Option<usize>| {
            c.and_then(|c| row.get(c))
                .map(str::trim)
                .filter(|v| !v.is_empty())
        };
        let name = get(Some(name_col)).unwrap_or("").to_string();
        let shown = if name.is_empty() {
            format!("line {line}")
        } else {
            name.clone()
        };
        let Some(host) = get(Some(host_col)) else {
            report.skip(&shown, "no host");
            continue;
        };
        let Some(platform) = get(Some(vendor_col)) else {
            report.skip(&shown, "no vendor/platform");
            continue;
        };
        let Some(vendor) = map.vendor(platform) else {
            report.skip(&shown, format!("unknown platform '{platform}'"));
            continue;
        };
        let port = match get(col(&["port"])) {
            None => None,
            Some(p) => match p.parse::<u16>() {
                Ok(p) if p > 0 => Some(p),
                _ => {
                    report.skip(&shown, format!("bad port '{p}'"));
                    continue;
                }
            },
        };
        let tags = get(col(&["tags"]))
            .map(|t| {
                t.split(|c: char| c == ';' || c == ',' || c == '|' || c.is_whitespace())
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let mut extra = BTreeMap::new();
        let mut bad = None;
        for key in ["golden", "jump", "username", "password", "enable_secret"] {
            if let Some(v) = get(col(&[key])) {
                if matches!(key, "password" | "enable_secret")
                    && SecretRef::parse(v, false).is_err()
                {
                    // Never echo the value: it may be the password itself.
                    bad = Some(format!(
                        "{key} must be a secret reference (env:, keychain:, vault:, op://, file:), not the secret itself"
                    ));
                    break;
                }
                extra.insert(key.to_string(), v.to_string());
            }
        }
        if let Some(reason) = bad {
            report.skip(&shown, reason);
            continue;
        }
        report.push(Imported {
            name,
            host: host.to_string(),
            port,
            vendor,
            tags,
            extra,
        });
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_the_documented_columns() {
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/import/devices.csv"
        ))
        .expect("fixture");
        let r = import(&text, "devices.csv", &PlatformMap::default()).expect("csv");
        let names: Vec<&str> = r.devices.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(
            names,
            ["core-rtr-01", "leaf-sw-01", "fgt-edge-01", "pa-fw-01"]
        );
        assert_eq!(r.devices[0].tags, ["dc1", "core"]);
        assert_eq!(r.devices[1].port, Some(2222));
        assert_eq!(r.devices[2].vendor, "fortinet_fortios");
        assert_eq!(
            r.devices[2].extra.get("jump").map(String::as_str),
            Some("bastion-1")
        );
        assert_eq!(
            r.devices[3].extra.get("password").map(String::as_str),
            Some("vault:secret/network/pa#password")
        );
        let reasons: Vec<String> = r
            .skipped
            .iter()
            .map(|s| format!("{}: {}", s.name, s.reason))
            .collect();
        assert!(
            reasons
                .iter()
                .any(|s| s.starts_with("sonic-01: unknown platform")),
            "{reasons:?}"
        );
        assert!(
            reasons.iter().any(|s| s.starts_with("bad-port: bad port")),
            "{reasons:?}"
        );
        assert!(reasons
            .iter()
            .any(|s| s.starts_with("leaky-01: password must be a secret reference")));
        assert!(
            !reasons.iter().any(|s| s.contains("Hunter2")),
            "never echo a literal password"
        );
        assert_eq!(r.notes, ["ignored columns: serial"]);
    }

    #[test]
    fn missing_required_columns_are_errors() {
        assert!(import("name,vendor\nr1,ios\n", "x.csv", &PlatformMap::default()).is_err());
        assert!(import("name,host\nr1,10.0.0.1\n", "x.csv", &PlatformMap::default()).is_err());
    }
}
