//! `--mock` mode: replay recorded SSH sessions instead of connecting.
//!
//! Each device has a transcript at `<mock_dir>/<device name>.txt` containing
//! exactly what a terminal would show: banner, prompt, the echoed commands,
//! pager markers, the configuration and the final prompt. The transcript is
//! cut at every command echo and served by a fake shell to the *same* CLI
//! dialog that drives real devices (login screen, prompt learning, enable,
//! paging, multi-part collection), so mock mode exercises the real code path.
//!
//! Optional directives at the top of a transcript (lines starting with `#!`):
//!
//! ```text
//! #! latency_ms = 420                      simulated round-trip time
//! #! error = Connection timed out          simulate an unreachable device
//! #! note = anything                       copied into the session log
//! #! escapes = on                          decode \e \r \b \xHH \\ in the body
//! ```

use std::collections::VecDeque;
use std::io::ErrorKind;
use std::time::{Duration, Instant};

use crate::error::NetdriftError;
use crate::inventory::Device;
use crate::phase::{Phase, PhaseHook};
use crate::ssh::{run_cli, FetchOutput, Shell};
use crate::store::Store;
use crate::vendor::{clean_terminal, Step, Vendor};

pub async fn fetch(
    store: &Store,
    mock_dir: &str,
    device: &Device,
    vendor: &'static dyn Vendor,
    phase: &PhaseHook,
    via: &[String],
) -> Result<FetchOutput, NetdriftError> {
    let rel = format!("{}/{}.txt", mock_dir.trim_end_matches('/'), device.name);
    let text = store.read(&rel)?.ok_or_else(|| {
        NetdriftError::Mock(format!(
            "no recorded session for '{}' (expected {})",
            device.name,
            store.display(&rel)
        ))
    })?;

    let mut latency_ms: u64 = 150;
    let mut error = None;
    let mut escapes = false;
    let mut log = vec![format!("[mock] replaying {}", store.display(&rel))];
    let mut body = String::new();
    for line in text.lines() {
        if let Some(directive) = line.strip_prefix("#!") {
            let (key, value) = directive.split_once('=').unwrap_or((directive, ""));
            match key.trim() {
                "latency_ms" => {
                    latency_ms = value.trim().parse().map_err(|_| {
                        NetdriftError::Mock(format!("{rel}: latency_ms must be a number"))
                    })?
                }
                "error" => error = Some(value.trim().to_string()),
                "note" => log.push(format!("[mock] note: {}", value.trim())),
                "escapes" => escapes = matches!(value.trim(), "on" | "true" | "yes"),
                other => {
                    return Err(NetdriftError::Mock(format!(
                        "{rel}: unknown directive '{other}'"
                    )))
                }
            }
        } else {
            body.push_str(line);
            body.push('\n');
        }
    }

    if escapes {
        body = decode_escapes(&body);
    }

    // Pretend the network takes a moment, like a real session would. The
    // time is split over the phases a live session goes through (same total).
    let connect_ms = if error.is_some() {
        latency_ms
    } else {
        latency_ms * 6 / 10
    };
    tokio::time::sleep(Duration::from_millis(connect_ms)).await;
    for hop in via {
        log.push(format!("[mock] jump {hop}: logged in, tunnel opened"));
    }
    log.push(format!(
        "[mock] tcp connected to {} ({latency_ms} ms){}",
        device.address(),
        if via.is_empty() {
            ""
        } else {
            " through the jump host tunnel"
        }
    ));

    if let Some(message) = error {
        log.push(format!("[mock] simulated failure: {message}"));
        return Err(NetdriftError::Connect {
            addr: device.address(),
            message,
        });
    }
    phase.report(Phase::Authenticating);
    let auth_ms = latency_ms / 4;
    tokio::time::sleep(Duration::from_millis(auth_ms)).await;
    phase.report(Phase::Fetching);
    tokio::time::sleep(Duration::from_millis(latency_ms - connect_ms - auth_ms)).await;

    let plan = vendor.config_plan(device);
    let origin = rel.clone();
    let (config, session_log) =
        tokio::task::spawn_blocking(move || replay(vendor, &plan, &body, &origin))
            .await
            .map_err(|e| NetdriftError::Internal(format!("mock worker failed: {e}")))??;
    log.extend(session_log.into_iter().map(|l| format!("[mock] {l}")));
    Ok(FetchOutput {
        config,
        log,
        warnings: Vec::new(),
    })
}

/// `#! escapes = on`: turn `\e` (ESC), `\r`, `\b` (backspace), `\xHH` and
/// `\\` into the raw bytes a terminal would receive, so transcripts with ANSI
/// codes and pager erasures stay readable text files.
pub(crate) fn decode_escapes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.peek().copied() {
            Some('e') => {
                chars.next();
                out.push('\u{1b}');
            }
            Some('r') => {
                chars.next();
                out.push('\r');
            }
            Some('b') => {
                chars.next();
                out.push('\u{8}');
            }
            Some('\\') => {
                chars.next();
                out.push('\\');
            }
            Some('x') => {
                let hex: String = chars.clone().skip(1).take(2).collect();
                match u8::from_str_radix(&hex, 16) {
                    Ok(byte) if hex.len() == 2 => {
                        chars.next();
                        chars.next();
                        chars.next();
                        out.push(char::from(byte));
                    }
                    _ => out.push('\\'),
                }
            }
            _ => out.push('\\'),
        }
    }
    out
}

/// What the fake shell expects next.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Expect {
    Line(String),
    /// The enable secret: any line is accepted (it is never in a transcript).
    Secret,
}

/// Serves a transcript cut at command echoes.
struct TranscriptShell {
    pending: VecDeque<u8>,
    responses: VecDeque<(Expect, String)>,
    partial: String,
}

impl Shell for TranscriptShell {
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
            let line = line.trim();
            let matches = match self.responses.front() {
                Some((Expect::Line(cmd), _)) => cmd == line,
                Some((Expect::Secret, _)) => true,
                None => false,
            };
            if matches {
                if let Some((_, response)) = self.responses.pop_front() {
                    self.pending.extend(response.bytes());
                }
            }
            // Anything else (`exit`, pager spaces) gets no answer, like a real
            // device that has nothing more to say.
        }
        Ok(())
    }

    fn at_eof(&self) -> bool {
        false
    }
}

/// Find the next echo of `command` at or after byte `from` (a line start):
/// a line with a prompt followed by the command. Requiring the prompt keeps
/// config lines such as FortiOS `end` from being taken for the `end` command.
/// Returns (position of the command text, start of the following line).
fn find_echo(
    vendor: &dyn Vendor,
    body: &str,
    from: usize,
    command: &str,
) -> Option<(usize, usize)> {
    let mut offset = from;
    for raw in body[from..].split_inclusive('\n') {
        let line = raw.trim_end_matches(['\n', '\r']);
        let clean = clean_terminal(line);
        let echoed = clean
            .trim_end()
            .strip_suffix(command)
            .map(str::trim_end)
            .is_some_and(|prefix| !prefix.trim().is_empty() && vendor.prompt().is_match(prefix));
        if echoed {
            if let Some(idx) = line.rfind(command) {
                return Some((offset + idx, offset + raw.len()));
            }
        }
        offset += raw.len();
    }
    None
}

/// Run a transcript through the real CLI dialog. Returns the collected config
/// and the session log.
pub(crate) fn replay(
    vendor: &dyn Vendor,
    plan: &[Step],
    body: &str,
    origin: &str,
) -> Result<(String, Vec<String>), NetdriftError> {
    let last_command = plan
        .last()
        .map(Step::command)
        .unwrap_or("the config command");
    if !vendor.ends_with_prompt(body) {
        return Err(NetdriftError::Timeout {
            secs: 0,
            what: format!(
                "the prompt after '{last_command}' ({origin} does not end with a prompt)"
            ),
        });
    }
    let missing = |cmd: &str| {
        NetdriftError::Mock(format!(
            "{origin}: no echo of '{cmd}' found (the recorded session must show every \
             command netdrift sends, after a prompt)"
        ))
    };

    let commands: Vec<String> = vendor
        .setup_commands()
        .iter()
        .map(|c| (*c).to_string())
        .chain(plan.iter().map(|s| s.command().to_string()))
        .collect();

    // Positions of every command echo, in order.
    let mut cuts: Vec<(Expect, usize)> = Vec::new();
    let mut from = 0;
    for cmd in &commands {
        let (pos, next) = find_echo(vendor, body, from, cmd).ok_or_else(|| missing(cmd))?;
        cuts.push((Expect::Line(cmd.clone()), pos));
        from = next;
    }
    let first = cuts.first().map(|(_, p)| *p).unwrap_or(body.len());

    // A session that starts at `>` shows `enable` + `Password:` before the first command.
    let mut uses_enable = false;
    if vendor.needs_enable() {
        if let Some((pos, next)) = find_echo(vendor, body, 0, vendor.enable_command()) {
            if pos < first {
                uses_enable = true;
                let mut segments = vec![(Expect::Line(vendor.enable_command().to_string()), pos)];
                let mut offset = next;
                for raw in body[next..first].split_inclusive('\n') {
                    let line = raw.trim_end_matches(['\n', '\r']);
                    if vendor.password_prompt().is_match(&clean_terminal(line)) {
                        segments.push((Expect::Secret, offset + line.len()));
                        break;
                    }
                    offset += raw.len();
                }
                segments.append(&mut cuts);
                cuts = segments;
            }
        }
    }

    // A login screen ("Press any key to continue") waits for our answer:
    // everything after it is only sent once the answer arrives.
    if let Some((quirk, answer)) = vendor.login_quirk() {
        let greeting_end = cuts.first().map(|(_, p)| *p).unwrap_or(body.len());
        let mut offset = 0;
        let mut screens = Vec::new();
        for raw in body[..greeting_end].split_inclusive('\n') {
            offset += raw.len();
            if quirk.is_match(&clean_terminal(raw.trim_end_matches(['\n', '\r']))) {
                screens.push((Expect::Line(answer.trim().to_string()), offset));
            }
        }
        screens.append(&mut cuts);
        cuts = screens;
    }

    let greeting_end = cuts.first().map(|(_, p)| *p).unwrap_or(body.len());
    let mut responses = VecDeque::new();
    for (i, (expect, start)) in cuts.iter().enumerate() {
        let end = cuts.get(i + 1).map(|(_, p)| *p).unwrap_or(body.len());
        responses.push_back((expect.clone(), body[*start..end].to_string()));
    }
    let mut shell = TranscriptShell {
        pending: body[..greeting_end].bytes().collect(),
        responses,
        partial: String::new(),
    };

    let mut log = Vec::new();
    let secret = uses_enable.then_some("mock-enable-secret");
    let config = run_cli(
        &mut shell,
        vendor,
        plan,
        secret,
        Instant::now() + Duration::from_secs(5),
        5,
        origin,
        &mut log,
    )?;
    log.push(format!("{} config lines received", config.lines().count()));
    Ok((config, log))
}
