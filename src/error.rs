//! Typed errors for everything netdrift can run into.
//!
//! Library-style modules return [`NetdriftError`]; the CLI layer wraps them in
//! `anyhow` for friendly top-level reporting.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum NetdriftError {
    /// No inventory was given and there is none in the current folder.
    #[error(
        "no inventory.toml in this folder: pass --inventory <file>, or create one with \
         `netdrift inventory import netbox|nautobot|csv|ansible`"
    )]
    NoInventory,

    /// A file could not be read (missing permissions, broken path, ...).
    #[error("could not read {path}: {source}")]
    Read {
        path: String,
        #[source]
        source: std::io::Error,
    },

    /// A file could not be written.
    #[error("could not write {path}: {source}")]
    Write {
        path: String,
        #[source]
        source: std::io::Error,
    },

    /// A TOML file is syntactically or structurally invalid.
    #[error("invalid {file}: {message}")]
    Parse { file: String, message: String },

    /// The inventory parsed, but its content does not make sense.
    #[error("invalid inventory: {0}")]
    Inventory(String),

    /// A device asks for a vendor we have no driver for.
    #[error("unsupported vendor '{vendor}' (supported: {supported})")]
    UnknownVendor { vendor: String, supported: String },

    /// A regex in compliance.toml does not compile.
    #[error("invalid regex in {context}: {source}")]
    Regex {
        context: String,
        #[source]
        source: regex::Error,
    },

    /// A credential named by an environment variable is missing.
    #[error("environment variable {0} is not set")]
    MissingCredential(String),

    /// A secret reference (keychain, Vault, 1Password, file) could not be read.
    #[error("could not read secret {reference}: {message}")]
    Secret { reference: String, message: String },

    /// Something went wrong at a jump host on the way to the device.
    #[error("jump host '{name}': {source}")]
    Jump {
        name: String,
        #[source]
        source: Box<NetdriftError>,
    },

    /// TCP connect / DNS failure.
    #[error("connection to {addr} failed: {message}")]
    Connect { addr: String, message: String },

    /// The device rejected our credentials.
    #[error("SSH authentication failed for user '{user}' on {addr}: {message}")]
    Auth {
        addr: String,
        user: String,
        message: String,
    },

    /// Host key verification failed (unknown key in strict mode, changed key,
    /// or the known_hosts file could not be used).
    #[error("host key verification failed for {addr}: {message}")]
    HostKey { addr: String, message: String },

    /// Anything that goes wrong inside an established SSH session.
    #[error("SSH session error on {addr}: {message}")]
    Session { addr: String, message: String },

    /// The device did not answer in time.
    #[error("timed out after {secs}s waiting for {what}")]
    Timeout { secs: u64, what: String },

    /// Problem with a `--mock` transcript.
    #[error("mock transcript: {0}")]
    Mock(String),

    /// Bug or panic inside a worker task.
    #[error("internal error: {0}")]
    Internal(String),
}
