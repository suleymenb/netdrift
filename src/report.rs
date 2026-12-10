//! Human-readable terminal output.

use colored::{ColoredString, Colorize};

use crate::diff;
use crate::engine::{CheckSummary, DeviceReport, Status, UpdateSummary};
use crate::workspace::Workspace;

const RULE: &str = "────────────────────────────────────────────────────────────────────────";

fn status_badge(status: Status) -> ColoredString {
    let label = status.label();
    match status {
        Status::Ok => label.green().bold(),
        Status::DriftDetected => label.yellow().bold(),
        Status::ComplianceFail => label.red().bold(),
        Status::ConnectionError => label.magenta().bold(),
    }
}

fn header(command: &str, mode: &str, devices: usize, ws: &Workspace) {
    println!(
        "{} {}  {}",
        "netdrift".cyan().bold(),
        env!("CARGO_PKG_VERSION").dimmed(),
        format!(
            "{command} · {mode} mode · {devices} device(s) · inventory {} · rules {}",
            ws.inventory_label, ws.compliance_label
        )
        .dimmed()
    );
    println!();
}

/// Print the result of `netdrift check`.
pub fn print_check(summary: &CheckSummary, ws: &Workspace, quiet: bool, show_diff: bool) {
    header("check", summary.mode.label(), summary.devices.len(), ws);
    let name_w = summary
        .devices
        .iter()
        .map(|d| d.name.len())
        .max()
        .unwrap_or(8)
        .max(8);
    let addr_w = summary
        .devices
        .iter()
        .map(|d| d.address.len())
        .max()
        .unwrap_or(8)
        .max(8);
    let vendor_w = summary
        .devices
        .iter()
        .map(|d| d.vendor_name.chars().count())
        .max()
        .unwrap_or(10)
        .max(10);

    for device in &summary.devices {
        print_device(device, name_w, addr_w, vendor_w, quiet, show_diff);
    }

    println!("{}", RULE.dimmed());
    let part = |n: usize, label: &str, color: fn(&str) -> ColoredString| {
        let text = format!("{n} {label}");
        if n > 0 {
            color(&text)
        } else {
            text.dimmed()
        }
    };
    println!(
        "{} devices   {}   {}   {}   {}   {}",
        summary.devices.len().to_string().bold(),
        part(summary.count(Status::Ok), "ok", |s| s.green()),
        part(summary.count(Status::DriftDetected), "drift", |s| s
            .yellow()),
        part(
            summary.count(Status::ComplianceFail),
            "compliance fail",
            |s| s.red()
        ),
        part(
            summary.count(Status::ConnectionError),
            "connection error",
            |s| s.magenta()
        ),
        format!("in {:.2}s", summary.elapsed_ms as f64 / 1000.0).dimmed()
    );
    if summary.exit_code() == 0 {
        println!(
            "{} {}",
            "Result:".bold(),
            "PASS — exit code 0".green().bold()
        );
    } else {
        println!(
            "{} {}",
            "Result:".bold(),
            format!(
                "FAIL — {} of {} device(s) need attention, exit code 1",
                summary.failures(),
                summary.devices.len()
            )
            .red()
            .bold()
        );
    }
}

fn print_device(
    d: &DeviceReport,
    name_w: usize,
    addr_w: usize,
    vendor_w: usize,
    quiet: bool,
    show_diff: bool,
) {
    println!(
        "{}  {}  {}  {}  {}",
        format!("{:<name_w$}", d.name).bold(),
        format!("{:<addr_w$}", d.address).dimmed(),
        format!("{:<vendor_w$}", d.vendor_name).dimmed(),
        status_badge(d.status),
        format!("{} ms", d.elapsed_ms).dimmed()
    );
    let pad = "    ";

    for warning in &d.warnings {
        println!(
            "{pad}{}     {}",
            "warning".yellow().bold(),
            warning.yellow()
        );
    }

    if let Some(err) = &d.error {
        println!("{pad}{} {}", "error".magenta().bold(), err);
        println!();
        return;
    }

    // Compliance
    if !d.rules.is_empty() {
        let passed = d.rules_passed();
        let summary = format!("{passed}/{} rules passed", d.rules.len());
        println!(
            "{pad}{}  {}",
            "compliance".bold(),
            if passed == d.rules.len() {
                summary.green()
            } else {
                summary.red()
            }
        );
        for rule in &d.rules {
            if rule.passed && quiet {
                continue;
            }
            if rule.passed {
                println!("{pad}  {}  {}", "PASS".green().bold(), rule.name);
            } else {
                println!(
                    "{pad}  {}  {} {}",
                    "FAIL".red().bold(),
                    rule.name,
                    format!("— {}", rule.detail).red()
                );
            }
        }
    }

    // Drift
    if d.golden_missing {
        println!(
            "{pad}{}       {}",
            "drift".bold(),
            format!(
                "no golden config at {} — run `netdrift update-golden -d {}` to create it",
                d.golden, d.name
            )
            .yellow()
        );
    } else if let Some(diff) = &d.diff {
        if diff.has_changes() {
            println!(
                "{pad}{}       {} {} {}",
                "drift".bold(),
                format!("+{}", diff.added).green(),
                format!("-{}", diff.removed).red(),
                format!("line(s) vs {}", d.golden).dimmed()
            );
            if show_diff && !quiet {
                diff::print_colored(diff, "      ");
            }
        } else {
            println!(
                "{pad}{}       {}",
                "drift".bold(),
                "none — matches golden config".green()
            );
        }
    }
    if !d.ignored_lines.is_empty() && !quiet {
        println!(
            "{pad}{}   {}",
            "sanitized".bold(),
            format!("{} dynamic line(s) ignored", d.ignored_lines.len()).dimmed()
        );
    }
    println!();
}

/// Print the result of `netdrift update-golden`.
pub fn print_update(summary: &UpdateSummary, ws: &Workspace) {
    header(
        "update-golden",
        summary.mode.label(),
        summary.devices.len(),
        ws,
    );
    let name_w = summary
        .devices
        .iter()
        .map(|d| d.name.len())
        .max()
        .unwrap_or(8)
        .max(8);
    for d in &summary.devices {
        match &d.outcome {
            Ok(lines) => println!(
                "{}  {}  → {} {}",
                "SAVED ".green().bold(),
                format!("{:<name_w$}", d.name).bold(),
                d.path,
                format!("({lines} lines, {} ms)", d.elapsed_ms).dimmed()
            ),
            Err(e) => println!(
                "{}  {}  {}",
                "FAILED".red().bold(),
                format!("{:<name_w$}", d.name).bold(),
                e.red()
            ),
        }
    }
    println!("{}", RULE.dimmed());
    let failed = summary
        .devices
        .iter()
        .filter(|d| d.outcome.is_err())
        .count();
    let saved = summary.devices.len() - failed;
    let line = format!(
        "{saved} golden config(s) saved, {failed} failed in {:.2}s",
        summary.elapsed_ms as f64 / 1000.0
    );
    if failed == 0 {
        println!("{}", line.green().bold());
    } else {
        println!("{} {}", line.red().bold(), "(exit code 1)".dimmed());
    }
}

/// Print `netdrift secrets`: where each login comes from and whether it
/// resolved. Values are never printed.
pub fn print_secrets(
    rows: &[(String, Vec<crate::logins::FieldStatus>)],
    ws: &Workspace,
    offline: bool,
) {
    use crate::secrets::CheckState;
    let mode = if offline { "offline" } else { "full lookup" };
    header("secrets", mode, rows.len(), ws);
    for (device, fields) in rows {
        let via = ws
            .inventory
            .devices
            .iter()
            .find(|d| &d.name == device)
            .map(|d| crate::logins::via(ws, d))
            .unwrap_or_default();
        if via.is_empty() {
            println!("{}", device.bold());
        } else {
            println!("{}  {}", device.bold(), format!("via {via}").dimmed());
        }
        for f in fields {
            let who = if f.owner == "device" {
                String::new()
            } else {
                format!("{} ", f.owner)
            };
            let state = match &f.state {
                CheckState::Resolved => "resolved".green(),
                CheckState::NotChecked => "not checked".dimmed(),
                CheckState::Missing(w) | CheckState::Failed(w) if f.optional => {
                    format!("unused (optional): {w}").dimmed()
                }
                CheckState::Missing(w) => format!("missing: {w}").yellow(),
                CheckState::Failed(w) => format!("failed: {w}").red(),
            };
            println!(
                "  {:<34} {:<40} {}",
                format!("{who}{}", f.field),
                f.source.dimmed(),
                state
            );
        }
    }
    let problems = rows
        .iter()
        .flat_map(|(_, f)| f)
        .filter(|f| f.is_problem())
        .count();
    println!();
    if problems == 0 {
        println!("{}", "Every credential resolved.".green().bold());
    } else {
        println!(
            "{}",
            format!("{problems} credential(s) could not be resolved.")
                .red()
                .bold()
        );
    }
}

/// Print the result of `netdrift inventory import` (to stderr with
/// `--print`, so stdout stays a clean inventory file).
pub fn print_import(
    report: &crate::import::ImportReport,
    written: Option<&[std::path::PathBuf]>,
    to_stderr: bool,
) {
    let mut out = String::new();
    let name_w = report
        .devices
        .iter()
        .map(|d| d.name.len())
        .max()
        .unwrap_or(4)
        .max(4);
    out.push_str(&format!(
        "{} {}\n\n",
        "netdrift".cyan().bold(),
        format!("inventory import · {}", report.source).dimmed()
    ));
    for d in &report.devices {
        let host = match d.port {
            Some(p) => crate::inventory::address(&d.host, p),
            None => d.host.clone(),
        };
        out.push_str(&format!(
            "  {} {:<name_w$}  {:<22} {:<18} {}\n",
            "+".green(),
            d.name,
            host,
            d.vendor,
            d.tags.join(", ").dimmed()
        ));
    }
    if !report.skipped.is_empty() {
        out.push_str(&format!("\n{}\n", "Skipped:".yellow().bold()));
        for s in &report.skipped {
            out.push_str(&format!("  {} {}: {}\n", "-".yellow(), s.name, s.reason));
        }
    }
    for n in &report.notes {
        out.push_str(&format!("\n{} {n}\n", "note:".dimmed()));
    }
    let mut jumps: Vec<&str> = report
        .devices
        .iter()
        .filter_map(|d| d.extra.get("jump").map(String::as_str))
        .collect();
    jumps.sort_unstable();
    jumps.dedup();
    for j in jumps {
        out.push_str(&format!(
            "\n{} devices use jump host '{j}': fill in its [[jump]] table (host is CHANGE-ME)\n",
            "note:".yellow()
        ));
    }
    out.push_str(&format!(
        "\n{} device(s) imported, {} skipped.\n",
        report.devices.len(),
        report.skipped.len()
    ));
    if let Some(files) = written {
        for f in files {
            out.push_str(&format!("{} {}\n", "wrote".green(), f.display()));
        }
        if let Some(inv) = files.first() {
            out.push_str(&format!(
                "Next: netdrift update-golden -i {}   (stores today's configs as the baseline)\n",
                inv.display()
            ));
        }
    }
    if to_stderr {
        eprint!("{out}");
    } else {
        print!("{out}");
    }
}
