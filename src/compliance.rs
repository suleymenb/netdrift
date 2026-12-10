//! `compliance.toml`: sanitizing rules and mandatory/forbidden config lines.
//!
//! ```toml
//! [sanitize]
//! ignore = ['^! Last configuration change at', '^ntp clock-period']
//!
//! [[rule]]
//! name = "SSH version 2"
//! pattern = '^ip ssh version 2$'
//! mode = "required"        # or "forbidden"
//! vendors = ["cisco_ios"]  # optional, default: every vendor
//! ```
//!
//! Patterns are regular expressions evaluated in multi-line mode, so `^` and
//! `$` match at the start and end of each config line.

use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};

use crate::error::NetdriftError;
use crate::vendor::{self, Vendor};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ComplianceFile {
    #[serde(default)]
    sanitize: SanitizeSection,
    #[serde(rename = "rule", default)]
    rules: Vec<RuleDef>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct SanitizeSection {
    ignore: Vec<String>,
    drop_blank_lines: bool,
    /// Regexes whose capture group(s) are replaced with `<masked>`.
    mask: Vec<String>,
    /// Merge each vendor's built-in ignore patterns (default true).
    use_vendor_defaults: bool,
}

impl Default for SanitizeSection {
    fn default() -> Self {
        Self {
            ignore: Vec::new(),
            drop_blank_lines: true,
            mask: Vec::new(),
            use_vendor_defaults: true,
        }
    }
}

/// Replacement for masked values.
pub const MASKED: &str = "<masked>";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleDef {
    name: String,
    pattern: String,
    #[serde(default)]
    mode: RuleMode,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    vendors: Vec<String>,
}

/// Whether a rule's pattern must be present or must be absent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleMode {
    #[default]
    Required,
    Forbidden,
}

impl RuleMode {
    pub fn label(self) -> &'static str {
        match self {
            RuleMode::Required => "required",
            RuleMode::Forbidden => "forbidden",
        }
    }
}

/// A compiled compliance rule.
#[derive(Debug, Clone)]
pub struct Rule {
    pub name: String,
    pub description: Option<String>,
    pub mode: RuleMode,
    pub pattern: String,
    pub vendors: Vec<String>,
    regex: Regex,
}

impl Rule {
    fn applies_to(&self, vendor: &str) -> bool {
        self.vendors.is_empty() || self.vendors.iter().any(|v| v == vendor)
    }
}

/// Outcome of one rule on one device.
#[derive(Debug, Clone, Serialize)]
pub struct RuleResult {
    pub name: String,
    pub description: Option<String>,
    pub mode: RuleMode,
    pub pattern: String,
    pub passed: bool,
    /// Why it passed or failed, e.g. `found at line 42: ip http server`.
    pub detail: String,
}

/// A configuration with dynamic lines removed.
#[derive(Debug, Clone, Default)]
pub struct Sanitized {
    pub text: String,
    /// Lines dropped by `[sanitize] ignore` patterns (1-based line number, text).
    pub ignored: Vec<(usize, String)>,
}

/// Everything loaded from `compliance.toml`.
#[derive(Debug, Clone)]
pub struct Compliance {
    ignore: Vec<Regex>,
    mask: Vec<Regex>,
    drop_blank_lines: bool,
    use_vendor_defaults: bool,
    pub rules: Vec<Rule>,
}

fn compile_all(patterns: &[String], context: &str) -> Result<Vec<Regex>, NetdriftError> {
    patterns
        .iter()
        .map(|p| {
            Regex::new(p).map_err(|source| NetdriftError::Regex {
                context: format!("{context} '{p}'"),
                source,
            })
        })
        .collect()
}

/// Built-in vendor patterns are static and covered by a unit test; any that
/// failed to compile would simply be skipped.
fn compile_static(patterns: &[&str]) -> Vec<Regex> {
    patterns.iter().filter_map(|p| Regex::new(p).ok()).collect()
}

/// Replace every capture group (or the whole match when the pattern has no
/// group) with `<masked>`.
pub fn mask_line<'a>(line: &str, masks: impl IntoIterator<Item = &'a Regex>) -> String {
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for re in masks {
        for caps in re.captures_iter(line) {
            let groups: Vec<_> = caps.iter().skip(1).flatten().collect();
            if groups.is_empty() {
                if let Some(m) = caps.get(0) {
                    ranges.push((m.start(), m.end()));
                }
            } else {
                ranges.extend(groups.iter().map(|m| (m.start(), m.end())));
            }
        }
    }
    if ranges.is_empty() {
        return line.to_string();
    }
    ranges.sort_unstable();
    let mut out = String::with_capacity(line.len());
    let mut pos = 0;
    for (start, end) in ranges {
        if start < pos {
            continue; // overlapping match, already masked
        }
        out.push_str(&line[pos..start]);
        out.push_str(MASKED);
        pos = end;
    }
    out.push_str(&line[pos..]);
    out
}

impl Compliance {
    pub fn parse(text: &str, origin: &str) -> Result<Self, NetdriftError> {
        let file: ComplianceFile = toml::from_str(text).map_err(|e| NetdriftError::Parse {
            file: origin.to_string(),
            message: e.to_string(),
        })?;

        let ignore = compile_all(
            &file.sanitize.ignore,
            &format!("{origin} [sanitize] ignore"),
        )?;
        let mask = compile_all(&file.sanitize.mask, &format!("{origin} [sanitize] mask"))?;

        let rules = file
            .rules
            .into_iter()
            .map(|def| {
                let regex = RegexBuilder::new(&def.pattern)
                    .multi_line(true)
                    .build()
                    .map_err(|source| NetdriftError::Regex {
                        context: format!("{origin} rule '{}'", def.name),
                        source,
                    })?;
                Ok(Rule {
                    name: def.name,
                    description: def.description,
                    mode: def.mode,
                    pattern: def.pattern,
                    // Aliases (e.g. Netmiko names) are stored as canonical ids.
                    vendors: def
                        .vendors
                        .into_iter()
                        .map(|v| vendor::lookup(&v).map(|d| d.id().to_string()).unwrap_or(v))
                        .collect(),
                    regex,
                })
            })
            .collect::<Result<Vec<_>, NetdriftError>>()?;

        Ok(Self {
            ignore,
            mask,
            drop_blank_lines: file.sanitize.drop_blank_lines,
            use_vendor_defaults: file.sanitize.use_vendor_defaults,
            rules,
        })
    }

    /// Remove lines that change on their own (timestamps, NTP drift, byte
    /// counters, ...) so they never show up as drift. Only the patterns from
    /// compliance.toml; see [`Compliance::sanitize_for`] for vendor defaults.
    #[cfg(test)]
    pub fn sanitize(&self, config: &str) -> Sanitized {
        self.sanitize_with(config, &[], &[])
    }

    /// Like [`Compliance::sanitize`], plus the vendor's built-in ignore
    /// patterns (unless `use_vendor_defaults = false`) and secret masks
    /// (always: they keep re-encrypted secrets out of diffs and golden files).
    pub fn sanitize_for(&self, vendor: &dyn Vendor, config: &str) -> Sanitized {
        let ignore = if self.use_vendor_defaults {
            compile_static(vendor.default_ignore())
        } else {
            Vec::new()
        };
        let mask = compile_static(vendor.default_mask());
        self.sanitize_with(config, &ignore, &mask)
    }

    /// Apply only the masks (compliance.toml + vendor defaults), keeping every
    /// line: what `update-golden` writes to disk.
    pub fn mask_for(&self, vendor: &dyn Vendor, config: &str) -> String {
        let vendor_masks = compile_static(vendor.default_mask());
        let mut out: String = config
            .lines()
            .map(|l| mask_line(l, self.mask.iter().chain(&vendor_masks)))
            .collect::<Vec<_>>()
            .join("\n");
        if config.ends_with('\n') {
            out.push('\n');
        }
        out
    }

    fn sanitize_with(
        &self,
        config: &str,
        extra_ignore: &[Regex],
        extra_mask: &[Regex],
    ) -> Sanitized {
        let mut out = Sanitized::default();
        for (idx, raw) in config.lines().enumerate() {
            let line = raw.trim_end_matches('\r').trim_end();
            let line = mask_line(line, self.mask.iter().chain(extra_mask));
            if self
                .ignore
                .iter()
                .chain(extra_ignore)
                .any(|re| re.is_match(&line))
            {
                out.ignored.push((idx + 1, line));
                continue;
            }
            if self.drop_blank_lines && line.trim().is_empty() {
                continue;
            }
            out.text.push_str(&line);
            out.text.push('\n');
        }
        out
    }

    /// Evaluate every rule that applies to `vendor` against a sanitized config.
    pub fn evaluate(&self, vendor: &str, config: &str) -> Vec<RuleResult> {
        self.rules
            .iter()
            .filter(|r| r.applies_to(vendor))
            .map(|rule| {
                let found = rule.regex.find(config).map(|m| {
                    let line_no = config[..m.start()].matches('\n').count() + 1;
                    let line = config
                        .lines()
                        .nth(line_no - 1)
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    (line_no, line)
                });
                let (passed, detail) = match (rule.mode, found) {
                    (RuleMode::Required, Some((n, l))) => {
                        (true, format!("present at line {n}: {l}"))
                    }
                    (RuleMode::Required, None) => (false, "required line is missing".to_string()),
                    (RuleMode::Forbidden, None) => (true, "not present".to_string()),
                    (RuleMode::Forbidden, Some((n, l))) => {
                        (false, format!("forbidden line found at line {n}: {l}"))
                    }
                };
                RuleResult {
                    name: rule.name.clone(),
                    description: rule.description.clone(),
                    mode: rule.mode,
                    pattern: rule.pattern.clone(),
                    passed,
                    detail,
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: &str = r#"
        [sanitize]
        ignore = ['^! Last configuration change at', '^ntp clock-period']

        [[rule]]
        name = "SSH v2"
        pattern = '^ip ssh version 2$'

        [[rule]]
        name = "No HTTP"
        pattern = '^ip http server$'
        mode = "forbidden"

        [[rule]]
        name = "EOS only"
        pattern = '^management ssh$'
        vendors = ["arista_eos"]
    "#;

    #[test]
    fn sanitize_drops_dynamic_lines() {
        let c = Compliance::parse(RULES, "t").unwrap();
        let s = c.sanitize(
            "! Last configuration change at 10:00\nhostname r1\n\nntp clock-period 123\nend\n",
        );
        assert_eq!(s.text, "hostname r1\nend\n");
        assert_eq!(s.ignored.len(), 2);
        assert_eq!(s.ignored[0].0, 1);
    }

    #[test]
    fn rules_pass_and_fail() {
        let c = Compliance::parse(RULES, "t").unwrap();
        let ok = c.evaluate(
            "cisco_ios",
            "hostname r1\nip ssh version 2\nno ip http server\n",
        );
        assert_eq!(ok.len(), 2, "vendor-scoped rule must be skipped");
        assert!(ok.iter().all(|r| r.passed));

        let bad = c.evaluate("cisco_ios", "hostname r1\nip http server\n");
        assert!(bad.iter().all(|r| !r.passed));
        assert!(bad[1].detail.contains("line 2"));
    }

    #[test]
    fn bad_regex_is_reported() {
        let err = Compliance::parse("[[rule]]\nname='x'\npattern='('\n", "t").unwrap_err();
        assert!(err.to_string().contains("rule 'x'"));
    }
}
