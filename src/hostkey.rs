//! Host key verification against an OpenSSH `known_hosts` file.
//!
//! Policies (`settings.host_key_checking` or `--host-key-checking`):
//!
//! | known_hosts says | strict | accept-new          | off                 |
//! |------------------|--------|---------------------|---------------------|
//! | key matches      | ok     | ok                  | ok                  |
//! | key differs      | FAIL   | FAIL                | FAIL                |
//! | host unknown     | FAIL   | add key, then ok    | ok, with a warning  |
//!
//! A changed key always fails: it is what a man-in-the-middle looks like.
//! Hosts on a port other than 22 are stored and looked up as `[host]:port`,
//! exactly like OpenSSH does.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use base64::Engine;
use serde::{Deserialize, Serialize};
use ssh2::{CheckResult, HostKeyType, KnownHostFileKind, KnownHosts, Session};

use crate::error::NetdriftError;

/// What to do with host keys that are not (yet) in known_hosts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum HostKeyPolicy {
    /// Unknown hosts are refused (default).
    #[default]
    Strict,
    /// Unknown hosts are trusted on first use and added to known_hosts.
    AcceptNew,
    /// Unknown hosts are accepted without being recorded (a warning is reported).
    Off,
}

impl HostKeyPolicy {
    pub fn label(self) -> &'static str {
        match self {
            HostKeyPolicy::Strict => "strict",
            HostKeyPolicy::AcceptNew => "accept-new",
            HostKeyPolicy::Off => "off",
        }
    }
}

/// Serializes known_hosts reads and writes: sessions run in parallel and
/// several of them may want to add a key at the same moment.
static KNOWN_HOSTS_LOCK: Mutex<()> = Mutex::new(());

/// The key presented by the server during the handshake.
#[derive(Debug, Clone)]
pub struct PresentedKey {
    /// Raw key blob as sent by the server.
    pub blob: Vec<u8>,
    pub kind: HostKeyType,
    /// `SHA256:<base64>` like `ssh-keygen -lf` prints it.
    pub fingerprint: String,
}

impl PresentedKey {
    /// Read the host key and its SHA-256 fingerprint from a session after the handshake.
    pub fn from_session(session: &Session, addr: &str) -> Result<Self, NetdriftError> {
        let (blob, kind) = session.host_key().ok_or_else(|| NetdriftError::HostKey {
            addr: addr.to_string(),
            message: "the server did not present a host key".into(),
        })?;
        let blob = blob.to_vec();
        let fingerprint = session
            .host_key_hash(ssh2::HashType::Sha256)
            .map(fingerprint_from_hash)
            .ok_or_else(|| NetdriftError::HostKey {
                addr: addr.to_string(),
                message: "could not compute the host key fingerprint".into(),
            })?;
        Ok(Self {
            blob,
            kind,
            fingerprint,
        })
    }

    pub fn type_name(&self) -> &'static str {
        key_type_name(self.kind).unwrap_or("unknown")
    }
}

/// `SHA256:` + unpadded base64 of the digest (OpenSSH style).
pub fn fingerprint_from_hash(digest: &[u8]) -> String {
    format!("SHA256:{}", STANDARD_NO_PAD.encode(digest))
}

/// The algorithm name used in known_hosts lines.
pub fn key_type_name(kind: HostKeyType) -> Option<&'static str> {
    match kind {
        HostKeyType::Rsa => Some("ssh-rsa"),
        HostKeyType::Dss => Some("ssh-dss"),
        HostKeyType::Ecdsa256 => Some("ecdsa-sha2-nistp256"),
        HostKeyType::Ecdsa384 => Some("ecdsa-sha2-nistp384"),
        HostKeyType::Ecdsa521 => Some("ecdsa-sha2-nistp521"),
        HostKeyType::Ed25519 => Some("ssh-ed25519"),
        _ => None,
    }
}

/// How a host appears in known_hosts: `host` on port 22, `[host]:port` otherwise.
pub fn host_entry(host: &str, port: u16) -> String {
    if port == 22 {
        host.to_string()
    } else {
        format!("[{host}]:{port}")
    }
}

/// Result of a successful verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The key is in known_hosts and matches.
    Verified,
    /// The host was unknown and its key was added (accept-new).
    Added,
    /// Not verified because checking is off.
    Skipped,
}

#[derive(Debug, Clone)]
pub struct Verification {
    /// What happened; the session only needs `log`/`warning`, tests assert on this.
    #[cfg_attr(not(test), allow(dead_code))]
    pub outcome: Outcome,
    /// Line for the session log.
    pub log: String,
    /// Set when the connection is allowed but not verified (policy `off`).
    pub warning: Option<String>,
}

/// Check `key` for `host:port` against the known_hosts file at `path`.
pub fn verify(
    session: &Session,
    path: &Path,
    policy: HostKeyPolicy,
    host: &str,
    port: u16,
    key: &PresentedKey,
    addr: &str,
) -> Result<Verification, NetdriftError> {
    let fail = |message: String| NetdriftError::HostKey {
        addr: addr.to_string(),
        message,
    };
    let entry = host_entry(host, port);
    let shown = path.display();
    let ty = key.type_name();
    let fp = &key.fingerprint;

    // A poisoned lock only means another session panicked; the file is still fine.
    let _guard = KNOWN_HOSTS_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    let mut known = session
        .known_hosts()
        .map_err(|e| fail(format!("libssh2 known_hosts unavailable: {e}")))?;
    let mut read_problem = None;
    let mut ignored_lines = 0;
    if path.exists() {
        match load(&mut known, path) {
            Ok(ignored) => ignored_lines = ignored,
            Err(e) => read_problem = Some(e),
        }
    }
    let note = if ignored_lines > 0 {
        format!(" ({ignored_lines} known_hosts line(s) libssh2 cannot parse were ignored)")
    } else {
        String::new()
    };
    if let Some(problem) = &read_problem {
        if policy != HostKeyPolicy::Off {
            return Err(fail(problem.clone()));
        }
    }

    let skipped = |why: &str| Verification {
        outcome: Outcome::Skipped,
        log: format!("host key NOT verified ({ty}, {fp}): host key checking is off"),
        warning: Some(format!(
            "host key checking is off: {why}; the {ty} key {fp} was not verified"
        )),
    };

    match known.check_port(host, port, &key.blob) {
        CheckResult::Match => Ok(Verification {
            outcome: Outcome::Verified,
            log: format!("host key verified ({ty}, {fp}){note}"),
            warning: None,
        }),
        CheckResult::Mismatch => Err(fail(format!(
            "the {ty} key presented by the device ({fp}) does NOT match the key stored for \
             {entry} in {shown}. This is what a man-in-the-middle attack looks like. If the \
             device was really re-installed or re-keyed (or now offers a different key type), \
             check the new fingerprint on the console, remove the old entry with \
             `ssh-keygen -R '{entry}' -f {shown}` and connect again."
        ))),
        CheckResult::NotFound => match policy {
            HostKeyPolicy::Strict => Err(fail(format!(
                "{entry} is not in {shown} and host_key_checking is \"strict\". The device \
                 presented a {ty} key with fingerprint {fp}. Compare it with the device \
                 (`show crypto key mypubkey rsa` / `show management ssh hostkey`), then add it \
                 with `ssh-keyscan -p {port} {host} >> {shown}`, or connect once with \
                 --host-key-checking accept-new."
            ))),
            HostKeyPolicy::AcceptNew => {
                append_entry(path, &entry, key).map_err(fail)?;
                Ok(Verification {
                    outcome: Outcome::Added,
                    log: format!("host key added to {shown} ({ty}, {fp}) [accept-new]"),
                    warning: None,
                })
            }
            HostKeyPolicy::Off => Ok(skipped(&format!("{entry} is not in {shown}"))),
        },
        CheckResult::Failure => match policy {
            HostKeyPolicy::Off => Ok(skipped("libssh2 could not check the key")),
            _ => Err(fail(format!(
                "libssh2 could not check the {ty} key {fp} against {shown}"
            ))),
        },
    }
}

/// Load known_hosts with libssh2's `read_file`. If libssh2 rejects the file
/// (it stops at the first line it cannot parse, e.g. `@cert-authority` or a
/// security-key type), fall back to loading it line by line and skip only the
/// lines it does not understand. Returns how many lines were skipped.
fn load(known: &mut KnownHosts, path: &Path) -> Result<usize, String> {
    if known.read_file(path, KnownHostFileKind::OpenSSH).is_ok() {
        return Ok(0);
    }
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("could not read {}: {e}", path.display()))?;
    let mut skipped = 0;
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if known.read_str(line, KnownHostFileKind::OpenSSH).is_err() {
            skipped += 1;
        }
    }
    Ok(skipped)
}

/// Append one OpenSSH known_hosts line (creating the file and folder if needed).
///
/// The entry is appended instead of rewriting the whole file with libssh2's
/// `write_file`, which would drop lines libssh2 does not understand (comments,
/// `@cert-authority` markers, security-key types) from the user's known_hosts.
fn append_entry(path: &Path, entry: &str, key: &PresentedKey) -> Result<(), String> {
    let ty = key_type_name(key.kind)
        .ok_or_else(|| "cannot store a host key of unknown type".to_string())?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("could not create {}: {e}", parent.display()))?;
        }
    }
    let needs_newline = std::fs::read(path)
        .map(|bytes| !bytes.is_empty() && !bytes.ends_with(b"\n"))
        .unwrap_or(false);
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| format!("could not open {} for writing: {e}", path.display()))?;
    let line = format!(
        "{}{entry} {ty} {}\n",
        if needs_newline { "\n" } else { "" },
        STANDARD.encode(&key.blob)
    );
    file.write_all(line.as_bytes())
        .and_then(|_| file.flush())
        .map_err(|e| format!("could not write {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A syntactically valid ssh-ed25519 key blob built from a seed byte.
    fn ed25519_key(seed: u8) -> PresentedKey {
        let mut blob = Vec::new();
        let name = b"ssh-ed25519";
        blob.extend_from_slice(&(name.len() as u32).to_be_bytes());
        blob.extend_from_slice(name);
        blob.extend_from_slice(&32u32.to_be_bytes());
        blob.extend((0..32u8).map(|i| i.wrapping_mul(7).wrapping_add(seed)));
        PresentedKey {
            blob,
            kind: HostKeyType::Ed25519,
            fingerprint: format!("SHA256:test-fingerprint-{seed}"),
        }
    }

    fn check(
        path: &Path,
        policy: HostKeyPolicy,
        port: u16,
        key: &PresentedKey,
    ) -> Result<Verification, NetdriftError> {
        let session = Session::new().expect("libssh2 session");
        verify(
            &session,
            path,
            policy,
            "10.0.0.1",
            port,
            key,
            "10.0.0.1:test",
        )
    }

    #[test]
    fn strict_refuses_unknown_hosts_and_shows_fingerprint() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("known_hosts");
        let err = check(&path, HostKeyPolicy::Strict, 22, &ed25519_key(1)).unwrap_err();
        let text = err.to_string();
        assert!(matches!(err, NetdriftError::HostKey { .. }));
        assert!(text.contains("SHA256:test-fingerprint-1"), "{text}");
        assert!(text.contains("accept-new"), "{text}");
        assert!(!path.exists(), "strict must not create the file");
    }

    #[test]
    fn accept_new_adds_then_strict_verifies() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("sub/known_hosts");
        let key = ed25519_key(2);

        let added = check(&path, HostKeyPolicy::AcceptNew, 2222, &key).expect("accept-new");
        assert_eq!(added.outcome, Outcome::Added);
        let text = std::fs::read_to_string(&path).expect("file written");
        assert!(text.starts_with("[10.0.0.1]:2222 ssh-ed25519 "), "{text}");

        let again = check(&path, HostKeyPolicy::Strict, 2222, &key).expect("now known");
        assert_eq!(again.outcome, Outcome::Verified);
        assert!(again
            .log
            .contains("host key verified (ssh-ed25519, SHA256:"));

        // Same host on port 22 is a different known_hosts entry.
        assert!(check(&path, HostKeyPolicy::Strict, 22, &key).is_err());
    }

    #[test]
    fn port_22_entries_have_no_brackets_and_existing_lines_are_kept() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("known_hosts");
        std::fs::write(
            &path,
            "# my comment\n@cert-authority *.corp ssh-ed25519 AAAA",
        )
        .expect("seed");
        check(&path, HostKeyPolicy::AcceptNew, 22, &ed25519_key(3)).expect("added");
        let text = std::fs::read_to_string(&path).expect("read");
        assert!(text.starts_with("# my comment\n@cert-authority"), "{text}");
        assert!(text.contains("\n10.0.0.1 ssh-ed25519 "), "{text}");
    }

    #[test]
    fn changed_key_fails_under_every_policy() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("known_hosts");
        check(&path, HostKeyPolicy::AcceptNew, 2222, &ed25519_key(4)).expect("seed");
        for policy in [
            HostKeyPolicy::Strict,
            HostKeyPolicy::AcceptNew,
            HostKeyPolicy::Off,
        ] {
            let err = check(&path, policy, 2222, &ed25519_key(5))
                .unwrap_err()
                .to_string();
            assert!(err.contains("man-in-the-middle"), "{policy:?}: {err}");
            assert!(
                err.contains("SHA256:test-fingerprint-5"),
                "{policy:?}: {err}"
            );
        }
    }

    #[test]
    fn off_accepts_unknown_hosts_with_a_warning() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("known_hosts");
        let v = check(&path, HostKeyPolicy::Off, 22, &ed25519_key(6)).expect("off");
        assert_eq!(v.outcome, Outcome::Skipped);
        assert!(v
            .warning
            .as_deref()
            .is_some_and(|w| w.contains("not verified")));
        assert!(!path.exists(), "off must not write known_hosts");
    }

    #[test]
    fn parallel_accept_new_writes_one_line() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("known_hosts");
        let key = ed25519_key(7);
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| check(&path, HostKeyPolicy::AcceptNew, 830, &key).expect("ok"));
            }
        });
        let text = std::fs::read_to_string(&path).expect("read");
        assert_eq!(text.lines().count(), 1, "{text}");
    }

    #[test]
    fn fingerprint_is_openssh_style() {
        assert_eq!(
            fingerprint_from_hash(&[0u8; 32]),
            "SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
        );
    }
}
