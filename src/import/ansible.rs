//! Ansible inventory import, YAML or INI (picked by file extension, then by
//! content). Reads `ansible_host`, `ansible_port` and `ansible_network_os`
//! (or `netdrift_vendor`, which wins) with Ansible's precedence: parent
//! groups, then child groups, then host variables. Every group a host is in
//! (directly or through children, except `all`/`ungrouped`) becomes a tag.
//! Host ranges like `sw[01:04]` and `[a:c]` are expanded.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use serde_yaml::Value;

use super::{ImportReport, Imported, PlatformMap};

type Vars = BTreeMap<String, String>;

#[derive(Debug, Default)]
struct Group {
    hosts: Vec<String>,
    vars: Vars,
    children: BTreeSet<String>,
}

#[derive(Debug, Default)]
struct Tree {
    groups: BTreeMap<String, Group>,
    host_vars: HashMap<String, Vars>,
    /// Hosts in the order they first appear.
    order: Vec<String>,
}

impl Tree {
    fn group(&mut self, name: &str) -> &mut Group {
        self.groups.entry(name.to_string()).or_default()
    }

    fn add_host(&mut self, group: &str, host: &str, vars: Vars) {
        if !self.host_vars.contains_key(host) {
            self.order.push(host.to_string());
        }
        self.host_vars
            .entry(host.to_string())
            .or_default()
            .extend(vars);
        let g = self.group(group);
        if !g.hosts.iter().any(|h| h == host) {
            g.hosts.push(host.to_string());
        }
    }
}

pub fn import(text: &str, path: &Path, map: &PlatformMap) -> Result<ImportReport, String> {
    let origin = path.display().to_string();
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let yaml = match ext.as_str() {
        "yml" | "yaml" => true,
        "ini" | "cfg" | "hosts" => false,
        _ => !looks_like_ini(text),
    };
    let tree = if yaml {
        parse_yaml(text).map_err(|e| format!("{origin}: {e}"))?
    } else {
        parse_ini(text).map_err(|e| format!("{origin}: {e}"))?
    };
    Ok(build(&tree, &format!("Ansible inventory {origin}"), map))
}

fn looks_like_ini(text: &str) -> bool {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with(';'))
        .is_some_and(|l| l.starts_with('[') || (l.contains('=') && !l.contains(':')))
}

// ------------------------------------------------------------------ YAML --

fn scalar(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn vars_of(v: Option<&Value>) -> Vars {
    let mut out = Vars::new();
    if let Some(Value::Mapping(m)) = v {
        for (k, v) in m {
            if let (Some(k), Some(v)) = (scalar(k), scalar(v)) {
                out.insert(k, v);
            }
        }
    }
    out
}

fn parse_yaml(text: &str) -> Result<Tree, String> {
    let doc: Value = serde_yaml::from_str(text).map_err(|e| format!("not valid YAML: {e}"))?;
    let Value::Mapping(top) = doc else {
        return Err("expected groups at the top level (e.g. `all:`)".into());
    };
    let mut tree = Tree::default();
    for (name, body) in &top {
        let name = scalar(name).ok_or("group names must be text")?;
        yaml_group(&mut tree, &name, body, 0)?;
    }
    Ok(tree)
}

fn yaml_group(tree: &mut Tree, name: &str, body: &Value, depth: usize) -> Result<(), String> {
    if depth > 64 {
        return Err(format!("groups nested too deeply at '{name}'"));
    }
    tree.group(name);
    let Value::Mapping(body) = body else {
        return Ok(()); // `group:` with nothing under it
    };
    let vars = vars_of(body.get("vars"));
    tree.group(name).vars.extend(vars);
    if let Some(Value::Mapping(hosts)) = body.get("hosts") {
        for (host, hv) in hosts {
            let host = scalar(host).ok_or("host names must be text")?;
            for h in expand(&host)? {
                tree.add_host(name, &h, vars_of(Some(hv)));
            }
        }
    }
    if let Some(Value::Mapping(children)) = body.get("children") {
        for (child, cbody) in children {
            let child = scalar(child).ok_or("group names must be text")?;
            tree.group(name).children.insert(child.clone());
            yaml_group(tree, &child, cbody, depth + 1)?;
        }
    }
    Ok(())
}

// ------------------------------------------------------------------- INI --

/// `a=1 b="two words"` → pairs.
fn kv_pairs(s: &str) -> Vars {
    let mut out = Vars::new();
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut quote = None;
    for c in s.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => cur.push(c),
            (None, '"' | '\'') => quote = Some(c),
            (None, c) if c.is_whitespace() => {
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
            }
            (None, c) => cur.push(c),
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    for t in tokens {
        if let Some((k, v)) = t.split_once('=') {
            out.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    out
}

fn parse_ini(text: &str) -> Result<Tree, String> {
    let mut tree = Tree::default();
    let mut section = ("ungrouped".to_string(), "hosts");
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(head) = line.strip_prefix('[') {
            let head = head
                .split(']')
                .next()
                .ok_or_else(|| format!("line {}: unclosed [", i + 1))?;
            section = match head.split_once(':') {
                Some((g, "vars")) => (g.to_string(), "vars"),
                Some((g, "children")) => (g.to_string(), "children"),
                Some((_, other)) => {
                    return Err(format!("line {}: unknown section type ':{other}'", i + 1))
                }
                None => (head.to_string(), "hosts"),
            };
            tree.group(&section.0);
            continue;
        }
        let group = section.0.clone();
        match section.1 {
            "vars" => {
                if let Some((k, v)) = line.split_once('=') {
                    let v = v.trim().trim_matches(|c| c == '"' || c == '\'');
                    tree.group(&group)
                        .vars
                        .insert(k.trim().to_string(), v.to_string());
                }
            }
            "children" => {
                let child = line.split_whitespace().next().unwrap_or(line).to_string();
                tree.group(&child);
                tree.group(&group).children.insert(child);
            }
            _ => {
                let (host, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
                let mut vars = kv_pairs(rest);
                // `host:2222` (but not IPv6 addresses)
                let host = match host.rsplit_once(':') {
                    Some((h, p)) if !h.contains(':') && p.chars().all(|c| c.is_ascii_digit()) => {
                        vars.entry("ansible_port".into()).or_insert(p.to_string());
                        h
                    }
                    _ => host,
                };
                for h in expand(host)? {
                    tree.add_host(&group, &h, vars.clone());
                }
            }
        }
    }
    Ok(tree)
}

// ---------------------------------------------------------------- ranges --

/// `sw[01:03].lab` → sw01.lab, sw02.lab, sw03.lab; `[a:c]` works too.
fn expand(pattern: &str) -> Result<Vec<String>, String> {
    let (Some(open), Some(close)) = (pattern.find('['), pattern.find(']')) else {
        return Ok(vec![pattern.to_string()]);
    };
    if close < open {
        return Ok(vec![pattern.to_string()]);
    }
    let (head, inner, tail) = (
        &pattern[..open],
        &pattern[open + 1..close],
        &pattern[close + 1..],
    );
    let mut parts = inner.split(':');
    let (start, end) = match (parts.next(), parts.next()) {
        (Some(s), Some(e)) => (s, e),
        _ => return Err(format!("bad host range '{pattern}'")),
    };
    let step: usize = parts
        .next()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1)
        .max(1);
    let mut out = Vec::new();
    if let (Ok(a), Ok(b)) = (start.parse::<u64>(), end.parse::<u64>()) {
        if b < a || b - a > 10_000 {
            return Err(format!("bad host range '{pattern}'"));
        }
        let width = start.len();
        for n in (a..=b).step_by(step) {
            for rest in expand(tail)? {
                out.push(format!("{head}{n:0width$}{rest}"));
            }
        }
    } else if let (Some(a), Some(b)) = (single_char(start), single_char(end)) {
        if b < a {
            return Err(format!("bad host range '{pattern}'"));
        }
        for c in (a..=b).step_by(step) {
            for rest in expand(tail)? {
                out.push(format!("{head}{c}{rest}"));
            }
        }
    } else {
        return Err(format!("bad host range '{pattern}'"));
    }
    Ok(out)
}

fn single_char(s: &str) -> Option<char> {
    let mut c = s.chars();
    match (c.next(), c.next()) {
        (Some(ch), None) if ch.is_ascii_alphabetic() => Some(ch),
        _ => None,
    }
}

// ----------------------------------------------------------------- build --

fn build(tree: &Tree, source: &str, map: &PlatformMap) -> ImportReport {
    // Parents of every group, and each group's depth below `all`.
    let mut parents: HashMap<&str, Vec<&str>> = HashMap::new();
    for (name, g) in &tree.groups {
        for c in &g.children {
            parents.entry(c.as_str()).or_default().push(name.as_str());
        }
    }
    fn depth<'a>(
        g: &'a str,
        parents: &HashMap<&'a str, Vec<&'a str>>,
        seen: &mut Vec<&'a str>,
    ) -> usize {
        if seen.contains(&g) {
            return 0; // cycle: stop
        }
        seen.push(g);
        let d = parents
            .get(g)
            .map(|ps| {
                ps.iter()
                    .map(|p| depth(p, parents, seen) + 1)
                    .max()
                    .unwrap_or(0)
            })
            .unwrap_or(if g == "all" { 0 } else { 1 });
        seen.pop();
        d
    }

    let mut report = ImportReport::new(source);
    for host in &tree.order {
        // Groups containing the host directly, plus all their ancestors.
        let mut member: BTreeSet<&str> = tree
            .groups
            .iter()
            .filter(|(_, g)| g.hosts.contains(host))
            .map(|(n, _)| n.as_str())
            .collect();
        let mut stack: Vec<&str> = member.iter().copied().collect();
        while let Some(g) = stack.pop() {
            for p in parents.get(g).into_iter().flatten() {
                if member.insert(p) {
                    stack.push(p);
                }
            }
        }
        member.insert("all");
        let mut ordered: Vec<(usize, &str)> = member
            .iter()
            .map(|g| (depth(g, &parents, &mut Vec::new()), *g))
            .collect();
        ordered.sort();
        let mut vars = Vars::new();
        for (_, g) in &ordered {
            if let Some(group) = tree.groups.get(*g) {
                vars.extend(group.vars.clone());
            }
        }
        if let Some(hv) = tree.host_vars.get(host) {
            vars.extend(hv.clone());
        }
        let tags: Vec<String> = ordered
            .iter()
            .map(|(_, g)| *g)
            .filter(|g| *g != "all" && *g != "ungrouped")
            .map(str::to_string)
            .collect();

        let platform = vars
            .get("netdrift_vendor")
            .or_else(|| vars.get("ansible_network_os"));
        let Some(platform) = platform else {
            report.skip(host, "no ansible_network_os (or netdrift_vendor)");
            continue;
        };
        let Some(vendor) = map.vendor(platform) else {
            report.skip(host, format!("unknown platform '{platform}'"));
            continue;
        };
        let port = match vars
            .get("ansible_port")
            .or_else(|| vars.get("ansible_ssh_port"))
        {
            None => None,
            Some(p) => match p.parse::<u16>() {
                Ok(p) if p > 0 => Some(p),
                _ => {
                    report.skip(host, format!("bad ansible_port '{p}'"));
                    continue;
                }
            },
        };
        let address = vars
            .get("ansible_host")
            .or_else(|| vars.get("ansible_ssh_host"))
            .cloned()
            .unwrap_or_else(|| host.clone());
        report.push(Imported {
            name: host.clone(),
            host: address,
            port,
            vendor,
            tags,
            extra: Default::default(),
        });
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> (String, std::path::PathBuf) {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/import")
            .join(name);
        (std::fs::read_to_string(&path).expect("fixture"), path)
    }

    fn summary(r: &ImportReport) -> Vec<String> {
        r.devices
            .iter()
            .map(|d| {
                format!(
                    "{} {}:{} {} [{}]",
                    d.name,
                    d.host,
                    d.port.unwrap_or(22),
                    d.vendor,
                    d.tags.join(",")
                )
            })
            .collect()
    }

    #[test]
    fn yaml_and_ini_give_the_same_result() {
        let (yaml, ypath) = fixture("hosts.yml");
        let (ini, ipath) = fixture("hosts.ini");
        let map = PlatformMap::default();
        let y = import(&yaml, &ypath, &map).expect("yaml");
        let i = import(&ini, &ipath, &map).expect("ini");
        let want = [
            "core-rtr-01 10.10.0.1:22 cisco_ios [network,dc1,core]",
            // No ansible_host: the inventory name is the address (as in Ansible).
            "leaf01 leaf01:22 arista_eos [network,dc1,leaf]",
            "leaf02 leaf02:22 arista_eos [network,dc1,leaf]",
            "fw-01 10.30.0.9:10022 fortinet_fortios [network,firewalls]",
            "ex-access-01 10.30.1.10:22 juniper_junos [network,campus]",
        ];
        assert_eq!(summary(&y), want);
        assert_eq!(summary(&i), want);
        for r in [&y, &i] {
            let skipped: Vec<String> = r
                .skipped
                .iter()
                .map(|s| format!("{}: {}", s.name, s.reason))
                .collect();
            assert_eq!(
                skipped,
                [
                    "linux-jump: no ansible_network_os (or netdrift_vendor)",
                    "wlc-01: unknown platform 'cisco.aireos.aireos'"
                ]
            );
        }
    }

    #[test]
    fn host_ranges_expand() {
        assert_eq!(expand("sw[1:3]").unwrap(), ["sw1", "sw2", "sw3"]);
        assert_eq!(
            expand("sw[08:10].lab").unwrap(),
            ["sw08.lab", "sw09.lab", "sw10.lab"]
        );
        assert_eq!(expand("r[a:c]").unwrap(), ["ra", "rb", "rc"]);
        assert!(expand("sw[3:1]").is_err());
    }
}
