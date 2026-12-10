//! Secret references for credentials.
//!
//! Any credential field in the inventory may hold a reference instead of an
//! environment variable name:
//!
//! | Reference                         | Source                                         |
//! |-----------------------------------|------------------------------------------------|
//! | `env:NAME`                        | environment variable                           |
//! | `keychain:service/account`        | OS keychain (macOS Keychain, Windows Credential Manager, Linux kernel keyring) |
//! | `vault:<mount>/<path>#<field>`    | HashiCorp Vault KV v2 (`VAULT_ADDR`, `VAULT_TOKEN`) |
//! | `op://vault/item/field`           | 1Password CLI (`op read`)                      |
//! | `file:/path`                      | a file only its owner can read                 |
//!
//! The old `*_env` fields still work: a value without a prefix is an
//! environment variable name. Values are fetched once per run, kept in memory
//! only, and never printed: [`Secret`] has no `Display` and its `Debug`
//! output is redacted.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;

use crate::error::NetdriftError;
use crate::http;

/// Where a credential comes from. The reference text itself is not secret.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SecretRef {
    Env(String),
    Keychain {
        service: String,
        account: String,
    },
    Vault {
        mount: String,
        path: String,
        field: String,
    },
    OnePassword(String),
    File(String),
    /// A plain value (usernames only; they are not secret).
    Literal(String),
}

impl SecretRef {
    /// Parse a reference with a prefix (`env:`, `keychain:`, `vault:`,
    /// `op://`, `file:`). `literal_ok` accepts a bare value as-is (usernames).
    pub fn parse(raw: &str, literal_ok: bool) -> Result<Self, String> {
        let raw = raw.trim();
        if let Some(name) = raw.strip_prefix("env:") {
            if name.is_empty() {
                return Err("env: needs a variable name".into());
            }
            return Ok(SecretRef::Env(name.to_string()));
        }
        if let Some(rest) = raw.strip_prefix("keychain:") {
            let (service, account) = rest
                .split_once('/')
                .filter(|(s, a)| !s.is_empty() && !a.is_empty())
                .ok_or_else(|| format!("'{raw}': expected keychain:<service>/<account>"))?;
            return Ok(SecretRef::Keychain {
                service: service.into(),
                account: account.into(),
            });
        }
        if let Some(rest) = raw.strip_prefix("vault:") {
            let (location, field) = rest
                .split_once('#')
                .ok_or_else(|| format!("'{raw}': expected vault:<mount>/<path>#<field>"))?;
            let (mount, path) = location
                .trim_matches('/')
                .split_once('/')
                .filter(|(m, p)| !m.is_empty() && !p.is_empty())
                .ok_or_else(|| format!("'{raw}': expected vault:<mount>/<path>#<field>"))?;
            if field.is_empty() {
                return Err(format!("'{raw}': the #field part is empty"));
            }
            return Ok(SecretRef::Vault {
                mount: mount.into(),
                path: path.into(),
                field: field.into(),
            });
        }
        if raw.starts_with("op://") {
            if raw.trim_start_matches("op://").split('/').count() < 3 {
                return Err(format!("'{raw}': expected op://<vault>/<item>/<field>"));
            }
            return Ok(SecretRef::OnePassword(raw.to_string()));
        }
        if let Some(path) = raw.strip_prefix("file:") {
            if path.is_empty() {
                return Err("file: needs a path".into());
            }
            return Ok(SecretRef::File(path.to_string()));
        }
        if literal_ok {
            return Ok(SecretRef::Literal(raw.to_string()));
        }
        Err(format!(
            "'{raw}' is not a secret reference (use env:, keychain:, vault:, op:// or file:)"
        ))
    }

    /// The old `*_env` fields: a bare value is an environment variable name;
    /// prefixed references work there too.
    pub fn parse_env_field(raw: &str) -> Result<Self, String> {
        match Self::parse(raw, true)? {
            SecretRef::Literal(name) => Ok(SecretRef::Env(name)),
            other => Ok(other),
        }
    }

    pub fn kind(&self) -> SourceKind {
        match self {
            SecretRef::Env(_) => SourceKind::Env,
            SecretRef::Keychain { .. } => SourceKind::Keychain,
            SecretRef::Vault { .. } => SourceKind::Vault,
            SecretRef::OnePassword(_) => SourceKind::OnePassword,
            SecretRef::File(_) => SourceKind::File,
            SecretRef::Literal(_) => SourceKind::Literal,
        }
    }

    /// The reference as written (safe to show: it names, not holds, a secret).
    pub fn describe(&self) -> String {
        match self {
            SecretRef::Env(n) => format!("env:{n}"),
            SecretRef::Keychain { service, account } => format!("keychain:{service}/{account}"),
            SecretRef::Vault { mount, path, field } => format!("vault:{mount}/{path}#{field}"),
            SecretRef::OnePassword(uri) => uri.clone(),
            SecretRef::File(p) => format!("file:{p}"),
            SecretRef::Literal(v) => v.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    Env,
    Keychain,
    Vault,
    #[serde(rename = "1password")]
    OnePassword,
    File,
    Literal,
}

impl SourceKind {
    pub fn label(self) -> &'static str {
        match self {
            SourceKind::Env => "env",
            SourceKind::Keychain => "keychain",
            SourceKind::Vault => "vault",
            SourceKind::OnePassword => "1password",
            SourceKind::File => "file",
            SourceKind::Literal => "inline",
        }
    }

    /// Cheap to check on every redraw (no network, no prompts).
    pub fn is_local(self) -> bool {
        matches!(
            self,
            SourceKind::Env | SourceKind::File | SourceKind::Literal
        )
    }
}

/// A resolved secret. No `Display`; `Debug` is redacted.
#[derive(Clone)]
pub struct Secret(Arc<str>);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Secret(Arc::from(value.into()))
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

/// Fetches secret values. The real one talks to the OS / Vault / `op`;
/// tests swap in their own.
pub trait Backend: Send + Sync {
    fn fetch(&self, reference: &SecretRef, base: Option<&Path>) -> Result<String, String>;
}

/// The real sources.
pub struct SystemBackend {
    /// `op` binary (override with `NETDRIFT_OP_BIN`).
    pub op_bin: String,
    pub http_timeout: Duration,
}

impl Default for SystemBackend {
    fn default() -> Self {
        SystemBackend {
            op_bin: std::env::var("NETDRIFT_OP_BIN").unwrap_or_else(|_| "op".into()),
            http_timeout: Duration::from_secs(15),
        }
    }
}

impl Backend for SystemBackend {
    fn fetch(&self, reference: &SecretRef, base: Option<&Path>) -> Result<String, String> {
        match reference {
            SecretRef::Literal(v) => Ok(v.clone()),
            SecretRef::Env(name) => {
                // An empty variable counts as unset (as it always did for credentials).
                std::env::var(name)
                    .ok()
                    .filter(|v| !v.is_empty())
                    .ok_or_else(|| format!("environment variable {name} is not set"))
            }
            SecretRef::File(p) => read_private_file(&crate::ssh::expand_path(p, base)),
            SecretRef::Keychain { service, account } => {
                // verify: a successful read is untested (no keychain writes in tests); the
                // "no such entry" path was run against the real macOS Keychain.
                let entry =
                    keyring::Entry::new(service, account).map_err(|e| format!("keychain: {e}"))?;
                entry.get_password().map_err(|e| format!("keychain: {e}"))
            }
            SecretRef::Vault { mount, path, field } => {
                let addr =
                    std::env::var("VAULT_ADDR").map_err(|_| "VAULT_ADDR is not set".to_string())?;
                let token = std::env::var("VAULT_TOKEN")
                    .map_err(|_| "VAULT_TOKEN is not set".to_string())?;
                let ca = std::env::var_os("VAULT_CACERT").map(PathBuf::from);
                vault_kv2(
                    &addr,
                    &token,
                    ca.as_deref(),
                    mount,
                    path,
                    field,
                    self.http_timeout,
                )
            }
            SecretRef::OnePassword(uri) => op_read(&self.op_bin, uri),
        }
    }
}

/// Read a secret file, refusing ones that group or others can access.
pub fn read_private_file(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = meta.permissions().mode() & 0o777;
        if mode & 0o077 != 0 {
            return Err(format!(
                "{} is accessible by group/others (mode {mode:o}); run chmod 600 on it",
                path.display()
            ));
        }
    }
    #[cfg(not(unix))]
    let _ = meta; // verify: no permission check on Windows (ACLs differ).
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(text.trim_end_matches(['\n', '\r']).to_string())
}

/// HashiCorp Vault KV v2: `GET {addr}/v1/{mount}/data/{path}` → `data.data.{field}`.
pub fn vault_kv2(
    addr: &str,
    token: &str,
    ca_file: Option<&Path>,
    mount: &str,
    path: &str,
    field: &str,
    timeout: Duration,
) -> Result<String, String> {
    http::check_url(addr).map_err(|e| format!("VAULT_ADDR {e}"))?;
    let url = http::join(addr, &format!("v1/{mount}/data/{path}"));
    let agent = http::agent(timeout, ca_file)?;
    let mut req = agent.get(&url).set("X-Vault-Token", token);
    if let Ok(ns) = std::env::var("VAULT_NAMESPACE") {
        req = req.set("X-Vault-Namespace", &ns);
    }
    let body: serde_json::Value = req
        .call()
        .map_err(|e| format!("vault {mount}/{path}: {}", http::describe(e)))?
        .into_json()
        .map_err(|e| format!("vault {mount}/{path}: bad JSON: {e}"))?;
    match body.pointer(&format!("/data/data/{field}")) {
        Some(serde_json::Value::String(s)) => Ok(s.clone()),
        Some(other) if !other.is_null() => Ok(other.to_string()),
        _ => Err(format!("vault {mount}/{path}: no field '{field}'")),
    }
}

/// 1Password CLI: `op read --no-newline <uri>`.
pub fn op_read(bin: &str, uri: &str) -> Result<String, String> {
    // verify: tested with a recorded fake `op`; real 1Password sign-in not tried.
    let out = std::process::Command::new(bin)
        .args(["read", "--no-newline", uri])
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("could not run '{bin}' (1Password CLI): {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let first = err.lines().next().unwrap_or("failed").trim().to_string();
        return Err(format!("op read {uri}: {first}"));
    }
    String::from_utf8(out.stdout)
        .map(|s| s.trim_end_matches(['\n', '\r']).to_string())
        .map_err(|_| format!("op read {uri}: value is not UTF-8"))
}

/// Resolves references once per run and caches the results in memory.
pub struct Resolver {
    backend: Box<dyn Backend>,
    base: Option<PathBuf>,
    cache: Mutex<HashMap<SecretRef, Result<Secret, String>>>,
}

impl fmt::Debug for Resolver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Resolver")
            .field("base", &self.base)
            .finish()
    }
}

impl Resolver {
    /// `base`: folder `file:` paths are relative to (the inventory's).
    pub fn new(base: Option<PathBuf>) -> Self {
        Self::with_backend(Box::new(SystemBackend::default()), base)
    }

    pub fn with_backend(backend: Box<dyn Backend>, base: Option<PathBuf>) -> Self {
        Resolver {
            backend,
            base,
            cache: Mutex::new(HashMap::new()),
        }
    }

    /// The value, fetched at most once per resolver (= per run).
    pub fn resolve(&self, reference: &SecretRef) -> Result<Secret, NetdriftError> {
        if let Ok(cache) = self.cache.lock() {
            if let Some(hit) = cache.get(reference) {
                return hit.clone().map_err(|m| error(reference, m));
            }
        }
        let result = self
            .backend
            .fetch(reference, self.base.as_deref())
            .map(Secret::new);
        if let Ok(mut cache) = self.cache.lock() {
            cache.insert(reference.clone(), result.clone());
        }
        result.map_err(|m| error(reference, m))
    }
}

fn error(reference: &SecretRef, message: String) -> NetdriftError {
    match reference {
        SecretRef::Env(name) => NetdriftError::MissingCredential(name.clone()),
        other => NetdriftError::Secret {
            reference: other.describe(),
            message,
        },
    }
}

/// Result of checking one credential (never the value).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", content = "detail", rename_all = "lowercase")]
pub enum CheckState {
    Resolved,
    Missing(String),
    Failed(String),
    NotChecked,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testserver::{self, TestServer};

    #[test]
    fn references_parse() {
        assert_eq!(
            SecretRef::parse("env:X", false),
            Ok(SecretRef::Env("X".into()))
        );
        assert_eq!(
            SecretRef::parse("keychain:netdrift/admin", false),
            Ok(SecretRef::Keychain {
                service: "netdrift".into(),
                account: "admin".into()
            })
        );
        assert_eq!(
            SecretRef::parse("vault:secret/network/core#password", false),
            Ok(SecretRef::Vault {
                mount: "secret".into(),
                path: "network/core".into(),
                field: "password".into()
            })
        );
        assert!(SecretRef::parse("op://Network/core-rtr/password", false).is_ok());
        assert!(SecretRef::parse("op://Network", false).is_err());
        assert!(SecretRef::parse("file:~/.netdrift/pass", false).is_ok());
        assert!(SecretRef::parse("hunter2", false).is_err());
        assert_eq!(
            SecretRef::parse("admin", true),
            Ok(SecretRef::Literal("admin".into()))
        );
        assert_eq!(
            SecretRef::parse_env_field("NETDRIFT_PASS"),
            Ok(SecretRef::Env("NETDRIFT_PASS".into()))
        );
        assert!(matches!(
            SecretRef::parse_env_field("vault:kv/a#b"),
            Ok(SecretRef::Vault { .. })
        ));
        assert!(SecretRef::parse("vault:secret#x", false).is_err());
    }

    #[test]
    fn secret_debug_is_redacted() {
        let s = Secret::new("hunter2");
        assert!(!format!("{s:?}").contains("hunter2"));
    }

    struct Counting(Arc<std::sync::atomic::AtomicUsize>);
    impl Backend for Counting {
        fn fetch(&self, r: &SecretRef, _: Option<&Path>) -> Result<String, String> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            match r {
                SecretRef::Keychain { account, .. } if account == "missing" => {
                    Err("no entry".into())
                }
                _ => Ok("value".into()),
            }
        }
    }

    #[test]
    fn resolver_fetches_once_and_caches_failures_too() {
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let r = Resolver::with_backend(Box::new(Counting(calls.clone())), None);
        let k = SecretRef::parse("keychain:svc/acct", false).expect("ref");
        assert_eq!(r.resolve(&k).expect("ok").expose(), "value");
        assert_eq!(r.resolve(&k).expect("ok").expose(), "value");
        let bad = SecretRef::parse("keychain:svc/missing", false).expect("ref");
        let err = r.resolve(&bad).expect_err("missing").to_string();
        assert!(err.contains("keychain:svc/missing") && err.contains("no entry"));
        let _ = r.resolve(&bad);
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    #[cfg(unix)]
    #[test]
    fn secret_files_must_be_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tempdir");
        let p = dir.path().join("pw");
        std::fs::write(&p, "s3cret\n").expect("write");
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).expect("chmod");
        let err = read_private_file(&p).expect_err("world readable");
        assert!(err.contains("chmod 600"));
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).expect("chmod");
        assert_eq!(read_private_file(&p).expect("private"), "s3cret");
        // Relative paths are resolved against the inventory folder.
        let r = Resolver::new(Some(dir.path().to_path_buf()));
        let v = r.resolve(&SecretRef::File("pw".into())).expect("file ref");
        assert_eq!(v.expose(), "s3cret");
    }

    #[test]
    fn vault_kv2_reads_a_field_from_a_recorded_response() {
        let server = TestServer::start(vec![
            (
                "GET /v1/secret/data/network/core",
                testserver::json(include_str!("../tests/fixtures/vault/kv2-read.json")),
            ),
            (
                "GET /v1/secret/data/network/denied",
                testserver::status(403, r#"{"errors":["permission denied"]}"#),
            ),
        ]);
        let t = Duration::from_secs(5);
        let v = vault_kv2(
            &server.url,
            "tok-123",
            None,
            "secret",
            "network/core",
            "password",
            t,
        )
        .expect("read");
        assert_eq!(v, "fixture-password");
        let reqs = server.requests();
        assert_eq!(
            reqs[0].headers.get("x-vault-token").map(String::as_str),
            Some("tok-123")
        );
        let err = vault_kv2(
            &server.url,
            "tok",
            None,
            "secret",
            "network/core",
            "nope",
            t,
        )
        .expect_err("no field");
        assert!(err.contains("no field 'nope'"));
        let err = vault_kv2(&server.url, "tok", None, "secret", "network/denied", "x", t)
            .expect_err("denied");
        assert!(err.contains("403") && err.contains("permission denied"));
        assert!(vault_kv2("http://vault.example.net", "t", None, "a", "b", "c", t).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn op_read_uses_the_1password_cli() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tempdir");
        let bin = dir.path().join("op");
        std::fs::write(&bin, include_str!("../tests/fixtures/op/fake-op.sh")).expect("write");
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        let bin = bin.display().to_string();
        assert_eq!(
            op_read(&bin, "op://Network/core-rtr/password").expect("read"),
            "op-fixture-password"
        );
        let err = op_read(&bin, "op://Network/missing/password").expect_err("missing");
        assert!(err.contains("isn't an item"));
    }
}
