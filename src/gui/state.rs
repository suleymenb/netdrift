//! UI state, kept apart from drawing: what is selected, filtered, open or
//! remembered between runs. Views read it, change it, and push [`Action`]s
//! for anything that touches data or the engine; the app applies those
//! actions after the frame is drawn.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::diffmodel::FullDiff;
use super::model::{Filters, GroupBy, SortKey, StatusKey};
use crate::engine::Mode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum View {
    #[default]
    Overview,
    Devices,
    Compliance,
    History,
    Settings,
}

impl View {
    pub const ALL: [View; 5] = [
        View::Overview,
        View::Devices,
        View::Compliance,
        View::History,
        View::Settings,
    ];

    pub fn label(self) -> &'static str {
        match self {
            View::Overview => "Overview",
            View::Devices => "Devices",
            View::Compliance => "Compliance",
            View::History => "History",
            View::Settings => "Settings",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ThemePref {
    #[default]
    System,
    Dark,
    Light,
    Midnight,
    Forest,
    Graphite,
    Paper,
    Arctic,
    /// High contrast.
    Contrast,
}

impl ThemePref {
    pub const ALL: [ThemePref; 9] = [
        ThemePref::System,
        ThemePref::Dark,
        ThemePref::Light,
        ThemePref::Midnight,
        ThemePref::Forest,
        ThemePref::Graphite,
        ThemePref::Paper,
        ThemePref::Arctic,
        ThemePref::Contrast,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ThemePref::System => "System",
            ThemePref::Dark => "Dark",
            ThemePref::Light => "Light",
            ThemePref::Midnight => "Midnight",
            ThemePref::Forest => "Forest",
            ThemePref::Graphite => "Graphite",
            ThemePref::Paper => "Paper",
            ThemePref::Arctic => "Arctic",
            ThemePref::Contrast => "High contrast",
        }
    }

    /// Name used by `NETDRIFT_GUI_THEME`.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| {
            t.label()
                .split_whitespace()
                .next()
                .unwrap_or("")
                .eq_ignore_ascii_case(name)
        })
    }

    /// The fixed palette, or `None` for "follow the system".
    pub fn fixed(self) -> Option<&'static super::theme::Palette> {
        use super::theme as t;
        match self {
            ThemePref::System => None,
            ThemePref::Dark => Some(&t::DARK),
            ThemePref::Light => Some(&t::LIGHT),
            ThemePref::Midnight => Some(&t::MIDNIGHT),
            ThemePref::Forest => Some(&t::FOREST),
            ThemePref::Graphite => Some(&t::GRAPHITE),
            ThemePref::Paper => Some(&t::PAPER),
            ThemePref::Arctic => Some(&t::ARCTIC),
            ThemePref::Contrast => Some(&t::CONTRAST),
        }
    }

    /// The palette to draw with (`system` = what the OS asks for).
    pub fn palette(self, system: eframe::egui::Theme) -> &'static super::theme::Palette {
        self.fixed()
            .unwrap_or_else(|| super::theme::Palette::of(system))
    }

    pub fn icon(self) -> &'static str {
        use super::icons::ph;
        match self {
            ThemePref::System => ph::CIRCLE_HALF,
            ThemePref::Contrast => ph::EYE,
            other if other.fixed().is_some_and(|p| p.dark) => ph::MOON,
            _ => ph::SUN,
        }
    }

    /// The next theme (the sidebar button cycles through all of them).
    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|t| *t == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DiffLayout {
    #[default]
    Unified,
    Split,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DeviceTab {
    #[default]
    Diff,
    Compliance,
    Config,
    Log,
}

/// Remembered between runs (eframe persistence).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Persisted {
    pub view: View,
    pub theme: ThemePref,
    pub ui_scale: f32,
    pub live: bool,
    pub diff_layout: DiffLayout,
    pub group_by: GroupBy,
    pub sort: SortKey,
    pub sort_desc: bool,
    pub show_ignored: bool,
    /// The inventory opened last time (reopened at start).
    pub last_inventory: Option<std::path::PathBuf>,
}

impl Default for Persisted {
    fn default() -> Self {
        Self {
            view: View::Overview,
            theme: ThemePref::System,
            ui_scale: 1.0,
            // No sample data ships with the app, so checks go to the real devices.
            live: true,
            diff_layout: DiffLayout::Unified,
            group_by: GroupBy::None,
            sort: SortKey::Status,
            sort_desc: false,
            show_ignored: true,
            last_inventory: None,
        }
    }
}

impl Persisted {
    pub fn mode(&self) -> Mode {
        if self.live {
            Mode::Live
        } else {
            Mode::Mock
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Success,
    Info,
    Error,
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub text: String,
    pub kind: ToastKind,
    /// `ctx.input(|i| i.time)` when shown.
    pub born: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportKind {
    Json,
    Html,
}

/// Something a view wants done.
#[derive(Debug, Clone)]
pub enum Action {
    RunCheck,
    CancelJob,
    SetMode(Mode),
    SetView(View),
    OpenDevice(String),
    OpenDeviceTab(String, DeviceTab),
    /// Jump from the matrix (or a link) to a device's rule.
    OpenRule {
        device: String,
        rule: String,
    },
    CloseDevice,
    ShowStatus(StatusKey),
    AskUpdateGolden(Vec<String>),
    ConfirmUpdateGolden(Vec<String>),
    Export(ExportKind),
    Reload,
    SaveSettings,
    SetTheme(ThemePref),
    Zoom(f32),
    Copy(String, String),
    OpenPalette,
    ToggleShortcuts,
    ShowConfigLine(usize),
    /// Resolve every secret reference (values are never shown).
    CheckSecrets,
    /// Open another inventory file.
    OpenInventory(std::path::PathBuf),
    /// Open the Import dialog.
    OpenImport,
    /// Run an import and show what it would produce.
    ImportPreview(Box<crate::import::SourceConfig>),
    /// Run an import and write the inventory.
    ImportSave(Box<ImportSave>),
}

/// The diff tab's state for the open device.
#[derive(Debug, Default)]
pub struct DiffState {
    /// (device, generation) the cached diff belongs to.
    pub key: Option<(String, u64)>,
    pub diff: Option<Arc<FullDiff>>,
    /// Golden file could not be read: the engine's hunks are shown instead.
    pub note: Option<String>,
    pub search: String,
    pub current_change: usize,
    /// Display rows where each change block starts (refreshed every frame).
    pub change_rows: Vec<usize>,
    /// Next search hit to jump to with Enter.
    pub search_index: usize,
    pub expanded: HashSet<usize>,
    pub scroll_to_row: Option<usize>,
    pub focus_search: bool,
}

#[derive(Debug, Default)]
pub struct ConfigState {
    pub search: String,
    pub highlight_line: Option<usize>,
    pub scroll_to_line: Option<usize>,
    pub focus_search: bool,
}

#[derive(Debug, Default)]
pub struct PaletteState {
    pub query: String,
    pub index: usize,
    pub opened: bool,
}

/// In-memory edits on the Settings page (applied to the next run).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SettingsEdit {
    pub concurrency: Option<usize>,
    pub timeout_secs: Option<u64>,
    pub context_lines: Option<usize>,
}

impl SettingsEdit {
    pub fn is_dirty(&self) -> bool {
        self.concurrency.is_some() || self.timeout_secs.is_some() || self.context_lines.is_some()
    }
}

/// Everything about the UI that is not data.
#[derive(Debug, Default)]
pub struct UiState {
    pub persisted: Persisted,
    pub selected: Option<String>,
    pub detail_open: bool,
    pub tab: DeviceTab,
    pub filters: Filters,
    pub collapsed_groups: BTreeSet<String>,
    pub focus_search: bool,
    pub list_scroll_to: Option<usize>,
    /// Test hook: force the device list's scroll offset.
    pub list_scroll_offset: Option<f32>,
    pub diff: DiffState,
    pub config: ConfigState,
    pub highlight_rule: Option<String>,
    pub palette: Option<PaletteState>,
    pub show_shortcuts: bool,
    pub golden_confirm: Option<Vec<String>>,
    /// The open Import dialog.
    pub import: Option<ImportForm>,
    /// Path typed on the welcome screen.
    pub open_path: String,
    pub toasts: Vec<Toast>,
    pub history_compare: Option<u64>,
    pub history_expanded: BTreeSet<u64>,
    pub matrix_only_failing: bool,
    pub matrix_query: String,
    pub settings: SettingsEdit,
}

impl UiState {
    pub fn toast(&mut self, now: f64, kind: ToastKind, text: impl Into<String>) {
        self.toasts.push(Toast {
            text: text.into(),
            kind,
            born: now,
        });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    /// Select a device and reset per-device view state.
    pub fn select(&mut self, name: &str) {
        if self.selected.as_deref() != Some(name) {
            self.selected = Some(name.to_string());
            self.diff.current_change = 0;
            self.diff.expanded.clear();
            self.diff.scroll_to_row = Some(0);
            self.config.highlight_line = None;
            self.config.scroll_to_line = None;
            self.highlight_rule = None;
        }
    }
}

/// What the Import dialog asks for (all text, as typed).
#[derive(Debug, Clone)]
pub struct ImportForm {
    pub kind: crate::import::SourceKind,
    pub url: String,
    /// A secret reference; empty = env:NETBOX_TOKEN / env:NAUTOBOT_TOKEN.
    pub token: String,
    pub file: String,
    pub site: String,
    pub role: String,
    /// Comma separated.
    pub tags: String,
    pub status: String,
    pub platform_map: String,
    pub output: String,
    pub golden_dir: String,
    pub overwrite: bool,
    pub open_after: bool,
}

impl ImportForm {
    pub fn new(output: String) -> Self {
        Self {
            kind: crate::import::SourceKind::Netbox,
            url: String::new(),
            token: String::new(),
            file: String::new(),
            site: String::new(),
            role: String::new(),
            tags: String::new(),
            status: "active".into(),
            platform_map: String::new(),
            output,
            golden_dir: "golden".into(),
            overwrite: false,
            open_after: true,
        }
    }

    /// The import settings, with paths relative to `base`.
    pub fn config(&self, base: &std::path::Path) -> Result<crate::import::SourceConfig, String> {
        use crate::import::{SourceConfig, SourceKind};
        let opt = |s: &str| Some(s.trim().to_string()).filter(|s| !s.is_empty());
        let path = |s: &str| {
            opt(s).map(|p| {
                crate::ssh::expand_path(&p, Some(base))
                    .display()
                    .to_string()
            })
        };
        let mut cfg = SourceConfig::new(self.kind);
        if self.kind.is_api() {
            cfg.url = opt(&self.url);
            if cfg.url.is_none() {
                return Err(format!("Enter the {} URL", self.kind.label()));
            }
            if let Some(t) = opt(&self.token) {
                // Never echo what was typed: it might be the token itself.
                crate::secrets::SecretRef::parse(&t, false).map_err(|_| {
                    "Token: enter where the token is stored (env:NAME, keychain:…, vault:…, op://…, file:…), not the token itself".to_string()
                })?;
                cfg.token = Some(t);
            }
            cfg.site = opt(&self.site);
            cfg.role = opt(&self.role);
            cfg.tags = self
                .tags
                .split(',')
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_string)
                .collect();
            cfg.status = Some(self.status.trim().to_string());
        } else {
            cfg.file = path(&self.file);
            if cfg.file.is_none() {
                return Err(match self.kind {
                    SourceKind::Csv => "Choose the CSV file".into(),
                    _ => "Choose the Ansible inventory file (YAML or INI)".into(),
                });
            }
        }
        cfg.platform_map = path(&self.platform_map);
        Ok(cfg)
    }
}

#[derive(Debug, Clone)]
pub struct ImportSave {
    pub config: crate::import::SourceConfig,
    pub output: std::path::PathBuf,
    pub golden_dir: String,
    pub overwrite: bool,
    pub open_after: bool,
}
