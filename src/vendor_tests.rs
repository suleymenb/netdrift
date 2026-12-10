//! Multi-vendor tests: every driver's recorded session goes through the real
//! CLI dialog (`run_cli`, via the mock replay), prompts are learned for every
//! prompt style, the config is cut out exactly, and vendor ignore/mask
//! defaults behave.
//!
//! All of this runs on hand-written transcripts. None of it proves a driver
//! against real hardware.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::compliance::Compliance;
use crate::engine::{self, Mode, RunOptions, Status};
use crate::inventory::Device;
use crate::mock::{decode_escapes, replay};
use crate::vendor::{self, Vendor};
use crate::workspace;

fn driver(id: &str) -> &'static dyn Vendor {
    vendor::lookup(id).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn multivendor_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/demo/multivendor")
}

/// A transcript file without its `#!` directives (escapes decoded when asked).
fn transcript_body(path: &Path) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
    let escapes = text.lines().any(|l| l.trim() == "#! escapes = on");
    let body: String = text
        .lines()
        .filter(|l| !l.starts_with("#!"))
        .map(|l| format!("{l}\n"))
        .collect();
    if escapes {
        decode_escapes(&body)
    } else {
        body
    }
}

/// Replay `body` for a plain device of vendor `id`.
fn run(id: &str, body: &str) -> (String, Vec<String>) {
    run_device(&Device::for_test("dut", id), body)
}

fn run_device(device: &Device, body: &str) -> (String, Vec<String>) {
    let d = driver(&device.vendor);
    let plan = d.config_plan(device);
    replay(d, &plan, body, "test")
        .unwrap_or_else(|e| panic!("{} replay failed: {e}", device.vendor))
}

// ------------------------------------------------- example transcripts ----

/// (device, vendor, prompt logged, first config line, last config line)
const EXAMPLES: &[(&str, &str, &str, &str, &str)] = &[
    (
        "nx-core-01",
        "cisco_nxos",
        "nx-core-01#",
        "!Command: show running-config",
        "boot nxos bootflash:/nxos.9.3.10.bin",
    ),
    (
        "xr-pe-01",
        "cisco_iosxr",
        "RP/0/RSP0/CPU0:xr-pe-01#",
        "Wed Dec  9 08:14:52.384 UTC",
        "end",
    ),
    ("asa-fw-01", "cisco_asa", "asa-fw-01>", ": Saved", ": end"),
    (
        "ex-access-01",
        "juniper_junos",
        "netops@ex-access-01>",
        "## Last commit: 2026-12-09 07:51:12 UTC by netops",
        "set vlans WIFI vlan-id 40",
    ),
    (
        "cx-agg-01",
        "aruba_aoscx",
        "cx-agg-01#",
        "Current configuration:",
        "https-server vrf mgmt",
    ),
    (
        "aoss-acc-02",
        "aruba_aoss",
        "aoss-acc-02#",
        "Running configuration:",
        "password manager",
    ),
    (
        "mc-01",
        "aruba_aos",
        "(mc-01) [mynode] #",
        "Building Configuration...",
        "end",
    ),
    (
        "fgt-edge-01",
        "fortinet_fortios",
        "fgt-edge-01 #",
        "# ---- netdrift: global ----",
        "end",
    ),
    (
        "pa-fw-01",
        "paloalto_panos",
        "netops@pa-fw-01(active)>",
        "config {",
        "}",
    ),
    (
        "comware-sw-01",
        "hp_comware",
        "<comware-sw-01>",
        "#",
        "return",
    ),
    (
        "vrp-br-01",
        "huawei_vrp",
        "<AR-BR-01>",
        "[V300R021C10SPC100]",
        "return",
    ),
    (
        "mt-br-02",
        "mikrotik_routeros",
        "[netops@mt-br-02] >",
        "# 2026-12-09 08:14:58 by RouterOS 7.16.2",
        "add address=10.30.100.1",
    ),
    (
        "vyos-gw-01",
        "vyos",
        "vyos@vyos-gw-01:~$",
        "set interfaces ethernet eth0 address '198.51.100.110/30'",
        "set system time-zone 'Europe/Berlin'",
    ),
    (
        "os10-leaf-01",
        "dell_os10",
        "os10-leaf-01#",
        "! Version 10.5.4.2",
        " ip access-class MGMT-ONLY",
    ),
    (
        "exos-edge-01",
        "extreme_exos",
        "* exos-edge-01.5 #",
        "#",
        "enable log target syslog 10.30.100.20:514 vr VR-Mgmt local0",
    ),
    (
        "cp-gw-01",
        "checkpoint_gaia",
        "cp-gw-01>",
        "#",
        "set expert-password-hash $6$EXAMPLE2$notarealhashEXAMPLEONLYnotarealhash",
    ),
];

#[test]
fn every_new_vendor_has_an_example_transcript() {
    for d in vendor::all() {
        if matches!(d.id(), "cisco_ios" | "arista_eos") {
            continue; // covered by the 5-device demo in tests/fixtures/demo/
        }
        assert!(
            EXAMPLES.iter().any(|(_, v, ..)| *v == d.id()),
            "{} has no example transcript",
            d.id()
        );
    }
}

#[test]
fn example_transcripts_go_through_the_real_dialog() {
    let inventory = crate::inventory::Inventory::parse(
        &std::fs::read_to_string(multivendor_dir().join("inventory.toml")).unwrap(),
        "multivendor",
    )
    .unwrap();
    for (name, id, prompt, first, last) in EXAMPLES {
        let device = inventory
            .devices
            .iter()
            .find(|d| d.name == *name)
            .unwrap_or_else(|| panic!("{name} missing from the inventory"));
        assert_eq!(driver(&device.vendor).id(), *id, "{name}");
        let body = transcript_body(&multivendor_dir().join(format!("mock/{name}.txt")));
        let (config, log) = run_device(device, &body);

        // Prompt learned from the greeting.
        let expected = format!("prompt detected: {prompt}");
        assert!(log.iter().any(|l| l == &expected), "{name}: {log:#?}");

        // Exactly the config: first and last line, nothing from the terminal.
        let lines: Vec<&str> = config.lines().collect();
        assert_eq!(lines.first().copied(), Some(*first), "{name}: first line");
        assert_eq!(lines.last().copied(), Some(*last), "{name}: last line");
        assert!(!config.contains('\u{1b}'), "{name}: ANSI codes left");
        assert!(!config.contains('\r'), "{name}: carriage returns left");
        assert!(!config.contains("--More--"), "{name}: pager marker left");
        let d = driver(id);
        for line in &lines {
            assert!(
                !d.prompt().is_match(line.trim_end()) || line.starts_with('['),
                "{name}: prompt line left in config: {line:?}"
            );
            for cmd in d.setup_commands() {
                assert!(
                    !line.ends_with(cmd),
                    "{name}: echo of '{cmd}' left: {line:?}"
                );
            }
        }

        // Privileged mode is only attempted where it exists.
        let not_applicable = log
            .iter()
            .any(|l| l == "privileged mode: not applicable on this platform");
        assert_eq!(not_applicable, !d.needs_enable(), "{name}: {log:#?}");
    }
}

#[test]
fn asa_session_enters_enable_with_the_secret() {
    let body = transcript_body(&multivendor_dir().join("mock/asa-fw-01.txt"));
    let (_, log) = run("cisco_asa", &body);
    assert!(log
        .iter()
        .any(|l| l == "privileged mode: yes (entered via enable)"));
}

#[test]
fn aoss_login_screen_is_answered_in_the_example() {
    let body = transcript_body(&multivendor_dir().join("mock/aoss-acc-02.txt"));
    let (config, log) = run("aruba_aoss", &body);
    assert!(log.iter().any(|l| l.contains("press any key")), "{log:#?}");
    assert!(config.contains("vlan 99\n   name \"MGMT\"\n"));
}

#[test]
fn fortios_vdom_mode_collects_labelled_parts_and_keeps_indentation() {
    let mut device = Device::for_test("fgt", "fortinet_fortios");
    device.fortios_vdom_mode = true;
    device.vdoms = vec!["root".into(), "DMZ".into()];
    let body = transcript_body(&multivendor_dir().join("mock/fgt-edge-01.txt"));
    let (config, log) = run_device(&device, &body);
    let labels: Vec<&str> = config
        .lines()
        .filter(|l| l.starts_with("# ---- netdrift:"))
        .collect();
    assert_eq!(
        labels,
        [
            "# ---- netdrift: global ----",
            "# ---- netdrift: vdom root ----",
            "# ---- netdrift: vdom DMZ ----"
        ]
    );
    // The line printed right after `--More--` keeps its indentation.
    assert!(config.contains("    next\n    edit \"wan1\"\n"), "{config}");
    assert!(log.iter().any(|l| l == "sent: config global"));
    assert!(log.iter().any(|l| l == "sent: edit DMZ"));
    // Never the console-output workaround that changes the device config.
    assert!(!log.iter().any(|l| l.contains("set output standard")));
}

// --------------------------------------------------------- prompt styles --

#[test]
fn junos_master_and_primary_node_lines_are_tolerated() {
    for preamble in ["{master:0}", "{primary:node0}", "{backup}"] {
        let body = format!(
            "--- JUNOS 21.4R3-S5.4 Kernel 64-bit\n{preamble}\nnetops@ex1> set cli screen-length 0 \n\
             Screen length set to 0\n\n{preamble}\nnetops@ex1> set cli screen-width 0 \n\
             Screen width set to 0\n\n{preamble}\nnetops@ex1> show configuration | display set | no-more \n\
             set system host-name ex1\nset system services ssh protocol-version v2\n\n{preamble}\nnetops@ex1> "
        );
        let (config, log) = run("juniper_junos", &body);
        assert_eq!(
            config, "set system host-name ex1\nset system services ssh protocol-version v2\n",
            "{preamble}"
        );
        assert!(log.iter().any(|l| l == "prompt detected: netops@ex1>"));
    }
}

#[test]
fn fortigate_vdom_prompt_is_learned() {
    let body = "FGT60F (root) # show\nconfig system interface\n    edit \"port1\"\n        \
                set ip 192.0.2.1 255.255.255.0\n    next\nend\n\nFGT60F (root) # ";
    let (config, log) = run("fortinet_fortios", body);
    assert_eq!(
        config,
        "config system interface\n    edit \"port1\"\n        set ip 192.0.2.1 255.255.255.0\n    next\nend\n"
    );
    assert!(log.iter().any(|l| l == "prompt detected: FGT60F (root) #"));
}

#[test]
fn huawei_angle_bracket_prompt_is_learned() {
    let body = "Info: The max number of VTY users is 5.\n<HUAWEI>screen-length 0 temporary\n\
                Info: The configuration takes effect on the current user terminal interface only.\n\
                <HUAWEI>display current-configuration\n#\n sysname HUAWEI\n#\nreturn\n<HUAWEI>";
    let (config, log) = run("huawei_vrp", body);
    assert_eq!(config, "#\n sysname HUAWEI\n#\nreturn\n");
    assert!(log.iter().any(|l| l == "prompt detected: <HUAWEI>"));
}

#[test]
fn fortios_pager_is_erased_without_losing_indentation() {
    let body = decode_escapes(
        "FGT60F # show\nconfig system global\n    set hostname \"FGT60F\"\n--More-- \\r         \\r    \
         set timezone 28\nend\n\nFGT60F # ",
    );
    let (config, _) = run("fortinet_fortios", &body);
    assert_eq!(
        config,
        "config system global\n    set hostname \"FGT60F\"\n    set timezone 28\nend\n"
    );
}

/// (vendor, greeting, later prompt that must match, line that must not)
const PROMPTS: &[(&str, &str, &str, &str)] = &[
    ("cisco_ios", "\nhost#", "host(config-if)#", "other#"),
    (
        "fortinet_fortios",
        "\nFGT60F # ",
        "FGT60F (global) # ",
        "FGT60G # ",
    ),
    (
        "fortinet_fortios",
        "\nFGT60F (root) # ",
        "FGT60F # ",
        "    set alias \"FGT60F #\"",
    ),
    (
        "aruba_aos",
        "\n(host) [mynode] #",
        "(host) [mynode] (config) #",
        "(other) [mynode] #",
    ),
    (
        "huawei_vrp",
        "\n<HUAWEI>",
        "[HUAWEI-GigabitEthernet0/0/1]",
        "[V200R010C10SPC700]",
    ),
    ("hp_comware", "\n[H3C]", "<H3C>", "[H3C2]"),
    (
        "mikrotik_routeros",
        "\n[admin@MikroTik] > ",
        "[admin@MikroTik] /ip address> ",
        "[admin@Other] > ",
    ),
    (
        "juniper_junos",
        "\nuser@host>",
        "user@host#",
        "set system host-name host",
    ),
    (
        "paloalto_panos",
        "\nadmin@PA-VM(active)>",
        "admin@PA-VM(active)#",
        "admin@PA-VM2>",
    ),
    (
        "cisco_iosxr",
        "\nRP/0/RSP0/CPU0:router#",
        "RP/0/RSP0/CPU0:router(config)#",
        "RP/0/RSP0/CPU0:other#",
    ),
    (
        "vyos",
        "\nvyos@vyos:~$ ",
        "vyos@vyos# ",
        "set system host-name vyos",
    ),
    (
        "extreme_exos",
        "\n* X460G2.1 # ",
        "X460G2.2 # ",
        "* X460G3.1 # ",
    ),
    (
        "juniper_junos",
        "\n{master:0}\nuser@host> ",
        "user@host> ",
        "{master:0}",
    ),
];

#[test]
fn every_prompt_style_is_learned() {
    for (id, greeting, later, other) in PROMPTS {
        let d = driver(id);
        assert!(
            d.ends_with_prompt(greeting),
            "{id}: generic prompt misses {greeting:?}"
        );
        let learned = d
            .prompt_from_greeting(greeting)
            .unwrap_or_else(|| panic!("{id}: no prompt learned from {greeting:?}"));
        assert!(
            learned.is_match(&format!("x\n{greeting}")),
            "{id}: {greeting:?}"
        );
        assert!(learned.is_match(&format!("x\n{later}")), "{id}: {later:?}");
        assert!(
            !learned.is_match(&format!("x\n{other}")),
            "{id}: matched {other:?}"
        );
    }
}

// ---------------------------------------------------- ignore and masks ----

/// A line each vendor's `default_ignore` must drop.
const DYNAMIC: &[(&str, &str)] = &[
    (
        "cisco_ios",
        "! Last configuration change at 10:01:02 UTC Wed Dec 9 2026",
    ),
    (
        "arista_eos",
        "! Startup-config last modified at Tue Dec  8 18:30:44 2026 by admin",
    ),
    ("cisco_nxos", "!Time: Wed Dec  9 08:14:51 2026"),
    ("cisco_iosxr", "Wed Dec  9 08:14:52.384 UTC"),
    (
        "cisco_asa",
        "Cryptochecksum:5f0e8a7b1c2d3e4f5a6b7c8d9e0f1a2b",
    ),
    (
        "juniper_junos",
        "## Last commit: 2026-12-09 07:51:12 UTC by netops",
    ),
    ("aruba_aoscx", "Current configuration:"),
    (
        "aruba_aoss",
        "; JL260A Configuration Editor; Created on release #WC.16.11.0012",
    ),
    ("aruba_aos", "Building Configuration..."),
    ("fortinet_fortios", "#conf_file_ver=48211937542651"),
    (
        "huawei_vrp",
        "!Last configuration was updated at 2026-12-09 08:00:01+01:00",
    ),
    (
        "mikrotik_routeros",
        "# 2026-12-09 08:14:58 by RouterOS 7.16.2",
    ),
    (
        "dell_os10",
        "! Last configuration change at Dec  09 07:40:12 2026",
    ),
    (
        "checkpoint_gaia",
        "# Exported by netops on Wed Dec  9 08:15:03 2026",
    ),
];

#[test]
fn vendor_default_ignore_drops_dynamic_lines() {
    let on = Compliance::parse("", "t").unwrap();
    let off = Compliance::parse("[sanitize]\nuse_vendor_defaults = false\n", "t").unwrap();
    for d in vendor::all() {
        let sample = DYNAMIC.iter().find(|(id, _)| *id == d.id());
        if d.default_ignore().is_empty() {
            assert!(sample.is_none(), "{}: has no defaults to test", d.id());
            continue;
        }
        let (_, line) = sample.unwrap_or_else(|| panic!("{}: add a DYNAMIC sample", d.id()));
        let config = format!("hostname x\n{line}\nend\n");
        let s = on.sanitize_for(d, &config);
        assert_eq!(s.text, "hostname x\nend\n", "{}", d.id());
        assert_eq!(s.ignored, vec![(2, line.to_string())], "{}", d.id());
        // The switch turns the vendor list off.
        assert!(
            off.sanitize_for(d, &config).text.contains(line),
            "{}",
            d.id()
        );
    }
}

const FGT_A: &str = "config system admin\n    edit \"netops\"\n        set password ENC SH2nTx8EXAMPLEb6yq4sB0pUq=\n    next\nend\nconfig vpn ipsec phase1-interface\n    edit \"to-branch\"\n        set psksecret ENC kT3EXAMPLEqv8pW2nM6x=\n    next\nend\n";
const FGT_B: &str = "config system admin\n    edit \"netops\"\n        set password ENC SH2zzQ1OTHERc9ab7tT3eWq=\n    next\nend\nconfig vpn ipsec phase1-interface\n    edit \"to-branch\"\n        set psksecret ENC Pp0OTHERaa1bb2cc3dd4e=\n    next\nend\n";

#[test]
fn fortios_different_enc_values_are_not_drift() {
    let c = Compliance::parse("", "t").unwrap();
    let fgt = driver("fortinet_fortios");
    let a = c.sanitize_for(fgt, FGT_A).text;
    let b = c.sanitize_for(fgt, FGT_B).text;
    assert_eq!(a, b, "masked configs must be identical");
    assert!(a.contains("set password ENC <masked>"));
    let d = crate::diff::compute(&a, &b, "golden", "running", 3);
    assert_eq!((d.added, d.removed), (0, 0));
    // ... even with the vendor ignore list switched off: masks always apply.
    let off = Compliance::parse("[sanitize]\nuse_vendor_defaults = false\n", "t").unwrap();
    assert_eq!(
        off.sanitize_for(fgt, FGT_A).text,
        off.sanitize_for(fgt, FGT_B).text
    );
    // What update-golden writes never holds the secret.
    let golden = c.mask_for(fgt, FGT_A);
    assert!(
        !golden.contains("SH2nTx8") && !golden.contains("kT3EXAMPLE"),
        "{golden}"
    );
    assert_eq!(golden.lines().count(), FGT_A.lines().count());
}

#[test]
fn user_masks_cover_common_secrets() {
    let c = Compliance::parse(
        &std::fs::read_to_string(multivendor_dir().join("compliance.toml")).unwrap(),
        "multivendor",
    )
    .unwrap();
    let ios = driver("cisco_ios");
    let masked = c.mask_for(
        ios,
        "username admin privilege 15 secret 9 $9$abcdEXAMPLE$xyz\nsnmp-server community PUBLIC-RO RO\n",
    );
    assert_eq!(
        masked,
        "username admin privilege 15 secret 9 <masked>\nsnmp-server community <masked> RO\n"
    );
    let junos = driver("juniper_junos");
    let masked = c.mask_for(
        junos,
        "set system radius-server 10.0.0.1 secret \"$9$EXAMPLEonly\"\nset snmp community CAMPUS authorization read-only\n",
    );
    assert_eq!(
        masked,
        "set system radius-server 10.0.0.1 secret \"<masked>\"\nset snmp community <masked> authorization read-only\n"
    );
}

#[test]
fn rule_vendor_aliases_are_canonicalised() {
    let c = Compliance::parse(
        "[[rule]]\nname = 'x'\npattern = '^a$'\nvendors = ['juniper', 'hp_procurve']\n",
        "t",
    )
    .unwrap();
    assert_eq!(c.rules[0].vendors, ["juniper_junos", "aruba_aoss"]);
    assert_eq!(c.evaluate("juniper_junos", "a\n").len(), 1);
    assert_eq!(c.evaluate("cisco_ios", "a\n").len(), 0);
}

#[test]
fn needs_enable_only_where_the_platform_has_it() {
    for id in [
        "cisco_ios",
        "cisco_asa",
        "arista_eos",
        "aruba_aoss",
        "aruba_aoscx",
        "aruba_aos",
        "dell_os10",
    ] {
        assert!(driver(id).needs_enable(), "{id}");
    }
    for id in [
        "juniper_junos",
        "fortinet_fortios",
        "paloalto_panos",
        "mikrotik_routeros",
        "vyos",
    ] {
        assert!(!driver(id).needs_enable(), "{id}");
    }
}

#[test]
fn panos_reads_running_config_in_operational_mode_with_a_long_timeout() {
    let pa = driver("paloalto_panos");
    assert_eq!(pa.config_commands(), ["show config running"]);
    let plan = pa.config_plan(&Device::for_test("pa", "paloalto_panos"));
    assert!(plan.iter().all(|s| !s.command().starts_with("configure")));
    assert!(pa.min_timeout_secs() >= 120);
}

// ------------------------------------------------------------ end to end --

fn mock_opts() -> RunOptions {
    RunOptions {
        mode: Mode::Mock,
        concurrency: None,
        timeout_secs: None,
        context_lines: None,
        devices: Vec::new(),
        host_key_checking: None,
    }
}

#[tokio::test]
async fn multivendor_example_mock_run() {
    let ws = workspace::load(Some(&multivendor_dir().join("inventory.toml")), None).unwrap();
    let summary = engine::run_check(Arc::new(ws), mock_opts(), None)
        .await
        .unwrap();
    let expected = [
        ("nx-core-01", Status::DriftDetected),
        ("xr-pe-01", Status::Ok),
        ("asa-fw-01", Status::Ok),
        ("ex-access-01", Status::DriftDetected),
        ("cx-agg-01", Status::Ok),
        ("aoss-acc-02", Status::Ok),
        ("mc-01", Status::Ok),
        ("fgt-edge-01", Status::Ok),
        ("pa-fw-01", Status::ComplianceFail),
        ("comware-sw-01", Status::DriftDetected),
        ("vrp-br-01", Status::Ok),
        ("mt-br-02", Status::ComplianceFail),
        ("vyos-gw-01", Status::Ok),
        ("os10-leaf-01", Status::Ok),
        ("exos-edge-01", Status::Ok),
        ("cp-gw-01", Status::Ok),
    ];
    assert_eq!(summary.devices.len(), expected.len());
    for (name, status) in expected {
        let report = summary.devices.iter().find(|d| d.name == name).unwrap();
        assert_eq!(report.status, status, "{name}: {:#?}", report.log);
    }
    let failed_rule = |name: &str| {
        let report = summary.devices.iter().find(|d| d.name == name).unwrap();
        report
            .rules
            .iter()
            .filter(|r| !r.passed)
            .map(|r| r.name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        failed_rule("pa-fw-01"),
        ["PAN-OS: HTTP disabled on management"]
    );
    assert_eq!(
        failed_rule("mt-br-02"),
        ["RouterOS: telnet service disabled"]
    );
    // The FortiGate's ENC values differ from the golden file; masked, they are no drift.
    let fgt = summary
        .devices
        .iter()
        .find(|d| d.name == "fgt-edge-01")
        .unwrap();
    assert!(fgt.running.contains("ENC <masked>") && !fgt.running.contains("SH2nTx8"));
    assert_eq!(summary.exit_code(), 1);
}

#[test]
fn multivendor_golden_files_hold_no_fortios_secrets() {
    let enc = regex::Regex::new(r"\bENC\s+(\S+)").unwrap();
    for entry in std::fs::read_dir(multivendor_dir().join("golden")).unwrap() {
        let path = entry.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        for caps in enc.captures_iter(&text) {
            assert_eq!(&caps[1], "<masked>", "{path:?}");
        }
    }
}

#[tokio::test]
async fn update_golden_masks_fortios_secrets() {
    let dir = tempfile::tempdir().unwrap();
    let src = multivendor_dir();
    std::fs::create_dir_all(dir.path().join("mock")).unwrap();
    std::fs::copy(
        src.join("mock/fgt-edge-01.txt"),
        dir.path().join("mock/fgt-edge-01.txt"),
    )
    .unwrap();
    std::fs::write(dir.path().join("compliance.toml"), "").unwrap();
    std::fs::write(
        dir.path().join("inventory.toml"),
        "[[device]]\nname = \"fgt-edge-01\"\nhost = \"192.0.2.9\"\nvendor = \"fortios\"\n\
         golden = \"golden/fgt-edge-01.cfg\"\nfortios_vdom_mode = true\nvdoms = [\"root\", \"DMZ\"]\n",
    )
    .unwrap();
    let ws = Arc::new(workspace::load(Some(&dir.path().join("inventory.toml")), None).unwrap());
    let update = engine::update_golden(ws.clone(), mock_opts())
        .await
        .unwrap();
    assert_eq!(update.exit_code(), 0);
    let golden = std::fs::read_to_string(dir.path().join("golden/fgt-edge-01.cfg")).unwrap();
    assert!(golden.contains("set password ENC <masked>"), "{golden}");
    assert!(golden.contains("set psksecret ENC <masked>"));
    assert!(!golden.contains("SH2nTx8") && !golden.contains("kT3EXAMPLE"));
    // And the next check is clean.
    let summary = engine::run_check(ws, mock_opts(), None).await.unwrap();
    assert_eq!(summary.devices[0].status, Status::Ok);
}
