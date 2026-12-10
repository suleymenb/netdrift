//! Live SSH collection using libssh2 (`ssh2` crate).
//!
//! libssh2 is a blocking library with excellent compatibility with older
//! network gear, so every session runs on tokio's blocking thread pool via
//! [`tokio::task::spawn_blocking`]. Many devices are processed in parallel by
//! the engine; this module only handles one device at a time:
//!
//! 1. TCP connect, SSH handshake
//! 2. host key verification against known_hosts ([`crate::hostkey`])
//! 3. login: public key → password → keyboard-interactive (what the server offers)
//! 4. interactive shell: `enable` if the prompt ends in `>`, `terminal length 0`,
//!    `show running-config`, read until the prompt comes back

use std::fmt;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use regex::Regex;
use ssh2::{Channel, KeyboardInteractivePrompt, Prompt, Session};

use crate::error::NetdriftError;
use crate::hostkey::{self, HostKeyPolicy, PresentedKey};
use crate::inventory::{AuthSpec, Device};
use crate::phase::{Phase, PhaseHook};
use crate::secrets::{Resolver, SecretRef};
use crate::vendor::{self, clean_terminal, last_line, Step, Vendor};
#[cfg(test)]
use crate::vendor::{learn_hostname, prompt_for};

// ------------------------------------------------------------ credentials --

/// Login material, resolved from the secret references in the inventory.
/// Secrets are never logged; `Debug` redacts them.
pub struct Credentials {
    pub username: String,
    password: Option<String>,
    key_file: Option<PathBuf>,
    passphrase: Option<String>,
    enable_secret: Option<String>,
    /// Try keys from the SSH agent (enabled and an agent is reachable).
    agent: bool,
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let redact = |s: &Option<String>| if s.is_some() { "<redacted>" } else { "<none>" };
        f.debug_struct("Credentials")
            .field("username", &self.username)
            .field("password", &redact(&self.password))
            .field("key_file", &self.key_file)
            .field("passphrase", &redact(&self.passphrase))
            .field("enable_secret", &redact(&self.enable_secret))
            .field("agent", &self.agent)
            .finish()
    }
}

/// An SSH agent can be asked for keys (`SSH_AUTH_SOCK` on Unix, Pageant on Windows).
pub fn agent_available() -> bool {
    // verify: Windows (Pageant / OpenSSH agent pipe) not tested.
    cfg!(windows) || std::env::var_os("SSH_AUTH_SOCK").is_some_and(|s| !s.is_empty())
}

impl Credentials {
    /// Resolve what this login needs. `key_file` is the already resolved path
    /// of the key. Only what is actually needed must resolve: with a key file
    /// or an SSH agent the password is optional.
    pub fn resolve(
        spec: &AuthSpec,
        resolver: &Resolver,
        key_file: Option<PathBuf>,
    ) -> Result<Self, NetdriftError> {
        let username = resolver.resolve(&spec.username)?.expose().to_string();
        if let Some(path) = &key_file {
            if !path.is_file() {
                return Err(NetdriftError::Read {
                    path: path.display().to_string(),
                    source: std::io::Error::new(ErrorKind::NotFound, "private key file not found"),
                });
            }
        }
        let agent = spec.agent && agent_available();
        let password = if key_file.is_some() || agent {
            resolver
                .resolve(&spec.password)
                .ok()
                .map(|s| s.expose().to_string())
        } else {
            Some(resolver.resolve(&spec.password)?.expose().to_string())
        };
        let resolve_opt = |r: &Option<SecretRef>| -> Result<Option<String>, NetdriftError> {
            r.as_ref()
                .map(|r| resolver.resolve(r).map(|s| s.expose().to_string()))
                .transpose()
        };
        Ok(Self {
            username,
            password,
            key_file,
            passphrase: resolve_opt(&spec.key_passphrase)?,
            enable_secret: resolve_opt(&spec.enable)?,
            agent,
        })
    }
}

/// One jump host on the way to a device, with its resolved login.
#[derive(Debug)]
pub struct Hop {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub creds: Credentials,
}

// ----------------------------------------------------------------- output --

/// What a successful collection returns.
#[derive(Debug, Clone, Default)]
pub struct FetchOutput {
    /// The configuration, cut out of the session output.
    pub config: String,
    /// Step-by-step session log for troubleshooting (never contains secrets).
    pub log: Vec<String>,
    /// Things the report should point out even though the fetch worked.
    pub warnings: Vec<String>,
}

/// A failed collection, with the session log and warnings gathered up to the
/// failure so the report can still show them.
#[derive(Debug)]
pub struct FetchFailure {
    pub error: NetdriftError,
    pub partial: FetchOutput,
}

impl From<NetdriftError> for Box<FetchFailure> {
    fn from(error: NetdriftError) -> Self {
        Box::new(FetchFailure {
            error,
            partial: FetchOutput::default(),
        })
    }
}

pub type FetchResult = Result<FetchOutput, Box<FetchFailure>>;

/// Connection options that are not credentials.
#[derive(Debug, Clone)]
pub struct SshOptions {
    pub timeout: Duration,
    pub known_hosts: PathBuf,
    pub host_key_checking: HostKeyPolicy,
    /// Progress callback (dashboard only; a no-op by default).
    pub phase: PhaseHook,
}

/// Connect (through `hops`, outermost first, if any), log in, enter
/// privileged mode if needed, disable paging, run `show running-config` and
/// return the config.
pub async fn fetch_running_config(
    device: &Device,
    vendor: &'static dyn Vendor,
    creds: Credentials,
    hops: Vec<Hop>,
    opts: SshOptions,
) -> FetchResult {
    let device_owned = device.clone();
    let timeout = opts.timeout;
    // Every hop gets the full timeout for its own handshake and login.
    let budget = timeout * (hops.len() as u32 + 1);
    let task = tokio::task::spawn_blocking(move || {
        let mut out = FetchOutput::default();
        match fetch_blocking(&device_owned, vendor, &creds, &hops, &opts, &mut out) {
            Ok(()) => Ok(out),
            Err(error) => Err(Box::new(FetchFailure {
                error,
                partial: out,
            })),
        }
    });
    // Safety net on top of libssh2's own timeouts.
    match tokio::time::timeout(budget + Duration::from_secs(5), task).await {
        Err(_) => Err(NetdriftError::Timeout {
            secs: budget.as_secs(),
            what: format!("{} to answer", device.address()),
        }
        .into()),
        Ok(Err(join_err)) => {
            Err(NetdriftError::Internal(format!("SSH worker failed: {join_err}")).into())
        }
        Ok(Ok(result)) => result,
    }
}

/// TCP connect, trying every resolved address.
fn connect_tcp(host: &str, port: u16, timeout: Duration) -> Result<TcpStream, NetdriftError> {
    let addr = crate::inventory::address(host, port);
    let targets = (host, port)
        .to_socket_addrs()
        .map_err(|e| NetdriftError::Connect {
            addr: addr.clone(),
            message: format!("cannot resolve host: {e}"),
        })?;
    let mut last_error = String::from("no address resolved");
    for target in targets {
        match TcpStream::connect_timeout(&target, timeout) {
            Ok(stream) => return Ok(stream),
            Err(e) => last_error = e.to_string(),
        }
    }
    Err(NetdriftError::Connect {
        addr,
        message: last_error,
    })
}

/// SSH handshake, host key check (against the real `host`/`port`, also when
/// the stream is a tunnel) and login.
#[allow(clippy::too_many_arguments)]
fn open_session(
    stream: TcpStream,
    host: &str,
    port: u16,
    creds: &Credentials,
    login: &str,
    opts: &SshOptions,
    label: &str,
    out: &mut FetchOutput,
) -> Result<Session, NetdriftError> {
    let addr = crate::inventory::address(host, port);
    let session_err = |message: String| NetdriftError::Session {
        addr: addr.clone(),
        message,
    };
    let mut session = Session::new().map_err(|e| session_err(e.to_string()))?;
    session.set_tcp_stream(stream);
    session.set_timeout(duration_ms(opts.timeout));
    session
        .handshake()
        .map_err(|e| session_err(format!("handshake failed: {e}")))?;
    out.log.push(format!(
        "{label}ssh handshake ok ({})",
        session.banner().unwrap_or("no banner").trim()
    ));
    // Host key, before any credential is sent.
    let key = PresentedKey::from_session(&session, &addr)?;
    let verification = hostkey::verify(
        &session,
        &opts.known_hosts,
        opts.host_key_checking,
        host,
        port,
        &key,
        &addr,
    )?;
    out.log.push(format!("{label}{}", verification.log));
    if let Some(warning) = verification.warning {
        out.log.push(format!("warning: {warning}"));
        out.warnings.push(warning);
    }
    let first = out.log.len();
    authenticate(&session, creds, login, &addr, &mut out.log)?;
    if !label.is_empty() {
        for line in &mut out.log[first..] {
            line.insert_str(0, label);
        }
    }
    Ok(session)
}

/// Everything for one device. Log lines and warnings are written to `out`
/// as they happen, so they survive a failure half-way.
fn fetch_blocking(
    device: &Device,
    vendor: &dyn Vendor,
    creds: &Credentials,
    hops: &[Hop],
    opts: &SshOptions,
    out: &mut FetchOutput,
) -> Result<(), NetdriftError> {
    let addr = device.address();
    let timeout = opts.timeout;
    let session_err = |message: String| NetdriftError::Session {
        addr: addr.clone(),
        message,
    };

    // 1. TCP: directly, or a tunnel through each jump host in turn.
    let stream = match hops.first() {
        None => {
            let s = connect_tcp(&device.host, device.port, timeout)?;
            out.log.push(format!("tcp connected to {addr}"));
            s
        }
        Some(first) => {
            let mut stream = connect_tcp(&first.host, first.port, timeout)?;
            for (i, hop) in hops.iter().enumerate() {
                let hop_addr = crate::inventory::address(&hop.host, hop.port);
                let label = format!("jump {}: ", hop.name);
                out.log.push(format!("{label}tcp connected to {hop_addr}"));
                let session = open_session(
                    stream,
                    &hop.host,
                    hop.port,
                    &hop.creds,
                    &hop.creds.username,
                    opts,
                    &label,
                    out,
                )?;
                let (next_host, next_port) = match hops.get(i + 1) {
                    Some(next) => (next.host.as_str(), next.port),
                    None => (device.host.as_str(), device.port),
                };
                let next_addr = crate::inventory::address(next_host, next_port);
                let channel = session
                    .channel_direct_tcpip(next_host, next_port, None)
                    .map_err(|e| NetdriftError::Connect {
                        addr: next_addr.clone(),
                        message: format!("jump host {} could not open a tunnel: {e}", hop.name),
                    })?;
                stream = bridge(session, channel).map_err(|e| NetdriftError::Connect {
                    addr: next_addr.clone(),
                    message: format!("local tunnel through {}: {e}", hop.name),
                })?;
                out.log.push(format!("{label}tunnel open to {next_addr}"));
            }
            stream
        }
    };

    // 2.-4. Handshake, host key, login (some platforms want a suffix on the
    // login name, e.g. MikroTik `+ct`).
    opts.phase.report(Phase::Authenticating);
    let login = vendor::login_name(vendor, &creds.username);
    let session = open_session(
        stream,
        &device.host,
        device.port,
        creds,
        &login,
        opts,
        "",
        out,
    )?;
    opts.phase.report(Phase::Fetching);

    // 5. Interactive shell (network OSes rarely support plain `exec`).
    let mut channel = session
        .channel_session()
        .map_err(|e| session_err(e.to_string()))?;
    channel
        .request_pty("vt100", None, Some((511, 24, 0, 0)))
        .map_err(|e| session_err(format!("pty request refused: {e}")))?;
    channel
        .shell()
        .map_err(|e| session_err(format!("shell refused: {e}")))?;

    // Short read timeout so we can watch the overall deadline.
    session.set_timeout(500);
    let deadline = Instant::now() + timeout;
    let plan = vendor.config_plan(device);
    let config = run_cli(
        &mut channel,
        vendor,
        &plan,
        creds.enable_secret.as_deref(),
        deadline,
        timeout.as_secs(),
        &addr,
        &mut out.log,
    )?;
    let _ = channel.close();
    out.log.push("session closed".into());
    out.config = config;
    Ok(())
}

// ----------------------------------------------------------- jump tunnels --

/// Bridge a `direct-tcpip` channel to a fresh loopback TCP connection and
/// return our end of it, which the next SSH session then runs over. A
/// background thread copies bytes both ways and owns the jump session; it
/// stops when either side closes.
fn bridge(session: Session, channel: Channel) -> std::io::Result<TcpStream> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let ours = TcpStream::connect(listener.local_addr()?)?;
    let (theirs, peer) = listener.accept()?;
    drop(listener);
    // Only our own socket may be on the other end.
    if peer != ours.local_addr()? {
        return Err(std::io::Error::new(
            ErrorKind::PermissionDenied,
            "unexpected local connection to the tunnel",
        ));
    }
    std::thread::Builder::new()
        .name("netdrift-jump".into())
        .spawn(move || pump(session, channel, theirs))?;
    Ok(ours)
}

fn pump(session: Session, mut channel: Channel, mut sock: TcpStream) {
    const MAX_PENDING: usize = 256 * 1024;
    session.set_blocking(false);
    if sock.set_nonblocking(true).is_err() {
        return;
    }
    let mut buf = [0u8; 32 * 1024];
    let mut up: Vec<u8> = Vec::new(); // socket → channel
    let mut down: Vec<u8> = Vec::new(); // channel → socket
    let mut sock_open = true;
    let would_block = |e: &std::io::Error| {
        matches!(
            e.kind(),
            ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
        )
    };
    loop {
        let mut moved = false;
        if sock_open && up.len() < MAX_PENDING {
            match sock.read(&mut buf) {
                Ok(0) => sock_open = false,
                Ok(n) => {
                    up.extend_from_slice(&buf[..n]);
                    moved = true;
                }
                Err(e) if would_block(&e) => {}
                Err(_) => break,
            }
        }
        if !up.is_empty() {
            match channel.write(&up) {
                Ok(n) => {
                    up.drain(..n);
                    moved = moved || n > 0;
                }
                Err(e) if would_block(&e) => {}
                Err(_) => break,
            }
        }
        if down.len() < MAX_PENDING {
            match channel.read(&mut buf) {
                Ok(0) => {}
                Ok(n) => {
                    down.extend_from_slice(&buf[..n]);
                    moved = true;
                }
                Err(e) if would_block(&e) => {}
                Err(_) => break,
            }
        }
        if !down.is_empty() {
            match sock.write(&down) {
                Ok(n) => {
                    down.drain(..n);
                    moved = moved || n > 0;
                }
                Err(e) if would_block(&e) => {}
                Err(_) => break,
            }
        }
        if !sock_open && up.is_empty() {
            break; // the device session is finished
        }
        if channel.eof() && down.is_empty() {
            break; // the far end closed
        }
        if !moved {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    let _ = channel.send_eof();
    let _ = channel.close();
}

fn duration_ms(d: Duration) -> u32 {
    u32::try_from(d.as_millis()).unwrap_or(u32::MAX)
}

// ------------------------------------------------------------------ login --

/// SSH user authentication methods netdrift can use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthMethod {
    PublicKey,
    /// Keys held by a running SSH agent.
    Agent,
    Password,
    KeyboardInteractive,
}

impl AuthMethod {
    pub fn name(self) -> &'static str {
        match self {
            AuthMethod::PublicKey => "publickey",
            AuthMethod::Agent => "publickey (agent)",
            AuthMethod::Password => "password",
            AuthMethod::KeyboardInteractive => "keyboard-interactive",
        }
    }
}

/// Which methods to try, in order, given what the server offers
/// (`session.auth_methods()`, comma separated) and what we have: key file,
/// then SSH agent keys, then password, then keyboard-interactive.
pub fn plan_auth(
    offered: &str,
    has_key: bool,
    has_agent: bool,
    has_password: bool,
) -> Vec<AuthMethod> {
    let offers = |m: &str| offered.split(',').any(|o| o.trim() == m);
    let mut plan = Vec::new();
    if has_key && offers("publickey") {
        plan.push(AuthMethod::PublicKey);
    }
    if has_agent && offers("publickey") {
        plan.push(AuthMethod::Agent);
    }
    if has_password && offers("password") {
        plan.push(AuthMethod::Password);
    }
    if has_password && offers("keyboard-interactive") {
        plan.push(AuthMethod::KeyboardInteractive);
    }
    plan
}

/// Answers keyboard-interactive prompts: hidden prompts get the password,
/// visible "username" prompts get the username.
struct PasswordPrompter<'a> {
    username: &'a str,
    password: &'a str,
}

impl KeyboardInteractivePrompt for PasswordPrompter<'_> {
    fn prompt<'b>(
        &mut self,
        _username: &str,
        _instructions: &str,
        prompts: &[Prompt<'b>],
    ) -> Vec<String> {
        prompts
            .iter()
            .map(|p| {
                if !p.echo {
                    self.password.to_string()
                } else if p.text.to_lowercase().contains("user")
                    || p.text.to_lowercase().contains("login")
                {
                    self.username.to_string()
                } else {
                    String::new()
                }
            })
            .collect()
    }
}

/// Offer each key the SSH agent holds until one is accepted.
fn agent_login(session: &Session, user: &str, log: &mut Vec<String>) -> Result<(), ssh2::Error> {
    let mut agent = session.agent()?;
    agent.connect()?;
    agent.list_identities()?;
    let identities = agent.identities()?;
    if identities.is_empty() {
        let _ = agent.disconnect();
        return Err(ssh2::Error::new(
            ssh2::ErrorCode::Session(-18),
            "the SSH agent holds no keys",
        ));
    }
    let mut last = None;
    for identity in &identities {
        match agent.userauth(user, identity) {
            Ok(()) if session.authenticated() => {
                log.push(format!("ssh agent key accepted: {}", identity.comment()));
                let _ = agent.disconnect();
                return Ok(());
            }
            Ok(()) => {}
            Err(e) => last = Some(e),
        }
    }
    let _ = agent.disconnect();
    Err(last.unwrap_or_else(|| {
        ssh2::Error::new(ssh2::ErrorCode::Session(-18), "no agent key was accepted")
    }))
}

fn authenticate(
    session: &Session,
    creds: &Credentials,
    user: &str,
    addr: &str,
    log: &mut Vec<String>,
) -> Result<(), NetdriftError> {
    let auth_err = |message: String| NetdriftError::Auth {
        addr: addr.to_string(),
        user: user.to_string(),
        message,
    };
    let offered = match session.auth_methods(user) {
        Ok(methods) => methods.to_string(),
        // Some servers accept the "none" method; then we are already in.
        Err(_) if session.authenticated() => {
            log.push(format!(
                "authenticated as {user} (no authentication required)"
            ));
            return Ok(());
        }
        Err(e) => return Err(auth_err(format!("could not list login methods: {e}"))),
    };
    log.push(format!("server offers login methods: {offered}"));

    let plan = plan_auth(
        &offered,
        creds.key_file.is_some(),
        creds.agent,
        creds.password.is_some(),
    );
    if plan.is_empty() {
        return Err(auth_err(format!(
            "no usable login method: server offers [{offered}], configured: key_file {}, ssh agent {}, password {}",
            if creds.key_file.is_some() { "set" } else { "not set" },
            if creds.agent { "available" } else { "not used" },
            if creds.password.is_some() { "set" } else { "not set" },
        )));
    }

    let mut tried = Vec::new();
    for method in plan {
        let result = match method {
            AuthMethod::PublicKey => match &creds.key_file {
                Some(key) => {
                    session.userauth_pubkey_file(user, None, key, creds.passphrase.as_deref())
                }
                None => continue,
            },
            AuthMethod::Agent => agent_login(session, user, log),
            AuthMethod::Password => match &creds.password {
                Some(pw) => session.userauth_password(user, pw),
                None => continue,
            },
            AuthMethod::KeyboardInteractive => match &creds.password {
                Some(pw) => session.userauth_keyboard_interactive(
                    user,
                    &mut PasswordPrompter {
                        username: user,
                        password: pw,
                    },
                ),
                None => continue,
            },
        };
        match result {
            Ok(()) if session.authenticated() => {
                log.push(format!("authenticated as {user} via {}", method.name()));
                return Ok(());
            }
            Ok(()) => tried.push(format!("{} (not accepted)", method.name())),
            Err(e) => tried.push(format!("{} ({})", method.name(), e.message())),
        }
        log.push(format!("login via {} failed", method.name()));
    }
    Err(auth_err(format!(
        "server offers [{offered}], tried: {}",
        tried.join(", ")
    )))
}

// -------------------------------------------------------- interactive CLI --

/// The few things the CLI dialog needs from an SSH channel. Implemented for
/// [`ssh2::Channel`]; tests use a scripted fake device.
pub trait Shell {
    /// Read available output. `TimedOut`/`WouldBlock` mean "nothing yet".
    fn read_some(&mut self, buf: &mut [u8]) -> std::io::Result<usize>;
    /// Send bytes to the device.
    fn send_bytes(&mut self, data: &[u8]) -> std::io::Result<()>;
    /// True once the device closed the session.
    fn at_eof(&self) -> bool;
}

impl Shell for Channel {
    fn read_some(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.read(buf)
    }
    fn send_bytes(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.write_all(data)?;
        self.flush()
    }
    fn at_eof(&self) -> bool {
        self.eof()
    }
}

/// A command/response conversation with a device CLI.
struct Dialog<'a, S: Shell> {
    shell: &'a mut S,
    vendor: &'a dyn Vendor,
    deadline: Instant,
    secs: u64,
    addr: &'a str,
}

impl<S: Shell> Dialog<'_, S> {
    fn error(&self, message: String) -> NetdriftError {
        NetdriftError::Session {
            addr: self.addr.to_string(),
            message,
        }
    }

    fn send(&mut self, command: &str) -> Result<(), NetdriftError> {
        self.shell
            .send_bytes(format!("{command}\n").as_bytes())
            .map_err(|e| self.error(format!("could not send '{command}': {e}")))
    }

    /// Send a secret; error messages never include it.
    fn send_secret(&mut self, secret: &str) -> Result<(), NetdriftError> {
        self.shell
            .send_bytes(format!("{secret}\n").as_bytes())
            .map_err(|e| self.error(format!("could not send the enable secret: {e}")))
    }

    /// Read until one of `patterns` matches the end of the output. Returns the
    /// index of the pattern that matched and everything read. Answers
    /// `--More--` pagers with a space if paging could not be disabled.
    fn read_until(
        &mut self,
        patterns: &[&Regex],
        what: &str,
    ) -> Result<(usize, String), NetdriftError> {
        let mut output = String::new();
        let mut buf = [0u8; 16 * 1024];
        // Only pager markers received after our last answer count, so the
        // erase codes a device sends after a marker never trigger a 2nd space.
        let mut answered_upto = 0;
        loop {
            if Instant::now() >= self.deadline {
                return Err(NetdriftError::Timeout {
                    secs: self.secs,
                    what: format!("the prompt after '{what}'"),
                });
            }
            match self.shell.read_some(&mut buf) {
                Ok(0) => {
                    if self.shell.at_eof() {
                        return Err(self.error(format!(
                            "device closed the session while waiting for '{what}'"
                        )));
                    }
                }
                Ok(n) => {
                    output.push_str(&String::from_utf8_lossy(&buf[..n]));
                    let tail_start = output.len().saturating_sub(256);
                    let tail_start = (tail_start..output.len())
                        .find(|i| output.is_char_boundary(*i))
                        .unwrap_or(0);
                    let tail = clean_terminal(&output[tail_start..]);
                    if let Some(index) = patterns.iter().position(|p| p.is_match(&tail)) {
                        return Ok((index, output));
                    }
                    let fresh_start = tail_start.max(answered_upto);
                    let fresh = clean_terminal(&output[fresh_start..]);
                    let waiting = self
                        .vendor
                        .pager()
                        .find_iter(&fresh)
                        .last()
                        .is_some_and(|m| fresh[m.end()..].trim().is_empty());
                    if waiting {
                        self.shell
                            .send_bytes(b" ")
                            .map_err(|e| self.error(format!("could not answer pager: {e}")))?;
                        answered_upto = output.len();
                    }
                }
                Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => {}
                Err(e) => {
                    return Err(self.error(format!("read failed while waiting for '{what}': {e}")))
                }
            }
        }
    }
}

/// Drive the device CLI: answer login quirks, learn the prompt, enter
/// privileged mode where the platform has one, disable paging, run the
/// collection `plan` and return the configuration.
#[allow(clippy::too_many_arguments)]
pub fn run_cli<S: Shell>(
    shell: &mut S,
    vendor: &dyn Vendor,
    plan: &[Step],
    enable_secret: Option<&str>,
    deadline: Instant,
    secs: u64,
    addr: &str,
    log: &mut Vec<String>,
) -> Result<String, NetdriftError> {
    let mut dialog = Dialog {
        shell,
        vendor,
        deadline,
        secs,
        addr,
    };

    // 1. First prompt, answering things like "Press any key to continue".
    let mut patterns: Vec<&Regex> = vec![vendor.prompt()];
    if let Some((quirk, _)) = vendor.login_quirk() {
        patterns.push(quirk);
    }
    let mut greeting = String::new();
    for attempt in 0..4 {
        let (matched, out) = dialog.read_until(&patterns, "the first prompt")?;
        // Only what follows the last login screen holds the prompt.
        greeting = out;
        match vendor.login_quirk() {
            Some((_, answer)) if matched == 1 && attempt < 3 => {
                dialog
                    .shell
                    .send_bytes(answer.as_bytes())
                    .map_err(|e| dialog.error(format!("could not answer the login screen: {e}")))?;
                log.push("login screen answered (press any key)".into());
            }
            _ => break,
        }
    }

    // 2. Exact prompt for this host; it keeps matching across mode changes.
    let prompt = vendor
        .prompt_from_greeting(&greeting)
        .unwrap_or_else(|| vendor.prompt().clone());
    log.push(format!("prompt detected: {}", last_line(&greeting)));

    // 3. Privileged mode, only on platforms that have `enable`.
    if !vendor.needs_enable() {
        log.push("privileged mode: not applicable on this platform".into());
    } else if prompt_mode(&greeting) == Some('>') {
        enter_enable(&mut dialog, &prompt, enable_secret)?;
        log.push("privileged mode: yes (entered via enable)".into());
    } else {
        log.push("privileged mode: yes".into());
    }

    // 4. Paging off etc.
    for cmd in vendor.setup_commands() {
        dialog.send(cmd)?;
        dialog.read_until(&[&prompt], cmd)?;
        log.push(format!("sent: {cmd}"));
    }

    // 5. Collect.
    let mut parts: Vec<String> = Vec::new();
    let labelled = plan
        .iter()
        .any(|s| matches!(s, Step::Collect { label: Some(_), .. }));
    for step in plan {
        let command = step.command();
        dialog.send(command)?;
        let (_, output) = dialog.read_until(&[&prompt], command)?;
        match step {
            Step::Run(_) => log.push(format!("sent: {command}")),
            Step::Collect { label, .. } => {
                log.push(format!("sent: {command} ({} bytes received)", output.len()));
                let config = vendor.extract_config(&output, command);
                if labelled {
                    let name = label.as_deref().unwrap_or(command);
                    parts.push(format!(
                        "{} ---- netdrift: {name} ----\n{config}",
                        vendor.comment_prefix()
                    ));
                } else {
                    parts.push(config);
                }
            }
        }
    }

    // Leave politely; failures here do not matter any more.
    let _ = dialog.send("exit");

    let config = parts.concat();
    if config.trim().is_empty() {
        let commands: Vec<&str> = plan.iter().map(Step::command).collect();
        return Err(dialog.error(format!(
            "'{}' returned no configuration",
            commands.join("; ")
        )));
    }
    Ok(config)
}

/// `>` (user EXEC) → `#` (privileged EXEC).
fn enter_enable<S: Shell>(
    dialog: &mut Dialog<'_, S>,
    prompt: &Regex,
    secret: Option<&str>,
) -> Result<(), NetdriftError> {
    let vendor = dialog.vendor;
    let command = vendor.enable_command();
    let password_prompt = vendor.password_prompt();
    dialog.send(command)?;
    let (matched, mut output) = dialog.read_until(&[prompt, password_prompt], command)?;

    if matched == 1 {
        let Some(secret) = secret else {
            // Abort the secret prompt so the session is left in a clean state.
            let _ = dialog.shell.send_bytes(b"\x03");
            return Err(dialog.error(
                "the device asks for an enable secret, but no enable_env is set for this \
                 device. Add `enable_env = \"NETDRIFT_ENABLE\"` to the device in the inventory \
                 and export the secret in that variable."
                    .into(),
            ));
        };
        dialog.send_secret(secret)?;
        let (again, after) = dialog.read_until(&[prompt, password_prompt], "the enable secret")?;
        if again == 1 {
            let _ = dialog.shell.send_bytes(b"\x03");
            return Err(dialog.error(
                "enable failed (wrong secret?): the device asked for the secret again".into(),
            ));
        }
        output = after;
    }

    if prompt_mode(&output) == Some('#') {
        Ok(())
    } else if secret.is_some() {
        Err(dialog.error(format!(
            "enable failed (wrong secret?): prompt is still '{}'",
            last_line(&output)
        )))
    } else {
        Err(dialog.error(format!(
            "enable failed: the device refused '{command}' (prompt is still '{}'); set enable_env \
             if it needs a secret",
            last_line(&output)
        )))
    }
}

/// `#` or `>` at the end of the last line.
fn prompt_mode(output: &str) -> Option<char> {
    last_line(output)
        .chars()
        .last()
        .filter(|c| matches!(c, '#' | '>'))
}

/// Resolve a path from the inventory: `~` is the home directory, relative
/// paths are relative to `base` (the inventory's folder).
pub fn expand_path(raw: &str, base: Option<&Path>) -> PathBuf {
    let home = || {
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
    };
    if raw == "~" {
        if let Some(h) = home() {
            return h;
        }
    }
    if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        if let Some(h) = home() {
            return h.join(rest);
        }
    }
    let path = PathBuf::from(raw);
    if path.is_absolute() {
        return path;
    }
    match base {
        Some(dir) => dir.join(path),
        None => std::env::current_dir()
            .map(|cwd| cwd.join(&path))
            .unwrap_or(path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vendor;
    use std::collections::VecDeque;

    #[test]
    fn hostname_is_learned_from_prompt() {
        assert_eq!(learn_hostname("banner\r\n\r\ncore-rtr-01#"), "core-rtr-01");
        assert_eq!(learn_hostname("sw1(config)#"), "sw1");
        assert_eq!(learn_hostname("edge>"), "edge");
    }

    #[test]
    fn host_prompt_ignores_other_hash_lines() {
        let re = prompt_for("r1").unwrap();
        assert!(re.is_match("end\nr1#"));
        assert!(re.is_match("enable\nr1>"));
        assert!(!re.is_match("banner motd #"));
        assert!(!re.is_match("x\nr2#"));
    }

    // ---- login order ----

    #[test]
    fn login_order_follows_offer_and_configuration() {
        use AuthMethod::*;
        assert_eq!(
            plan_auth("publickey,password,keyboard-interactive", true, true, true),
            vec![PublicKey, Agent, Password, KeyboardInteractive]
        );
        assert_eq!(
            plan_auth("publickey,keyboard-interactive", false, false, true),
            vec![KeyboardInteractive]
        );
        assert_eq!(
            plan_auth("keyboard-interactive", true, true, true),
            vec![KeyboardInteractive]
        );
        assert_eq!(plan_auth("publickey", true, false, false), vec![PublicKey]);
        assert_eq!(
            plan_auth("publickey,password", false, true, true),
            vec![Agent, Password]
        );
        assert_eq!(
            plan_auth("password", true, true, false),
            Vec::<AuthMethod>::new()
        );
        assert_eq!(
            plan_auth(" password , publickey ", true, false, true),
            vec![PublicKey, Password]
        );
    }

    #[test]
    fn keyboard_interactive_answers_hidden_prompts_with_password() {
        let mut p = PasswordPrompter {
            username: "netops",
            password: "pw",
        };
        let prompts = [
            Prompt {
                text: "Username: ".into(),
                echo: true,
            },
            Prompt {
                text: "Password: ".into(),
                echo: false,
            },
        ];
        assert_eq!(p.prompt("netops", "", &prompts), vec!["netops", "pw"]);
    }

    #[test]
    fn credentials_only_require_what_is_needed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let key = dir.path().join("id_test");
        std::fs::write(&key, "dummy").expect("key");
        std::env::set_var("ND_TEST_CRED_USER", "netops");
        let mut device: Device = toml::from_str(
            r#"name = "x"
               host = "h"
               vendor = "cisco_ios"
               golden = "g"
               username_env = "ND_TEST_CRED_USER"
               password_env = "ND_TEST_CRED_PASS_UNSET""#,
        )
        .expect("device");
        let settings = crate::inventory::Settings {
            ssh_agent: false,
            ..Default::default()
        };
        let resolver = Resolver::new(None);
        let creds_for = |d: &Device, key: Option<PathBuf>| {
            Credentials::resolve(&d.auth(&settings).expect("spec"), &resolver, key)
        };
        // No key: the password is required.
        let err = creds_for(&device, None).unwrap_err().to_string();
        assert!(err.contains("ND_TEST_CRED_PASS_UNSET"), "{err}");
        // With a key: the password is optional.
        let creds = creds_for(&device, Some(key.clone())).expect("key only");
        assert!(creds.password.is_none());
        // An enable_env that is set in the inventory must exist.
        device.enable_env = Some("ND_TEST_CRED_ENABLE_UNSET".into());
        let err = creds_for(&device, Some(key.clone()))
            .unwrap_err()
            .to_string();
        assert!(err.contains("ND_TEST_CRED_ENABLE_UNSET"), "{err}");
        // With the agent on (and one running), the password is optional too.
        device.enable_env = None;
        let agent_settings = crate::inventory::Settings::default();
        let spec = device.auth(&agent_settings).expect("spec");
        let result = Credentials::resolve(&spec, &resolver, None);
        if agent_available() {
            let creds = result.expect("agent makes the password optional");
            assert!(creds.agent && creds.password.is_none());
        } else {
            assert!(result.is_err());
        }
    }

    #[test]
    fn debug_output_redacts_secrets() {
        let creds = Credentials {
            username: "netops".into(),
            password: Some("hunter2".into()),
            key_file: None,
            passphrase: Some("pp".into()),
            enable_secret: Some("en".into()),
            agent: false,
        };
        let text = format!("{creds:?}");
        assert!(!text.contains("hunter2") && !text.contains("\"pp\"") && !text.contains("\"en\""));
    }

    #[test]
    fn paths_expand_home_and_inventory_folder() {
        let base = Path::new("/inv");
        assert_eq!(
            expand_path("keys/id", Some(base)),
            PathBuf::from("/inv/keys/id")
        );
        assert_eq!(expand_path("/abs/id", Some(base)), PathBuf::from("/abs/id"));
        if let Some(home) = std::env::var_os("HOME") {
            assert_eq!(
                expand_path("~/.ssh/known_hosts", Some(base)),
                PathBuf::from(home).join(".ssh/known_hosts")
            );
        }
    }

    // ---- scripted device for the CLI dialog ----

    /// A fake device: each line we send is compared with the next expected
    /// line and answered with its scripted response.
    struct Scripted {
        pending: VecDeque<u8>,
        script: VecDeque<(&'static str, &'static str)>,
        sent: Vec<String>,
        partial: String,
    }

    impl Scripted {
        fn new(greeting: &str, script: &[(&'static str, &'static str)]) -> Self {
            Self {
                pending: greeting.bytes().collect(),
                script: script.iter().copied().collect(),
                sent: Vec::new(),
                partial: String::new(),
            }
        }
    }

    impl Shell for Scripted {
        fn read_some(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.pending.is_empty() {
                std::thread::sleep(Duration::from_millis(1));
                return Err(ErrorKind::WouldBlock.into());
            }
            let n = buf.len().min(self.pending.len());
            for (slot, byte) in buf.iter_mut().zip(self.pending.drain(..n)) {
                *slot = byte;
            }
            Ok(n)
        }
        fn send_bytes(&mut self, data: &[u8]) -> std::io::Result<()> {
            self.partial.push_str(&String::from_utf8_lossy(data));
            while let Some(pos) = self.partial.find('\n') {
                let line: String = self.partial.drain(..=pos).collect();
                let line = line.trim_end().to_string();
                if let Some((expect, response)) = self.script.front().copied() {
                    if expect == line {
                        self.script.pop_front();
                        self.pending.extend(response.bytes());
                    }
                }
                self.sent.push(line);
            }
            Ok(())
        }
        fn at_eof(&self) -> bool {
            false
        }
    }

    const SHOW_RUN: (&str, &str) = (
        "show running-config",
        "show running-config\r\nBuilding configuration...\r\nhostname r1\r\nend\r\n\r\nr1#",
    );
    const TERM: (&str, &str) = ("terminal length 0", "terminal length 0\r\nr1#");

    fn drive(
        shell: &mut Scripted,
        secret: Option<&str>,
    ) -> (Result<String, NetdriftError>, Vec<String>) {
        drive_vendor(shell, "cisco_ios", secret)
    }

    fn drive_vendor(
        shell: &mut Scripted,
        id: &str,
        secret: Option<&str>,
    ) -> (Result<String, NetdriftError>, Vec<String>) {
        let mut log = Vec::new();
        let driver = vendor::lookup(id).expect("vendor");
        let plan = driver.config_plan(&Device::for_test("r1", id));
        let deadline = Instant::now() + Duration::from_secs(2);
        let result = run_cli(shell, driver, &plan, secret, deadline, 2, "r1:22", &mut log);
        (result, log)
    }

    #[test]
    fn aoss_press_any_key_is_answered() {
        let mut dev = Scripted::new(
            "\x1b[2J\x1b[1;1HHPE Aruba 2930F-48G\r\nPress any key to continue",
            &[
                ("", "\x1b[2J\x1b[24;1HHP-2930F# "),
                ("no page", "no page\r\nHP-2930F# "),
                (
                    "show running-config",
                    "show running-config\r\n\x1b[24;1H\r\nRunning configuration:\r\n\r\n; J9728A Configuration Editor; Created on release #WC.16.11.0012\r\nhostname \"HP-2930F\"\r\nvlan 1\r\n   name \"DEFAULT_VLAN\"\r\n   exit\r\n\r\nHP-2930F# ",
                ),
            ],
        );
        let (result, log) = drive_vendor(&mut dev, "aruba_aoss", None);
        let config = result.unwrap_or_else(|e| panic!("{e:?} log={log:?} sent={:?}", dev.sent));
        assert_eq!(dev.sent[0], "", "the login screen must be answered first");
        assert!(log.iter().any(|l| l.contains("press any key")));
        assert!(config.starts_with("Running configuration:"), "{config}");
        assert!(config.ends_with("   exit\n"), "{config}");
        assert!(!config.contains("HP-2930F#"));
    }

    #[test]
    fn mikrotik_login_name_gets_ct_suffix() {
        let mt = vendor::lookup("mikrotik_routeros").expect("vendor");
        assert_eq!(vendor::login_name(mt, "admin"), "admin+ct");
        assert_eq!(vendor::login_name(mt, "admin+ct"), "admin+ct");
        let ios = vendor::lookup("cisco_ios").expect("vendor");
        assert_eq!(vendor::login_name(ios, "admin"), "admin");
    }

    #[test]
    fn pager_is_answered_once_per_marker() {
        // Huawei: marker, then (after our space) ANSI erase codes and the rest.
        struct Pager {
            chunks: VecDeque<&'static str>,
            ready: VecDeque<&'static str>,
            pending: VecDeque<u8>,
            spaces: usize,
        }
        impl Shell for Pager {
            fn read_some(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.pending.is_empty() {
                    // Deliver the chunks after the space one read at a time.
                    match self.ready.pop_front() {
                        Some(chunk) => self.pending.extend(chunk.bytes()),
                        None => {
                            std::thread::sleep(Duration::from_millis(1));
                            return Err(ErrorKind::WouldBlock.into());
                        }
                    }
                }
                let n = buf.len().min(self.pending.len());
                for (slot, b) in buf.iter_mut().zip(self.pending.drain(..n)) {
                    *slot = b;
                }
                Ok(n)
            }
            fn send_bytes(&mut self, data: &[u8]) -> std::io::Result<()> {
                if data == b" " {
                    self.spaces += 1;
                    self.ready.extend(self.chunks.drain(..));
                }
                Ok(())
            }
            fn at_eof(&self) -> bool {
                false
            }
        }
        let mut shell = Pager {
            chunks: VecDeque::from([
                "\x1b[16D                \x1b[16D",
                "sysname HUAWEI\r\n#\r\nreturn\r\n<HUAWEI>",
            ]),
            ready: VecDeque::new(),
            pending: "display current-configuration\r\n#\r\n  ---- More ----"
                .bytes()
                .collect(),
            spaces: 0,
        };
        let vrp = vendor::lookup("huawei_vrp").expect("vendor");
        let prompt = vrp.prompt_from_greeting("<HUAWEI>").expect("prompt");
        let mut dialog = Dialog {
            shell: &mut shell,
            vendor: vrp,
            deadline: Instant::now() + Duration::from_secs(2),
            secs: 2,
            addr: "t",
        };
        let (_, out) = dialog.read_until(&[&prompt], "display").expect("prompt");
        assert_eq!(shell.spaces, 1);
        let cfg = vrp.extract_config(&out, "display current-configuration");
        assert_eq!(cfg, "#\nsysname HUAWEI\n#\nreturn\n");
    }

    #[test]
    fn enable_with_secret_reaches_privileged_mode() {
        let mut dev = Scripted::new(
            "\r\nAuthorized access only\r\n\r\nr1>",
            &[
                ("enable", "enable\r\nPassword: "),
                ("s3cret", "\r\nr1#"),
                TERM,
                SHOW_RUN,
                ("exit", ""),
            ],
        );
        let (result, log) = drive(&mut dev, Some("s3cret"));
        let config = result.expect("config");
        assert!(config.contains("hostname r1"));
        assert!(log
            .iter()
            .any(|l| l == "privileged mode: yes (entered via enable)"));
        assert!(
            !log.iter().any(|l| l.contains("s3cret")),
            "secret leaked into the log"
        );
        assert_eq!(dev.sent[..2], ["enable".to_string(), "s3cret".to_string()]);
    }

    #[test]
    fn already_privileged_skips_enable() {
        let mut dev = Scripted::new("r1#", &[TERM, SHOW_RUN, ("exit", "")]);
        let (result, log) = drive(&mut dev, Some("unused"));
        assert!(result.is_ok());
        assert!(!dev.sent.contains(&"enable".to_string()));
        assert!(log.iter().any(|l| l == "privileged mode: yes"));
    }

    #[test]
    fn enable_without_secret_works_when_device_needs_none() {
        let mut dev = Scripted::new("r1>", &[("enable", "enable\r\nr1#"), TERM, SHOW_RUN]);
        let (result, _) = drive(&mut dev, None);
        assert!(result.is_ok());
    }

    #[test]
    fn secret_prompt_without_enable_env_explains_what_to_set() {
        let mut dev = Scripted::new("r1>", &[("enable", "enable\r\nPassword: ")]);
        let err = drive(&mut dev, None).0.unwrap_err().to_string();
        assert!(err.contains("enable_env"), "{err}");
    }

    #[test]
    fn wrong_secret_is_reported() {
        let mut dev = Scripted::new(
            "r1>",
            &[
                ("enable", "enable\r\nPassword: "),
                ("nope", "\r\n% Access denied\r\n\r\nr1>"),
            ],
        );
        let err = drive(&mut dev, Some("nope")).0.unwrap_err().to_string();
        assert!(err.contains("enable failed (wrong secret?)"), "{err}");
        assert!(!err.contains("nope"), "secret leaked into the error");

        // IOS re-prompts for the secret instead of returning to `>`.
        let mut dev = Scripted::new(
            "r1>",
            &[
                ("enable", "enable\r\nPassword: "),
                ("nope", "\r\nPassword: "),
            ],
        );
        let err = drive(&mut dev, Some("nope")).0.unwrap_err().to_string();
        assert!(err.contains("enable failed (wrong secret?)"), "{err}");
    }
}
