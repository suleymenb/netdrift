//! Live test against real OpenSSH servers on this machine (no Docker):
//! two jump hosts and a fake Cisco IOS device, each an unprivileged `sshd`
//! on a loopback port. Run with
//!
//!   cargo test ssh_lab -- --ignored --nocapture
//!
//! Needs `/usr/sbin/sshd`, `ssh-keygen` and (for the agent part) `ssh-agent`
//! + `ssh-add`. It is ignored by default because it starts processes.

use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::hostkey::HostKeyPolicy;
use crate::inventory::{AuthSpec, Device};
use crate::secrets::{Resolver, SecretRef};
use crate::ssh::{self, Credentials, Hop, SshOptions};

const CLI: &str = r#"#!/bin/sh
# A tiny Cisco-IOS-like shell for the lab sshd (ForceCommand).
printf 'lab-sw1#'
while IFS= read -r line; do
  line=$(printf '%s' "$line" | tr -d '\r')
  case "$line" in
    "show running-config")
      printf 'Building configuration...\n\nCurrent configuration : 120 bytes\n!\nhostname lab-sw1\n!\ninterface GigabitEthernet0/1\n description reached through two jump hosts\n!\nip ssh version 2\n!\nend\n'
      ;;
    exit) exit 0 ;;
  esac
  printf 'lab-sw1#'
done
"#;

struct Lab {
    dir: tempfile::TempDir,
    children: Vec<Child>,
}

impl Drop for Lab {
    fn drop(&mut self) {
        for c in &mut self.children {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .expect("free port")
}

fn run(cmd: &mut Command) {
    let out = cmd.output().expect("run helper");
    assert!(
        out.status.success(),
        "{cmd:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn keygen(path: &Path) {
    run(Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f"])
        .arg(path));
}

impl Lab {
    fn sshd(&mut self, name: &str, port: u16, device: bool) {
        let d = self.dir.path();
        let key = d.join(format!("host_{name}"));
        keygen(&key);
        let mut cfg = format!(
            "Port {port}\nListenAddress 127.0.0.1\nHostKey {}\nPidFile {}\n\
             AuthorizedKeysFile {}\nStrictModes no\nUsePAM no\n\
             PasswordAuthentication no\nKbdInteractiveAuthentication no\n\
             PubkeyAuthentication yes\nAllowTcpForwarding yes\nLogLevel DEBUG1\n",
            key.display(),
            d.join(format!("{name}.pid")).display(),
            d.join("authorized_keys").display(),
        );
        if device {
            cfg.push_str(&format!(
                "ForceCommand /bin/sh {}\n",
                d.join("cli.sh").display()
            ));
        }
        let cfg_path = d.join(format!("{name}.conf"));
        std::fs::write(&cfg_path, cfg).expect("write sshd config");
        let child = Command::new("/usr/sbin/sshd")
            .args(["-D", "-f"])
            .arg(&cfg_path)
            .arg("-E")
            .arg(d.join(format!("{name}.log")))
            .stdin(Stdio::null())
            .spawn()
            .expect("start sshd");
        self.children.push(child);
        let start = Instant::now();
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "sshd {name} did not start: {}",
                self.log(name)
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn log(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.path().join(format!("{name}.log"))).unwrap_or_default()
    }
}

fn creds(user: &str, key: Option<PathBuf>, agent: bool) -> Credentials {
    let spec = AuthSpec {
        username: SecretRef::Literal(user.into()),
        password: SecretRef::Env("NETDRIFT_LAB_UNSET_PASSWORD".into()),
        key_file: key.as_ref().map(|k| k.display().to_string()),
        key_passphrase: None,
        enable: None,
        agent,
    };
    Credentials::resolve(&spec, &Resolver::new(None), key).expect("credentials")
}

async fn fetch(
    device: &Device,
    user: &str,
    key: Option<PathBuf>,
    agent: bool,
    jumps: &[(&str, u16)],
    known_hosts: &Path,
    policy: HostKeyPolicy,
) -> Result<ssh::FetchOutput, String> {
    let hops = jumps
        .iter()
        .map(|(name, port)| Hop {
            name: name.to_string(),
            host: "127.0.0.1".into(),
            port: *port,
            creds: creds(user, key.clone(), agent),
        })
        .collect();
    let opts = SshOptions {
        timeout: Duration::from_secs(15),
        known_hosts: known_hosts.to_path_buf(),
        host_key_checking: policy,
        phase: Default::default(),
    };
    let vendor = crate::vendor::lookup("cisco_ios").map_err(|e| e.to_string())?;
    ssh::fetch_running_config(device, vendor, creds(user, key, agent), hops, opts)
        .await
        .map_err(|f| format!("{f:?}"))
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "starts local sshd processes; run with --ignored"]
async fn ssh_lab_jump_chain_against_local_openssh() {
    if !Path::new("/usr/sbin/sshd").exists() {
        eprintln!("SKIPPED: /usr/sbin/sshd not found");
        return;
    }
    let user = std::env::var("USER").expect("USER");
    let mut lab = Lab {
        dir: tempfile::tempdir().expect("tempdir"),
        children: Vec::new(),
    };
    let d = lab.dir.path().to_path_buf();
    std::fs::write(d.join("cli.sh"), CLI).expect("cli script");
    let client = d.join("client_key");
    keygen(&client);
    std::fs::copy(d.join("client_key.pub"), d.join("authorized_keys")).expect("authorized_keys");

    let (p1, p2, pd) = (free_port(), free_port(), free_port());
    lab.sshd("bastion1", p1, false);
    lab.sshd("bastion2", p2, false);
    lab.sshd("device", pd, true);

    let mut device = Device::for_test("lab-sw1", "cisco_ios");
    device.host = "127.0.0.1".into();
    device.port = pd;
    let known = d.join("known_hosts");
    let chain = [("bastion1", p1), ("bastion2", p2)];

    // 1. Strict with an empty known_hosts: refused at the FIRST jump host.
    let err = fetch(
        &device,
        &user,
        Some(client.clone()),
        false,
        &chain,
        &known,
        HostKeyPolicy::Strict,
    )
    .await
    .expect_err("strict must refuse unknown jump host");
    assert!(
        err.contains("bastion1"),
        "error should name the jump host: {err}"
    );
    println!("strict, unknown jump host -> refused: OK");

    // 2. accept-new: works through both jumps and records all three keys.
    let out = fetch(
        &device,
        &user,
        Some(client.clone()),
        false,
        &chain,
        &known,
        HostKeyPolicy::AcceptNew,
    )
    .await
    .expect("fetch through two jump hosts");
    assert!(out.config.contains("hostname lab-sw1"), "{}", out.config);
    assert!(out
        .config
        .contains("description reached through two jump hosts"));
    let hosts = std::fs::read_to_string(&known).expect("known_hosts");
    for port in [p1, p2, pd] {
        assert!(hosts.contains(&format!("[127.0.0.1]:{port}")), "{hosts}");
    }
    println!("accept-new through bastion1 -> bastion2 -> device: OK");

    // The tunnel really went through the jump hosts.
    assert!(
        lab.log("bastion1").contains(&format!("port {p2}")),
        "bastion1 did not forward to bastion2:\n{}",
        lab.log("bastion1")
    );
    assert!(
        lab.log("bastion2").contains(&format!("port {pd}")),
        "bastion2 did not forward to the device:\n{}",
        lab.log("bastion2")
    );
    println!("sshd logs show direct-tcpip forwarding on both jump hosts: OK");

    // 3. strict again: now everything is known.
    let out = fetch(
        &device,
        &user,
        Some(client.clone()),
        false,
        &chain,
        &known,
        HostKeyPolicy::Strict,
    )
    .await
    .expect("strict with known hosts");
    assert!(out.config.contains("hostname lab-sw1"));
    let log = out.log.join("\n");
    assert!(!log.contains("BEGIN OPENSSH PRIVATE KEY"));
    println!("strict with recorded keys: OK");

    // 4. A changed jump host key is refused even in accept-new mode.
    // bastion1's entry now carries bastion2's key (as after a re-install).
    let entry = |port: u16| {
        hosts
            .lines()
            .find(|l| l.starts_with(&format!("[127.0.0.1]:{port} ")))
            .expect("known_hosts entry")
            .to_string()
    };
    let key_of_p2 = entry(p2)
        .split_once(' ')
        .map(|(_, k)| k.to_string())
        .expect("key");
    let tampered = hosts.replace(&entry(p1), &format!("[127.0.0.1]:{p1} {key_of_p2}"));
    let bad_known = d.join("known_hosts_bad");
    std::fs::write(&bad_known, tampered).expect("write");
    let err = fetch(
        &device,
        &user,
        Some(client.clone()),
        false,
        &chain,
        &bad_known,
        HostKeyPolicy::AcceptNew,
    )
    .await
    .expect_err("changed key must fail");
    assert!(err.contains("bastion1"), "{err}");
    println!("changed jump host key -> refused: OK");

    // 5. ssh-agent only (no key file, no password), through the jumps.
    let sock = d.join("agent.sock");
    let agent = Command::new("ssh-agent")
        .arg("-D")
        .arg("-a")
        .arg(&sock)
        .stdout(Stdio::null())
        .spawn();
    let Ok(agent) = agent else {
        println!("ssh-agent not available: agent login NOT tested");
        return;
    };
    lab.children.push(agent);
    let start = Instant::now();
    while !sock.exists() && start.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(50));
    }
    run(Command::new("ssh-add")
        .env("SSH_AUTH_SOCK", &sock)
        .arg(&client));
    std::env::set_var("SSH_AUTH_SOCK", &sock);
    let out = fetch(
        &device,
        &user,
        None,
        true,
        &chain,
        &known,
        HostKeyPolicy::Strict,
    )
    .await
    .expect("agent login through jumps");
    assert!(out.config.contains("hostname lab-sw1"));
    assert!(
        out.log.join("\n").contains("agent"),
        "{}",
        out.log.join("\n")
    );
    println!("ssh-agent login through both jump hosts: OK");
}
