//! Exports of the current report: JSON (exactly what `netdrift check --json`
//! prints) and a standalone HTML page with the dashboard's look, for sharing
//! with colleagues and auditors. No external files, scripts or fonts.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use super::history::format_utc;
use super::model::{needs_attention, reason, StatusKey};
use crate::compliance::Rule;
use crate::diff::LineKind;
use crate::engine::{CheckSummary, DeviceReport, Status};

pub fn json(summary: &CheckSummary) -> Result<String, String> {
    serde_json::to_string_pretty(summary).map_err(|e| e.to_string())
}

/// Where exports go: `<inventory folder>/.netdrift/exports`, or the current
/// directory for in-memory test data.
pub fn export_dir(base: Option<&Path>) -> PathBuf {
    match base {
        Some(b) => b.join(".netdrift").join("exports"),
        None => std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("netdrift-exports"),
    }
}

pub fn write(dir: &Path, name: &str, content: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join(name);
    std::fs::write(&path, content).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn status_class(s: StatusKey) -> &'static str {
    match s {
        StatusKey::Ok => "ok",
        StatusKey::Drift => "drift",
        StatusKey::Compliance => "fail",
        StatusKey::Error => "error",
        StatusKey::Pending => "pending",
    }
}

/// Text symbols stand in for the dashboard's icons, so the page needs no font.
fn status_symbol(s: StatusKey) -> &'static str {
    match s {
        StatusKey::Ok => "✓",
        StatusKey::Drift => "±",
        StatusKey::Compliance => "✕",
        StatusKey::Error => "!",
        StatusKey::Pending => "…",
    }
}

fn badge(s: Status) -> String {
    let k = StatusKey::from(s);
    format!(
        "<span class=\"badge {}\"><span aria-hidden=\"true\">{}</span> {}</span>",
        status_class(k),
        status_symbol(k),
        k.badge()
    )
}

const CSS: &str = r#"
:root{--bg:#0d1015;--surface:#14181f;--raised:#1b2029;--border:#282e39;--text:#e6eaf0;--muted:#9ea8b6;--faint:#8690a0;--accent:#979fff;
--ok:#46be5a;--drift:#d7a02d;--fail:#fa645c;--error:#e16eac;--add:#163021;--del:#3a1b1e}
@media (prefers-color-scheme: light){:root{--bg:#f5f6f8;--surface:#fff;--raised:#fff;--border:#dee2e8;--text:#14171c;--muted:#555e6c;--faint:#646d7a;--accent:#3f4ac4;
--ok:#147330;--drift:#8c5c00;--fail:#be1e2a;--error:#aa2c76;--add:#dcf7e2;--del:#fde8e7}}
*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--text);font:14px/1.5 Inter,-apple-system,"Segoe UI",Roboto,sans-serif}
main{max-width:1200px;margin:0 auto;padding:32px 24px}h1{font-size:24px;margin:0 0 4px}h2{font-size:17px;margin:32px 0 12px}
.muted{color:var(--muted)}.cards{display:grid;grid-template-columns:repeat(auto-fit,minmax(150px,1fr));gap:12px;margin-top:24px}
.card{background:var(--surface);border:1px solid var(--border);border-radius:10px;padding:14px 16px}.card .n{font-size:28px;font-weight:600}
.card .l{color:var(--muted);font-size:12px;text-transform:uppercase;letter-spacing:.04em}
table{width:100%;border-collapse:collapse;background:var(--surface);border:1px solid var(--border);border-radius:10px;overflow:hidden}
th,td{text-align:left;padding:8px 12px;border-bottom:1px solid var(--border);vertical-align:top}th{color:var(--muted);font-weight:500;font-size:12px}
.badge{display:inline-block;padding:1px 8px;border-radius:999px;font-size:12px;font-weight:600;white-space:nowrap}
.ok{color:var(--ok);background:color-mix(in srgb,var(--ok) 14%,transparent)}.drift{color:var(--drift);background:color-mix(in srgb,var(--drift) 14%,transparent)}
.fail{color:var(--fail);background:color-mix(in srgb,var(--fail) 14%,transparent)}.error{color:var(--error);background:color-mix(in srgb,var(--error) 14%,transparent)}
.pending{color:var(--muted)}code,pre{font:12.5px/1.45 "JetBrains Mono",ui-monospace,Menlo,Consolas,monospace}
pre{margin:0;background:var(--surface);border:1px solid var(--border);border-radius:8px;padding:10px 0;overflow:auto}
pre span{display:block;padding:0 12px;white-space:pre}pre .a{background:var(--add)}pre .r{background:var(--del)}pre .h{color:var(--accent)}
details{background:var(--surface);border:1px solid var(--border);border-radius:10px;margin:10px 0;padding:0 16px}
summary{cursor:pointer;padding:12px 0;font-weight:600;display:flex;gap:10px;align-items:center}details[open] summary{border-bottom:1px solid var(--border);margin-bottom:12px}
.m td{text-align:center;padding:4px}.m th.r{writing-mode:vertical-rl;transform:rotate(180deg);font-size:11px;padding:8px 4px}
.na{color:var(--faint)}footer{margin-top:40px;color:var(--faint);font-size:12px}
"#;

/// A standalone HTML report.
pub fn html(summary: &CheckSummary, inventory: &str, rules: &[Rule], generated_ms: u64) -> String {
    let mut h = String::new();
    let count = |k: StatusKey| {
        summary
            .devices
            .iter()
            .filter(|d| StatusKey::from(d.status) == k)
            .count()
    };
    let _ = write!(
        h,
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>netdrift report · {}</title><style>{CSS}</style></head><body><main>",
        esc(inventory)
    );
    let verdict = if summary.exit_code() == 0 {
        "<span class=\"badge ok\">✓ PASS</span>".to_string()
    } else {
        format!(
            "<span class=\"badge fail\">✕ FAIL</span> <span class=\"muted\">{} of {} devices need attention</span>",
            summary.failures(),
            summary.devices.len()
        )
    };
    let _ = write!(
        h,
        "<h1>netdrift report</h1><div class=\"muted\">{} · {} mode · {:.2} s · generated {}</div><p>{verdict}</p>",
        esc(inventory),
        summary.mode.label(),
        summary.elapsed_ms as f64 / 1000.0,
        format_utc(generated_ms)
    );

    h.push_str("<div class=\"cards\">");
    let _ = write!(
        h,
        "<div class=\"card\"><div class=\"l\">Devices</div><div class=\"n\">{}</div></div>",
        summary.devices.len()
    );
    for k in [
        StatusKey::Ok,
        StatusKey::Drift,
        StatusKey::Compliance,
        StatusKey::Error,
    ] {
        let _ = write!(
            h,
            "<div class=\"card\"><div class=\"l\">{} {}</div><div class=\"n {}\" style=\"background:none\">{}</div></div>",
            status_symbol(k),
            k.label(),
            status_class(k),
            count(k)
        );
    }
    h.push_str("</div>");

    let attention = needs_attention(summary.devices.iter());
    if !attention.is_empty() {
        h.push_str(
            "<h2>Needs attention</h2><table><tr><th>Device</th><th>Status</th><th>Reason</th></tr>",
        );
        for r in attention {
            let _ = write!(
                h,
                "<tr><td><a href=\"#{0}\" style=\"color:inherit\">{0}</a></td><td>{1}</td><td>{2}</td></tr>",
                esc(&r.name),
                badge(r.status),
                esc(&reason(r))
            );
        }
        h.push_str("</table>");
    }

    if !rules.is_empty() {
        h.push_str("<h2>Compliance matrix</h2><div style=\"overflow:auto\"><table class=\"m\"><tr><th>Device</th>");
        for rule in rules {
            let _ = write!(h, "<th class=\"r\" title=\"{0}\">{0}</th>", esc(&rule.name));
        }
        h.push_str("</tr>");
        for d in &summary.devices {
            let _ = write!(h, "<tr><td style=\"text-align:left\">{}</td>", esc(&d.name));
            for rule in rules {
                let cell = d.rules.iter().find(|r| r.name == rule.name);
                let (class, sym, label) = match cell {
                    _ if d.error.is_some() => ("na", "·", "not evaluated"),
                    Some(r) if r.passed => ("ok", "✓", "pass"),
                    Some(_) => ("fail", "✕", "fail"),
                    None => ("na", "–", "not applicable"),
                };
                let _ = write!(
                    h,
                    "<td class=\"{class}\" title=\"{}: {label}\" style=\"background:none\">{sym}</td>",
                    esc(&rule.name)
                );
            }
            h.push_str("</tr>");
        }
        h.push_str("</table></div>");
    }

    h.push_str("<h2>Devices</h2>");
    for d in &summary.devices {
        device_section(&mut h, d);
    }
    let _ = write!(
        h,
        "<footer>Generated by netdrift {} · secrets masked by [sanitize] mask rules never appear in this report.</footer></main></body></html>",
        env!("CARGO_PKG_VERSION")
    );
    h
}

fn device_section(h: &mut String, d: &DeviceReport) {
    let open = if d.status.is_failure() { " open" } else { "" };
    let _ = write!(
        h,
        "<details id=\"{0}\"{open}><summary>{1} {0} <span class=\"muted\" style=\"font-weight:400\">{2} · {3} · {4} ms</span></summary>",
        esc(&d.name),
        badge(d.status),
        esc(&d.address),
        esc(&d.vendor_name),
        d.elapsed_ms
    );
    let _ = write!(h, "<p class=\"muted\">{}</p>", esc(&reason(d)));
    if let Some(e) = &d.error {
        let _ = write!(h, "<pre><span>{}</span></pre>", esc(e));
    }
    if !d.rules.is_empty() {
        h.push_str("<table><tr><th>Result</th><th>Rule</th><th>Pattern</th><th>Detail</th></tr>");
        for r in &d.rules {
            let _ = write!(
                h,
                "<tr><td>{}</td><td>{}<div class=\"muted\">{}</div></td><td><code>{} /{}/</code></td><td><code>{}</code></td></tr>",
                if r.passed {
                    "<span class=\"badge ok\">✓ PASS</span>"
                } else {
                    "<span class=\"badge fail\">✕ FAIL</span>"
                },
                esc(&r.name),
                esc(r.description.as_deref().unwrap_or("")),
                r.mode.label(),
                esc(&r.pattern),
                esc(&r.detail)
            );
        }
        h.push_str("</table>");
    }
    if let Some(diff) = d.diff.as_ref().filter(|x| x.has_changes()) {
        let _ = write!(
            h,
            "<p class=\"muted\">Drift: +{} −{} lines vs {}</p><pre>",
            diff.added,
            diff.removed,
            esc(&d.golden)
        );
        for hunk in &diff.hunks {
            let _ = write!(h, "<span class=\"h\">{}</span>", esc(&hunk.header));
            for line in &hunk.lines {
                let (class, sign) = match line.kind {
                    LineKind::Added => ("a", '+'),
                    LineKind::Removed => ("r", '-'),
                    LineKind::Context => ("", ' '),
                };
                let _ = write!(
                    h,
                    "<span class=\"{class}\">{sign} {}</span>",
                    esc(&line.text)
                );
            }
        }
        h.push_str("</pre>");
    }
    h.push_str("<p></p></details>");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Mode;
    use crate::gui::model::tests::report;

    #[test]
    fn html_is_standalone_and_escaped() {
        let mut bad = report("r<1>", Status::DriftDetected);
        bad.error = None;
        let summary = CheckSummary {
            mode: Mode::Mock,
            elapsed_ms: 1234,
            devices: vec![bad, report("ok-1", Status::Ok)],
        };
        let page = html(&summary, "inv & co", &[], 0);
        assert!(page.starts_with("<!doctype html>"));
        assert!(page.contains("r&lt;1&gt;") && !page.contains("r<1>"));
        assert!(page.contains("inv &amp; co"));
        assert!(!page.contains("<script") && !page.contains("<link"));
        assert!(page.contains("±</span> DRIFT"));
        let j = json(&summary).unwrap();
        assert_eq!(j, serde_json::to_string_pretty(&summary).unwrap());
    }
}
