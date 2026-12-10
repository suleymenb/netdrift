//! Command-line interface (clap derive) and subcommand dispatch.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{bail, Context, Result};
use clap::{Args, Parser, Subcommand};

use crate::engine::{self, Mode, RunOptions};
use crate::hostkey::HostKeyPolicy;
use crate::report;
use crate::workspace;

const AFTER_HELP: &str = "\
Examples:
  netdrift check --mock -i inventory.toml  Replay recorded sessions instead of connecting
  netdrift check -i inventory.toml         Check real devices over SSH
  netdrift check -d core-rtr-01,edge-rtr-02 --no-diff
  netdrift check --json > report.json      Machine-readable output for CI
  netdrift update-golden -d dist-sw-01     Accept a device's current config
  netdrift secrets                         Show where each login comes from (never values)
  netdrift gui                             Open the desktop dashboard

Credentials are never stored in the inventory: each login field names where
to get it: env:NAME, keychain:service/account, vault:mount/path#field,
op://vault/item/field or file:/path (default env:NETDRIFT_USER / NETDRIFT_PASS).

Exit codes: 0 = every device OK, 1 = drift, compliance failure or error.";

#[derive(Debug, Parser)]
#[command(
    name = "netdrift",
    version,
    about = "Network config drift & compliance checker",
    long_about = "netdrift connects to network devices over SSH (in parallel), fetches their \
running configuration, removes lines that change on their own, checks mandatory compliance \
rules and shows a colorized diff against a locally stored golden config.\n\n\
Run without a subcommand to open the desktop dashboard.",
    after_help = AFTER_HELP
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,

    /// Inventory file [default: ./inventory.toml]
    #[arg(short, long, global = true, value_name = "FILE")]
    pub inventory: Option<PathBuf>,

    /// Compliance rules file [default: `settings.compliance` next to the inventory]
    #[arg(short, long, global = true, value_name = "FILE")]
    pub compliance: Option<PathBuf>,

    /// Replay the recorded sessions in `mock_dir` instead of connecting over SSH
    #[arg(long, global = true, visible_alias = "dry-run")]
    pub mock: bool,

    /// Only these devices (comma separated or repeated)
    #[arg(
        short,
        long = "device",
        global = true,
        value_name = "NAME",
        value_delimiter = ','
    )]
    pub devices: Vec<String>,

    /// Maximum parallel SSH sessions [default: settings.concurrency]
    #[arg(short = 'j', long, global = true, value_name = "N")]
    pub concurrency: Option<usize>,

    /// Per-device timeout in seconds [default: settings.timeout_secs]
    #[arg(short, long, global = true, value_name = "SECS")]
    pub timeout: Option<u64>,

    /// Host key policy for live SSH [default: settings.host_key_checking, which defaults to strict]
    #[arg(long, global = true, value_enum, value_name = "POLICY")]
    pub host_key_checking: Option<HostKeyPolicy>,

    /// Disable colors (also honoured: NO_COLOR environment variable)
    #[arg(long, global = true)]
    pub no_color: bool,

    /// Open the dashboard, save a PNG of the window after it has drawn, and exit
    #[arg(long, value_name = "FILE.png", hide = true)]
    pub screenshot: Option<PathBuf>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Fetch configs, validate compliance rules and show drift against the golden configs
    Check(CheckArgs),
    /// Save the currently fetched configs as the new golden configs
    UpdateGolden,
    /// Show where every login (devices and jump hosts) comes from and whether it resolves; never prints values
    Secrets(SecretsArgs),
    /// Inventory tools: import devices from NetBox, Nautobot, a CSV file or an Ansible inventory
    #[command(subcommand)]
    Inventory(InventoryCommand),
    /// Open the desktop dashboard (the default when no subcommand is given)
    Gui,
}

#[derive(Debug, Args)]
pub struct CheckArgs {
    /// Don't print diffs, only the per-device status
    #[arg(long)]
    pub no_diff: bool,

    /// Unchanged lines shown around each change [default: settings.context_lines]
    #[arg(short = 'U', long, value_name = "LINES")]
    pub context: Option<usize>,

    /// Only print failing rules and the status line per device
    #[arg(short, long)]
    pub quiet: bool,

    /// Print the full report as JSON (for CI pipelines and dashboards)
    #[arg(long, conflicts_with_all = ["quiet", "no_diff"])]
    pub json: bool,
}

#[derive(Debug, Subcommand)]
pub enum InventoryCommand {
    /// Write an inventory.toml from NetBox, Nautobot, CSV or an Ansible inventory
    #[command(after_help = IMPORT_HELP)]
    Import(Box<ImportArgs>),
}

const IMPORT_HELP: &str = "\
Examples:
  netdrift inventory import netbox --url https://netbox.example.net --site dc1 -o dc1/inventory.toml
  netdrift inventory import nautobot --url https://nautobot.example.net --token vault:secret/nautobot#token
  netdrift inventory import csv devices.csv
  netdrift inventory import ansible hosts.yml --print

The API token comes from NETBOX_TOKEN / NAUTOBOT_TOKEN unless --token-env or --token
says otherwise. Devices whose platform has no netdrift vendor are listed and skipped;
map extra platform names with --platform-map (a TOML file with a [platforms] table).";

#[derive(Debug, Args)]
pub struct ImportArgs {
    /// Where the devices come from
    #[arg(value_enum)]
    pub from: crate::import::SourceKind,

    /// CSV or Ansible inventory file (csv / ansible)
    #[arg(value_name = "FILE")]
    pub file: Option<PathBuf>,

    /// NetBox / Nautobot URL, e.g. https://netbox.example.net
    #[arg(long)]
    pub url: Option<String>,

    /// Environment variable holding the API token [default: NETBOX_TOKEN or NAUTOBOT_TOKEN]
    #[arg(long, value_name = "NAME", conflicts_with = "token")]
    pub token_env: Option<String>,

    /// API token as a secret reference (env:, keychain:, vault:, op://, file:)
    #[arg(long, value_name = "REF")]
    pub token: Option<String>,

    /// Only this site (NetBox site slug, Nautobot location name)
    #[arg(long)]
    pub site: Option<String>,

    /// Only this device role
    #[arg(long)]
    pub role: Option<String>,

    /// Only devices with this tag (repeatable)
    #[arg(long = "tag", value_name = "TAG")]
    pub tags: Vec<String>,

    /// Device status filter; "" for any status
    #[arg(long, default_value = "active")]
    pub status: String,

    /// TOML file with extra platform mappings ([platforms] "slug" = "vendor_id")
    #[arg(long, value_name = "FILE")]
    pub platform_map: Option<PathBuf>,

    /// Extra CA certificate(s) (PEM) for the API's HTTPS certificate
    #[arg(long, value_name = "FILE")]
    pub ca_file: Option<PathBuf>,

    /// Read a recorded API response (JSON) instead of calling the API
    #[arg(long, value_name = "FILE", hide = true)]
    pub fixture: Option<PathBuf>,

    /// Golden configs go to DIR/<name>.cfg
    #[arg(long, value_name = "DIR", default_value = "golden")]
    pub golden_dir: String,

    /// Inventory file to write
    #[arg(short, long, value_name = "FILE", default_value = "inventory.toml")]
    pub output: PathBuf,

    /// Overwrite the output file if it exists
    #[arg(long)]
    pub force: bool,

    /// Print the inventory to stdout instead of writing it
    #[arg(long)]
    pub print: bool,

    /// Print the import result (devices + skipped) as JSON instead of writing
    #[arg(long, conflicts_with = "print")]
    pub json: bool,
}

impl ImportArgs {
    pub fn source_config(&self) -> crate::import::SourceConfig {
        let path = |p: &PathBuf| p.display().to_string();
        let mut cfg = crate::import::SourceConfig::new(self.from);
        cfg.url = self.url.clone();
        cfg.token = self
            .token
            .clone()
            .or_else(|| self.token_env.as_ref().map(|n| format!("env:{n}")));
        cfg.file = self.file.as_ref().map(path);
        cfg.site = self.site.clone();
        cfg.role = self.role.clone();
        cfg.tags = self.tags.clone();
        cfg.status = Some(self.status.clone());
        cfg.platform_map = self.platform_map.as_ref().map(path);
        cfg.ca_file = self.ca_file.as_ref().map(path);
        cfg.fixture = self.fixture.as_ref().map(path);
        cfg.golden_dir = Some(self.golden_dir.clone());
        cfg
    }
}

#[derive(Debug, Args)]
pub struct SecretsArgs {
    /// Only check environment variables and key files; skip keychain, Vault and 1Password lookups
    #[arg(long)]
    pub offline: bool,

    /// Print the result as JSON (sources and states only, never values)
    #[arg(long)]
    pub json: bool,
}

impl Cli {
    fn run_options(&self, context: Option<usize>) -> RunOptions {
        RunOptions {
            mode: if self.mock { Mode::Mock } else { Mode::Live },
            concurrency: self.concurrency,
            timeout_secs: self.timeout,
            context_lines: context,
            devices: self.devices.clone(),
            host_key_checking: self.host_key_checking,
        }
    }
}

/// Run `check` or `update-golden`; returns the process exit code.
pub async fn run(cli: Cli) -> Result<u8> {
    if let Some(Command::Inventory(InventoryCommand::Import(args))) = &cli.command {
        return import(args).await;
    }
    let ws = workspace::load(cli.inventory.as_deref(), cli.compliance.as_deref())
        .context("could not load the inventory")?;
    let ws = Arc::new(ws);

    match &cli.command {
        Some(Command::Check(args)) => {
            if let (Some(s), false) = (&ws.source, args.json) {
                eprintln!("{}", s.line());
            }
            let opts = cli.run_options(args.context);
            let summary = engine::run_check(ws.clone(), opts, None).await?;
            if args.json {
                println!("{}", serde_json::to_string_pretty(&summary)?);
            } else {
                report::print_check(&summary, &ws, args.quiet, !args.no_diff);
            }
            Ok(summary.exit_code())
        }
        Some(Command::UpdateGolden) => {
            let opts = cli.run_options(None);
            let summary = engine::update_golden(ws.clone(), opts).await?;
            report::print_update(&summary, &ws);
            Ok(summary.exit_code())
        }
        Some(Command::Secrets(args)) => {
            let base = ws.store.base_dir().map(std::path::Path::to_path_buf);
            let offline = args.offline;
            let ws2 = ws.clone();
            let devices = cli.devices.clone();
            let rows = tokio::task::spawn_blocking(move || {
                let resolver = crate::secrets::Resolver::new(base);
                ws2.inventory
                    .devices
                    .iter()
                    .filter(|d| devices.is_empty() || devices.contains(&d.name))
                    .map(|d| {
                        let r = (!offline).then_some(&resolver);
                        (d.name.clone(), crate::logins::check(&ws2, d, r))
                    })
                    .collect::<Vec<_>>()
            })
            .await
            .context("secret check stopped")?;
            if let Some(missing) = cli
                .devices
                .iter()
                .find(|n| !rows.iter().any(|(d, _)| d == *n))
            {
                bail!("no device named {missing:?} in the inventory");
            }
            if args.json {
                let out: Vec<_> = rows
                    .iter()
                    .map(|(d, f)| serde_json::json!({"device": d, "credentials": f}))
                    .collect();
                println!("{}", serde_json::to_string_pretty(&out)?);
            } else {
                report::print_secrets(&rows, &ws, offline);
            }
            let bad = rows.iter().flat_map(|(_, f)| f).any(|f| f.is_problem());
            Ok(u8::from(bad))
        }
        Some(Command::Inventory(_)) => bail!("inventory commands are handled before loading"),
        Some(Command::Gui) | None => bail!("the dashboard is started from main"),
    }
}

/// `netdrift inventory import …`: no workspace needed.
async fn import(args: &ImportArgs) -> Result<u8> {
    let cfg = args.source_config();
    let base = std::env::current_dir().context("no current folder")?;
    let report = tokio::task::spawn_blocking(move || {
        let resolver = crate::secrets::Resolver::new(Some(base.clone()));
        crate::import::run(&cfg, &base, &resolver)
    })
    .await
    .context("import stopped")?
    .map_err(|e| anyhow::anyhow!(e))?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(u8::from(report.devices.is_empty()));
    }
    if args.print {
        print!("{}", crate::import::render(&report, &args.golden_dir));
        report::print_import(&report, None, true);
        return Ok(u8::from(report.devices.is_empty()));
    }
    let written = crate::import::write(&report, &args.output, &args.golden_dir, args.force)
        .map_err(|e| anyhow::anyhow!(e))?;
    report::print_import(&report, Some(&written), false);
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn dry_run_is_an_alias_for_mock() {
        let cli = Cli::parse_from(["netdrift", "check", "--dry-run", "-d", "a,b"]);
        assert!(cli.mock);
        assert_eq!(cli.devices, vec!["a", "b"]);
    }
}
