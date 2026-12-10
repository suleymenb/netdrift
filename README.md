# netdrift

**Network Config Drift & Compliance Checker** — a fast, async command-line tool (with an optional desktop dashboard) written in Rust.

netdrift connects to many network devices **in parallel over SSH**, fetches their running configuration, strips lines that change on their own, checks **mandatory compliance rules** and shows a **colorized unified diff** against a locally stored *golden config*. Exit codes make it a drop-in step for CI/CD pipelines.

```text
$ netdrift check --mock -i tests/fixtures/demo/inventory.toml
netdrift 0.1.0  check · mock mode · 5 device(s) · inventory tests/fixtures/demo/inventory.toml

core-rtr-01    10.10.0.1:22   Cisco IOS   OK  440 ms
    compliance  8/8 rules passed
    drift       none — matches golden config

dist-sw-01     10.10.1.2:22   Cisco IOS   DRIFT DETECTED  624 ms
    drift       +7 -4 line(s) vs golden/dist-sw-01.cfg
      @@ -57,8 +60,8 @@
       interface GigabitEthernet1/0/12
      - description PRINTER-3F-WEST
      - switchport access vlan 20
      + description AP-3F-WEST
      + switchport access vlan 140

edge-rtr-02    10.10.2.1:22   Cisco IOS   COMPLIANCE FAIL  546 ms
    compliance  4/8 rules passed
      FAIL  SSH version 2 — required line is missing
      FAIL  Password encryption — required line is missing
      FAIL  No HTTP server — forbidden line found at line 38: ip http server
      FAIL  No Telnet on VTY lines — forbidden line found at line 53: transport input telnet ssh

branch-rtr-03  192.0.2.50:22  Cisco IOS   CONNECTION ERROR  906 ms
    error connection to 192.0.2.50:22 failed: TCP connect timed out after 10s (no route to host)

────────────────────────────────────────────────────────────────────────
5 devices   2 ok   1 drift   1 compliance fail   1 connection error   in 0.91s
Result: FAIL — 3 of 5 device(s) need attention, exit code 1
```

## Features

- **Concurrent SSH collection** — one session per device on tokio's blocking pool (`ssh2`/libssh2 for broad compatibility with older gear), bounded by a configurable concurrency limit and per-device timeout.
- **18 vendor drivers** — Cisco IOS/IOS-XE, NX-OS, IOS-XR, ASA, Arista EOS, Juniper Junos, Aruba AOS-CX/AOS-S/AOS 8, FortiGate, Palo Alto, HPE Comware, Huawei VRP, MikroTik, VyOS, Dell OS10, Extreme EXOS and Check Point Gaia (see [Supported platforms](#supported-platforms)). Each driver knows its paging command, config command, prompt style, pager and login quirks. netdrift learns the exact prompt, answers pagers and strips ANSI/backspace noise. Netmiko device-type names are accepted as aliases.
- **Sanitizing and masking** — regex filters drop dynamic lines (`! Last configuration change at …`, `ntp clock-period …`, FortiOS `#conf_file_ver=…`) before anything is compared, and secrets that change on every output (FortiOS `ENC …`) are replaced with `<masked>`. Every vendor ships its own defaults.
- **Compliance rules** — `required` or `forbidden` regex rules, optionally scoped per vendor, reported as **PASS / FAIL** with the offending line number.
- **Readable diffs** — unified diff with `+` in green and `-` in red, with configurable context.
- **CI-ready** — exit code `0` when every device is OK, `1` on drift, compliance failure or any error. `--json` gives a machine-readable report.
- **`--mock` mode** — replays recorded SSH sessions, so anyone can try netdrift in seconds without network hardware.
- **Host key verification** — OpenSSH `known_hosts` checking with `strict`, `accept-new` or `off` policies. A changed key always fails.
- **Real-world logins** — SSH keys (with optional passphrase), ssh-agent, password and keyboard-interactive, tried in that order based on what the device offers. Automatic `enable` when the login lands at a `>` prompt.
- **No credentials in files** — each login field is a reference: `env:`, `keychain:`, `vault:` (HashiCorp Vault KV v2), `op://` (1Password) or `file:`. Fetched once per run, kept in memory, never shown. `netdrift secrets` checks them all.
- **Jump hosts** — `[[jump]]` bastions (chains allowed, per device or as `default_jump`), with the same host key checking and login options as devices.
- **Inventory import** — from NetBox, Nautobot, CSV or Ansible inventories (`netdrift inventory import`, or a dynamic `[source]`), with a platform → vendor mapping and a list of what was skipped and why.
- **Desktop dashboard** — `netdrift gui` runs the same check in a native window (nine themes, including high contrast): overview cards, a devices × rules compliance matrix, a fast device list for hundreds of devices with live per-device progress, unified or side-by-side diffs, run history with a trend chart, and JSON/HTML export.

## Installation

Download the file for your system from the [latest release](https://github.com/suleymenb/netdrift/releases/latest).

| System | File | Install |
|---|---|---|
| Ubuntu 22.04 or newer, Debian 12 (x86-64) | `netdrift_0.1.0-1_amd64.deb` | `sudo apt install ./netdrift_0.1.0-1_amd64.deb` |
| AlmaLinux / Red Hat Enterprise Linux 8, 9, 10 (x86-64) | `netdrift-0.1.0-1.x86_64.rpm` | `sudo dnf install ./netdrift-0.1.0-1.x86_64.rpm` |
| Other Linux with glibc 2.28 or newer (x86-64) | `netdrift-0.1.0-linux-x86_64.tar.gz` | unpack, then copy `netdrift` into your `PATH` |
| macOS 11 or newer (Apple Silicon and Intel), app | `netdrift-0.1.0-macos-app.zip` | unzip, then move `netdrift.app` to Applications |
| macOS 11 or newer, command line | `netdrift-0.1.0-macos-universal.tar.gz` | unpack, then copy `netdrift` into your `PATH` |
| Windows 10 or newer (64-bit) | `netdrift-0.1.0-windows-x86_64.zip` | unzip, then run `netdrift.exe` |

`SHA256SUMS` in the release lists the checksum of every file (`sha256sum --check --ignore-missing SHA256SUMS`).

**The downloads are not code-signed**, so macOS and Windows warn the first time:

- **macOS**: open the app once, then choose *System Settings → Privacy & Security → Open Anyway*. For the command line version, run `xattr -d com.apple.quarantine ./netdrift`.
- **Windows**: in the SmartScreen window, choose *More info → Run anyway*. Double-clicking `netdrift.exe` opens the dashboard together with a console window.

The dashboard needs a desktop session and OpenGL. On servers, use the command line; `sudo apt install --no-install-recommends` or `sudo dnf install --setopt=install_weak_deps=False` skips the graphics libraries.

### Build from source

You need Rust 1.88 or newer (<https://rustup.rs>), a C compiler, `make` and `perl` (OpenSSL is compiled from source on Linux and macOS).

```bash
git clone https://github.com/suleymenb/netdrift.git
cd netdrift
cargo install --locked --path .
```

## Quick start

1. Create `inventory.toml`, either by [importing your devices](#importing-devices) or by hand:

   ```toml
   [settings]
   compliance = "compliance.toml"

   [[device]]
   name   = "core-rtr-01"
   host   = "10.10.0.1"
   vendor = "cisco_ios"
   golden = "golden/core-rtr-01.cfg"
   ```

2. Create `compliance.toml` next to it:

   ```toml
   [[rule]]
   name    = "SSH version 2"
   mode    = "required"
   pattern = '^ip ssh version 2$'
   ```

3. Set the login, save the current configs as the baseline, then check whenever you like:

   ```bash
   export NETDRIFT_USER=netops
   export NETDRIFT_PASS='…'
   netdrift update-golden --host-key-checking accept-new   # first contact: records host keys
   netdrift check
   netdrift gui                                            # the same in the dashboard
   ```

### Try it without hardware

The repository has recorded sessions that the tests use. From a clone:

```bash
netdrift check --mock -i tests/fixtures/demo/inventory.toml               # one device of every result
netdrift check --mock -i tests/fixtures/demo/multivendor/inventory.toml   # the 16 other platforms
netdrift gui -i tests/fixtures/demo/inventory.toml                        # the dashboard (choose Mock at the top)
```

The checks exit with code `1` because some of the recorded devices have drift or failing rules.

## How `--mock` mode works

`--mock` (alias `--dry-run`) replaces the SSH connection with a **recorded session**. For every device netdrift reads `<mock_dir>/<device-name>.txt` (`settings.mock_dir`, by default `mock/` next to the inventory). The file holds exactly what a terminal would show:

```text
#! latency_ms = 610
#! note = guest Wi-Fi VLAN added by hand

dist-sw-01#terminal length 0
dist-sw-01#show running-config
Building configuration...
...
end

dist-sw-01#
```

The transcript goes through **the same vendor parser as a live session**: netdrift finds the echoed `show running-config`, cuts the config out up to the final prompt, then sanitizes it, evaluates the compliance rules and diffs it against the golden config. Mock mode tests the real pipeline. Only the network is simulated.

Optional directives at the top of a transcript:

| Directive | Effect |
|---|---|
| `#! latency_ms = 420` | Simulated session time (default 150 ms). |
| `#! error = <message>` | Simulates an unreachable device (reported as `CONNECTION ERROR`). |
| `#! note = <text>` | Copied into the session log. |
| `#! escapes = on` | Decode `\e` (ESC), `\r`, `\b`, `\xHH` and `\\` in the transcript, for ANSI codes and pager erasures. |

The transcript is cut at every command netdrift sends (each echo must follow a prompt) and served to the real CLI dialog. Login screens ("Press any key to continue"), `enable` + `Password:`, paging and FortiGate VDOM steps therefore run exactly as they do over SSH.

The test set in `tests/fixtures/demo/`:

| Device | Vendor | What the mock shows |
|---|---|---|
| `core-rtr-01` | Cisco IOS | Only timestamps and `ntp clock-period` changed. Sanitizing removes them: **OK** |
| `dist-sw-01` | Cisco IOS | A guest VLAN was added, a port repurposed, an unused port enabled: **DRIFT DETECTED** |
| `edge-rtr-02` | Cisco IOS | SSHv2 removed, Telnet and HTTP enabled: **COMPLIANCE FAIL** (plus drift) |
| `leaf-sw-01` | Arista EOS | Unchanged: **OK** |
| `branch-rtr-03` | Cisco IOS | WAN link down: **CONNECTION ERROR** |

The program itself contains no sample data. netdrift reads `./inventory.toml` from the current folder, or the file given with `--inventory`. Without either, `netdrift check` stops with a message saying so, and the dashboard opens a welcome screen where you can open an inventory or import one.

## Supported platforms

Set `vendor` in the inventory to the id or to any alias (the Netmiko `device_type` names work).

| id | aliases | setup commands | config command | needs enable |
|---|---|---|---|---|
| `cisco_ios`¹ | `cisco_xe`, `cisco_iosxe` | `terminal length 0` | `show running-config` | yes |
| `arista_eos` | — | `terminal length 0` | `show running-config` | yes |
| `cisco_nxos` | `nxos`, `cisco_nxos_ssh` | `terminal length 0`, `terminal width 511` | `show running-config` | no |
| `cisco_iosxr` | `cisco_xr`, `iosxr` | `terminal length 0`, `terminal width 0` | `show running-config` | no |
| `cisco_asa` | — | `terminal pager 0` | `show running-config` | yes |
| `juniper_junos` | `juniper`, `junos` | `set cli screen-length 0`, `set cli screen-width 0` | `show configuration \| display set \| no-more` | no |
| `aruba_aoscx` | `aruba_cx`, `hp_aoscx` | `no page` | `show running-config` | yes |
| `aruba_aoss` | `hp_procurve`, `aruba_procurve`, `aruba_osswitch` | `no page` | `show running-config` | yes |
| `aruba_aos` | `aruba_os` | `no paging` | `show running-config` | yes |
| `fortinet_fortios` | `fortinet`, `fortios` | none (the `--More--` pager is answered) | `show` (VDOM mode: `config global` / `show` / `end`, then `config vdom` / `edit <vdom>` / `show` / `end` per VDOM) | no |
| `paloalto_panos` | `panos`, `paloalto` | `set cli pager off` | `show config running` (operational mode) | no |
| `hp_comware` | `h3c_comware`, `h3c`, `comware` | `screen-length disable` | `display current-configuration` | no |
| `huawei_vrp` | `huawei`, `huawei_vrpv8` | `screen-length 0 temporary` | `display current-configuration` | no |
| `mikrotik_routeros` | `mikrotik`, `routeros` | none (login name gets `+ct`) | `/export` | no |
| `vyos` | `vyatta_vyos` | `set terminal length 0` | `show configuration commands` | no |
| `dell_os10` | — | `terminal length 0` | `show running-configuration` | yes |
| `extreme_exos` | `extreme`, `exos` | `disable clipaging` | `show configuration` | no |
| `checkpoint_gaia` | `gaia` | `set clienv rows 0` | `show configuration` | no |

¹ The SSH layer (host keys, key + passphrase login, `enable` with a secret) was tested against a real OpenSSH server that runs a scripted IOS-style CLI. It has not been tested on Cisco hardware.

**How each driver was tested.** The author has run netdrift against virtual appliances over a VPN, logging in with SSH keys or a password and using read-only accounts. It has not been tested on physical hardware, and the tested software versions are not listed here. The automated tests don't connect to devices: `cisco_ios` and `arista_eos` use the recorded sessions in `tests/fixtures/demo/` and unit tests, and the 16 other drivers use hand-written transcripts in `tests/fixtures/demo/multivendor/mock/` and the unit tests in `src/vendor_tests.rs`. Those transcripts follow vendor documentation and public examples, so details such as banner text, pager strings or the exact FortiGate VDOM enter/leave sequence may differ on real devices. Uncertain points are marked `// verify:` in `src/vendor.rs`. Please test a driver against a lab image (below) before relying on it.

Per-platform notes:

- **Prompts.** netdrift learns the exact prompt from the login greeting, including `host#`, `FGT60F # `, `FGT60F (root) # `, `(host) [mynode] #`, `<HUAWEI>`, `[H3C]`, `[admin@MikroTik] >`, `user@host>`, `admin@PA-VM(active)>`, `RP/0/RSP0/CPU0:router#`, `vyos@vyos:~$` and `* X460G2.1 #` (the EXOS counter may change). Junos `{master:0}` / `{primary:node0}` lines before the prompt are not included in the config.
- **Enable.** netdrift only sends `enable` on platforms that have it (the "needs enable" column), and only when the login lands at `>`.
- **FortiGate.** netdrift never runs `config system console` / `set output standard`, because that would change the device's configuration. It answers `--More--` instead. With `fortios_vdom_mode = true` and `vdoms = ["root", "DMZ"]` it collects `config global` and each VDOM into one file, and each part starts with a `# ---- netdrift: vdom DMZ ----` comment line. FortiOS re-encrypts every secret on each output (`set password ENC …`), so `ENC` values are always masked. They never show up as drift and are never written to golden files.
- **PAN-OS.** netdrift reads the running config with `show config running` in operational mode and never enters configure mode. The default timeout is raised to at least 120 s, because the management plane is slow. An explicit `--timeout` still wins.
- **MikroTik.** `+ct` is appended to the login name, which turns off colours and terminal auto-detection.
- **Aruba AOS-S.** The "Press any key to continue" screen is answered before the prompt is learned.
- **Check Point Gaia.** netdrift collects the Gaia OS settings (`show configuration` in clish): interfaces, routes, NTP, DNS, users. It does **not** collect the security policy, which lives on the management server.

### Lab images for testing

To check a driver against real software before using it in production, these images run on a laptop or in a lab:

| Platform | Image |
|---|---|
| `arista_eos` | Arista **cEOS-lab** (container, free download with an Arista account) |
| `juniper_junos` | Juniper **vJunos-switch** or **vSRX** (free evaluation / lab images) |
| `aruba_aoscx` | **Aruba AOS-CX simulator** (OVA, free from the HPE Networking support portal) |
| `mikrotik_routeros` | MikroTik **CHR** (Cloud Hosted Router, free with a 1 Mbit/s limit) |
| `vyos` | **VyOS** rolling release ISO / image (free) |
| `fortinet_fortios` | **FortiGate-VM** permanent trial license (limited, free with a Fortinet account) |
| `paloalto_panos` | **PA-VM** with an evaluation license (through Palo Alto or your reseller) |
| `cisco_ios`, `cisco_nxos`, `cisco_iosxr`, `cisco_asa` | **Cisco Modeling Labs (CML)**: IOSv / IOL / CSR1000v, NX-OSv 9000, IOS XRv 9000, ASAv |

Tools such as containerlab or EVE-NG can run several of these together. Point an inventory at the lab devices, run `netdrift update-golden` once, then change something and run `netdrift check`.

## Usage

```text
netdrift [OPTIONS] [COMMAND]

Commands:
  check          Fetch configs, validate compliance rules and show drift against the golden configs
  update-golden  Save the currently fetched configs as the new golden configs
  secrets        Show where every login (devices and jump hosts) comes from and whether it resolves; never prints values
  inventory      Inventory tools: `inventory import netbox|nautobot|csv|ansible`
  gui            Open the desktop dashboard (the default when no subcommand is given)

Options:
  -i, --inventory <FILE>    Inventory file [default: ./inventory.toml]
  -c, --compliance <FILE>   Compliance rules file [default: `settings.compliance` next to the inventory]
      --mock                Replay the recorded sessions in `mock_dir` instead of connecting over SSH [aliases: --dry-run]
  -d, --device <NAME>       Only these devices (comma separated or repeated)
  -j, --concurrency <N>     Maximum parallel SSH sessions [default: settings.concurrency]
  -t, --timeout <SECS>      Per-device timeout in seconds [default: settings.timeout_secs]
      --host-key-checking <POLICY>
                            Host key policy for live SSH: strict | accept-new | off
                            [default: settings.host_key_checking, which defaults to strict]
      --no-color            Disable colors (also honoured: NO_COLOR environment variable)

check options:
      --no-diff             Don't print diffs, only the per-device status
  -U, --context <LINES>     Unchanged lines shown around each change
  -q, --quiet               Only print failing rules and the status line per device
      --json                Print the full report as JSON

secrets options:
      --offline             Only check environment variables and key files (no keychain, Vault or 1Password lookups)
      --json                Sources and states as JSON (never values)
```

### Checking real devices

```bash
export NETDRIFT_USER=netops
export NETDRIFT_PASS='correct horse battery staple'
netdrift check --inventory inventory.toml
```

The first time you check a new device, run it once with `--host-key-checking accept-new` to record its host key, or add the key yourself (see [Host key verification](#host-key-verification)).

### Host key verification

Before any credential is sent, netdrift checks the key the device presents against an OpenSSH `known_hosts` file (`settings.known_hosts`, default `~/.ssh/known_hosts`). Devices on a port other than 22 are stored and looked up as `[host]:port`, the same way OpenSSH does it.

| known_hosts says | `strict` (default) | `accept-new` | `off` |
|---|---|---|---|
| key matches | ✅ connects, logs `host key verified (<type>, SHA256:…)` | ✅ | ✅ |
| **key differs** | ❌ fails | ❌ fails | ❌ fails |
| host unknown | ❌ fails, shows the fingerprint | ✅ key is added to known_hosts | ✅ connects, with a warning in the log and report |

- A **changed key always fails**, whatever the policy. This is what a man-in-the-middle attack looks like. If the device really was re-installed, check the new fingerprint on the console, then remove the old entry with `ssh-keygen -R '[host]:port' -f <known_hosts>`.
- In `strict` mode, the error shows the device's fingerprint. Compare it with the device, then add the key with `ssh-keyscan -p <port> <host> >> ~/.ssh/known_hosts`, or connect once with `--host-key-checking accept-new`.
- `accept-new` appends one line per new host (the file and its folder are created if missing). Parallel sessions are serialized while writing, and existing lines, comments and markers are kept as they are.
- The policy comes from `settings.host_key_checking` and can be overridden per run with `--host-key-checking`.
- The comparison is per host, not per key type. A device that starts offering a different key type than the stored one is reported as a changed key.

### Login methods

netdrift asks the device which login methods it offers, then tries, in this order:

1. **public key**: when `key_file` is set and the device offers `publickey` (passphrase from `key_passphrase` / `key_passphrase_env`)
2. **ssh-agent**: every key in a running agent (`SSH_AUTH_SOCK`), when the device offers `publickey`. On by default; turn it off with `ssh_agent = false` under `[settings]` or per device or jump host
3. **password**: when a password is set and the device offers `password`
4. **keyboard-interactive**: when a password is set and the device offers `keyboard-interactive`. Many IOS/EOS images only offer this. Hidden prompts are answered with the password.

If one method is rejected, the next one is tried. If all fail, the error lists the methods the device offered and the ones that were tried. With a `key_file` or a running ssh-agent, the password is optional. Credentials are only required for what is configured, and missing ones are reported by name (see [Secret references](#secret-references)). Passwords, passphrases and enable secrets never appear in logs, reports or errors.

### Secret references

Every login field (`username`, `password`, `key_passphrase`, `enable_secret`, on devices and on jump hosts) says *where* to fetch the value. The value itself never goes in the file:

| Reference | Where the value comes from | What you set up |
|---|---|---|
| `env:NAME` | environment variable `NAME` | `export NAME=…` |
| `keychain:service/account` | macOS Keychain, Windows Credential Manager, or on Linux the kernel keyring (via the `keyring` crate; entries there are lost at reboot, so prefer another source on servers) | store it once, e.g. `security add-generic-password -s service -a account -w` on macOS |
| `vault:<mount>/<path>#<field>` | HashiCorp Vault KV v2, `GET $VAULT_ADDR/v1/<mount>/data/<path>` | `VAULT_ADDR` (https) and `VAULT_TOKEN`; optional `VAULT_CACERT`, `VAULT_NAMESPACE` |
| `op://vault/item/field` | 1Password CLI (`op read`) | `op` installed and signed in (or `OP_SERVICE_ACCOUNT_TOKEN`) |
| `file:/path` | contents of a file (one trailing newline removed; `~` and paths relative to the inventory work) | the file must be readable only by you (`chmod 600`); group/other-readable files are refused |

```toml
[[device]]
name          = "core-rtr-01"
username      = "netops"                               # usernames may be plain text
password      = "vault:secret/network/core#password"
enable_secret = "keychain:netdrift/core-enable"
```

- The older `username_env`, `password_env`, `key_passphrase_env` and `enable_env` fields keep working exactly as before. Setting both forms of the same field is an error.
- Each reference is fetched at most once per run and kept in memory only. Values never appear in logs, reports, JSON, exports or the dashboard. Errors name the reference, never the value.
- `netdrift secrets` lists, per device and jump host, which source each field uses and whether it resolves. `--offline` checks only environment variables and key files; `--json` gives the same as JSON. The dashboard shows the same in **Settings → Live credentials**, with a **Check secrets** button, and in each device's header.
- Vault is only contacted over `https://` (plain `http://` is accepted for `127.0.0.1`/`localhost`, i.e. a dev server), and certificates are always verified.

### Jump hosts

Devices that are only reachable through an SSH bastion name it with `jump`:

```toml
[settings]
default_jump = "bastion-1"        # optional: every device goes through it unless it sets jump = ""

[[jump]]
name     = "bastion-1"
host     = "198.51.100.20"
port     = 22                     # default 22
user     = "netops"               # same login options as devices
key_file = "~/.ssh/netdrift_ed25519"

[[jump]]
name     = "dc2-bastion"
host     = "10.30.255.1"
jump     = "bastion-1"            # chains: reached through bastion-1
user     = "netops"
password = "keychain:netdrift/dc2-bastion"

[[device]]
name = "nx-core-01"
host = "10.30.0.1"
jump = "dc2-bastion"              # bastion-1 → dc2-bastion → device
```

- netdrift logs in to each jump host in turn and opens a `direct-tcpip` channel to the next hop (the same as `ssh -J`). Each device gets its own tunnel, bridged through a private loopback socket, so the device session is a normal SSH session.
- Host keys of jump hosts are checked against `known_hosts` with the same policy as devices, before any credential is sent to them.
- The jump host must allow TCP forwarding (`AllowTcpForwarding yes`, the OpenSSH default).
- Loops and unknown names are rejected when the inventory is loaded. The timeout applies per hop.

### Enable mode

On platforms that have a privileged mode (Cisco IOS/ASA, Arista, Aruba, Dell OS10; see the "needs enable" column in [Supported platforms](#supported-platforms)), a login that lands at a `>` prompt (user EXEC) cannot read the running config, so netdrift sends `enable` first. Platforms without one (Junos, FortiOS, PAN-OS, MikroTik, VyOS, …) never get an `enable`, and their log says `privileged mode: not applicable on this platform`.

- With `enable_env` set, it answers the `Password:` prompt with the secret and checks that the prompt now ends in `#`. Otherwise it fails with `enable failed (wrong secret?)`.
- Without `enable_env`, it still tries `enable`, because some devices need no secret. If a `Password:` prompt appears, it stops with a message telling you to set `enable_env`.
- The session log says `privileged mode: yes` or `privileged mode: yes (entered via enable)`. The secret is never logged.

### Accepting changes

When a change was intentional, make the current config the new baseline:

```bash
netdrift update-golden -d dist-sw-01           # one device
netdrift update-golden                          # every device
```

`update-golden` writes the config cut out of the session, with dynamic lines still in it, to each device's `golden` path. Masks are applied first, so secrets such as FortiOS `ENC …` values are stored as `<masked>`. Ignore patterns are applied to both sides at compare time. Devices that cannot be reached keep their previous golden config, and the command exits with `1`.

> Running `netdrift update-golden --mock` against `tests/fixtures/demo/` overwrites the sample golden configs, after which every sample device reports OK. Restore them with `git checkout tests/fixtures/demo`.

## Configuration

### `inventory.toml`

```toml
[settings]
concurrency   = 10                 # parallel SSH sessions
timeout_secs  = 30                 # per device: connect + login + fetch
compliance    = "compliance.toml"  # relative to this file
mock_dir      = "mock"             # recorded sessions for --mock
context_lines = 3                  # diff context
known_hosts   = "~/.ssh/known_hosts"  # OpenSSH format
host_key_checking = "strict"       # strict | accept-new | off
ssh_agent     = true               # try ssh-agent keys (default true)
default_jump  = "bastion-1"        # optional, see Jump hosts

[[device]]
name         = "core-rtr-01"
host         = "10.10.0.1"
port         = 22                  # default 22
vendor       = "cisco_ios"         # any id or alias from "Supported platforms"
golden       = "golden/core-rtr-01.cfg"
username     = "env:NETDRIFT_USER" # default env:NETDRIFT_USER (a plain name works too)
password     = "env:NETDRIFT_PASS" # default; optional with key_file or ssh-agent (see Secret references)
key_file     = "~/.ssh/netdrift_ed25519"  # optional: private key for public-key login
key_passphrase = "env:NETDRIFT_KEY_PASS"  # optional
enable_secret  = "env:NETDRIFT_ENABLE"    # optional: for platforms that need `enable`
jump         = "bastion-1"         # optional: reach it through a [[jump]] host ("" = direct)
ssh_agent    = true                # optional per-device override
# Older form, still accepted: username_env / password_env / key_passphrase_env / enable_env = "VAR_NAME"
tags         = ["dc1", "core"]     # optional

# FortiGate with VDOMs (fortinet_fortios only):
# fortios_vdom_mode = true
# vdoms             = ["root", "DMZ"]
```

All paths (`compliance`, `mock_dir`, `golden`, `known_hosts`, `key_file`) are relative to the inventory file, and `~` is expanded to your home folder. Unknown keys are rejected, so typos are reported instead of silently ignored.

### Importing devices

`netdrift inventory import` writes an `inventory.toml` from another source of truth. Credentials are never imported: devices use the default `env:NETDRIFT_USER` / `env:NETDRIFT_PASS` until you add references (see [Secret references](#secret-references)).

```bash
# NetBox (token from NETBOX_TOKEN, or --token-env NAME, or --token <secret reference>)
netdrift inventory import netbox --url https://netbox.example.net --site dc1 --role core-router --tag core -o dc1/inventory.toml

# Nautobot 2.x (token from NAUTOBOT_TOKEN; --site filters by location)
netdrift inventory import nautobot --url https://nautobot.example.net --token vault:secret/nautobot#token

# CSV and Ansible inventories (YAML or INI)
netdrift inventory import csv devices.csv
netdrift inventory import ansible hosts.yml --print     # show the result, write nothing
```

| Option | Meaning |
|---|---|
| `--site`, `--role`, `--tag` (repeatable), `--status` | API filters; `--status` defaults to `active`, `--status ""` takes every status |
| `--platform-map FILE` | extra platform → vendor mappings (below) |
| `--ca-file FILE` | private CA (PEM) for the API's HTTPS certificate; certificates are always checked |
| `-o, --output FILE` | inventory to write (default `inventory.toml`); an existing file is only replaced with `--force` |
| `--golden-dir DIR` | golden configs go to `DIR/<name>.cfg` (default `golden`) |
| `--print` / `--json` | print the inventory or the import result instead of writing |

What is imported:

- **NetBox**: devices from `/api/dcim/devices/` (all pages). The platform slug picks the vendor, the primary IP (prefix length removed) is the host, and the site, role and tags become netdrift tags.
- **Nautobot**: the same, using the platform's `network_driver` (then its name), `primary_ip4`/`primary_ip6`, and location, role and tags.
- **CSV**: one device per row with a header row; columns in any order:

  | Column | Required | |
  |---|---|---|
  | `name` | yes | |
  | `host` (or `ip`, `address`) | yes | |
  | `vendor` (or `platform`) | yes | netdrift id, Netmiko name or platform slug |
  | `port` | no | default 22 |
  | `tags` | no | separated by `;`, `,`, `\|` or spaces |
  | `golden`, `jump`, `username` | no | |
  | `password`, `enable_secret` | no | secret references only; a row with a plain password is skipped (and the value is not echoed) |

  Lines starting with `#` are comments, and other columns are ignored (the import says which).
- **Ansible**: YAML or INI inventories. It reads `ansible_host`, `ansible_port` and `ansible_network_os` (or `netdrift_vendor`, which wins) with Ansible's variable precedence, expands host ranges such as `leaf[01:04]`, and turns every group a host belongs to into a tag.

Devices with an unknown platform, no primary IP, no name or a duplicate name are listed with the reason and skipped. If any device uses a jump host, a `[[jump]]` table with `host = "CHANGE-ME"` is written for you to fill in. A starter `compliance.toml` is created next to the inventory if there is none.

**Platform mapping.** Common names are built in (`cisco-ios-xe` and `cisco.ios.ios` → `cisco_ios`, `arista-eos` → `arista_eos`, `junos`, `fortios`, `panos`, …), as are all netdrift vendor ids and Netmiko names. Add your own with `--platform-map platforms.toml`:

```toml
[platforms]
"catalyst-9k"  = "cisco_ios"
"ex-series"    = "juniper_junos"
```

**Dynamic source.** Instead of a one-off import, an inventory can read its devices every time it is loaded:

```toml
[source]
type       = "netbox"                    # netbox | nautobot | csv | ansible
url        = "https://netbox.example.net"
token      = "env:NETBOX_TOKEN"          # default; any secret reference
site       = "dc1"                       # optional: role, tags = [...], status
golden_dir = "golden"
# platform_map = "platforms.toml"
# file = "hosts.yml"                     # for csv / ansible
```

`[[device]]` tables in the same file are kept, and one with the same name as a source device replaces it, so single devices can be adjusted by hand. `netdrift check` prints a note with how many devices the source added and skipped. `tests/fixtures/demo/import/` runs this against a recorded NetBox response, without a NetBox: `netdrift check --mock -i tests/fixtures/demo/import/inventory.toml`.

**Dashboard.** The **⋯** menu (or the command palette) has **Import devices…**. Pick NetBox, Nautobot, CSV or Ansible, preview the devices and the skipped entries, then save the inventory and optionally open it straight away. Settings → Files shows the inventory's dynamic source and what it skipped.

> The NetBox and Nautobot responses used in the tests and in `tests/fixtures/demo/import/` were written by hand from the API documentation, not captured from live servers (see `tests/fixtures/README.md`).

### `compliance.toml`

```toml
[sanitize]
drop_blank_lines = true
ignore = [
  '^! Last configuration change at',
  '^! NVRAM config last updated at',
  '^ntp clock-period',
]

[[rule]]
name        = "SSH version 2"
description = "Only SSHv2 may be used for management"
pattern     = '^ip ssh version 2$'
vendors     = ["cisco_ios"]          # optional

[[rule]]
name    = "No Telnet on VTY lines"
pattern = '^\s*transport input .*telnet'
mode    = "forbidden"                # default: "required"
```

Rule patterns are evaluated in multi-line mode against the **sanitized** running config, so `^` and `$` match at each line. Use single-quoted TOML strings so backslashes don't need escaping. `vendors` accepts ids and aliases.

**Vendor defaults and masks.** Each driver brings its own ignore list for lines that change by themselves (Junos `## Last commit`, IOS-XR command timestamps, the RouterOS export header, FortiOS `#conf_file_ver=`, …). These are merged with your `ignore` list. Set `use_vendor_defaults = false` to use only your list.

`mask` patterns hide values instead of dropping the line. The capture group (or the whole match, if there is no group) becomes `<masked>` before diffing, compliance checks and `update-golden`. The FortiOS `ENC …` mask is built in and always applied. Add your own for anything you don't want in diffs or golden files:

```toml
[sanitize]
use_vendor_defaults = true            # default
mask = [
  '\bsecret (?:5|8|9) (\S+)',          # Cisco secret 5/8/9 hashes
  '\bpassword 7 (\S+)',                # Cisco type 7
  '"(\$9\$[^"]+)"',                    # Junos $9$ secrets
  '^snmp-server community (\S+)',      # SNMP communities (Cisco style)
  '^set snmp community (\S+)',         # SNMP communities (Junos)
]
```

`tests/fixtures/demo/multivendor/compliance.toml` has a full set, plus vendor-scoped rules: Junos SSH v2, FortiOS `set admin-telnet disable`, no telnet/HTTP on PAN-OS management, MikroTik `/ip service` telnet disabled, and Huawei/Comware STelnet with SSH-only VTYs.

## Status and exit codes

| Status | Meaning |
|---|---|
| `OK` | All rules pass and the sanitized config equals the golden config. |
| `DRIFT DETECTED` | The config differs from the golden config, or no golden config exists yet. |
| `COMPLIANCE FAIL` | At least one rule failed. The diff is still shown. |
| `CONNECTION ERROR` | DNS, TCP, SSH, host key verification, authentication, enable, timeout, missing credentials or unreadable golden file. |

| Exit code | When |
|---|---|
| `0` | Every checked device is `OK` (or every golden config was saved). |
| `1` | Drift, compliance failure, connection error, or invalid input. |

### CI example (GitHub Actions)

```yaml
- name: Network drift & compliance
  env:
    NETDRIFT_USER: ${{ secrets.NETDRIFT_USER }}
    NETDRIFT_PASS: ${{ secrets.NETDRIFT_PASS }}
  run: netdrift check --inventory network/inventory.toml --no-color
```

## Desktop dashboard

Run `netdrift` with no subcommand (or `netdrift gui`) to open the dashboard. It drives the same engine as the CLI, so results, exit codes and files are identical.

![Overview, dark theme](shots/overview-dark.png)

![Device diff, side by side](shots/device-diff-split.png)

More screenshots: [light theme](shots/overview-light.png), [compliance matrix](shots/compliance-matrix.png).

**Views** (left rail):

- **Overview**: cards for total / OK / drift / compliance fail / error / last run (click one to filter the device list), *Needs attention* (worst devices first, one-line reason each), a compliance matrix and breakdowns by vendor and tag.
- **Devices**: a sortable table (status, name, host, vendor, tags, rules passed, +/− lines, time) with search, status/vendor/tag filters and grouping by vendor or tag. Only visible rows are drawn, so 500+ devices stay smooth. While a check runs, every device shows its phase (queued → connecting → authenticating → fetching → comparing → done), with an overall progress bar and *Cancel*.
- **Device detail**: header with address, vendor, golden file and key numbers, then tabs for the **diff** (unified or side by side, unchanged blocks folded with "show N more lines", search, `n`/`p` to jump between changes, copy, light syntax highlighting), **compliance** (PASS/FAIL with description and pattern; a failing line links into the config), **config** (sanitized, line numbers, search, ignored dynamic lines shown greyed on request) and **session log** (copyable).
- **Compliance**: the full devices × rules matrix with PASS / FAIL / not applicable cells. Click a cell to open that device on that rule.
- **History**: every finished check is saved as JSON in `.netdrift/history/` next to the inventory (last 100 runs). Shows a trend chart, a timeline with per-device status changes, and a comparison of any earlier run with the latest one.
- **Settings**: change concurrency, timeout and context lines for the next run, and optionally save them to `inventory.toml`. Only the `[settings]` values change; comments and formatting are kept. Also: theme, UI scale, where each device's and jump host's logins come from and whether they resolve (**Check secrets** fetches them all; values are never shown), and file locations.

**Top bar**: inventory name and path, the Mock ↔ Live switch and *Run check*. The **…** menu has JSON export (same as `--json`), a standalone HTML report, reload, and *Update golden…*. Updating golden files always asks first and lists every device and file that will be overwritten; the device view has the same button for one device. **Status bar**: result, exit code, duration, mode and the equivalent `netdrift check …` command with a copy button. Exports go to `.netdrift/exports/` next to the inventory.

**Keyboard**: `Ctrl/⌘ R` run, `Ctrl/⌘ F` search, `Ctrl/⌘ K` command palette (every action and device), `Ctrl/⌘ 1…5` switch view, `↑`/`↓` move through devices, `Enter` open, `Esc` back, `n`/`p` next/previous change, `Ctrl/⌘ +`/`−`/`0` UI scale, `?` shortcut overview.

The theme follows the OS by default (System). Settings → Appearance shows a preview of every theme: Dark, Light, Midnight, Forest, Graphite, Paper, Arctic and High contrast; the sidebar button cycles through them. With no inventory open, the dashboard shows a welcome screen to open or import one, and the last inventory you opened is reopened next time. Window size, selected view, theme, UI scale, panel widths and table settings are remembered. Status is never shown by colour alone: every badge has an icon and a word, and text meets WCAG AA contrast in every theme (checked by a test).

`--screenshot <file.png>` draws the window without taking focus, saves a PNG once the check has finished, and exits. The screenshots above were made this way; see `src/gui/mod.rs` for the environment variables that pick the view and theme.

## Project layout

```text
src/
  main.rs        entry point: CLI or dashboard
  cli.rs         clap definitions and subcommand dispatch
  engine.rs      parallel pipeline: fetch → sanitize → compliance → diff
  ssh.rs         live SSH collection (ssh2 + spawn_blocking)
  mock.rs        --mock transcript replay
  vendor.rs      Vendor trait, 18 drivers, prompt learning, terminal cleanup
  vendor_tests.rs  per-vendor transcript, prompt, mask and end-to-end tests
  compliance.rs  sanitizing and PASS/FAIL rules
  diff.rs        unified diff (similar) + colored output
  report.rs      terminal report
  inventory.rs   inventory.toml model and validation
  import/        inventory import: NetBox/Nautobot API, CSV, Ansible (YAML+INI), platform map
  secrets.rs     secret references (env, keychain, Vault, 1Password, file) and the resolver
  logins.rs      per-device credential sources and status (CLI + dashboard)
  http.rs        the one HTTPS client (certificates always verified)
  workspace.rs   locating and loading inventory/compliance files
  store.rs       inventory-relative file access (+ test samples)
  error.rs       typed errors (thiserror)
  phase.rs       per-device progress phases (used by the dashboard)
  gui/           eframe/egui dashboard
    app.rs         app shell: data, background jobs, actions, keyboard, persistence
    state.rs       UI state and actions (kept apart from drawing)
    model.rs       filtering, sorting, grouping, summaries (no drawing)
    theme.rs       design tokens, fonts, nine themes, contrast test
    widgets/       badges, buttons, chips, cards, banners, toasts
    views/         overview, devices, device, diff, compliance_matrix,
                   history, settings, command palette, dialogs, shell
    diffmodel.rs   whole-file diff with folds  highlight.rs  config highlighting
    history.rs     .netdrift/history JSON runs  export.rs  JSON / HTML export
    settings_io.rs comment-preserving inventory.toml edits (toml_edit)
assets/fonts/    Inter and JetBrains Mono (+ licences)
shots/           dashboard screenshots
assets/icon/     app icon
packaging/       Linux menu entry, macOS app bundle
tests/fixtures/  test data only, not part of the program
  demo/           5 recorded Cisco/Arista devices; multivendor/ has one per other
                  platform, import/ a recorded NetBox [source]
  ...             recorded API responses (Vault, NetBox, Nautobot), import samples
```

### Adding a vendor

Implement the `Vendor` trait in `src/vendor.rs`. Every method except `id` and `display_name` has a Cisco-style default, so you only override what differs:

| Method | Default | Override when |
|---|---|---|
| `id`, `display_name`, `aliases` | — / — / none | always / always / Netmiko names exist |
| `setup_commands` | `terminal length 0` | paging is turned off differently (or not at all) |
| `config_commands`, `config_plan` | `show running-config` | other command, or several steps (FortiGate VDOMs) |
| `prompt`, `prompt_from_greeting`, `prompt_preamble` | `host#` / `host>` | other prompt style (`<host>`, `[user@host] >`, `{master:0}` lines) |
| `pager` | `--More--` | other pager text |
| `login_quirk`, `username_suffix` | none | "Press any key" screens, MikroTik `+ct` |
| `needs_enable`, `enable_command`, `password_prompt` | no enable | the platform has a privileged mode |
| `default_ignore`, `default_mask` | none | dynamic header lines, re-encrypted secrets |
| `comment_prefix`, `min_timeout_secs` | `!`, none | `#` comments, slow CLIs |

```rust
pub struct NokiaSrl;

impl Vendor for NokiaSrl {
    fn id(&self) -> &'static str { "nokia_srl" }
    fn display_name(&self) -> &'static str { "Nokia SR Linux" }
    fn setup_commands(&self) -> &'static [&'static str] { &["environment cli-engine type basic"] }
    fn config_commands(&self) -> &'static [&'static str] { &["info flat"] }
    fn comment_prefix(&self) -> &'static str { "#" }
}
```

(This sketch has not been tested. Uncertain values in a new driver should be marked `// verify:`.)

Then:

1. Add the driver to `all()` in the same file. A test checks that ids and aliases are unique and that every pattern compiles.
2. Record a session as `tests/fixtures/demo/multivendor/mock/<device>.txt`, add the device and its golden file, and add a line to `EXAMPLES` in `src/vendor_tests.rs`. The test runs the transcript through the real dialog and checks the learned prompt and the first and last config lines.
3. Add the prompt style to `PROMPTS` and a dynamic line to `DYNAMIC` in the same file.
4. Add a row to the [Supported platforms](#supported-platforms) table, and say under the table how the driver was tested.

## Development

```bash
cargo test        # unit tests + end-to-end mock run
cargo clippy --all-targets -- -D warnings
cargo fmt
```

Jump hosts and ssh-agent login against real OpenSSH servers (three unprivileged `sshd` on loopback ports: bastion → bastion → fake Cisco device; needs `/usr/sbin/sshd`, `ssh-keygen` and `ssh-agent`, no Docker):

```bash
cargo test ssh_lab -- --ignored --nocapture
```

Dashboard performance with 500 mock devices:

```bash
cargo test -- --ignored generate_scale_inventory      # writes target/scale500/
cargo build --release
NETDRIFT_GUI_SCROLL_TEST=1 NETDRIFT_GUI_FRAME_STATS=1 \
  ./target/release/netdrift --screenshot target/scale500.png -i target/scale500/inventory.toml
```

On an Apple Silicon Mac this measured a mean CPU frame time of 0.44 ms (p95 0.52 ms) for the device list while scrolling, filtering and grouping, 1.7 ms for the overview and 2.6 ms for the full compliance matrix.

## Security notes

- Credentials (password, key passphrase, enable secret) are never stored in the inventory. They come from environment variables, the OS keychain, Vault, 1Password or private files, are fetched once per run into memory, and are never logged. The `Credentials` and `Secret` debug output redacts them. `file:` secrets readable by group or others are refused.
- HTTPS connections (Vault and later integrations) always verify certificates against the Mozilla root set plus an optional CA file. There is no option to turn this off.
- Masked values (`[sanitize] mask` and vendor masks such as FortiOS `ENC`) never reach diffs, reports or golden files. Everything else in the config is stored in clear text, so protect the golden folder.
- netdrift only reads. It never changes device configuration (no FortiGate console-output change, and PAN-OS is never put in configure mode).
- Host keys are verified against `known_hosts` before any credential is sent (see [Host key verification](#host-key-verification)). Keep the default `strict` policy in production. Use `accept-new` only for the first contact, and `off` only in labs.

## License

MIT. See [LICENSE](LICENSE).

Bundled fonts: [Inter](https://rsms.me/inter/) and [JetBrains Mono](https://www.jetbrains.com/lp/mono/), both under the SIL Open Font License 1.1 (texts in `assets/fonts/`). Icons: [Phosphor](https://phosphoricons.com/), MIT, via the `egui-phosphor` crate.
