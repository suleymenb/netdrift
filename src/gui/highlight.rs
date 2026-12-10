//! Basic syntax highlighting for network configs: section keywords,
//! comments, quoted strings and numbers / addresses. Deliberately simple and
//! vendor-neutral; it only colours text, it never hides or changes it.

use std::ops::Range;

use eframe::egui::{text::LayoutJob, Color32, FontId, TextFormat};

use super::theme::Palette;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tok {
    Plain,
    Keyword,
    String,
    Number,
    Comment,
}

const KEYWORDS: &[&str] = &[
    "aaa",
    "access-list",
    "acl",
    "add",
    "address-family",
    "banner",
    "class-map",
    "config",
    "configure",
    "crypto",
    "delete",
    "description",
    "edit",
    "enable",
    "end",
    "exit",
    "feature",
    "firewall",
    "hostname",
    "interface",
    "interfaces",
    "ip",
    "ipv6",
    "line",
    "local-user",
    "logging",
    "next",
    "no",
    "ntp",
    "ntp-service",
    "policy-map",
    "policy-options",
    "protocols",
    "return",
    "route",
    "route-map",
    "router",
    "routing-options",
    "rule",
    "security",
    "service",
    "set",
    "shutdown",
    "snmp",
    "snmp-agent",
    "snmp-server",
    "spanning-tree",
    "ssh",
    "switchport",
    "sysname",
    "system",
    "unset",
    "user-interface",
    "username",
    "version",
    "vlan",
    "vlans",
    "vrf",
];

fn is_number(word: &str) -> bool {
    let word = word.trim_end_matches([';', ',']);
    !word.is_empty()
        && word.chars().any(|c| c.is_ascii_digit())
        && word
            .chars()
            .all(|c| c.is_ascii_hexdigit() || matches!(c, '.' | ':' | '/' | '-'))
        && (word.chars().all(|c| c.is_ascii_digit())
            || word.contains('.')
            || word.contains(':')
            || word.contains('/'))
}

/// Token ranges (byte offsets) covering the whole line.
pub fn tokens(line: &str) -> Vec<(Range<usize>, Tok)> {
    let trimmed = line.trim_start();
    if trimmed.starts_with('!') || trimmed.starts_with('#') || trimmed.starts_with(';') {
        return vec![(0..line.len(), Tok::Comment)];
    }
    let mut out: Vec<(Range<usize>, Tok)> = Vec::new();
    let push = |out: &mut Vec<(Range<usize>, Tok)>, r: Range<usize>, t: Tok| {
        if r.is_empty() {
            return;
        }
        if let Some(last) = out.last_mut() {
            if last.1 == t && last.0.end == r.start {
                last.0.end = r.end;
                return;
            }
        }
        out.push((r, t));
    };
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut word_index = 0;
    let mut first_was_no = false;
    while i < bytes.len() {
        let c = bytes[i];
        if c.is_ascii_whitespace() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            push(&mut out, start..i, Tok::Plain);
            continue;
        }
        if c == b'"' || c == b'\'' {
            let start = i;
            i += 1;
            while i < bytes.len() && bytes[i] != c {
                i += 1;
            }
            i = (i + 1).min(bytes.len());
            push(&mut out, start..i, Tok::String);
            word_index += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'"' {
            i += 1;
        }
        let word = &line[start..i];
        let tok = if (word_index == 0 || (word_index == 1 && first_was_no))
            && (KEYWORDS.contains(&word) || (word_index == 0 && word.starts_with('/')))
        {
            Tok::Keyword
        } else if is_number(word) {
            Tok::Number
        } else {
            Tok::Plain
        };
        if word_index == 0 {
            first_was_no = word == "no" || word == "undo";
        }
        push(&mut out, start..i, tok);
        word_index += 1;
    }
    out
}

/// A layout job with the line coloured, in `font`.
pub fn line_job(line: &str, pal: &Palette, font: &FontId, base: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    for (range, tok) in tokens(line) {
        let color = match tok {
            Tok::Plain => base,
            Tok::Keyword => pal.syn_keyword,
            Tok::String => pal.syn_string,
            Tok::Number => pal.syn_number,
            Tok::Comment => pal.syn_comment,
        };
        job.append(
            &line[range],
            0.0,
            TextFormat {
                font_id: font.clone(),
                color,
                ..Default::default()
            },
        );
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(line: &str) -> Vec<(&str, Tok)> {
        tokens(line)
            .into_iter()
            .filter(|(_, t)| *t != Tok::Plain)
            .map(|(r, t)| (&line[r], t))
            .collect()
    }

    #[test]
    fn keywords_strings_numbers_and_comments() {
        assert_eq!(
            kinds(" ip address 10.0.0.1 255.255.255.0"),
            [
                ("ip", Tok::Keyword),
                ("10.0.0.1", Tok::Number),
                ("255.255.255.0", Tok::Number)
            ]
        );
        assert_eq!(
            kinds("    set hostname \"fgt-01\""),
            [("set", Tok::Keyword), ("\"fgt-01\"", Tok::String)]
        );
        assert_eq!(
            kinds("! Last configuration change"),
            [("! Last configuration change", Tok::Comment)]
        );
        assert_eq!(
            kinds("no ip http server"),
            [("no", Tok::Keyword), ("ip", Tok::Keyword)]
        );
        assert_eq!(kinds("/ip service"), [("/ip", Tok::Keyword)]);
        // Words made of hex letters only are not numbers.
        assert_eq!(kinds("description face"), [("description", Tok::Keyword)]);
    }

    #[test]
    fn tokens_cover_the_whole_line() {
        for line in [
            "",
            "   ",
            "interface Gi0/1",
            "set x 'a b' 42",
            "a\"unterminated",
        ] {
            let total: usize = tokens(line).iter().map(|(r, _)| r.len()).sum();
            assert_eq!(total, line.len(), "{line:?}");
        }
    }
}
