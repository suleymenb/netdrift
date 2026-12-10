//! Dashboard data, without any drawing: the latest results per device, live
//! phases, and the pure functions that filter, sort, group and summarise
//! them. Views only read from here.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

use crate::compliance::Rule;
use crate::engine::{CheckSummary, DeviceReport, Mode, Status};
use crate::inventory::Device;
use crate::phase::Phase;
use crate::vendor;

/// A device's state for display: the four statuses plus "not checked yet".
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum StatusKey {
    Ok,
    Drift,
    Compliance,
    Error,
    Pending,
}

impl From<Status> for StatusKey {
    fn from(s: Status) -> Self {
        match s {
            Status::Ok => StatusKey::Ok,
            Status::DriftDetected => StatusKey::Drift,
            Status::ComplianceFail => StatusKey::Compliance,
            Status::ConnectionError => StatusKey::Error,
        }
    }
}

impl StatusKey {
    pub const ALL: [StatusKey; 5] = [
        StatusKey::Ok,
        StatusKey::Drift,
        StatusKey::Compliance,
        StatusKey::Error,
        StatusKey::Pending,
    ];

    pub fn label(self) -> &'static str {
        match self {
            StatusKey::Ok => "OK",
            StatusKey::Drift => "Drift",
            StatusKey::Compliance => "Compliance fail",
            StatusKey::Error => "Error",
            StatusKey::Pending => "Not checked",
        }
    }

    /// Short badge text.
    pub fn badge(self) -> &'static str {
        match self {
            StatusKey::Ok => "OK",
            StatusKey::Drift => "DRIFT",
            StatusKey::Compliance => "COMPLIANCE",
            StatusKey::Error => "ERROR",
            StatusKey::Pending => "PENDING",
        }
    }

    /// Higher = needs attention sooner.
    pub fn severity(self) -> u8 {
        match self {
            StatusKey::Compliance => 4,
            StatusKey::Error => 3,
            StatusKey::Drift => 2,
            StatusKey::Pending => 1,
            StatusKey::Ok => 0,
        }
    }
}

/// Devices per status.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub ok: usize,
    pub drift: usize,
    pub compliance: usize,
    pub error: usize,
    pub pending: usize,
}

impl Counts {
    pub fn add(&mut self, key: StatusKey) {
        match key {
            StatusKey::Ok => self.ok += 1,
            StatusKey::Drift => self.drift += 1,
            StatusKey::Compliance => self.compliance += 1,
            StatusKey::Error => self.error += 1,
            StatusKey::Pending => self.pending += 1,
        }
    }
    pub fn get(&self, key: StatusKey) -> usize {
        match key {
            StatusKey::Ok => self.ok,
            StatusKey::Drift => self.drift,
            StatusKey::Compliance => self.compliance,
            StatusKey::Error => self.error,
            StatusKey::Pending => self.pending,
        }
    }
    pub fn total(&self) -> usize {
        self.ok + self.drift + self.compliance + self.error + self.pending
    }
    pub fn checked(&self) -> usize {
        self.total() - self.pending
    }
    pub fn failures(&self) -> usize {
        self.drift + self.compliance + self.error
    }
}

/// Results of the current (or last) run, streamed in while it runs.
#[derive(Debug, Default)]
pub struct RunData {
    pub reports: HashMap<String, DeviceReport>,
    pub phases: HashMap<String, Phase>,
    /// When each phase started (unix ms), for the session log timestamps.
    pub phase_times: HashMap<String, Vec<(Phase, u64)>>,
    /// The last complete run.
    pub summary: Option<CheckSummary>,
    pub finished_at_ms: Option<u64>,
    pub running: bool,
    pub cancelled: bool,
    pub mode: Option<Mode>,
    /// Bumped whenever reports change (cache key for derived views).
    pub generation: u64,
}

impl RunData {
    pub fn start(&mut self, devices: &[Device], mode: Mode, now_ms: u64) {
        self.reports.clear();
        self.phase_times.clear();
        self.phases = devices
            .iter()
            .map(|d| (d.name.clone(), Phase::Queued))
            .collect();
        for d in devices {
            self.phase_times
                .insert(d.name.clone(), vec![(Phase::Queued, now_ms)]);
        }
        self.running = true;
        self.cancelled = false;
        self.mode = Some(mode);
        self.generation += 1;
    }

    pub fn phase(&mut self, device: &str, phase: Phase, now_ms: u64) {
        self.phases.insert(device.to_string(), phase);
        self.phase_times
            .entry(device.to_string())
            .or_default()
            .push((phase, now_ms));
    }

    pub fn device_done(&mut self, report: DeviceReport) {
        self.phases.insert(report.name.clone(), Phase::Done);
        self.reports.insert(report.name.clone(), report);
        self.generation += 1;
    }

    pub fn finish(&mut self, summary: CheckSummary, now_ms: u64) {
        self.reports = summary
            .devices
            .iter()
            .map(|d| (d.name.clone(), d.clone()))
            .collect();
        for name in self.reports.keys() {
            self.phases.insert(name.clone(), Phase::Done);
        }
        self.summary = Some(summary);
        self.finished_at_ms = Some(now_ms);
        self.running = false;
        self.generation += 1;
    }

    pub fn cancel(&mut self) {
        self.running = false;
        self.cancelled = true;
        self.phases.retain(|_, p| *p == Phase::Done);
        self.generation += 1;
    }

    pub fn key_of(&self, name: &str) -> StatusKey {
        self.reports
            .get(name)
            .map(|r| StatusKey::from(r.status))
            .unwrap_or(StatusKey::Pending)
    }

    /// Phase of a device that is still in progress.
    pub fn active_phase(&self, name: &str) -> Option<Phase> {
        if !self.running {
            return None;
        }
        self.phases.get(name).copied().filter(|p| *p != Phase::Done)
    }

    pub fn counts(&self, devices: &[Device]) -> Counts {
        let mut c = Counts::default();
        for d in devices {
            c.add(self.key_of(&d.name));
        }
        c
    }

    pub fn done_count(&self) -> usize {
        self.reports.len()
    }
}

// ------------------------------------------------------------- filtering --

/// Device list filters (search box + chips).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filters {
    pub query: String,
    pub statuses: BTreeSet<StatusKey>,
    pub vendors: BTreeSet<String>,
    pub tags: BTreeSet<String>,
}

impl Filters {
    pub fn is_active(&self) -> bool {
        !self.query.trim().is_empty()
            || !self.statuses.is_empty()
            || !self.vendors.is_empty()
            || !self.tags.is_empty()
    }

    pub fn clear(&mut self) {
        *self = Filters::default();
    }

    pub fn matches(&self, device: &Device, key: StatusKey) -> bool {
        if !self.statuses.is_empty() && !self.statuses.contains(&key) {
            return false;
        }
        if !self.vendors.is_empty() && !self.vendors.contains(&vendor_id(device)) {
            return false;
        }
        if !self.tags.is_empty() && !device.tags.iter().any(|t| self.tags.contains(t)) {
            return false;
        }
        let q = self.query.trim().to_lowercase();
        if q.is_empty() {
            return true;
        }
        q.split_whitespace().all(|term| {
            device.name.to_lowercase().contains(term)
                || device.host.to_lowercase().contains(term)
                || vendor_id(device).contains(term)
                || vendor_name(device).to_lowercase().contains(term)
                || device.tags.iter().any(|t| t.to_lowercase().contains(term))
        })
    }
}

/// Canonical vendor id of a device (aliases resolved).
pub fn vendor_id(device: &Device) -> String {
    vendor::lookup(&device.vendor)
        .map(|v| v.id().to_string())
        .unwrap_or_else(|_| device.vendor.clone())
}

pub fn vendor_name(device: &Device) -> &'static str {
    vendor::lookup(&device.vendor)
        .map(|v| v.display_name())
        .unwrap_or("unknown vendor")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SortKey {
    #[default]
    Status,
    Name,
    Host,
    Vendor,
    Tags,
    Rules,
    Drift,
    Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum GroupBy {
    #[default]
    None,
    Vendor,
    Tag,
}

/// One line of the device list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListItem {
    Group {
        key: String,
        count: usize,
        counts: Counts,
        collapsed: bool,
    },
    /// Index into `inventory.devices`.
    Device(usize),
}

/// Filter, sort and group the inventory for the device list.
pub fn list_items(
    devices: &[Device],
    run: &RunData,
    filters: &Filters,
    sort: SortKey,
    desc: bool,
    group: GroupBy,
    collapsed: &BTreeSet<String>,
) -> Vec<ListItem> {
    let mut idx: Vec<usize> = (0..devices.len())
        .filter(|&i| filters.matches(&devices[i], run.key_of(&devices[i].name)))
        .collect();
    sort_indices(&mut idx, devices, run, sort, desc);

    match group {
        GroupBy::None => idx.into_iter().map(ListItem::Device).collect(),
        GroupBy::Vendor | GroupBy::Tag => {
            let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
            for i in idx {
                let d = &devices[i];
                if group == GroupBy::Vendor {
                    groups
                        .entry(vendor_name(d).to_string())
                        .or_default()
                        .push(i);
                } else if d.tags.is_empty() {
                    groups.entry("(no tag)".into()).or_default().push(i);
                } else {
                    for t in &d.tags {
                        groups.entry(t.clone()).or_default().push(i);
                    }
                }
            }
            let mut out = Vec::new();
            for (key, members) in groups {
                let mut counts = Counts::default();
                for &i in &members {
                    counts.add(run.key_of(&devices[i].name));
                }
                let is_collapsed = collapsed.contains(&key);
                out.push(ListItem::Group {
                    key,
                    count: members.len(),
                    counts,
                    collapsed: is_collapsed,
                });
                if !is_collapsed {
                    out.extend(members.into_iter().map(ListItem::Device));
                }
            }
            out
        }
    }
}

pub fn sort_indices(
    idx: &mut [usize],
    devices: &[Device],
    run: &RunData,
    sort: SortKey,
    desc: bool,
) {
    let report = |i: usize| run.reports.get(&devices[i].name);
    idx.sort_by(|&a, &b| {
        let (da, db) = (&devices[a], &devices[b]);
        let ord = match sort {
            SortKey::Status => run
                .key_of(&db.name)
                .severity()
                .cmp(&run.key_of(&da.name).severity()),
            SortKey::Name => da.name.cmp(&db.name),
            SortKey::Host => da.host.cmp(&db.host),
            SortKey::Vendor => vendor_name(da).cmp(vendor_name(db)),
            SortKey::Tags => da.tags.cmp(&db.tags),
            SortKey::Rules => {
                let failed = |i| report(i).map_or(usize::MAX, |r| r.rules.len() - r.rules_passed());
                failed(b).cmp(&failed(a))
            }
            SortKey::Drift => {
                let lines = |i| {
                    report(i)
                        .and_then(|r| r.diff.as_ref())
                        .map_or(0, |d| d.added + d.removed)
                };
                lines(b).cmp(&lines(a))
            }
            SortKey::Duration => {
                let ms = |i| report(i).map_or(0, |r| r.elapsed_ms);
                ms(b).cmp(&ms(a))
            }
        };
        let ord = if desc { ord.reverse() } else { ord };
        ord.then_with(|| da.name.cmp(&db.name))
    });
}

/// Device names in list order, without group headers or duplicates.
pub fn visible_names<'a>(devices: &'a [Device], items: &[ListItem]) -> Vec<&'a str> {
    let mut seen = BTreeSet::new();
    items
        .iter()
        .filter_map(|it| match it {
            ListItem::Device(i) => Some(devices[*i].name.as_str()),
            ListItem::Group { .. } => None,
        })
        .filter(|n| seen.insert(*n))
        .collect()
}

// ------------------------------------------------------------- summaries --

/// One line saying why a device needs attention.
pub fn reason(report: &DeviceReport) -> String {
    match report.status {
        Status::ConnectionError => report
            .error
            .as_deref()
            .unwrap_or("connection failed")
            .lines()
            .next()
            .unwrap_or("connection failed")
            .to_string(),
        Status::ComplianceFail => {
            let failed: Vec<&str> = report
                .rules
                .iter()
                .filter(|r| !r.passed)
                .map(|r| r.name.as_str())
                .collect();
            let mut text = format!(
                "{} rule{} failed: {}",
                failed.len(),
                if failed.len() == 1 { "" } else { "s" },
                failed
                    .iter()
                    .take(3)
                    .copied()
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            if failed.len() > 3 {
                text.push_str(", …");
            }
            text
        }
        Status::DriftDetected => {
            if report.golden_missing {
                "no golden config yet".into()
            } else {
                let (a, r) = report
                    .diff
                    .as_ref()
                    .map_or((0, 0), |d| (d.added, d.removed));
                format!("+{a} −{r} lines differ from the golden config")
            }
        }
        Status::Ok => "matches the golden config".into(),
    }
}

/// Reports worst first (compliance, error, drift), then by name.
pub fn needs_attention<'a>(
    reports: impl Iterator<Item = &'a DeviceReport>,
) -> Vec<&'a DeviceReport> {
    let mut v: Vec<&DeviceReport> = reports.filter(|r| r.status.is_failure()).collect();
    v.sort_by(|a, b| {
        StatusKey::from(b.status)
            .severity()
            .cmp(&StatusKey::from(a.status).severity())
            .then_with(|| {
                let failed = |r: &DeviceReport| r.rules.len() - r.rules_passed();
                failed(b).cmp(&failed(a))
            })
            .then_with(|| a.name.cmp(&b.name))
    });
    v
}

/// Status counts per vendor and per tag.
pub fn breakdown(devices: &[Device], run: &RunData, by_tag: bool) -> Vec<(String, Counts)> {
    let mut map: BTreeMap<String, Counts> = BTreeMap::new();
    for d in devices {
        let key = run.key_of(&d.name);
        if by_tag {
            if d.tags.is_empty() {
                map.entry("(no tag)".into()).or_default().add(key);
            }
            for t in &d.tags {
                map.entry(t.clone()).or_default().add(key);
            }
        } else {
            map.entry(vendor_name(d).to_string()).or_default().add(key);
        }
    }
    let mut v: Vec<(String, Counts)> = map.into_iter().collect();
    v.sort_by(|a, b| b.1.total().cmp(&a.1.total()).then_with(|| a.0.cmp(&b.0)));
    v
}

/// One cell of the compliance matrix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cell {
    Pass,
    Fail,
    /// The rule is scoped to other vendors.
    NotApplicable,
    /// Not evaluated (device not checked yet, or unreachable).
    Unknown,
}

pub fn cell(device: &Device, report: Option<&DeviceReport>, rule: &Rule) -> Cell {
    let applies = rule.vendors.is_empty() || rule.vendors.iter().any(|v| *v == vendor_id(device));
    if !applies {
        return Cell::NotApplicable;
    }
    match report {
        Some(r) if r.error.is_none() => match r.rules.iter().find(|x| x.name == rule.name) {
            Some(x) if x.passed => Cell::Pass,
            Some(_) => Cell::Fail,
            None => Cell::NotApplicable,
        },
        _ => Cell::Unknown,
    }
}

/// Line number mentioned in a rule detail ("found at line 38: ...").
pub fn detail_line(detail: &str) -> Option<usize> {
    detail.match_indices("line ").find_map(|(i, m)| {
        let digits: String = detail[i + m.len()..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        digits.parse().ok()
    })
}

/// Unix time in milliseconds.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::compliance::RuleMode;
    use crate::compliance::RuleResult;
    use crate::diff;

    pub fn device(name: &str, vendor: &str, tags: &[&str]) -> Device {
        let mut d = Device::for_test(name, vendor);
        d.tags = tags.iter().map(|t| t.to_string()).collect();
        d
    }

    pub fn report(name: &str, status: Status) -> DeviceReport {
        let rules = match status {
            Status::ComplianceFail => vec![
                RuleResult {
                    name: "SSH v2".into(),
                    description: None,
                    mode: RuleMode::Required,
                    pattern: "^ip ssh version 2$".into(),
                    passed: false,
                    detail: "required line is missing".into(),
                },
                RuleResult {
                    name: "No HTTP".into(),
                    description: None,
                    mode: RuleMode::Forbidden,
                    pattern: "^ip http server$".into(),
                    passed: false,
                    detail: "forbidden line found at line 38: ip http server".into(),
                },
            ],
            _ => Vec::new(),
        };
        let diff = match status {
            Status::DriftDetected => Some(diff::compute("a\nb\n", "a\nc\nd\n", "g", "r", 3)),
            _ => Some(diff::compute("a\n", "a\n", "g", "r", 3)),
        };
        DeviceReport {
            name: name.into(),
            address: "192.0.2.1:22".into(),
            vendor: "cisco_ios".into(),
            vendor_name: "Cisco IOS".into(),
            golden: format!("golden/{name}.cfg"),
            status,
            error: (status == Status::ConnectionError).then(|| "TCP connect timed out".into()),
            golden_missing: false,
            rules,
            diff,
            ignored_lines: Vec::new(),
            elapsed_ms: 100,
            log: Vec::new(),
            warnings: Vec::new(),
            running: String::new(),
        }
    }

    fn sample() -> (Vec<Device>, RunData) {
        let devices = vec![
            device("core-1", "cisco_ios", &["dc1", "core"]),
            device("leaf-1", "arista_eos", &["dc1"]),
            device("fw-1", "fortios", &["dc2"]),
            device("edge-1", "cisco_ios", &[]),
        ];
        let mut run = RunData::default();
        run.start(&devices, Mode::Mock, 0);
        run.device_done(report("core-1", Status::Ok));
        run.device_done(report("leaf-1", Status::DriftDetected));
        run.device_done(report("fw-1", Status::ComplianceFail));
        (devices, run)
    }

    fn names(devices: &[Device], items: &[ListItem]) -> Vec<String> {
        items
            .iter()
            .map(|i| match i {
                ListItem::Device(i) => devices[*i].name.clone(),
                ListItem::Group { key, .. } => format!("[{key}]"),
            })
            .collect()
    }

    #[test]
    fn default_sort_puts_worst_first() {
        let (devices, run) = sample();
        let items = list_items(
            &devices,
            &run,
            &Filters::default(),
            SortKey::Status,
            false,
            GroupBy::None,
            &BTreeSet::new(),
        );
        assert_eq!(
            names(&devices, &items),
            ["fw-1", "leaf-1", "edge-1", "core-1"]
        );
    }

    #[test]
    fn filters_combine_status_vendor_tag_and_text() {
        let (devices, run) = sample();
        let mut f = Filters::default();
        f.vendors.insert("fortinet_fortios".into());
        assert!(f.matches(&devices[2], run.key_of("fw-1")));
        assert!(!f.matches(&devices[0], run.key_of("core-1")));
        let mut f = Filters::default();
        f.statuses.insert(StatusKey::Pending);
        let items = list_items(
            &devices,
            &run,
            &f,
            SortKey::Name,
            false,
            GroupBy::None,
            &BTreeSet::new(),
        );
        assert_eq!(names(&devices, &items), ["edge-1"]);
        let f = Filters {
            query: "dc1 core".into(),
            ..Filters::default()
        };
        let items = list_items(
            &devices,
            &run,
            &f,
            SortKey::Name,
            false,
            GroupBy::None,
            &BTreeSet::new(),
        );
        assert_eq!(names(&devices, &items), ["core-1"]);
    }

    #[test]
    fn grouping_by_tag_lists_devices_in_every_tag_and_collapses() {
        let (devices, run) = sample();
        let mut collapsed = BTreeSet::new();
        collapsed.insert("dc2".to_string());
        let items = list_items(
            &devices,
            &run,
            &Filters::default(),
            SortKey::Name,
            false,
            GroupBy::Tag,
            &collapsed,
        );
        assert_eq!(
            names(&devices, &items),
            [
                "[(no tag)]",
                "edge-1",
                "[core]",
                "core-1",
                "[dc1]",
                "core-1",
                "leaf-1",
                "[dc2]"
            ]
        );
        assert_eq!(
            visible_names(&devices, &items),
            ["edge-1", "core-1", "leaf-1"]
        );
    }

    #[test]
    fn needs_attention_and_reasons() {
        let (_, run) = sample();
        let worst = needs_attention(run.reports.values());
        assert_eq!(worst[0].name, "fw-1");
        assert_eq!(worst[1].name, "leaf-1");
        assert_eq!(reason(worst[0]), "2 rules failed: SSH v2, No HTTP");
        assert_eq!(
            reason(worst[1]),
            "+2 −1 lines differ from the golden config"
        );
        assert_eq!(
            detail_line("forbidden line found at line 38: ip http server"),
            Some(38)
        );
        assert_eq!(detail_line("required line is missing"), None);
    }

    #[test]
    fn five_hundred_devices_filter_and_sort_quickly() {
        let devices: Vec<Device> = (0..500)
            .map(|i| device(&format!("dev-{i:04}"), "cisco_ios", &["dc1"]))
            .collect();
        let run = RunData::default();
        let started = std::time::Instant::now();
        for _ in 0..50 {
            let f = Filters {
                query: "dev-04".into(),
                ..Filters::default()
            };
            let items = list_items(
                &devices,
                &run,
                &f,
                SortKey::Name,
                true,
                GroupBy::Tag,
                &BTreeSet::new(),
            );
            assert_eq!(items.len(), 101);
        }
        // 50 full passes; generous bound so slow CI machines pass too.
        assert!(started.elapsed().as_millis() < 2_000);
    }
}
