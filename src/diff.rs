//! Line diff between the golden config and the running config.

use colored::Colorize;
use serde::Serialize;
use similar::{ChangeTag, TextDiff};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LineKind {
    Context,
    Added,
    Removed,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiffLine {
    pub kind: LineKind,
    /// 1-based line number in the golden config.
    pub old_no: Option<usize>,
    /// 1-based line number in the running config.
    pub new_no: Option<usize>,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Hunk {
    /// `@@ -a,b +c,d @@`
    pub header: String,
    pub lines: Vec<DiffLine>,
}

/// Result of comparing golden (old) against running (new).
#[derive(Debug, Clone, Serialize)]
pub struct DiffReport {
    pub added: usize,
    pub removed: usize,
    pub hunks: Vec<Hunk>,
    /// Classic unified diff text (what `diff -u` would print).
    pub unified: String,
}

impl DiffReport {
    pub fn has_changes(&self) -> bool {
        self.added + self.removed > 0
    }
}

/// Compare two sanitized configs. `context` = unchanged lines around changes.
pub fn compute(
    golden: &str,
    running: &str,
    golden_label: &str,
    running_label: &str,
    context: usize,
) -> DiffReport {
    let diff = TextDiff::from_lines(golden, running);
    let mut added = 0;
    let mut removed = 0;
    let mut hunks = Vec::new();

    for group in diff.grouped_ops(context) {
        let (Some(first), Some(last)) = (group.first(), group.last()) else {
            continue;
        };
        let old_start = first.old_range().start;
        let old_len = last.old_range().end - old_start;
        let new_start = first.new_range().start;
        let new_len = last.new_range().end - new_start;
        let header = format!(
            "@@ -{},{} +{},{} @@",
            if old_len == 0 {
                old_start
            } else {
                old_start + 1
            },
            old_len,
            if new_len == 0 {
                new_start
            } else {
                new_start + 1
            },
            new_len
        );

        let mut lines = Vec::new();
        for op in &group {
            for change in diff.iter_changes(op) {
                let kind = match change.tag() {
                    ChangeTag::Equal => LineKind::Context,
                    ChangeTag::Insert => {
                        added += 1;
                        LineKind::Added
                    }
                    ChangeTag::Delete => {
                        removed += 1;
                        LineKind::Removed
                    }
                };
                lines.push(DiffLine {
                    kind,
                    old_no: change.old_index().map(|i| i + 1),
                    new_no: change.new_index().map(|i| i + 1),
                    text: change.value().trim_end_matches(['\n', '\r']).to_string(),
                });
            }
        }
        hunks.push(Hunk { header, lines });
    }

    let unified = if added + removed > 0 {
        diff.unified_diff()
            .context_radius(context)
            .header(golden_label, running_label)
            .to_string()
    } else {
        String::new()
    };

    DiffReport {
        added,
        removed,
        hunks,
        unified,
    }
}

/// Print a unified diff with `+` in green and `-` in red.
pub fn print_colored(report: &DiffReport, indent: &str) {
    for line in report.unified.lines() {
        let styled = if line.starts_with("+++") || line.starts_with("---") {
            line.bold()
        } else if line.starts_with("@@") {
            line.cyan()
        } else if line.starts_with('+') {
            line.green()
        } else if line.starts_with('-') {
            line.red()
        } else {
            line.dimmed()
        };
        println!("{indent}{styled}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_configs_have_no_drift() {
        let d = compute("a\nb\n", "a\nb\n", "g", "r", 3);
        assert!(!d.has_changes());
        assert!(d.hunks.is_empty());
        assert!(d.unified.is_empty());
    }

    #[test]
    fn counts_added_and_removed_lines() {
        let d = compute("a\nb\nc\n", "a\nB\nc\nd\n", "golden", "running", 1);
        assert_eq!(d.added, 2);
        assert_eq!(d.removed, 1);
        assert!(d.unified.contains("--- golden"));
        assert!(d.unified.contains("+B"));
        assert!(d.unified.contains("-b"));
        let first = &d.hunks[0];
        assert!(first.header.starts_with("@@ -1,"));
    }
}
