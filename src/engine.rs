//! The check pipeline: fetch → sanitize → compliance → diff, for many devices
//! in parallel (bounded by `settings.concurrency`).

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::compliance::RuleResult;
use crate::diff::{self, DiffReport};
use crate::error::NetdriftError;
use crate::hostkey::HostKeyPolicy;
use crate::inventory::Device;
use crate::mock;
use crate::phase::{self, Phase, PhaseFn, PhaseHook};
use crate::secrets::Resolver;
use crate::ssh::{self, Credentials, FetchFailure, FetchResult, Hop, SshOptions};
use crate::vendor;
use crate::workspace::Workspace;

/// Where configurations come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Replay recorded sessions from `mock_dir`.
    Mock,
    /// Real SSH sessions.
    Live,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Mode::Mock => "mock",
            Mode::Live => "live",
        }
    }
}

/// Options shared by `check` and `update-golden`.
#[derive(Debug, Clone)]
pub struct RunOptions {
    pub mode: Mode,
    /// Overrides `settings.concurrency`.
    pub concurrency: Option<usize>,
    /// Overrides `settings.timeout_secs`.
    pub timeout_secs: Option<u64>,
    /// Overrides `settings.context_lines`.
    pub context_lines: Option<usize>,
    /// Only these devices (empty = all).
    pub devices: Vec<String>,
    /// Overrides `settings.host_key_checking`.
    pub host_key_checking: Option<HostKeyPolicy>,
}

/// Overall verdict for one device, from best to worst.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Status {
    Ok,
    DriftDetected,
    ComplianceFail,
    ConnectionError,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::Ok => "OK",
            Status::DriftDetected => "DRIFT DETECTED",
            Status::ComplianceFail => "COMPLIANCE FAIL",
            Status::ConnectionError => "CONNECTION ERROR",
        }
    }

    pub fn is_failure(self) -> bool {
        self != Status::Ok
    }
}

/// Everything known about one device after a check.
#[derive(Debug, Clone, Serialize)]
pub struct DeviceReport {
    pub name: String,
    pub address: String,
    pub vendor: String,
    pub vendor_name: String,
    pub golden: String,
    pub status: Status,
    pub error: Option<String>,
    pub golden_missing: bool,
    pub rules: Vec<RuleResult>,
    pub diff: Option<DiffReport>,
    /// Dynamic lines removed before diffing (line number, text).
    pub ignored_lines: Vec<(usize, String)>,
    pub elapsed_ms: u64,
    pub log: Vec<String>,
    /// Problems that did not stop the check (e.g. host key checking is off).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// Sanitized running config (used by the GUI viewer).
    #[serde(skip)]
    pub running: String,
}

impl DeviceReport {
    pub fn rules_passed(&self) -> usize {
        self.rules.iter().filter(|r| r.passed).count()
    }
    pub fn drift(&self) -> bool {
        self.golden_missing || self.diff.as_ref().is_some_and(DiffReport::has_changes)
    }
}

/// Result of `netdrift check`.
#[derive(Debug, Clone, Serialize)]
pub struct CheckSummary {
    pub mode: Mode,
    pub elapsed_ms: u64,
    pub devices: Vec<DeviceReport>,
}

impl CheckSummary {
    pub fn count(&self, status: Status) -> usize {
        self.devices.iter().filter(|d| d.status == status).count()
    }
    pub fn failures(&self) -> usize {
        self.devices
            .iter()
            .filter(|d| d.status.is_failure())
            .count()
    }
    /// CI-friendly exit code: 0 when every device is OK, otherwise 1.
    pub fn exit_code(&self) -> u8 {
        u8::from(self.failures() > 0)
    }
}

/// Result of saving one golden config.
#[derive(Debug, Clone, Serialize)]
pub struct GoldenUpdate {
    pub name: String,
    pub path: String,
    /// Number of lines written, or the error.
    pub outcome: Result<usize, String>,
    pub elapsed_ms: u64,
}

/// Result of `netdrift update-golden`.
#[derive(Debug, Clone, Serialize)]
pub struct UpdateSummary {
    pub mode: Mode,
    pub elapsed_ms: u64,
    pub devices: Vec<GoldenUpdate>,
}

impl UpdateSummary {
    pub fn exit_code(&self) -> u8 {
        u8::from(self.devices.iter().any(|d| d.outcome.is_err()))
    }
}

/// Called whenever a device finishes (used by the GUI for live progress).
pub type Progress = Arc<dyn Fn(&DeviceReport) + Send + Sync>;

fn timeout(ws: &Workspace, opts: &RunOptions) -> Duration {
    Duration::from_secs(
        opts.timeout_secs
            .unwrap_or(ws.inventory.settings.timeout_secs)
            .max(1),
    )
}

fn concurrency(ws: &Workspace, opts: &RunOptions) -> usize {
    opts.concurrency
        .unwrap_or(ws.inventory.settings.concurrency)
        .max(1)
}

/// How to collect configurations, resolved from settings + CLI overrides.
#[derive(Debug, Clone, Copy)]
struct FetchParams {
    mode: Mode,
    timeout: Duration,
    /// `--timeout` was given: it wins over vendor minimums.
    timeout_overridden: bool,
    host_keys: HostKeyPolicy,
}

impl FetchParams {
    /// The settings timeout, raised to the vendor's minimum (PAN-OS is slow)
    /// unless `--timeout` was given explicitly.
    fn timeout_for(&self, driver: &dyn vendor::Vendor) -> Duration {
        if self.timeout_overridden {
            self.timeout
        } else {
            self.timeout
                .max(Duration::from_secs(driver.min_timeout_secs()))
        }
    }
}

fn fetch_params(ws: &Workspace, opts: &RunOptions) -> FetchParams {
    FetchParams {
        mode: opts.mode,
        timeout: timeout(ws, opts),
        timeout_overridden: opts.timeout_secs.is_some(),
        host_keys: opts
            .host_key_checking
            .unwrap_or(ws.inventory.settings.host_key_checking),
    }
}

/// Collect one device's configuration (mock or live).
async fn fetch_device(
    ws: &Workspace,
    device: &Device,
    params: FetchParams,
    phase: &PhaseHook,
    resolver: &Arc<Resolver>,
) -> FetchResult {
    let driver = vendor::lookup(&device.vendor)?;
    let chain = ws
        .inventory
        .jump_chain(device)
        .map_err(NetdriftError::Inventory)?;
    match params.mode {
        Mode::Mock => {
            let via: Vec<String> = chain
                .iter()
                .map(|j| format!("{} ({})", j.name, j.address()))
                .collect();
            Ok(mock::fetch(
                &ws.store,
                &ws.inventory.settings.mock_dir,
                device,
                driver,
                phase,
                &via,
            )
            .await?)
        }
        Mode::Live => {
            let (creds, hops) = resolve_logins(ws, device, &chain, resolver).await?;
            let opts = SshOptions {
                timeout: params.timeout_for(driver),
                known_hosts: ws.store.resolve_path(&ws.inventory.settings.known_hosts),
                host_key_checking: params.host_keys,
                phase: phase.clone(),
            };
            ssh::fetch_running_config(device, driver, creds, hops, opts).await
        }
    }
}

/// Resolve the device's and every jump host's credentials. Keychain, Vault
/// and 1Password lookups block, so they run on the blocking pool; the run's
/// resolver caches each reference, so shared secrets are fetched once.
async fn resolve_logins(
    ws: &Workspace,
    device: &Device,
    chain: &[&crate::inventory::Jump],
    resolver: &Arc<Resolver>,
) -> Result<(Credentials, Vec<Hop>), NetdriftError> {
    let settings = &ws.inventory.settings;
    let spec = device.auth(settings).map_err(NetdriftError::Inventory)?;
    let key_file = device.key_file.as_deref().map(|k| ws.store.resolve_path(k));
    let mut hop_specs = Vec::new();
    for j in chain {
        let jspec = j
            .auth(settings)
            .map_err(|e| NetdriftError::Inventory(format!("jump '{}': {e}", j.name)))?;
        let jkey = j.key_file.as_deref().map(|k| ws.store.resolve_path(k));
        hop_specs.push((j.name.clone(), j.host.clone(), j.port, jspec, jkey));
    }
    let resolver = resolver.clone();
    tokio::task::spawn_blocking(move || {
        let mut hops = Vec::new();
        for (name, host, port, jspec, jkey) in hop_specs {
            let creds =
                Credentials::resolve(&jspec, &resolver, jkey).map_err(|e| NetdriftError::Jump {
                    name: name.clone(),
                    source: Box::new(e),
                })?;
            hops.push(Hop {
                name,
                host,
                port,
                creds,
            });
        }
        let creds = Credentials::resolve(&spec, &resolver, key_file)?;
        Ok((creds, hops))
    })
    .await
    .map_err(|e| NetdriftError::Internal(format!("credential lookup failed: {e}")))?
}

/// Run a job for every selected device, at most `concurrency` at a time,
/// returning results in inventory order.
async fn for_each_device<T, F, Fut>(
    ws: Arc<Workspace>,
    opts: &RunOptions,
    job: F,
) -> Result<Vec<T>, NetdriftError>
where
    T: Send + 'static,
    F: Fn(Arc<Workspace>, Device) -> Fut,
    Fut: std::future::Future<Output = T> + Send + 'static,
{
    let devices = ws.inventory.select(&opts.devices)?;
    let semaphore = Arc::new(Semaphore::new(concurrency(&ws, opts)));
    let mut set = JoinSet::new();
    let count = devices.len();
    for (index, device) in devices.into_iter().enumerate() {
        let semaphore = semaphore.clone();
        let fut = job(ws.clone(), device);
        set.spawn(async move {
            // The semaphore is never closed, so acquiring cannot fail.
            let _permit = semaphore.acquire_owned().await.ok();
            (index, fut.await)
        });
    }
    let mut results: Vec<Option<T>> = (0..count).map(|_| None).collect();
    while let Some(joined) = set.join_next().await {
        let (index, value) =
            joined.map_err(|e| NetdriftError::Internal(format!("device task failed: {e}")))?;
        results[index] = Some(value);
    }
    Ok(results.into_iter().flatten().collect())
}

/// `netdrift check`.
pub async fn run_check(
    ws: Arc<Workspace>,
    opts: RunOptions,
    progress: Option<Progress>,
) -> Result<CheckSummary, NetdriftError> {
    run_check_observed(ws, opts, progress, None).await
}

/// `netdrift check`, also reporting each device's phase (connecting,
/// authenticating, fetching, comparing, done) for live progress displays.
pub async fn run_check_observed(
    ws: Arc<Workspace>,
    opts: RunOptions,
    progress: Option<Progress>,
    phases: Option<PhaseFn>,
) -> Result<CheckSummary, NetdriftError> {
    let started = Instant::now();
    let mode = opts.mode;
    let params = fetch_params(&ws, &opts);
    let resolver = run_resolver(&ws);
    let context = opts
        .context_lines
        .unwrap_or(ws.inventory.settings.context_lines);
    let devices = for_each_device(ws, &opts, move |ws, device| {
        let progress = progress.clone();
        let phase = phase::hook_for(&phases, &device.name);
        let resolver = resolver.clone();
        async move {
            let report = check_device(&ws, &device, params, context, &phase, &resolver).await;
            phase.report(Phase::Done);
            if let Some(callback) = &progress {
                callback(&report);
            }
            report
        }
    })
    .await?;
    Ok(CheckSummary {
        mode,
        elapsed_ms: elapsed_ms(started),
        devices,
    })
}

async fn check_device(
    ws: &Workspace,
    device: &Device,
    params: FetchParams,
    context: usize,
    phase: &PhaseHook,
    resolver: &Arc<Resolver>,
) -> DeviceReport {
    phase.report(Phase::Connecting);
    let started = Instant::now();
    let vendor_name = vendor::lookup(&device.vendor)
        .map(|v| v.display_name().to_string())
        .unwrap_or_else(|_| device.vendor.clone());
    let mut report = DeviceReport {
        name: device.name.clone(),
        address: device.address(),
        vendor: device.vendor.clone(),
        vendor_name,
        golden: device.golden.clone(),
        status: Status::ConnectionError,
        error: None,
        golden_missing: false,
        rules: Vec::new(),
        diff: None,
        ignored_lines: Vec::new(),
        elapsed_ms: 0,
        log: Vec::new(),
        warnings: Vec::new(),
        running: String::new(),
    };

    let fetched = match fetch_device(ws, device, params, phase, resolver).await {
        Ok(fetched) => fetched,
        Err(failure) => {
            let FetchFailure { error, partial } = *failure;
            report.log = partial.log;
            report.warnings = partial.warnings;
            report.error = Some(error.to_string());
            report.log.push(format!("error: {error}"));
            report.elapsed_ms = elapsed_ms(started);
            return report;
        }
    };
    report.log = fetched.log;
    report.warnings = fetched.warnings;
    phase.report(Phase::Comparing);

    let driver = match vendor::lookup(&device.vendor) {
        Ok(driver) => driver,
        Err(e) => {
            report.error = Some(e.to_string());
            report.elapsed_ms = elapsed_ms(started);
            return report;
        }
    };

    // Mask secrets and drop dynamic lines, then check compliance.
    let running = ws.compliance.sanitize_for(driver, &fetched.config);
    report.rules = ws.compliance.evaluate(driver.id(), &running.text);
    report.ignored_lines = running.ignored;
    report.log.push(format!(
        "sanitized: {} dynamic line(s) ignored, {} rule(s) evaluated",
        report.ignored_lines.len(),
        report.rules.len()
    ));

    // Compare against the golden config.
    match ws.store.read(&device.golden) {
        Ok(golden) => {
            report.golden_missing = golden.is_none();
            let golden_text = golden
                .map(|g| ws.compliance.sanitize_for(driver, &g).text)
                .unwrap_or_default();
            let d = diff::compute(
                &golden_text,
                &running.text,
                &format!("golden/{}", device.name),
                &format!("running/{}", device.name),
                context,
            );
            report
                .log
                .push(format!("diff: +{} -{} lines", d.added, d.removed));
            report.diff = Some(d);
        }
        Err(e) => {
            report.error = Some(format!("golden config: {e}"));
        }
    }
    report.running = running.text;

    report.status = if report.error.is_some() {
        Status::ConnectionError
    } else if report.rules.iter().any(|r| !r.passed) {
        Status::ComplianceFail
    } else if report.drift() {
        Status::DriftDetected
    } else {
        Status::Ok
    };
    report.elapsed_ms = elapsed_ms(started);
    report
}

/// `netdrift update-golden`: store the fetched configs as the new baseline.
pub async fn update_golden(
    ws: Arc<Workspace>,
    opts: RunOptions,
) -> Result<UpdateSummary, NetdriftError> {
    let started = Instant::now();
    let mode = opts.mode;
    let params = fetch_params(&ws, &opts);
    let resolver = run_resolver(&ws);
    let devices = for_each_device(ws, &opts, move |ws, device| {
        let resolver = resolver.clone();
        async move {
            let started = Instant::now();
            let outcome =
                match fetch_device(&ws, &device, params, &PhaseHook::default(), &resolver).await {
                    Ok(fetched) => match vendor::lookup(&device.vendor) {
                        // Secrets that change on every output (FortiOS ENC, ...) are
                        // masked so golden files never hold them.
                        Ok(driver) => {
                            let masked = ws.compliance.mask_for(driver, &fetched.config);
                            ws.store
                                .write(&device.golden, &masked)
                                .map(|_| masked.lines().count())
                                .map_err(|e| e.to_string())
                        }
                        Err(e) => Err(e.to_string()),
                    },
                    Err(failure) => Err(failure.error.to_string()),
                };
            GoldenUpdate {
                name: device.name.clone(),
                path: ws.store.display(&device.golden),
                outcome,
                elapsed_ms: elapsed_ms(started),
            }
        }
    })
    .await?;
    Ok(UpdateSummary {
        mode,
        elapsed_ms: elapsed_ms(started),
        devices,
    })
}

/// One secret cache per run: each reference is fetched at most once.
fn run_resolver(ws: &Workspace) -> Arc<Resolver> {
    Arc::new(Resolver::new(
        ws.store.base_dir().map(std::path::Path::to_path_buf),
    ))
}

fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compliance::Compliance;
    use crate::inventory::Inventory;
    use crate::store::Store;

    fn sample_workspace() -> Arc<Workspace> {
        let store = Store::embedded();
        let inventory =
            Inventory::parse(&store.read("inventory.toml").unwrap().unwrap(), "inv").unwrap();
        let compliance =
            Compliance::parse(&store.read("compliance.toml").unwrap().unwrap(), "c").unwrap();
        Arc::new(Workspace {
            store,
            inventory,
            compliance,
            inventory_label: "inv".into(),
            compliance_label: "c".into(),
            source: None,
        })
    }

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
    async fn sample_mock_run_shows_every_status() {
        let summary = run_check(sample_workspace(), mock_opts(), None)
            .await
            .unwrap();
        let status = |name: &str| {
            summary
                .devices
                .iter()
                .find(|d| d.name == name)
                .unwrap()
                .status
        };
        assert_eq!(status("core-rtr-01"), Status::Ok);
        assert_eq!(status("dist-sw-01"), Status::DriftDetected);
        assert_eq!(status("edge-rtr-02"), Status::ComplianceFail);
        assert_eq!(status("leaf-sw-01"), Status::Ok);
        assert_eq!(status("branch-rtr-03"), Status::ConnectionError);
        assert_eq!(summary.exit_code(), 1);
    }

    #[tokio::test]
    async fn update_golden_then_check_is_clean() {
        let ws = sample_workspace();
        let mut opts = mock_opts();
        opts.devices = vec!["dist-sw-01".into()];
        let update = update_golden(ws.clone(), opts.clone()).await.unwrap();
        assert_eq!(update.exit_code(), 0);
        let summary = run_check(ws, opts, None).await.unwrap();
        assert_eq!(summary.devices[0].status, Status::Ok);
        assert_eq!(summary.exit_code(), 0);
    }
}
