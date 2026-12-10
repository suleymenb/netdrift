//! Run history: every check run from the dashboard is saved as one JSON file
//! in `.netdrift/history/` next to the inventory (the last 100 are kept), so
//! trends and status changes can be shown and runs compared.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::model::{Counts, StatusKey};
use crate::engine::{CheckSummary, Mode, Status};

/// How many runs are kept on disk.
pub const LIMIT: usize = 100;
const FORMAT_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryDevice {
    pub name: String,
    pub vendor: String,
    pub status: Status,
    pub rules_passed: usize,
    pub rules_total: usize,
    #[serde(default)]
    pub failed_rules: Vec<String>,
    pub added: usize,
    pub removed: usize,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryRun {
    pub version: u32,
    /// Unix time in milliseconds when the run finished (also the id).
    pub id: u64,
    pub mode: Mode,
    pub elapsed_ms: u64,
    pub inventory: String,
    pub counts: Counts,
    pub devices: Vec<HistoryDevice>,
}

impl HistoryRun {
    pub fn from_summary(summary: &CheckSummary, inventory: &str, finished_ms: u64) -> Self {
        let mut counts = Counts::default();
        let devices = summary
            .devices
            .iter()
            .map(|d| {
                counts.add(StatusKey::from(d.status));
                let (added, removed) = d.diff.as_ref().map_or((0, 0), |x| (x.added, x.removed));
                HistoryDevice {
                    name: d.name.clone(),
                    vendor: d.vendor_name.clone(),
                    status: d.status,
                    rules_passed: d.rules_passed(),
                    rules_total: d.rules.len(),
                    failed_rules: d
                        .rules
                        .iter()
                        .filter(|r| !r.passed)
                        .map(|r| r.name.clone())
                        .collect(),
                    added,
                    removed,
                    error: d.error.clone(),
                }
            })
            .collect();
        HistoryRun {
            version: FORMAT_VERSION,
            id: finished_ms,
            mode: summary.mode,
            elapsed_ms: summary.elapsed_ms,
            inventory: inventory.to_string(),
            counts,
            devices,
        }
    }

    pub fn device(&self, name: &str) -> Option<&HistoryDevice> {
        self.devices.iter().find(|d| d.name == name)
    }
}

/// A device whose status differs between two runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub device: String,
    pub before: Option<Status>,
    pub after: Option<Status>,
}

/// Devices whose status changed from `before` to `after`.
pub fn changes(before: &HistoryRun, after: &HistoryRun) -> Vec<Change> {
    let mut out = Vec::new();
    for d in &after.devices {
        let prev = before.device(&d.name).map(|p| p.status);
        if prev != Some(d.status) {
            out.push(Change {
                device: d.name.clone(),
                before: prev,
                after: Some(d.status),
            });
        }
    }
    for d in &before.devices {
        if after.device(&d.name).is_none() {
            out.push(Change {
                device: d.name.clone(),
                before: Some(d.status),
                after: None,
            });
        }
    }
    out
}

/// Per-device comparison between an earlier run and the current one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comparison {
    pub device: String,
    pub before: Option<HistoryDevice>,
    pub after: Option<HistoryDevice>,
    /// Rules failing now that passed (or did not exist) before.
    pub new_failures: Vec<String>,
    /// Rules that failed before and pass now.
    pub fixed: Vec<String>,
}

pub fn compare(before: &HistoryRun, after: &HistoryRun) -> Vec<Comparison> {
    let mut names: Vec<&str> = after
        .devices
        .iter()
        .chain(&before.devices)
        .map(|d| d.name.as_str())
        .collect();
    names.sort_unstable();
    names.dedup();
    names
        .into_iter()
        .filter_map(|name| {
            let b = before.device(name).cloned();
            let a = after.device(name).cloned();
            if b == a {
                return None;
            }
            let failing = |d: &Option<HistoryDevice>| -> Vec<String> {
                d.as_ref()
                    .map(|d| d.failed_rules.clone())
                    .unwrap_or_default()
            };
            let (fb, fa) = (failing(&b), failing(&a));
            Some(Comparison {
                device: name.to_string(),
                new_failures: fa.iter().filter(|r| !fb.contains(r)).cloned().collect(),
                fixed: fb.iter().filter(|r| !fa.contains(r)).cloned().collect(),
                before: b,
                after: a,
            })
        })
        .collect()
}

/// Saved runs, oldest first.
#[derive(Debug, Default)]
pub struct History {
    /// `None` for in-memory test data: history then lives in memory only.
    pub dir: Option<PathBuf>,
    pub runs: Vec<HistoryRun>,
    pub load_errors: Vec<String>,
}

impl History {
    pub fn load(dir: Option<PathBuf>) -> Self {
        let mut history = History {
            dir,
            ..History::default()
        };
        let Some(dir) = history.dir.clone() else {
            return history;
        };
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return history,
            Err(e) => {
                history.load_errors.push(format!("{}: {e}", dir.display()));
                return history;
            }
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            match std::fs::read_to_string(&path)
                .map_err(|e| e.to_string())
                .and_then(|t| serde_json::from_str::<HistoryRun>(&t).map_err(|e| e.to_string()))
            {
                Ok(run) => history.runs.push(run),
                Err(e) => history.load_errors.push(format!("{}: {e}", path.display())),
            }
        }
        history.runs.sort_by_key(|r| r.id);
        let excess = history.runs.len().saturating_sub(LIMIT);
        history.runs.drain(..excess);
        history
    }

    /// Add a run (and save it when there is a folder). Returns the file written.
    pub fn record(&mut self, run: HistoryRun, persist: bool) -> Result<Option<PathBuf>, String> {
        let mut written = None;
        if persist {
            if let Some(dir) = &self.dir {
                std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
                let path = dir.join(file_name(run.id));
                let text = serde_json::to_string_pretty(&run).map_err(|e| e.to_string())?;
                std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
                written = Some(path);
                prune(dir, LIMIT);
            }
        }
        self.runs.push(run);
        let excess = self.runs.len().saturating_sub(LIMIT);
        self.runs.drain(..excess);
        Ok(written)
    }

    pub fn latest(&self) -> Option<&HistoryRun> {
        self.runs.last()
    }

    pub fn get(&self, id: u64) -> Option<&HistoryRun> {
        self.runs.iter().find(|r| r.id == id)
    }
}

fn file_name(id: u64) -> String {
    format!("run-{id}.json")
}

/// Keep the newest `keep` run files in `dir`.
fn prune(dir: &Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(u64, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let id = path
                .file_name()?
                .to_str()?
                .strip_prefix("run-")?
                .strip_suffix(".json")?
                .parse()
                .ok()?;
            Some((id, path))
        })
        .collect();
    files.sort_by_key(|(id, _)| *id);
    let excess = files.len().saturating_sub(keep);
    for (_, path) in files.into_iter().take(excess) {
        let _ = std::fs::remove_file(path);
    }
}

// ------------------------------------------------------------------- time --

/// `2026-12-09 16:05` (UTC).
pub fn format_utc(ms: u64) -> String {
    let secs = (ms / 1000) as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02} UTC",
        rem / 3600,
        (rem % 3600) / 60
    )
}

/// `16:05:01.123` (UTC).
pub fn format_clock(ms: u64) -> String {
    let rem = (ms / 1000) % 86_400;
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60,
        ms % 1000
    )
}

/// `just now`, `5 min ago`, `3 h ago`, `2 days ago`.
pub fn relative(ms: u64, now_ms: u64) -> String {
    let s = now_ms.saturating_sub(ms) / 1000;
    match s {
        0..=44 => "just now".into(),
        45..=3599 => format!("{} min ago", (s + 30) / 60),
        3600..=86_399 => format!("{} h ago", s / 3600),
        _ => {
            let d = s / 86_400;
            format!("{d} day{} ago", if d == 1 { "" } else { "s" })
        }
    }
}

/// Days since 1970-01-01 → (year, month, day). (H. Hinnant's algorithm.)
pub(crate) fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::model::tests::report;

    fn summary(statuses: &[(&str, Status)]) -> CheckSummary {
        CheckSummary {
            mode: Mode::Mock,
            elapsed_ms: 900,
            devices: statuses.iter().map(|(n, s)| report(n, *s)).collect(),
        }
    }

    #[test]
    fn runs_are_saved_pruned_and_reloaded() {
        let dir = tempfile::tempdir().unwrap();
        let hdir = dir.path().join(".netdrift/history");
        let mut h = History::load(Some(hdir.clone()));
        assert!(h.runs.is_empty());
        for i in 0..(LIMIT as u64 + 3) {
            let run = HistoryRun::from_summary(&summary(&[("r1", Status::Ok)]), "inv", 1_000 + i);
            h.record(run, true).unwrap();
        }
        assert_eq!(h.runs.len(), LIMIT);
        assert_eq!(std::fs::read_dir(&hdir).unwrap().count(), LIMIT);
        let again = History::load(Some(hdir));
        assert_eq!(again.runs.len(), LIMIT);
        assert_eq!(again.runs[0].id, 1_003);
        assert!(again.load_errors.is_empty());
    }

    #[test]
    fn changes_and_comparison_between_runs() {
        let a = HistoryRun::from_summary(
            &summary(&[
                ("r1", Status::Ok),
                ("r2", Status::ComplianceFail),
                ("r3", Status::Ok),
            ]),
            "inv",
            1,
        );
        let b = HistoryRun::from_summary(
            &summary(&[
                ("r1", Status::DriftDetected),
                ("r2", Status::Ok),
                ("r4", Status::Ok),
            ]),
            "inv",
            2,
        );
        let c = changes(&a, &b);
        assert_eq!(c.len(), 4, "{c:?}");
        assert!(c.contains(&Change {
            device: "r3".into(),
            before: Some(Status::Ok),
            after: None
        }));
        let cmp = compare(&a, &b);
        let r2 = cmp.iter().find(|x| x.device == "r2").unwrap();
        assert_eq!(r2.fixed, ["SSH v2", "No HTTP"]);
        assert!(r2.new_failures.is_empty());
        assert_eq!(a.counts.compliance, 1);
    }

    #[test]
    fn time_formatting() {
        assert_eq!(format_utc(0), "1970-01-01 00:00 UTC");
        assert_eq!(format_utc(1_796_832_000_000), "2026-12-09 16:00 UTC");
        assert_eq!(format_clock(3_723_004), "01:02:03.004");
        assert_eq!(relative(0, 30_000), "just now");
        assert_eq!(relative(0, 300_000), "5 min ago");
        assert_eq!(relative(0, 2 * 86_400_000), "2 days ago");
    }
}
