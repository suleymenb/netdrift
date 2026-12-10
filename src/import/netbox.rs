//! NetBox and Nautobot device import over their REST APIs
//! (`GET /api/dcim/devices/`, paginated through `next`).
//!
//! NetBox: platform slug, `primary_ip.address`, site / role / tags as tags.
//! Nautobot 2.x: platform `network_driver` (then name), `primary_ip4/6`,
//! location / role / tags as tags; `depth=1` so related objects are inline.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{slug, ImportReport, Imported, PlatformMap, SourceConfig, SourceKind};
use crate::http;
use crate::secrets::{Resolver, Secret};

const PAGE_SIZE: &str = "250";
const MAX_PAGES: usize = 2000;

pub enum Api {
    Http {
        kind: SourceKind,
        base: String,
        token: Secret,
        agent: ureq::Agent,
    },
    /// A recorded response: one page object, or a JSON array of pages.
    Fixture { kind: SourceKind, path: PathBuf },
}

impl Api {
    pub fn from_config(
        cfg: &SourceConfig,
        base: &Path,
        resolver: &Resolver,
    ) -> Result<Self, String> {
        if let Some(f) = &cfg.fixture {
            return Ok(Api::Fixture {
                kind: cfg.kind,
                path: super::resolve(base, f),
            });
        }
        let url = cfg
            .url
            .as_deref()
            .filter(|u| !u.trim().is_empty())
            .ok_or_else(|| format!("{} import needs --url", cfg.kind.label()))?;
        http::check_url(url)?;
        let token_ref = cfg.token_ref()?;
        let token = resolver
            .resolve(&token_ref)
            .map_err(|e| format!("API token: {e}"))?;
        let ca = cfg.ca_file.as_deref().map(|c| super::resolve(base, c));
        let agent = http::agent(super::HTTP_TIMEOUT, ca.as_deref())?;
        Ok(Api::Http {
            kind: cfg.kind,
            base: url.trim_end_matches('/').to_string(),
            token,
            agent,
        })
    }

    fn kind(&self) -> SourceKind {
        match self {
            Api::Http { kind, .. } | Api::Fixture { kind, .. } => *kind,
        }
    }

    /// Every device object matching the filters.
    fn devices(&self, cfg: &SourceConfig) -> Result<Vec<Value>, String> {
        match self {
            Api::Fixture { path, .. } => {
                let text = super::read(path)?;
                let v: Value = serde_json::from_str(&text)
                    .map_err(|e| format!("{}: not valid JSON: {e}", path.display()))?;
                let pages = match v {
                    Value::Array(pages) => pages,
                    page => vec![page],
                };
                let mut out = Vec::new();
                for page in pages {
                    out.extend(results(&page)?);
                }
                Ok(out)
            }
            Api::Http {
                kind,
                base,
                token,
                agent,
            } => {
                let mut out = Vec::new();
                let mut next = Some(first_page_url(*kind, base, cfg));
                let mut pages = 0;
                while let Some(url) = next.take() {
                    pages += 1;
                    if pages > MAX_PAGES {
                        return Err(format!("{}: more than {MAX_PAGES} pages", kind.label()));
                    }
                    http::check_url(&url).map_err(|e| {
                        format!(
                            "{} returned a next-page link that cannot be used ({e}); \
                             check its BASE_URL / proxy settings",
                            kind.label()
                        )
                    })?;
                    let page: Value = agent
                        .get(&url)
                        .set("Authorization", &auth_header(*kind, token))
                        .set("Accept", "application/json")
                        .call()
                        .map_err(|e| format!("{} API: {}", kind.label(), http::describe(e)))?
                        .into_json()
                        .map_err(|e| format!("{} API: invalid JSON: {e}", kind.label()))?;
                    out.extend(results(&page)?);
                    next = page
                        .get("next")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                }
                Ok(out)
            }
        }
    }
}

/// NetBox ≥ 4.5 "v2" tokens (`nbt_…`) use `Bearer`; classic tokens and
/// Nautobot use `Token`.
// verify: NetBox v2 token header format, checked against the NetBox 4.5 docs only.
fn auth_header(kind: SourceKind, token: &Secret) -> String {
    let t = token.expose();
    if kind == SourceKind::Netbox && t.starts_with("nbt_") {
        format!("Bearer {t}")
    } else {
        format!("Token {t}")
    }
}

fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn first_page_url(kind: SourceKind, base: &str, cfg: &SourceConfig) -> String {
    let mut q: Vec<(String, String)> = vec![("limit".into(), PAGE_SIZE.into())];
    let nautobot = kind == SourceKind::Nautobot;
    if nautobot {
        q.push(("depth".into(), "1".into()));
    }
    if let Some(status) = cfg.status_filter() {
        // Nautobot 2.x filters statuses by name ("Active").
        // verify: Nautobot status filter casing, checked against the docs only.
        let status = if nautobot {
            capitalize(status)
        } else {
            status.to_string()
        };
        q.push(("status".into(), status));
    }
    if let Some(site) = &cfg.site {
        q.push((
            if nautobot { "location" } else { "site" }.into(),
            site.clone(),
        ));
    }
    if let Some(role) = &cfg.role {
        q.push(("role".into(), role.clone()));
    }
    for tag in &cfg.tags {
        q.push((if nautobot { "tags" } else { "tag" }.into(), tag.clone()));
    }
    let query: Vec<String> = q
        .iter()
        .map(|(k, v)| format!("{k}={}", encode(v)))
        .collect();
    format!("{base}/api/dcim/devices/?{}", query.join("&"))
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

fn results(page: &Value) -> Result<Vec<Value>, String> {
    page.get("results")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(|| "unexpected API response: no \"results\" list".to_string())
}

fn str_at<'a>(v: &'a Value, path: &[&str]) -> Option<&'a str> {
    let mut cur = v;
    for p in path {
        cur = cur.get(*p)?;
    }
    cur.as_str().filter(|s| !s.trim().is_empty())
}

/// `10.0.0.1/24` → `10.0.0.1`.
fn strip_prefix_len(addr: &str) -> String {
    addr.split('/').next().unwrap_or(addr).trim().to_string()
}

pub fn import(api: &Api, cfg: &SourceConfig, map: &PlatformMap) -> Result<ImportReport, String> {
    let kind = api.kind();
    let mut report = ImportReport::new(cfg.describe());
    for d in api.devices(cfg)? {
        let name = str_at(&d, &["name"]).unwrap_or("").to_string();
        let shown = if name.is_empty() {
            format!(
                "(unnamed, id {})",
                d.get("id").map(|i| i.to_string()).unwrap_or_default()
            )
        } else {
            name.clone()
        };
        // Platform → vendor.
        let candidates: Vec<&str> = [
            str_at(&d, &["platform", "network_driver"]),
            str_at(&d, &["platform", "slug"]),
            str_at(&d, &["platform", "name"]),
        ]
        .into_iter()
        .flatten()
        .collect();
        let Some(first) = candidates.first() else {
            report.skip(&shown, "no platform set");
            continue;
        };
        let Some(vendor) = candidates.iter().find_map(|c| map.vendor(c)) else {
            report.skip(
                &shown,
                format!("unknown platform '{first}' (add it to a platform map file)"),
            );
            continue;
        };
        // Primary IP.
        let ip = str_at(&d, &["primary_ip", "address"])
            .or_else(|| str_at(&d, &["primary_ip4", "address"]))
            .or_else(|| str_at(&d, &["primary_ip6", "address"]));
        let Some(ip) = ip else {
            report.skip(&shown, "no primary IP");
            continue;
        };
        // Tags: site/location, role, then the object's own tags.
        let mut tags: Vec<String> = Vec::new();
        let mut add = |t: Option<&str>| {
            if let Some(t) = t.map(slug).filter(|t| !t.is_empty()) {
                if !tags.contains(&t) {
                    tags.push(t);
                }
            }
        };
        add(str_at(&d, &["site", "slug"]).or_else(|| str_at(&d, &["location", "name"])));
        add(str_at(&d, &["role", "slug"])
            .or_else(|| str_at(&d, &["device_role", "slug"]))
            .or_else(|| str_at(&d, &["role", "name"])));
        if let Some(list) = d.get("tags").and_then(Value::as_array) {
            for t in list {
                add(str_at(t, &["slug"]).or_else(|| str_at(t, &["name"])));
            }
        }
        report.push(Imported {
            name,
            host: strip_prefix_len(ip),
            port: None,
            vendor,
            tags,
            extra: Default::default(),
        });
    }
    if report.devices.is_empty() && report.skipped.is_empty() {
        report.skip(
            "(none)",
            format!("{} returned no devices for these filters", kind.label()),
        );
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testserver::{self, TestServer};

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(format!(
            "{}/tests/fixtures/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .expect("fixture")
    }

    #[test]
    fn netbox_pages_filters_and_platform_mapping() {
        // Page 1 links to page 2 on the same (test) server.
        let page1 = fixture("netbox/devices-page1.json");
        let page2 = fixture("netbox/devices-page2.json");
        let server = TestServer::start(vec![
            (
                "GET /api/dcim/devices/?limit=250&status=active&site=dc1&tag=core",
                testserver::json(&page1),
            ),
            (
                "GET /api/dcim/devices/?limit=250&offset=250&status=active&site=dc1&tag=core",
                testserver::json(&page2),
            ),
        ]);
        std::env::set_var("ND_TEST_NETBOX_TOKEN", "0123456789abcdef");
        let mut cfg = SourceConfig::new(SourceKind::Netbox);
        cfg.url = Some(server.url.clone());
        cfg.token = Some("env:ND_TEST_NETBOX_TOKEN".into());
        cfg.site = Some("dc1".into());
        cfg.tags = vec!["core".into()];
        let report = super::super::run(&cfg, Path::new("."), &Resolver::new(None)).expect("import");

        let names: Vec<&str> = report.devices.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["core-rtr-01", "dist-sw-01", "leaf-sw-01"]);
        let core = &report.devices[0];
        assert_eq!(core.host, "10.10.0.1");
        assert_eq!(core.vendor, "cisco_ios");
        assert_eq!(core.tags, ["dc1", "core-router", "core"]);
        assert_eq!(report.devices[2].vendor, "arista_eos");
        let skipped: Vec<(&str, &str)> = report
            .skipped
            .iter()
            .map(|s| (s.name.as_str(), s.reason.as_str()))
            .collect();
        assert!(skipped.iter().any(
            |(n, r)| *n == "fw-sonic-01" && r.contains("unknown platform 'sonicwall-sonicos'")
        ));
        assert!(skipped
            .iter()
            .any(|(n, r)| *n == "pdu-01" && r.contains("no platform")));
        assert!(skipped
            .iter()
            .any(|(n, r)| *n == "spare-sw-09" && r.contains("no primary IP")));

        let reqs = server.requests();
        assert_eq!(reqs.len(), 2);
        assert_eq!(
            reqs[0].headers.get("authorization").map(String::as_str),
            Some("Token 0123456789abcdef")
        );
    }

    #[test]
    fn nautobot_uses_network_driver_and_location() {
        let server = TestServer::start(vec![(
            "GET /api/dcim/devices/",
            testserver::json(&fixture("nautobot/devices.json")),
        )]);
        std::env::set_var("ND_TEST_NAUTOBOT_TOKEN", "nautobot-token");
        let mut cfg = SourceConfig::new(SourceKind::Nautobot);
        cfg.url = Some(server.url.clone());
        cfg.token = Some("env:ND_TEST_NAUTOBOT_TOKEN".into());
        cfg.site = Some("DC 2".into());
        let report = super::super::run(&cfg, Path::new("."), &Resolver::new(None)).expect("import");
        let names: Vec<(&str, &str)> = report
            .devices
            .iter()
            .map(|d| (d.name.as_str(), d.vendor.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                ("ex-access-01", "juniper_junos"),
                ("nx-core-01", "cisco_nxos"),
                ("xr-pe-01", "cisco_iosxr")
            ]
        );
        assert_eq!(report.devices[1].tags, ["dc-2", "core", "production"]);
        assert_eq!(report.skipped.len(), 1);
        let q = &server.requests()[0].path;
        assert!(
            q.contains("depth=1") && q.contains("status=Active") && q.contains("location=DC%202"),
            "{q}"
        );
    }

    #[test]
    fn http_errors_and_insecure_urls_are_reported() {
        let server = TestServer::start(vec![(
            "GET /api/dcim/devices/",
            testserver::status(403, r#"{"detail":"Invalid token"}"#),
        )]);
        std::env::set_var("ND_TEST_NETBOX_TOKEN2", "tok-SECRET-123");
        let mut cfg = SourceConfig::new(SourceKind::Netbox);
        cfg.url = Some(server.url.clone());
        cfg.token = Some("env:ND_TEST_NETBOX_TOKEN2".into());
        let err = super::super::run(&cfg, Path::new("."), &Resolver::new(None)).unwrap_err();
        assert!(
            err.contains("403") && err.contains("Invalid token"),
            "{err}"
        );
        assert!(
            !err.contains("tok-SECRET-123"),
            "token must not leak: {err}"
        );

        cfg.url = Some("http://netbox.example.net".into());
        let err = super::super::run(&cfg, Path::new("."), &Resolver::new(None)).unwrap_err();
        assert!(err.contains("https"), "{err}");
    }

    #[test]
    fn recorded_fixture_needs_no_server() {
        let mut cfg = SourceConfig::new(SourceKind::Nautobot);
        cfg.fixture = Some("tests/fixtures/nautobot/devices.json".into());
        let report = super::super::run(
            &cfg,
            Path::new(env!("CARGO_MANIFEST_DIR")),
            &Resolver::new(None),
        )
        .expect("fixture import");
        assert_eq!(report.devices.len(), 3);
    }

    #[test]
    fn v2_tokens_use_bearer() {
        assert_eq!(
            auth_header(SourceKind::Netbox, &Secret::new("nbt_abc.def")),
            "Bearer nbt_abc.def"
        );
        assert_eq!(
            auth_header(SourceKind::Nautobot, &Secret::new("nbt_x")),
            "Token nbt_x"
        );
    }
}
