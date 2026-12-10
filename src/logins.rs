//! Which credentials a device needs (its own and its jump hosts'), where
//! each comes from, and whether it resolves. Shared by `netdrift secrets`
//! and the dashboard. Only sources and states are reported, never values.

use serde::Serialize;

use crate::inventory::{AuthSpec, Device};
use crate::secrets::{CheckState, Resolver, SecretRef, SourceKind};
use crate::ssh::agent_available;
use crate::workspace::Workspace;

#[derive(Debug, Clone, Serialize)]
pub struct FieldStatus {
    /// `device` or `jump <name>`.
    pub owner: String,
    /// `username`, `password`, `key file`, `key passphrase`, `enable secret`, `ssh agent`.
    pub field: &'static str,
    /// The reference (`vault:secret/net#password`) or path, never the value.
    pub source: String,
    pub kind: Option<SourceKind>,
    /// Other login material makes this one unnecessary.
    pub optional: bool,
    #[serde(flatten)]
    pub state: CheckState,
}

impl FieldStatus {
    /// Needed but not available.
    pub fn is_problem(&self) -> bool {
        !self.optional && matches!(self.state, CheckState::Missing(_) | CheckState::Failed(_))
    }
}

fn check_ref(reference: &SecretRef, resolver: Option<&Resolver>) -> CheckState {
    let local = reference.kind().is_local();
    match resolver {
        Some(r) => match r.resolve(reference) {
            Ok(_) => CheckState::Resolved,
            Err(e) if local => CheckState::Missing(e.to_string()),
            Err(e) => CheckState::Failed(e.to_string()),
        },
        None if local => match reference {
            SecretRef::Env(name) if std::env::var_os(name).is_none_or(|v| v.is_empty()) => {
                CheckState::Missing(format!("{name} is not set"))
            }
            SecretRef::Env(_) | SecretRef::Literal(_) => CheckState::Resolved,
            // Files: existence only; permissions are checked on a full check.
            SecretRef::File(_) => CheckState::NotChecked,
            _ => CheckState::NotChecked,
        },
        None => CheckState::NotChecked,
    }
}

fn spec_fields(
    owner: &str,
    spec: &AuthSpec,
    key_path: Option<std::path::PathBuf>,
    resolver: Option<&Resolver>,
    out: &mut Vec<FieldStatus>,
) {
    let mut push = |field: &'static str, r: &SecretRef, optional: bool| {
        out.push(FieldStatus {
            owner: owner.to_string(),
            field,
            source: r.describe(),
            kind: Some(r.kind()),
            optional,
            state: check_ref(r, resolver),
        });
    };
    push("username", &spec.username, false);
    let agent = spec.agent && agent_available();
    push("password", &spec.password, key_path.is_some() || agent);
    if let Some(p) = &spec.key_passphrase {
        push("key passphrase", p, false);
    }
    if let Some(e) = &spec.enable {
        push("enable secret", e, false);
    }
    if let (Some(path), Some(raw)) = (key_path, spec.key_file.as_deref()) {
        out.push(FieldStatus {
            owner: owner.to_string(),
            field: "key file",
            source: raw.to_string(),
            kind: None,
            optional: false,
            state: if path.is_file() {
                CheckState::Resolved
            } else {
                CheckState::Missing(format!("{} not found", path.display()))
            },
        });
    }
    if spec.agent {
        out.push(FieldStatus {
            owner: owner.to_string(),
            field: "ssh agent",
            source: "SSH_AUTH_SOCK".into(),
            kind: None,
            optional: true,
            state: if agent {
                CheckState::Resolved
            } else {
                CheckState::Missing("no agent running".into())
            },
        });
    }
}

/// Every credential `device` needs, jump hosts first. With a resolver,
/// every reference is actually fetched (Vault, keychain, 1Password, ...);
/// without one, only environment variables are checked and the rest show
/// as "not checked".
pub fn check(ws: &Workspace, device: &Device, resolver: Option<&Resolver>) -> Vec<FieldStatus> {
    let settings = &ws.inventory.settings;
    let mut out = Vec::new();
    if let Ok(chain) = ws.inventory.jump_chain(device) {
        for jump in chain {
            if let Ok(spec) = jump.auth(settings) {
                let key = jump.key_file.as_deref().map(|k| ws.store.resolve_path(k));
                spec_fields(
                    &format!("jump {}", jump.name),
                    &spec,
                    key,
                    resolver,
                    &mut out,
                );
            }
        }
    }
    if let Ok(spec) = device.auth(settings) {
        let key = device.key_file.as_deref().map(|k| ws.store.resolve_path(k));
        spec_fields("device", &spec, key, resolver, &mut out);
    }
    out
}

/// The jump chain as text (`edge-bastion → dc-bastion`), empty when direct.
pub fn via(ws: &Workspace, device: &Device) -> String {
    ws.inventory
        .jump_chain(device)
        .map(|c| {
            c.iter()
                .map(|j| j.name.as_str())
                .collect::<Vec<_>>()
                .join(" → ")
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compliance::Compliance;
    use crate::inventory::Inventory;
    use crate::store::Store;

    fn ws(text: &str) -> Workspace {
        Workspace {
            store: Store::embedded(),
            inventory: Inventory::parse(text, "t").expect("inventory"),
            compliance: Compliance::parse("", "c").expect("rules"),
            inventory_label: "t".into(),
            compliance_label: "c".into(),
            source: None,
        }
    }

    #[test]
    fn statuses_cover_jump_hosts_and_never_values() {
        std::env::set_var("ND_LOGINS_USER", "netops");
        std::env::set_var("ND_LOGINS_PASS", "super-secret-value");
        let w = ws(r#"
            [settings]
            ssh_agent = false
            [[jump]]
            name = "bastion"
            host = "203.0.113.10"
            username = "jumper"
            password = "vault:secret/bastion#password"
            [[device]]
            name = "r1"
            host = "10.0.0.1"
            vendor = "cisco_ios"
            golden = "g"
            jump = "bastion"
            username_env = "ND_LOGINS_USER"
            password = "env:ND_LOGINS_PASS"
            enable_secret = "env:ND_LOGINS_ENABLE_UNSET"
        "#);
        let fields = check(&w, &w.inventory.devices[0], None);
        let get = |owner: &str, field: &str| {
            fields
                .iter()
                .find(|f| f.owner == owner && f.field == field)
                .cloned()
                .expect("field")
        };
        assert_eq!(
            get("jump bastion", "password").state,
            CheckState::NotChecked
        );
        assert_eq!(
            get("jump bastion", "password").source,
            "vault:secret/bastion#password"
        );
        assert_eq!(get("device", "password").state, CheckState::Resolved);
        assert!(get("device", "enable secret").is_problem());
        let json = serde_json::to_string(&fields).expect("json");
        assert!(!json.contains("super-secret-value"));
        assert_eq!(via(&w, &w.inventory.devices[0]), "bastion");
    }
}
