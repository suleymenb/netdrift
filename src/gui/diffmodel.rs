//! Whole-file diff for the dashboard: every line of golden vs running, with
//! long unchanged stretches folded ("show N more lines"), a side-by-side
//! pairing, and the positions of each change for n / p navigation.

use std::collections::HashSet;
use std::ops::Range;

use similar::{ChangeTag, TextDiff};

use crate::diff::{DiffReport, LineKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Context,
    Added,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub kind: Kind,
    pub old_no: Option<usize>,
    pub new_no: Option<usize>,
    pub text: String,
}

#[derive(Debug, Clone, Default)]
pub struct FullDiff {
    pub rows: Vec<Row>,
    /// Unchanged stretches that start folded.
    pub folds: Vec<Range<usize>>,
    pub added: usize,
    pub removed: usize,
}

/// One line on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayRow {
    /// Unified view: index into `rows`.
    Line(usize),
    /// Side by side: golden on the left, running on the right.
    Pair {
        left: Option<usize>,
        right: Option<usize>,
    },
    /// A folded unchanged block.
    Fold { fold: usize, count: usize },
}

impl FullDiff {
    /// Diff two sanitized configs, keeping `context` lines around changes.
    pub fn build(golden: &str, running: &str, context: usize) -> Self {
        let diff = TextDiff::from_lines(golden, running);
        let mut rows = Vec::new();
        let (mut added, mut removed) = (0, 0);
        for change in diff.iter_all_changes() {
            let text = change.value().trim_end_matches(['\n', '\r']).to_string();
            let kind = match change.tag() {
                ChangeTag::Equal => Kind::Context,
                ChangeTag::Insert => {
                    added += 1;
                    Kind::Added
                }
                ChangeTag::Delete => {
                    removed += 1;
                    Kind::Removed
                }
            };
            rows.push(Row {
                kind,
                old_no: change.old_index().map(|i| i + 1),
                new_no: change.new_index().map(|i| i + 1),
                text,
            });
        }
        let folds = fold_ranges(&rows, context);
        FullDiff {
            rows,
            folds,
            added,
            removed,
        }
    }

    /// The engine's hunks, when the golden file cannot be read here.
    pub fn from_report(report: &DiffReport) -> Self {
        let mut rows = Vec::new();
        for hunk in &report.hunks {
            for line in &hunk.lines {
                rows.push(Row {
                    kind: match line.kind {
                        LineKind::Context => Kind::Context,
                        LineKind::Added => Kind::Added,
                        LineKind::Removed => Kind::Removed,
                    },
                    old_no: line.old_no,
                    new_no: line.new_no,
                    text: line.text.clone(),
                });
            }
        }
        FullDiff {
            rows,
            folds: Vec::new(),
            added: report.added,
            removed: report.removed,
        }
    }

    pub fn has_changes(&self) -> bool {
        self.added + self.removed > 0
    }

    fn fold_at(&self, row: usize, expanded: &HashSet<usize>) -> Option<(usize, &Range<usize>)> {
        self.folds
            .iter()
            .enumerate()
            .find(|(i, r)| r.start == row && !expanded.contains(i))
    }

    pub fn unified(&self, expanded: &HashSet<usize>) -> Vec<DisplayRow> {
        let mut out = Vec::with_capacity(self.rows.len());
        let mut i = 0;
        while i < self.rows.len() {
            if let Some((fold, range)) = self.fold_at(i, expanded) {
                out.push(DisplayRow::Fold {
                    fold,
                    count: range.len(),
                });
                i = range.end;
                continue;
            }
            out.push(DisplayRow::Line(i));
            i += 1;
        }
        out
    }

    pub fn split(&self, expanded: &HashSet<usize>) -> Vec<DisplayRow> {
        let mut out = Vec::with_capacity(self.rows.len());
        let mut i = 0;
        while i < self.rows.len() {
            if let Some((fold, range)) = self.fold_at(i, expanded) {
                out.push(DisplayRow::Fold {
                    fold,
                    count: range.len(),
                });
                i = range.end;
                continue;
            }
            if self.rows[i].kind == Kind::Context {
                out.push(DisplayRow::Pair {
                    left: Some(i),
                    right: Some(i),
                });
                i += 1;
                continue;
            }
            // A run of changes: removed lines on the left, added on the right.
            let (mut left, mut right) = (Vec::new(), Vec::new());
            while i < self.rows.len() && self.rows[i].kind != Kind::Context {
                match self.rows[i].kind {
                    Kind::Removed => left.push(i),
                    _ => right.push(i),
                }
                i += 1;
            }
            for k in 0..left.len().max(right.len()) {
                out.push(DisplayRow::Pair {
                    left: left.get(k).copied(),
                    right: right.get(k).copied(),
                });
            }
        }
        out
    }

    pub fn is_change(&self, row: &DisplayRow) -> bool {
        let changed = |i: Option<usize>| i.is_some_and(|i| self.rows[i].kind != Kind::Context);
        match *row {
            DisplayRow::Line(i) => changed(Some(i)),
            DisplayRow::Pair { left, right } => changed(left) || changed(right),
            DisplayRow::Fold { .. } => false,
        }
    }

    pub fn contains(&self, row: &DisplayRow, needle_lower: &str) -> bool {
        if needle_lower.is_empty() {
            return false;
        }
        let hit = |i: Option<usize>| {
            i.is_some_and(|i| self.rows[i].text.to_lowercase().contains(needle_lower))
        };
        match *row {
            DisplayRow::Line(i) => hit(Some(i)),
            DisplayRow::Pair { left, right } => hit(left) || hit(right),
            DisplayRow::Fold { .. } => false,
        }
    }
}

/// Unchanged runs longer than `2 * context + 2`, minus `context` lines kept
/// next to each change (all of a run at the very start/end is foldable).
fn fold_ranges(rows: &[Row], context: usize) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < rows.len() {
        if rows[i].kind != Kind::Context {
            i += 1;
            continue;
        }
        let start = i;
        while i < rows.len() && rows[i].kind == Kind::Context {
            i += 1;
        }
        let end = i;
        let keep_before = if start == 0 { 0 } else { context };
        let keep_after = if end == rows.len() { 0 } else { context };
        let fold_start = start + keep_before;
        let fold_end = end.saturating_sub(keep_after);
        // Folding fewer than 3 lines saves nothing.
        if fold_end > fold_start && fold_end - fold_start >= 3 {
            out.push(fold_start..fold_end);
        }
    }
    out
}

/// First display row of each change block (for n / p).
pub fn change_starts(diff: &FullDiff, rows: &[DisplayRow]) -> Vec<usize> {
    let mut out = Vec::new();
    let mut prev = false;
    for (i, r) in rows.iter().enumerate() {
        let c = diff.is_change(r);
        if c && !prev {
            out.push(i);
        }
        prev = c;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbered(n: usize) -> String {
        (1..=n).map(|i| format!("line {i}\n")).collect()
    }

    #[test]
    fn long_unchanged_runs_are_folded_around_changes() {
        let golden = numbered(30);
        let running = golden.replace("line 15\n", "line 15 changed\n");
        let d = FullDiff::build(&golden, &running, 3);
        assert_eq!((d.added, d.removed), (1, 1));
        // Lines 1-11 fold (keep 12-14), and 19-30 fold (keep 16-18).
        assert_eq!(d.folds, vec![0..11, 19..31]);
        let rows = d.unified(&HashSet::new());
        assert_eq!(rows[0], DisplayRow::Fold { fold: 0, count: 11 });
        assert_eq!(rows.len(), 1 + 3 + 2 + 3 + 1);
        let mut open = HashSet::new();
        open.insert(0);
        assert_eq!(d.unified(&open).len(), 11 + 3 + 2 + 3 + 1);
    }

    #[test]
    fn split_view_pairs_removed_with_added() {
        let d = FullDiff::build("a\nb\nc\nz\n", "a\nB\nC\nD\nz\n", 3);
        let rows = d.split(&HashSet::new());
        let text = |i: Option<usize>| i.map(|i| d.rows[i].text.as_str());
        let pairs: Vec<(Option<&str>, Option<&str>)> = rows
            .iter()
            .map(|r| match *r {
                DisplayRow::Pair { left, right } => (text(left), text(right)),
                _ => (None, None),
            })
            .collect();
        assert_eq!(
            pairs,
            vec![
                (Some("a"), Some("a")),
                (Some("b"), Some("B")),
                (Some("c"), Some("C")),
                (None, Some("D")),
                (Some("z"), Some("z")),
            ]
        );
        assert_eq!(change_starts(&d, &rows), vec![1]);
    }

    #[test]
    fn change_starts_find_each_block_and_search_matches() {
        let golden = numbered(20);
        let running = golden
            .replace("line 3\n", "line three\n")
            .replace("line 17\n", "line seventeen\n");
        let d = FullDiff::build(&golden, &running, 1);
        let rows = d.unified(&HashSet::new());
        let starts = change_starts(&d, &rows);
        assert_eq!(starts.len(), 2);
        assert!(d.contains(&rows[starts[1]], "line 17"));
        assert!(!d.contains(&rows[starts[1]], ""));
    }

    #[test]
    fn identical_configs_have_no_changes() {
        let d = FullDiff::build("a\nb\n", "a\nb\n", 3);
        assert!(!d.has_changes());
        assert!(change_starts(&d, &d.unified(&HashSet::new())).is_empty());
    }
}
