//! The one HTTPS client netdrift uses (Vault, NetBox/Nautobot, notifiers,
//! device APIs). Certificates are always verified against the Mozilla root
//! set, plus an optional extra CA file (PEM). There is no "insecure" switch.
//! Plain `http://` is accepted only for loopback addresses (local test
//! servers, a dev-mode Vault); everything else must be `https://`.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use rustls::{ClientConfig, RootCertStore};
use rustls_pki_types::pem::PemObject;
use rustls_pki_types::CertificateDer;

/// An HTTP agent with certificate checking on.
pub fn agent(timeout: Duration, ca_file: Option<&Path>) -> Result<ureq::Agent, String> {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    if let Some(path) = ca_file {
        let certs = CertificateDer::pem_file_iter(path)
            .map_err(|e| format!("could not read CA file {}: {e}", path.display()))?;
        let mut added = 0;
        for cert in certs {
            let cert = cert.map_err(|e| format!("bad certificate in {}: {e}", path.display()))?;
            roots
                .add(cert)
                .map_err(|e| format!("unusable certificate in {}: {e}", path.display()))?;
            added += 1;
        }
        if added == 0 {
            return Err(format!("no PEM certificates found in {}", path.display()));
        }
    }
    // ring, as used by ureq itself. (rustls now nudges towards aws-lc-rs for
    // post-quantum key exchange, which needs a C toolchain + CMake to build.)
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("TLS setup failed: {e}"))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(ureq::AgentBuilder::new()
        .timeout(timeout)
        .tls_config(Arc::new(config))
        .build())
}

/// `https://…`, or `http://` to a loopback address only.
pub fn check_url(url: &str) -> Result<(), String> {
    if url.starts_with("https://") {
        return Ok(());
    }
    if let Some(rest) = url.strip_prefix("http://") {
        let host = rest.split(['/', '?', '#']).next().unwrap_or("");
        let host = match host.rsplit_once(':') {
            Some((h, port)) if port.chars().all(|c| c.is_ascii_digit()) => h,
            _ => host,
        };
        let host = host.trim_start_matches('[').trim_end_matches(']');
        if matches!(host, "127.0.0.1" | "localhost" | "::1") {
            return Ok(());
        }
        return Err(format!(
            "{url}: plain http is only allowed to localhost; use https://"
        ));
    }
    Err(format!("{url}: expected an https:// URL"))
}

/// A short, secret-free description of a failed request.
pub fn describe(error: ureq::Error) -> String {
    match error {
        ureq::Error::Status(code, response) => {
            let reason = response.status_text().to_string();
            // The body helps (e.g. Vault's "permission denied"), but cap it.
            let body = response.into_string().unwrap_or_default();
            let body: String = body.chars().take(200).collect();
            format!("HTTP {code} {reason} {}", body.trim())
                .trim()
                .to_string()
        }
        ureq::Error::Transport(t) => t.to_string(),
    }
}

/// Join a base URL and a path without doubling slashes.
pub fn join(base: &str, path: &str) -> String {
    format!(
        "{}/{}",
        base.trim_end_matches('/'),
        path.trim_start_matches('/')
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_or_loopback_http_is_allowed() {
        assert!(check_url("https://vault.example.net:8200").is_ok());
        assert!(check_url("http://127.0.0.1:8200").is_ok());
        assert!(check_url("http://localhost/v1").is_ok());
        assert!(check_url("http://[::1]:9000/x").is_ok());
        assert!(check_url("http://vault.example.net").is_err());
        assert!(check_url("http://127.0.0.1.evil.net/").is_err());
        assert!(check_url("ftp://x").is_err());
    }

    #[test]
    fn missing_or_empty_ca_file_is_an_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(agent(Duration::from_secs(1), Some(&dir.path().join("none.pem"))).is_err());
        let empty = dir.path().join("empty.pem");
        std::fs::write(&empty, "").expect("write");
        assert!(agent(Duration::from_secs(1), Some(&empty)).is_err());
        assert!(agent(Duration::from_secs(1), None).is_ok());
    }

    #[test]
    fn join_handles_slashes() {
        assert_eq!(join("https://a/", "/v1/x"), "https://a/v1/x");
    }
}
