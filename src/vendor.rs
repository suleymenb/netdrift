//! Vendor drivers.
//!
//! A driver knows which commands to send, how a prompt looks, how the pager
//! looks, which header lines change on their own and how to cut the
//! configuration out of the raw terminal output. Almost everything has a
//! Cisco-style default, so a simple platform is a few lines. Adding one means
//! implementing [`Vendor`] and registering it in [`all`].
//!
//! Commands, prompts and pagers were taken from vendor documentation and the
//! open-source tools Netmiko, Oxidized and scrapli. Anything that still needs
//! confirmation on a real device is marked `// verify:`.

use std::sync::LazyLock;

use regex::Regex;

use crate::error::NetdriftError;
use crate::inventory::Device;

/// One step of collecting a configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Run a command whose output is not part of the config (mode changes).
    Run(String),
    /// Run a command whose output is (part of) the config. A `label` puts a
    /// comment line in front of that part, so multi-part configs stay readable.
    Collect {
        command: String,
        label: Option<String>,
    },
}

impl Step {
    pub fn command(&self) -> &str {
        match self {
            Step::Run(c) => c,
            Step::Collect { command, .. } => command,
        }
    }
}

/// Behaviour that differs between network operating systems.
pub trait Vendor: Send + Sync {
    /// Identifier used in `inventory.toml` (`vendor = "cisco_ios"`).
    fn id(&self) -> &'static str;

    /// Human-friendly platform name.
    fn display_name(&self) -> &'static str;

    /// Other accepted names, e.g. Netmiko `device_type` values.
    fn aliases(&self) -> &'static [&'static str] {
        &[]
    }

    /// Commands sent before fetching the config (paging off, screen width, ...).
    fn setup_commands(&self) -> &'static [&'static str] {
        &["terminal length 0"]
    }

    /// Commands whose output together forms the configuration.
    fn config_commands(&self) -> &'static [&'static str] {
        &["show running-config"]
    }

    /// Full collection plan for a device. The default runs every
    /// [`config_commands`](Vendor::config_commands) entry, labelling the parts
    /// when there is more than one.
    fn config_plan(&self, _device: &Device) -> Vec<Step> {
        let commands = self.config_commands();
        commands
            .iter()
            .map(|c| Step::Collect {
                command: (*c).to_string(),
                label: (commands.len() > 1).then(|| (*c).to_string()),
            })
            .collect()
    }

    /// Comment marker used for labels between config parts.
    fn comment_prefix(&self) -> &'static str {
        "!"
    }

    /// Matches any prompt of this platform at the very end of the output.
    /// Used until the exact prompt has been learned.
    fn prompt(&self) -> &'static Regex {
        &CISCO_PROMPT
    }

    /// Learn the exact prompt from the text received right after login.
    /// The returned regex must keep matching when the mode changes
    /// (`>` → `#`, `(config)`, `(vdom)`, ...).
    fn prompt_from_greeting(&self, greeting: &str) -> Option<Regex> {
        prompt_for(&learn_hostname(greeting))
    }

    /// Lines printed directly before the prompt that are not config
    /// (Junos `{master:0}`); dropped from the end of the output.
    fn prompt_preamble(&self) -> Option<&'static Regex> {
        None
    }

    /// Matches the pager marker in case paging could not be disabled.
    fn pager(&self) -> &'static Regex {
        &GENERIC_PAGER
    }

    /// Something shown after login that must be answered before the first
    /// prompt appears: (pattern at the end of the output, bytes to send).
    fn login_quirk(&self) -> Option<(&'static Regex, &'static str)> {
        None
    }

    /// Appended to the SSH login name (MikroTik `+ct`).
    fn username_suffix(&self) -> &'static str {
        ""
    }

    /// True if the platform has a user/privileged split that `enable` crosses.
    fn needs_enable(&self) -> bool {
        false
    }

    /// Command that enters privileged mode from a `>` prompt.
    fn enable_command(&self) -> &'static str {
        "enable"
    }

    /// Matches the secret prompt shown after the enable command.
    fn password_prompt(&self) -> &'static Regex {
        &GENERIC_PASSWORD_PROMPT
    }

    /// Built-in sanitize patterns for lines that change by themselves. Merged
    /// with `[sanitize] ignore` unless `use_vendor_defaults = false`.
    fn default_ignore(&self) -> &'static [&'static str] {
        &[]
    }

    /// Built-in mask patterns: the first capture group is replaced with
    /// `<masked>` (secrets re-encrypted with a random salt on every output).
    fn default_mask(&self) -> &'static [&'static str] {
        &[]
    }

    /// Smallest per-device timeout for slow CLIs (0 = no minimum).
    fn min_timeout_secs(&self) -> u64 {
        0
    }

    /// True if `output` ends with a prompt of this platform.
    fn ends_with_prompt(&self, output: &str) -> bool {
        self.prompt().is_match(&clean_terminal(output))
    }

    /// True if `line` is the echo of `command`: the command alone, or the
    /// command after a prompt (`router#show running-config`).
    fn is_echo_of(&self, line: &str, command: &str) -> bool {
        let line = line.trim_end();
        let Some(prefix) = line.strip_suffix(command) else {
            return false;
        };
        let prefix = prefix.trim_end();
        prefix.trim().is_empty() || self.prompt().is_match(prefix)
    }

    /// Cut the configuration out of one command's output: everything after
    /// the echo of `command`, without pager markers, the trailing prompt or
    /// the lines printed before it.
    fn extract_config(&self, output: &str, command: &str) -> String {
        let clean = self
            .pager()
            .replace_all(&clean_terminal(output), "")
            .into_owned();
        let lines: Vec<&str> = clean.lines().collect();

        // Take the last echo of the command.
        let start = lines
            .iter()
            .rposition(|l| self.is_echo_of(l, command))
            .map(|i| i + 1)
            .unwrap_or(0);

        let mut end = lines.len();
        let skip_blank = |end: &mut usize| {
            while *end > start && lines[*end - 1].trim().is_empty() {
                *end -= 1;
            }
        };
        skip_blank(&mut end);
        if end > start && self.prompt().is_match(lines[end - 1].trim_end()) {
            end -= 1;
        }
        skip_blank(&mut end);
        if let Some(preamble) = self.prompt_preamble() {
            while end > start && preamble.is_match(lines[end - 1].trim()) {
                end -= 1;
                skip_blank(&mut end);
            }
        }
        let mut begin = start;
        while begin < end && lines[begin].trim().is_empty() {
            begin += 1;
        }

        let mut config = lines[begin..end]
            .iter()
            .map(|l| l.trim_end())
            .collect::<Vec<_>>()
            .join("\n");
        config.push('\n');
        config
    }
}

// ------------------------------------------------------------ prompt help --

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("static vendor regex")
}

static CISCO_PROMPT: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?:^|\n)[A-Za-z0-9][A-Za-z0-9._\-@:/()]*[#>]\s*$"));
static FORTI_PROMPT: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?:^|\n)[A-Za-z0-9][\w.\-]*(?: \([^)\n]*\))? [#$]\s*$"));
static ARUBA_AOS_PROMPT: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?:^|\n)\([^)\n]+\)(?: \[[^\]\n]*\])?(?: \([^)\n]*\))? ?[#>]\s*$"));
static VRP_PROMPT: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?:^|\n)[<\[][~*]?[^\s<>\[\]]+[>\]]\s*$"));
static MIKROTIK_PROMPT: LazyLock<Regex> = LazyLock::new(|| re(r"(?:^|\n)\[[^\]\n]+\][^\n]*>\s*$"));
static JUNOS_PROMPT: LazyLock<Regex> = LazyLock::new(|| re(r"(?:^|\n)[\w.\-]+@[\w.\-]+[>#%]\s*$"));
static VYOS_PROMPT: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?:^|\n)[\w.\-]+@[\w.\-]+(?::[^\n]*)?[$#]\s*$"));
static EXOS_PROMPT: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?:^|\n)(?:\* )?(?:Slot-\d+ )?[\w.\-]+\.\d+ ?[#>]\s*$"));
static JUNOS_PREAMBLE: LazyLock<Regex> = LazyLock::new(|| re(r"^\{[\w:\-]+\}$"));

static GENERIC_PAGER: LazyLock<Regex> = LazyLock::new(|| re(r"[ \t]*--\s?More\s?--[ \t]*"));
static AOSS_PAGER: LazyLock<Regex> = LazyLock::new(|| {
    re(r"[ \t]*-- MORE --, next page: Space, next line: Enter, quit: Control-C[ \t]*")
});
// verify: exact AOS 8 pager text (only seen if `no paging` is refused).
static ARUBA_AOS_PAGER: LazyLock<Regex> =
    LazyLock::new(|| re(r"[ \t]*--More--(?: \(q\) quit[^\n]*?repeat)?[ \t]*"));
static VRP_PAGER: LazyLock<Regex> = LazyLock::new(|| re(r"[ \t]*-{2,4} ?More ?-{2,4}[ \t]*"));
static JUNOS_PAGER: LazyLock<Regex> = LazyLock::new(|| re(r"---\(more(?: \d+%)?\)---[ \t]*"));
static EXOS_PAGER: LazyLock<Regex> =
    LazyLock::new(|| re(r"Press <SPACE> to continue or <Q> to quit:[ \t]*"));
// verify: RouterOS pager text; `/export` normally does not page over SSH.
static MIKROTIK_PAGER: LazyLock<Regex> =
    LazyLock::new(|| re(r"-- \[Q quit\|D dump\|(?:C-z pause|down)\][ \t]*"));

static AOSS_ANY_KEY: LazyLock<Regex> = LazyLock::new(|| re(r"Press any key to continue\s*$"));
static GENERIC_PASSWORD_PROMPT: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)password:\s*$"));

/// Last non-empty line of terminal output, cleaned.
pub fn last_line(output: &str) -> String {
    clean_terminal(output)
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim()
        .to_string()
}

/// Cisco style: `core-rtr-01#` / `sw1(config)#` / `admin@PA-VM(active)>` → host part.
pub fn learn_hostname(greeting: &str) -> String {
    let last = last_line(greeting);
    let without_mode = last.trim_end_matches(['#', '>']);
    without_mode
        .split('(')
        .next()
        .unwrap_or(without_mode)
        .to_string()
}

/// Cisco-style prompt regex for an exact host (accepts `>`, `#` and `(mode)`),
/// so config lines ending in `#` or `>` are never taken for the prompt.
pub fn prompt_for(hostname: &str) -> Option<Regex> {
    if hostname.is_empty() {
        return None;
    }
    Regex::new(&format!(
        r"(?:^|\n){}(?:\([^)\n]*\))?[#>]\s*$",
        regex::escape(hostname)
    ))
    .ok()
}

fn non_empty(s: &str) -> Option<&str> {
    let s = s.trim();
    (!s.is_empty()).then_some(s)
}

/// `FGT60F # ` / `FGT60F (root) # `
fn forti_prompt(greeting: &str) -> Option<Regex> {
    let last = last_line(greeting);
    let host = non_empty(last.split([' ', '(']).next()?)?;
    Regex::new(&format!(
        r"(?:^|\n){}(?: \([^)\n]*\))? [#$]\s*$",
        regex::escape(host)
    ))
    .ok()
}

/// `(host) #` / `(host) [mynode] #` / `(host) [mynode] (config) #`
fn aruba_aos_prompt(greeting: &str) -> Option<Regex> {
    let last = last_line(greeting);
    let inner = last.strip_prefix('(')?.split(')').next()?;
    let host = non_empty(inner)?;
    Regex::new(&format!(
        r"(?:^|\n)\({}\)(?: \[[^\]\n]*\])?(?: \([^)\n]*\))? ?[#>]\s*$",
        regex::escape(host)
    ))
    .ok()
}

/// `<HUAWEI>` / `[HUAWEI]` / `[HUAWEI-GigabitEthernet0/0/1]` / `[~HUAWEI]`
fn vrp_prompt(greeting: &str) -> Option<Regex> {
    let last = last_line(greeting);
    let inner = last
        .trim_start_matches(['<', '['])
        .trim_start_matches(['~', '*'])
        .trim_end_matches(['>', ']']);
    let host = non_empty(inner)?;
    Regex::new(&format!(
        r"(?:^|\n)[<\[][~*]?{}(?:-[^\]>\n]*)?[>\]]\s*$",
        regex::escape(host)
    ))
    .ok()
}

/// `[admin@MikroTik] > ` / `[admin@MikroTik] /ip address> `
fn mikrotik_prompt(greeting: &str) -> Option<Regex> {
    let last = last_line(greeting);
    let inner = non_empty(last.strip_prefix('[')?.split(']').next()?)?;
    Regex::new(&format!(r"(?:^|\n)\[{}\][^\n]*>\s*$", regex::escape(inner))).ok()
}

/// `netops@ex4300>` / `netops@ex4300#` (configuration mode)
fn junos_prompt(greeting: &str) -> Option<Regex> {
    let last = last_line(greeting);
    let user_host = non_empty(last.trim_end_matches(['>', '#', '%']))?;
    Regex::new(&format!(r"(?:^|\n){}[>#%]\s*$", regex::escape(user_host))).ok()
}

/// `vyos@vyos:~$ ` / `vyos@vyos# ` (configuration mode)
fn vyos_prompt(greeting: &str) -> Option<Regex> {
    let last = last_line(greeting);
    let user_host = non_empty(last.trim_end_matches(['$', '#']).split(':').next()?)?;
    Regex::new(&format!(
        r"(?:^|\n){}(?::[^\n]*)?[$#]\s*$",
        regex::escape(user_host)
    ))
    .ok()
}

/// `* X460G2.1 # ` — leading `*` = unsaved changes, `.N` = command counter.
fn exos_prompt(greeting: &str) -> Option<Regex> {
    static COUNTER: LazyLock<Regex> = LazyLock::new(|| re(r"\.\d+$"));
    let last = last_line(greeting);
    let mut rest = last.trim_start_matches("* ");
    if rest.starts_with("Slot-") {
        rest = rest.split_once(' ').map(|(_, r)| r).unwrap_or(rest);
    }
    let token = rest.trim_end_matches(['#', '>']).trim();
    let host = non_empty(&COUNTER.replace(token, ""))?.to_string();
    Regex::new(&format!(
        r"(?:^|\n)(?:\* )?(?:Slot-\d+ )?{}\.\d+ ?[#>]\s*$",
        regex::escape(&host)
    ))
    .ok()
}

// ---------------------------------------------------------- terminal text --

static ANSI_NEWLINE: LazyLock<Regex> = LazyLock::new(|| re(r"\x1bE|\x1b\[\d*L"));
static ANSI: LazyLock<Regex> = LazyLock::new(|| {
    re(r"\x1b\[[0-9;?]*[A-Za-z]|\x1b[()][A-Za-z0-9]|\x1b\][^\x07]*\x07|\x1b[78=>cDM]")
});

/// Remove carriage returns, ANSI escape codes (cursor moves, colours, erase
/// line, scroll regions) and backspace sequences. "Next line" / "insert line"
/// codes, which some switches (HPE ProCurve) use instead of newlines, become `\n`.
/// A bare carriage return (not part of `\r\n`) moves back to the start of the
/// line and the following text overwrites it, as on a real terminal: FortiOS
/// erases its `--More--` marker with `\r         \r`.
pub fn clean_terminal(raw: &str) -> String {
    let with_newlines = ANSI_NEWLINE.replace_all(raw, "\n");
    let no_ansi = ANSI.replace_all(&with_newlines, "");
    let mut out: Vec<char> = Vec::with_capacity(no_ansi.len());
    let mut line_start = 0;
    // Some(col) while overwriting after a bare `\r`.
    let mut cursor: Option<usize> = None;
    let mut chars = no_ansi.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                if !matches!(chars.peek(), Some('\n') | Some('\r')) {
                    cursor = Some(line_start);
                }
            }
            '\n' => {
                out.push('\n');
                line_start = out.len();
                cursor = None;
            }
            '\u{8}' => match cursor {
                Some(c) if c < out.len() => cursor = Some(c.saturating_sub(1).max(line_start)),
                _ => {
                    if out.len() > line_start {
                        out.pop();
                    }
                    cursor = None;
                }
            },
            c => match cursor {
                Some(pos) if pos < out.len() => {
                    out[pos] = c;
                    cursor = Some(pos + 1);
                }
                _ => {
                    out.push(c);
                    cursor = None;
                }
            },
        }
    }
    out.into_iter().collect()
}

/// MikroTik and others: the name actually sent to the SSH server.
pub fn login_name(vendor: &dyn Vendor, username: &str) -> String {
    let suffix = vendor.username_suffix();
    if suffix.is_empty() || username.ends_with(suffix) {
        username.to_string()
    } else {
        format!("{username}{suffix}")
    }
}

// ---------------------------------------------------------------- drivers --

/// Cisco IOS / IOS-XE.
pub struct CiscoIos;
impl Vendor for CiscoIos {
    fn id(&self) -> &'static str {
        "cisco_ios"
    }
    fn display_name(&self) -> &'static str {
        "Cisco IOS"
    }
    fn aliases(&self) -> &'static [&'static str] {
        &["cisco_xe", "cisco_iosxe"]
    }
    fn needs_enable(&self) -> bool {
        true
    }
    fn default_ignore(&self) -> &'static [&'static str] {
        &[
            r"^! Last configuration change at",
            r"^! NVRAM config last updated at",
            r"^! No configuration change since last restart",
            r"^ntp clock-period",
            r"^Building configuration",
            r"^Current configuration\s*:",
        ]
    }
}

/// Arista EOS. Same CLI conventions as IOS for what netdrift needs.
pub struct AristaEos;
impl Vendor for AristaEos {
    fn id(&self) -> &'static str {
        "arista_eos"
    }
    fn display_name(&self) -> &'static str {
        "Arista EOS"
    }
    fn needs_enable(&self) -> bool {
        true
    }
    fn default_ignore(&self) -> &'static [&'static str] {
        &[r"^! Startup-config last modified at", r"^! Time:"]
    }
}

/// Cisco NX-OS.
pub struct CiscoNxos;
impl Vendor for CiscoNxos {
    fn id(&self) -> &'static str {
        "cisco_nxos"
    }
    fn display_name(&self) -> &'static str {
        "Cisco NX-OS"
    }
    fn aliases(&self) -> &'static [&'static str] {
        &["nxos", "cisco_nxos_ssh"]
    }
    fn setup_commands(&self) -> &'static [&'static str] {
        &["terminal length 0", "terminal width 511"]
    }
    fn default_ignore(&self) -> &'static [&'static str] {
        &[
            r"^!\s*Command:",
            r"^!\s*Time:",
            r"^!\s*Running configuration last done at:",
        ]
    }
}

/// Cisco IOS-XR. Prompt `RP/0/RSP0/CPU0:host#`.
pub struct CiscoIosXr;
impl Vendor for CiscoIosXr {
    fn id(&self) -> &'static str {
        "cisco_iosxr"
    }
    fn display_name(&self) -> &'static str {
        "Cisco IOS-XR"
    }
    fn aliases(&self) -> &'static [&'static str] {
        &["cisco_xr", "iosxr"]
    }
    fn setup_commands(&self) -> &'static [&'static str] {
        &["terminal length 0", "terminal width 0"]
    }
    fn default_ignore(&self) -> &'static [&'static str] {
        &[
            // Every command starts with a timestamp: `Mon Dec  9 13:00:00.123 UTC`
            r"^(?:Mon|Tue|Wed|Thu|Fri|Sat|Sun) (?:Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec) +\d+ \d{2}:\d{2}:\d{2}(?:\.\d+)? \S+$",
            r"^!! Last configuration change at",
            r"^Building configuration",
        ]
    }
}

/// Cisco ASA.
pub struct CiscoAsa;
impl Vendor for CiscoAsa {
    fn id(&self) -> &'static str {
        "cisco_asa"
    }
    fn display_name(&self) -> &'static str {
        "Cisco ASA"
    }
    fn setup_commands(&self) -> &'static [&'static str] {
        &["terminal pager 0"]
    }
    fn needs_enable(&self) -> bool {
        true
    }
    fn default_ignore(&self) -> &'static [&'static str] {
        &[
            r"^Cryptochecksum:",
            r"^: Serial Number:",
            r"^: Hardware:",
            r"^: Written by",
        ]
    }
}

/// Juniper Junos (EX/QFX/MX/SRX). `display set` gives one line per setting.
pub struct JuniperJunos;
impl Vendor for JuniperJunos {
    fn id(&self) -> &'static str {
        "juniper_junos"
    }
    fn display_name(&self) -> &'static str {
        "Juniper Junos"
    }
    fn aliases(&self) -> &'static [&'static str] {
        &["juniper", "junos"]
    }
    fn setup_commands(&self) -> &'static [&'static str] {
        &["set cli screen-length 0", "set cli screen-width 0"]
    }
    fn config_commands(&self) -> &'static [&'static str] {
        &["show configuration | display set | no-more"]
    }
    fn comment_prefix(&self) -> &'static str {
        "#"
    }
    fn prompt(&self) -> &'static Regex {
        &JUNOS_PROMPT
    }
    fn prompt_from_greeting(&self, greeting: &str) -> Option<Regex> {
        junos_prompt(greeting)
    }
    fn prompt_preamble(&self) -> Option<&'static Regex> {
        Some(&JUNOS_PREAMBLE)
    }
    fn pager(&self) -> &'static Regex {
        &JUNOS_PAGER
    }
    fn default_ignore(&self) -> &'static [&'static str] {
        &[r"^## Last commit:", r"^## Last changed:"]
    }
    fn default_mask(&self) -> &'static [&'static str] {
        // `$9$` secrets are stable, so they are not masked by default (see compliance.toml).
        &[]
    }
}

/// Aruba AOS-CX.
pub struct ArubaAosCx;
impl Vendor for ArubaAosCx {
    fn id(&self) -> &'static str {
        "aruba_aoscx"
    }
    fn display_name(&self) -> &'static str {
        "Aruba AOS-CX"
    }
    fn aliases(&self) -> &'static [&'static str] {
        &["aruba_cx", "hp_aoscx"]
    }
    fn setup_commands(&self) -> &'static [&'static str] {
        &["no page"]
    }
    fn needs_enable(&self) -> bool {
        true
    }
    fn default_ignore(&self) -> &'static [&'static str] {
        &[r"^Current configuration:", r"^!Version "]
    }
}

/// Aruba AOS-S / HPE ProCurve.
pub struct ArubaAosS;
impl Vendor for ArubaAosS {
    fn id(&self) -> &'static str {
        "aruba_aoss"
    }
    fn display_name(&self) -> &'static str {
        "Aruba AOS-S"
    }
    fn aliases(&self) -> &'static [&'static str] {
        &["hp_procurve", "aruba_procurve", "aruba_osswitch"]
    }
    fn setup_commands(&self) -> &'static [&'static str] {
        &["no page"]
    }
    fn pager(&self) -> &'static Regex {
        &AOSS_PAGER
    }
    fn login_quirk(&self) -> Option<(&'static Regex, &'static str)> {
        Some((&AOSS_ANY_KEY, "\n"))
    }
    fn needs_enable(&self) -> bool {
        true
    }
    fn default_ignore(&self) -> &'static [&'static str] {
        &[
            r"^; .*Configuration Editor; Created on release",
            r"^Running configuration:",
        ]
    }
}

/// Aruba Mobility Controller / Gateway (AOS 8). Prompt `(host) #`.
pub struct ArubaAos;
impl Vendor for ArubaAos {
    fn id(&self) -> &'static str {
        "aruba_aos"
    }
    fn display_name(&self) -> &'static str {
        "Aruba AOS 8"
    }
    fn aliases(&self) -> &'static [&'static str] {
        &["aruba_os"]
    }
    fn setup_commands(&self) -> &'static [&'static str] {
        &["no paging"]
    }
    fn prompt(&self) -> &'static Regex {
        &ARUBA_AOS_PROMPT
    }
    fn prompt_from_greeting(&self, greeting: &str) -> Option<Regex> {
        aruba_aos_prompt(greeting)
    }
    fn pager(&self) -> &'static Regex {
        &ARUBA_AOS_PAGER
    }
    fn needs_enable(&self) -> bool {
        true
    }
    fn default_ignore(&self) -> &'static [&'static str] {
        &[r"^Building Configuration"]
    }
}

/// FortiGate FortiOS. No setup command: `config system console / set output
/// standard` would change the device's config, so the `--More--` pager is
/// answered instead.
pub struct FortinetFortios;
impl Vendor for FortinetFortios {
    fn id(&self) -> &'static str {
        "fortinet_fortios"
    }
    fn display_name(&self) -> &'static str {
        "FortiGate FortiOS"
    }
    fn aliases(&self) -> &'static [&'static str] {
        &["fortinet", "fortios"]
    }
    fn setup_commands(&self) -> &'static [&'static str] {
        &[]
    }
    fn config_commands(&self) -> &'static [&'static str] {
        &["show"]
    }
    fn config_plan(&self, device: &Device) -> Vec<Step> {
        if !device.fortios_vdom_mode {
            return vec![Step::Collect {
                command: "show".into(),
                label: None,
            }];
        }
        // verify: the exact enter/leave sequence on a multi-VDOM FortiGate.
        let mut plan = vec![
            Step::Run("config global".into()),
            Step::Collect {
                command: "show".into(),
                label: Some("global".into()),
            },
            Step::Run("end".into()),
        ];
        for vdom in &device.vdoms {
            plan.push(Step::Run("config vdom".into()));
            plan.push(Step::Run(format!("edit {vdom}")));
            plan.push(Step::Collect {
                command: "show".into(),
                label: Some(format!("vdom {vdom}")),
            });
            plan.push(Step::Run("end".into()));
        }
        plan
    }
    fn comment_prefix(&self) -> &'static str {
        "#"
    }
    fn prompt(&self) -> &'static Regex {
        &FORTI_PROMPT
    }
    fn prompt_from_greeting(&self, greeting: &str) -> Option<Regex> {
        forti_prompt(greeting)
    }
    fn default_ignore(&self) -> &'static [&'static str] {
        &[
            r"^#config-version=",
            r"^#conf_file_ver=",
            r"^#buildno=",
            r"^#global_vdom=",
        ]
    }
    fn default_mask(&self) -> &'static [&'static str] {
        // FortiOS re-encrypts every secret with a random salt on each output:
        // `set password ENC SH2…`, `set passwd ENC …`, `set psksecret ENC …`.
        &[r"\bENC\s+(\S+)"]
    }
}

/// Palo Alto PAN-OS. Operational-mode `show config running` (never the
/// candidate config, never configure mode).
pub struct PaloAltoPanos;
impl Vendor for PaloAltoPanos {
    fn id(&self) -> &'static str {
        "paloalto_panos"
    }
    fn display_name(&self) -> &'static str {
        "Palo Alto PAN-OS"
    }
    fn aliases(&self) -> &'static [&'static str] {
        &["panos", "paloalto"]
    }
    fn setup_commands(&self) -> &'static [&'static str] {
        &["set cli pager off"]
    }
    fn config_commands(&self) -> &'static [&'static str] {
        &["show config running"]
    }
    fn comment_prefix(&self) -> &'static str {
        "#"
    }
    fn min_timeout_secs(&self) -> u64 {
        // The management plane CLI is slow, especially on VMs.
        120
    }
}

/// HPE Comware / H3C. Prompt `<HOST>` / `[HOST]`.
pub struct HpComware;
impl Vendor for HpComware {
    fn id(&self) -> &'static str {
        "hp_comware"
    }
    fn display_name(&self) -> &'static str {
        "HPE Comware"
    }
    fn aliases(&self) -> &'static [&'static str] {
        &["h3c_comware", "h3c", "comware"]
    }
    fn setup_commands(&self) -> &'static [&'static str] {
        &["screen-length disable"]
    }
    fn config_commands(&self) -> &'static [&'static str] {
        &["display current-configuration"]
    }
    fn comment_prefix(&self) -> &'static str {
        "#"
    }
    fn prompt(&self) -> &'static Regex {
        &VRP_PROMPT
    }
    fn prompt_from_greeting(&self, greeting: &str) -> Option<Regex> {
        vrp_prompt(greeting)
    }
    fn pager(&self) -> &'static Regex {
        &VRP_PAGER
    }
}

/// Huawei VRP. Prompt `<HOST>`.
pub struct HuaweiVrp;
impl Vendor for HuaweiVrp {
    fn id(&self) -> &'static str {
        "huawei_vrp"
    }
    fn display_name(&self) -> &'static str {
        "Huawei VRP"
    }
    fn aliases(&self) -> &'static [&'static str] {
        &["huawei", "huawei_vrpv8"]
    }
    fn setup_commands(&self) -> &'static [&'static str] {
        &["screen-length 0 temporary"]
    }
    fn config_commands(&self) -> &'static [&'static str] {
        &["display current-configuration"]
    }
    fn comment_prefix(&self) -> &'static str {
        "#"
    }
    fn prompt(&self) -> &'static Regex {
        &VRP_PROMPT
    }
    fn prompt_from_greeting(&self, greeting: &str) -> Option<Regex> {
        vrp_prompt(greeting)
    }
    fn pager(&self) -> &'static Regex {
        &VRP_PAGER
    }
    fn default_ignore(&self) -> &'static [&'static str] {
        &[
            r"^!Software Version",
            r"^!Last configuration was updated at",
            r"^!Last configuration was saved at",
        ]
    }
}

/// MikroTik RouterOS. The `+ct` login suffix turns off colours and terminal detection.
pub struct MikrotikRouteros;
impl Vendor for MikrotikRouteros {
    fn id(&self) -> &'static str {
        "mikrotik_routeros"
    }
    fn display_name(&self) -> &'static str {
        "MikroTik RouterOS"
    }
    fn aliases(&self) -> &'static [&'static str] {
        &["mikrotik", "routeros"]
    }
    fn setup_commands(&self) -> &'static [&'static str] {
        &[]
    }
    fn config_commands(&self) -> &'static [&'static str] {
        &["/export"]
    }
    fn comment_prefix(&self) -> &'static str {
        "#"
    }
    fn prompt(&self) -> &'static Regex {
        &MIKROTIK_PROMPT
    }
    fn prompt_from_greeting(&self, greeting: &str) -> Option<Regex> {
        mikrotik_prompt(greeting)
    }
    fn pager(&self) -> &'static Regex {
        &MIKROTIK_PAGER
    }
    fn username_suffix(&self) -> &'static str {
        "+ct"
    }
    fn default_ignore(&self) -> &'static [&'static str] {
        // `# 2026-12-09 08:14:33 by RouterOS 7.16.2` (v6: `# dec/09/2026 08:14:33 by RouterOS 6.49`)
        &[r"^# .* by RouterOS"]
    }
}

/// VyOS.
pub struct Vyos;
impl Vendor for Vyos {
    fn id(&self) -> &'static str {
        "vyos"
    }
    fn display_name(&self) -> &'static str {
        "VyOS"
    }
    fn aliases(&self) -> &'static [&'static str] {
        &["vyatta_vyos"]
    }
    fn setup_commands(&self) -> &'static [&'static str] {
        &["set terminal length 0"]
    }
    fn config_commands(&self) -> &'static [&'static str] {
        &["show configuration commands"]
    }
    fn comment_prefix(&self) -> &'static str {
        "#"
    }
    fn prompt(&self) -> &'static Regex {
        &VYOS_PROMPT
    }
    fn prompt_from_greeting(&self, greeting: &str) -> Option<Regex> {
        vyos_prompt(greeting)
    }
}

/// Dell OS10.
pub struct DellOs10;
impl Vendor for DellOs10 {
    fn id(&self) -> &'static str {
        "dell_os10"
    }
    fn display_name(&self) -> &'static str {
        "Dell OS10"
    }
    fn config_commands(&self) -> &'static [&'static str] {
        &["show running-configuration"]
    }
    fn needs_enable(&self) -> bool {
        // verify: OS10 has no classic enable for most roles; only used if the prompt ends in `>`.
        true
    }
    fn default_ignore(&self) -> &'static [&'static str] {
        &[r"^! Version", r"^! Last configuration change at"]
    }
}

/// Extreme EXOS. Prompt `X460G2.1 #`, `* X460G2.1 #` with unsaved changes.
pub struct ExtremeExos;
impl Vendor for ExtremeExos {
    fn id(&self) -> &'static str {
        "extreme_exos"
    }
    fn display_name(&self) -> &'static str {
        "Extreme EXOS"
    }
    fn aliases(&self) -> &'static [&'static str] {
        &["extreme", "exos"]
    }
    fn setup_commands(&self) -> &'static [&'static str] {
        &["disable clipaging"]
    }
    fn config_commands(&self) -> &'static [&'static str] {
        &["show configuration"]
    }
    fn comment_prefix(&self) -> &'static str {
        "#"
    }
    fn prompt(&self) -> &'static Regex {
        &EXOS_PROMPT
    }
    fn prompt_from_greeting(&self, greeting: &str) -> Option<Regex> {
        exos_prompt(greeting)
    }
    fn pager(&self) -> &'static Regex {
        &EXOS_PAGER
    }
}

/// Check Point Gaia (clish). Gaia OS settings only, not the security policy.
pub struct CheckpointGaia;
impl Vendor for CheckpointGaia {
    fn id(&self) -> &'static str {
        "checkpoint_gaia"
    }
    fn display_name(&self) -> &'static str {
        "Check Point Gaia"
    }
    fn aliases(&self) -> &'static [&'static str] {
        &["gaia"]
    }
    fn setup_commands(&self) -> &'static [&'static str] {
        &["set clienv rows 0"]
    }
    fn config_commands(&self) -> &'static [&'static str] {
        &["show configuration"]
    }
    fn comment_prefix(&self) -> &'static str {
        "#"
    }
    fn default_ignore(&self) -> &'static [&'static str] {
        &[r"^# Exported by .* on "]
    }
}

static CISCO_IOS: CiscoIos = CiscoIos;
static ARISTA_EOS: AristaEos = AristaEos;
static CISCO_NXOS: CiscoNxos = CiscoNxos;
static CISCO_IOSXR: CiscoIosXr = CiscoIosXr;
static CISCO_ASA: CiscoAsa = CiscoAsa;
static JUNIPER_JUNOS: JuniperJunos = JuniperJunos;
static ARUBA_AOSCX: ArubaAosCx = ArubaAosCx;
static ARUBA_AOSS: ArubaAosS = ArubaAosS;
static ARUBA_AOS: ArubaAos = ArubaAos;
static FORTINET_FORTIOS: FortinetFortios = FortinetFortios;
static PALOALTO_PANOS: PaloAltoPanos = PaloAltoPanos;
static HP_COMWARE: HpComware = HpComware;
static HUAWEI_VRP: HuaweiVrp = HuaweiVrp;
static MIKROTIK_ROUTEROS: MikrotikRouteros = MikrotikRouteros;
static VYOS: Vyos = Vyos;
static DELL_OS10: DellOs10 = DellOs10;
static EXTREME_EXOS: ExtremeExos = ExtremeExos;
static CHECKPOINT_GAIA: CheckpointGaia = CheckpointGaia;

/// Every registered driver.
pub fn all() -> [&'static dyn Vendor; 18] {
    [
        &CISCO_IOS,
        &ARISTA_EOS,
        &CISCO_NXOS,
        &CISCO_IOSXR,
        &CISCO_ASA,
        &JUNIPER_JUNOS,
        &ARUBA_AOSCX,
        &ARUBA_AOSS,
        &ARUBA_AOS,
        &FORTINET_FORTIOS,
        &PALOALTO_PANOS,
        &HP_COMWARE,
        &HUAWEI_VRP,
        &MIKROTIK_ROUTEROS,
        &VYOS,
        &DELL_OS10,
        &EXTREME_EXOS,
        &CHECKPOINT_GAIA,
    ]
}

/// Find the driver for a vendor id (or alias) from the inventory.
pub fn lookup(id: &str) -> Result<&'static dyn Vendor, NetdriftError> {
    all()
        .into_iter()
        .find(|v| v.id() == id || v.aliases().contains(&id))
        .ok_or_else(|| NetdriftError::UnknownVendor {
            vendor: id.to_string(),
            supported: all().iter().map(|v| v.id()).collect::<Vec<_>>().join(", "),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SESSION: &str = "Authorized access only\r\n\r\nr1#terminal length 0\r\nr1#show running-config\r\nBuilding configuration...\r\n\r\nhostname r1\r\n!\r\nend\r\n\r\nr1#";

    #[test]
    fn detects_prompts() {
        let v = lookup("cisco_ios").unwrap();
        assert!(v.ends_with_prompt("foo\nrouter-1#"));
        assert!(v.ends_with_prompt("foo\nrouter-1> "));
        assert!(v.ends_with_prompt("sw1(config)#"));
        assert!(!v.ends_with_prompt("hostname r1\n!\nend\n"));
    }

    #[test]
    fn extracts_config_between_echo_and_prompt() {
        let v = lookup("cisco_ios").unwrap();
        let cfg = v.extract_config(SESSION, "show running-config");
        assert_eq!(cfg, "Building configuration...\n\nhostname r1\n!\nend\n");
    }

    #[test]
    fn strips_pager_and_backspaces() {
        let raw = "r1#show running-config\nline a\n --More-- \u{8}\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}line b\nr1#";
        let v = lookup("cisco_ios").unwrap();
        let cfg = v.extract_config(raw, "show running-config");
        assert!(cfg.contains("line a"));
        assert!(cfg.contains("line b"));
        assert!(!cfg.contains("More"));
    }

    #[test]
    fn unknown_vendor() {
        assert!(lookup("nokia_sros").is_err());
    }

    #[test]
    fn ids_and_aliases_are_unique_and_all_patterns_compile() {
        let mut names = std::collections::HashSet::new();
        for v in all() {
            assert!(names.insert(v.id()), "duplicate id {}", v.id());
            for a in v.aliases() {
                assert!(names.insert(a), "duplicate alias {a}");
            }
            for p in v.default_ignore().iter().chain(v.default_mask()) {
                assert!(Regex::new(p).is_ok(), "{}: bad pattern {p}", v.id());
            }
        }
    }

    #[test]
    fn netmiko_names_are_accepted() {
        for (alias, id) in [
            ("cisco_xr", "cisco_iosxr"),
            ("hp_procurve", "aruba_aoss"),
            ("fortinet", "fortinet_fortios"),
            ("huawei", "huawei_vrp"),
            ("hp_comware", "hp_comware"),
            ("juniper", "juniper_junos"),
            ("aruba_os", "aruba_aos"),
            ("extreme", "extreme_exos"),
            ("vyatta_vyos", "vyos"),
        ] {
            assert_eq!(lookup(alias).unwrap().id(), id);
        }
    }

    #[test]
    fn clean_terminal_handles_procurve_ansi() {
        let raw = "\x1b[1;24r\x1b[24;1H\x1b[2K\x1b[?25hHP-2930F#\x1bEline\x1b[1L";
        assert_eq!(clean_terminal(raw), "HP-2930F#\nline\n");
    }
}
