use crate::config::{self, PortableConfig, ReforgeProfile};
use crate::core::app_icons::{self, IconFetchRequest, RgbaIcon};
use crate::core::catalog::{AppCategory, CatalogApp, catalog};
use crate::core::cleaner::{self, CleanCategoryId, CleanExecResult, CleanScanResult};
use crate::core::debloater::{self, BloatPackage, BloatSafety, DeepDebloatAction};
use crate::core::game::{self, GameCandidate};
use crate::core::installer::{self, InstallEvent, InstallJob, InstallStage, WingetSearchResult};
use crate::core::specs::{self, HardwareReport, RamCleanResult};
use crate::core::startup::{self, StartupItem};
use crate::core::tweaks::{self, SystemTweak, TweakCategory, TweakId};
use crate::core::uninstaller::{
    self, AppTrace, InstalledApp, TraceConfidence, TraceDeleteReport, UninstallOptions,
    UninstallProgressEvent, UninstallStage,
};
use crate::core::updater::{self, AppUpdate, UpdateItemStatus, UpdateProgressEvent};
use crate::core::winapi::{self, SystemInfo};
use crate::i18n::Lang;
use crate::ui::icons;
use crate::ui::motion::MotionState;
use crate::ui::theme::{self, FONT_MEDIUM, ThemeMode};
use crate::ui::views;
use iced::alignment::Vertical;
use iced::widget::image::Handle as ImageHandle;
use iced::widget::scrollable::{AbsoluteOffset, Viewport};
use iced::widget::{Id, Space, button, column, container, operation, row, stack, text};
use iced::{Element, Length, Padding, Subscription, Task, Theme, window};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

pub const INSTALLER_PAGE_SIZE: usize = 50;

pub fn featured_rank(id: &str) -> usize {
    const FEATURED_ORDER: &[&str] = &[
        "chrome",
        "brave",
        "firefox",
        "discord",
        "steam",
        "spotify",
        "7zip",
        "winrar",
        "vlc",
        "vscode",
        "vs2022_community",
        "git",
        "whatsapp",
        "telegram",
        "obs",
        "nvidia_app",
        "amd_adrenalin",
        "vcredist_2015_x64",
        "vcredist_2015_x86",
        "directx_runtime",
        "dotnet_desktop_8",
        "temurin_21",
        "everything",
        "powertoys",
        "claude_desktop",
        "chatgpt",
        "cursor",
        "opencode_desktop",
        "ivy_iii",
        "gemini_desktop",
        "intellij_idea",
        "hydra",
        "lunar_client",
        "cheatbreaker",
        "minecraft_launcher",
        "epic",
        "riot_client",
        "eac_eos",
        "ldplayer",
        "logitech_ghub",
        "razer_synapse4",
        "ddu",
        "process_lasso",
        "msi_afterburner",
        "blender",
        "capcut",
        "retoolkit",
        "obsidian",
        "anki",
    ];
    FEATURED_ORDER
        .iter()
        .position(|&x| x == id)
        .unwrap_or(FEATURED_ORDER.len())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Installer,
    Updater,
    Uninstaller,
    Cleaner,
    Debloater,
    Startup,
    Tweaks,
    Specs,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallerFilter {
    All,
    NotInstalled,
    Installed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UninstallerSort {
    Name,
    Size,
    Date,
}

#[derive(Debug, Clone)]
pub struct InstallTaskState {
    pub app_id: String,
    pub app_name: String,
    pub stage: InstallStage,
}

#[derive(Debug, Clone)]
pub struct UninstallTaskState {
    pub app_id: String,
    pub app_name: String,
    pub stage: UninstallStage,
}

#[derive(Debug, Clone)]
pub enum ActiveModal {
    ConfirmUninstall {
        apps: Vec<InstalledApp>,
        close_processes: bool,
        force_hung: bool,
        scan_traces_after: bool,
        prefer_quiet: bool,
    },
    UninstallProgress {
        items: Vec<UninstallTaskState>,
        finished: bool,
        scan_traces_after: bool,
    },
    AppDetailsInstalled(InstalledApp),
    AppDetailsCatalog(&'static CatalogApp),
    ConfirmTweaks {
        apply_recommended: bool,
        affected_count: usize,
        create_restore_point: bool,
    },
    ConfirmDebloat {
        packages: Vec<BloatPackage>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Error,
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub message: String,
    pub kind: ToastKind,
    pub expires_at: Instant,
}

impl Toast {
    pub fn new(message: String, kind: ToastKind) -> Self {
        let ttl = match kind {
            ToastKind::Error => Duration::from_secs(6),
            _ => Duration::from_secs(4),
        };
        Self {
            message,
            kind,
            expires_at: Instant::now() + ttl,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    // Navigation & Global
    SelectTab(Tab),
    CycleTheme,
    SetTheme(ThemeMode),
    ToggleLanguage,
    SetLanguage(Lang),
    ElevateAsAdmin,
    SyncDwmTitlebar,
    DismissToast,
    ToastTick,
    OpenPath(String),
    OpenUrl(String),
    PollStreams,
    AnimationTick(Instant),
    HoverEnter(String),
    HoverExit(String),
    WindowCloseRequested(window::Id),

    // Modals
    CloseModal,
    ModalToggleCloseProcs(bool),
    ModalToggleForceHung(bool),
    ModalToggleScanTracesAfter(bool),
    ModalToggleQuietUninstall(bool),
    ModalToggleRestorePoint(bool),

    // Real App Icons
    InstalledIconsLoaded(HashMap<String, RgbaIcon>),
    CatalogIconsStreamDone,
    StartupIconsLoaded(HashMap<String, RgbaIcon>),
    IconUrlDbLoaded(HashMap<String, String>),
    IconWorkerClosed,

    // System
    RefreshSystemInfo,
    SystemInfoLoaded(SystemInfo),
    CreateRestorePoint,
    RestorePointFinished(Result<String, String>),
    BootstrapWinget,
    BootstrapWingetFinished(Result<String, String>),

    // Installer (Unified Curated + 16,500+ Live WinGet Paginated Catalog)
    InstallerSearchChanged(String),
    InstallerCategoryChanged(AppCategory),
    InstallerFilterChanged(InstallerFilter),
    InstallerScrolled(Viewport),
    InstallerPageChanged(usize),
    ToggleCatalogApp(&'static str),
    OpenCatalogDetails(&'static CatalogApp),
    ClearInstallSelection,
    WingetIndexLoaded(Result<Vec<WingetSearchResult>, String>),
    ToggleWingetApp(String, String),
    StartInstallBatch,
    CancelInstallBatch,
    InstallBatchDone,
    ClearInstallQueue,

    // Uninstaller
    RefreshInstalledApps,
    InstalledAppsLoaded(Vec<InstalledApp>),
    UninstallerSearchChanged(String),
    UninstallerSortChanged(UninstallerSort),
    ToggleSystemApps(bool),
    ToggleUninstallSelection(String),
    ClearUninstallSelection,
    OpenInstalledDetails(InstalledApp),
    PromptBulkUninstall,
    ConfirmBulkUninstall,
    UninstallBatchDone,
    ProceedToBatchTraceScan,
    ForceRemoveApp(InstalledApp),
    DeepScanSelectedApps,
    DeepScanApps(Vec<InstalledApp>),
    DeepScanFinished(Vec<AppTrace>),
    ToggleTrace(usize),
    ToggleAllTraces(bool),
    SelectHighConfidenceTraces,
    DeleteSelectedTraces,
    TracesDeleted(TraceDeleteReport),
    CloseTraceReview,

    // Updater
    CheckUpdates,
    UpdatesChecked(Result<Vec<AppUpdate>, String>),
    ToggleUpdateSelection(String),
    RunSelectedUpdates,
    RunSingleUpdate(String),
    RetryFailedUpdates,
    UpdatesBatchDone,

    // Cleaner
    ScanJunk,
    JunkScanned(CleanScanResult),
    ToggleCleanCategory(CleanCategoryId),
    CleanSelectedJunk,
    JunkCleaned(CleanExecResult),

    // Debloater
    ScanBloatware,
    ToggleShowAllUwp(bool),
    BloatwareScanned(Result<Vec<BloatPackage>, String>),
    ToggleBloatPackage(String),
    SelectSafeBloatOnly,
    PromptDebloatConfirm,
    ExecuteConfirmedDebloat,
    BloatRemoved(usize, usize),
    RunDeepDebloat(DeepDebloatAction),
    DeepDebloatFinished(Result<String, String>),

    // Startup
    RefreshStartupItems,
    StartupItemsLoaded(Vec<StartupItem>),
    StartupSearchChanged(String),
    ToggleStartupItem(String, bool),
    DeleteStartupItem(String),

    // Tweaks
    TweakFilterChanged(Option<TweakCategory>),
    ToggleTweak(TweakId, bool),
    PromptTweaksConfirm(bool),
    ExecuteConfirmedTweaks,
    TweaksReloaded(Vec<SystemTweak>),

    // Specs & Performance
    RefreshHardware,
    HardwareLoaded(HardwareReport),
    OptimizeRam,
    RamOptimized(RamCleanResult),
    ApplyMaxPerformance,
    MaxPerformanceApplied(Result<Vec<String>, String>),
    RestorePowerDefaults,
    PowerDefaultsRestored(Result<(), String>),
    ToggleGpuScheduling(bool),
    ScanGameProcesses,
    GameProcessesLoaded(Vec<GameCandidate>),
    SelectGameProcess(u32),
    BoostGame,
    GameBoosted(Result<Vec<String>, String>),
    RestoreGameBoost,
    GameBoostRestored(Result<(), String>),

    // Settings
    SetMaxConcurrency(usize),
    SetAutoCleanup(bool),
    SetPreferQuietUninstall(bool),
    ExportProfile,
    ImportProfile,
}

pub struct App {
    pub active_tab: Tab,
    pub config: PortableConfig,
    pub sys_info: SystemInfo,
    pub motion: MotionState,
    pub modal: Option<ActiveModal>,
    pub toast: Option<Toast>,
    pub winget_bootstrapping: bool,

    // Icon handle caches
    installed_icons: HashMap<String, ImageHandle>,
    installed_name_icons: HashMap<String, ImageHandle>,
    installed_catalog_ids: HashSet<&'static str>,
    catalog_native_icons: HashMap<&'static str, ImageHandle>,
    catalog_icons: HashMap<String, ImageHandle>,
    startup_icons: HashMap<String, ImageHandle>,
    catalog_icons_streaming: bool,
    catalog_icon_rx: Option<Arc<Mutex<mpsc::UnboundedReceiver<(String, RgbaIcon)>>>>,

    // On-Demand 4-Tier WinGet Icon Engine
    winget_icon_db: HashMap<String, String>,
    winget_app_icons: HashMap<String, ImageHandle>,
    domain_icons: HashMap<String, ImageHandle>,
    winget_icon_requested: HashSet<String>,
    pending_winget_icons: usize,
    icon_req_tx: mpsc::UnboundedSender<IconFetchRequest>,
    icon_done_rx: Arc<Mutex<mpsc::UnboundedReceiver<(String, Option<RgbaIcon>)>>>,

    // Installer
    pub installer_scroll_id: Id,
    pub installer_search: String,
    pub installer_category: AppCategory,
    pub installer_filter: InstallerFilter,
    pub installer_page: usize,
    installer_last_scroll_y: f32,
    installer_full_page_max_y: f32,
    installer_page_flip_at: Option<Instant>,
    pub curated_matched: Vec<&'static CatalogApp>,
    pub selected_catalog_ids: HashSet<&'static str>,
    pub selected_winget_ids: HashMap<String, String>,
    pub winget_full_index: Vec<WingetSearchResult>,
    pub winget_matched_indices: Vec<usize>,
    pub winget_searching: bool,
    pub install_queue: Vec<InstallTaskState>,
    pub installing_active: bool,
    install_cancel: Option<Arc<AtomicBool>>,
    install_rx: Option<Arc<Mutex<mpsc::UnboundedReceiver<InstallEvent>>>>,

    // Uninstaller
    pub installed_apps: Vec<InstalledApp>,
    pub uninstaller_search: String,
    pub uninstaller_sort: UninstallerSort,
    pub show_system_apps: bool,
    pub selected_uninstall_ids: HashSet<String>,
    pub uninstalling_active: bool,
    last_uninstall_targets: Vec<InstalledApp>,
    uninstall_rx: Option<Arc<Mutex<mpsc::UnboundedReceiver<UninstallProgressEvent>>>>,
    pub trace_targets: Vec<InstalledApp>,
    pub detected_traces: Vec<AppTrace>,
    pub traces_scanning: bool,

    // Updater
    pub updates: Vec<AppUpdate>,
    pub updates_checking: bool,
    pub updates_checked_once: bool,
    pub updates_running: bool,
    update_rx: Option<Arc<Mutex<mpsc::UnboundedReceiver<UpdateProgressEvent>>>>,

    // Cleaner
    pub clean_scan: CleanScanResult,
    pub cleaner_scanning: bool,
    pub cleaner_cleaning: bool,
    pub last_clean_exec: Option<CleanExecResult>,

    // Debloater
    pub bloat_packages: Vec<BloatPackage>,
    pub bloat_scanning: bool,
    pub bloat_loaded_once: bool,
    pub bloat_removing: bool,
    pub show_all_uwp: bool,
    pub deep_debloat_busy: Option<DeepDebloatAction>,

    // Startup
    pub startup_items: Vec<StartupItem>,
    pub startup_search: String,

    // Tweaks
    pub tweaks: Vec<SystemTweak>,
    pub tweak_filter: Option<TweakCategory>,

    // Specs & performance tuning
    pub hw: HardwareReport,
    pub hw_loading: bool,
    pub ram_cleaning: bool,
    pub last_ram_clean: Option<RamCleanResult>,
    pub perf_applying: bool,
    pub perf_actions: Vec<String>,
    pub game_candidates: Vec<GameCandidate>,
    pub game_selected: Option<u32>,
    pub game_scanning: bool,
    pub game_boosting: bool,
    pub game_actions: Vec<String>,
    pub game_boosted_pid: Option<u32>,
    pub game_boosted_exe: Option<String>,

    preview_modal_on_load: bool,
    has_cli_overrides: bool,
}

impl App {
    pub fn boot() -> (Self, Task<Message>) {
        let mut cfg = config::load_config();
        let mut initial_tab = Tab::Installer;
        let mut initial_search = String::new();
        let mut initial_page: usize = 1;
        let mut preview_modal_on_load = false;
        let mut check_updates_on_load = false;
        let mut preview_select_installer = false;
        let mut has_cli_overrides = false;

        for arg in std::env::args().skip(1) {
            if let Some(t) = arg.strip_prefix("--tab=") {
                initial_tab = match t.to_lowercase().as_str() {
                    "installer" => Tab::Installer,
                    "updater" => Tab::Updater,
                    "uninstaller" => Tab::Uninstaller,
                    "cleaner" => Tab::Cleaner,
                    "debloater" => Tab::Debloater,
                    "startup" => Tab::Startup,
                    "tweaks" => Tab::Tweaks,
                    "specs" | "performance" => Tab::Specs,
                    "settings" => Tab::Settings,
                    _ => Tab::Installer,
                };
            } else if let Some(th) = arg.strip_prefix("--theme=") {
                has_cli_overrides = true;
                cfg.theme = match th.to_lowercase().as_str() {
                    "dark" | "vesper" => ThemeMode::Dark,
                    "gemini" | "legacydark" => ThemeMode::GeminiDark,
                    "light" => ThemeMode::Light,
                    _ => ThemeMode::System,
                };
            } else if let Some(l) = arg.strip_prefix("--lang=") {
                has_cli_overrides = true;
                cfg.lang = match l.to_lowercase().as_str() {
                    "pt" | "pt-br" => Lang::PtBr,
                    _ => Lang::En,
                };
            } else if let Some(q) = arg.strip_prefix("--search=") {
                initial_search = q.to_string();
            } else if let Some(pg) = arg.strip_prefix("--page=") {
                initial_page = pg.parse::<usize>().unwrap_or(1).max(1);
            } else if arg == "--preview-uninstall-modal" {
                initial_tab = Tab::Uninstaller;
                preview_modal_on_load = true;
            } else if arg == "--check-updates" {
                initial_tab = Tab::Updater;
                check_updates_on_load = true;
            } else if arg == "--preview-select" {
                preview_select_installer = true;
            }
        }

        let reduced = winapi::is_reduced_motion_enabled();

        let catalog_domains: Vec<(String, String)> = catalog()
            .iter()
            .map(|c| (c.id.to_string(), c.domain.to_string()))
            .collect();

        // Instant synchronous load of already-cached catalog icons (<5 ms on warm launches)
        let (cached_raw, missing_domains) = app_icons::load_disk_cached_web_icons(&catalog_domains);
        let mut catalog_icons: HashMap<String, ImageHandle> =
            HashMap::with_capacity(cached_raw.len());
        for (k, rgba) in cached_raw {
            catalog_icons.insert(k, rgba.into_handle());
        }

        let (icon_tx, icon_rx) = mpsc::unbounded_channel();
        let streaming = !missing_domains.is_empty();
        let (req_tx, req_rx) = mpsc::unbounded_channel::<IconFetchRequest>();
        let (done_tx, done_rx) = mpsc::unbounded_channel::<(String, Option<RgbaIcon>)>();

        let mut app = Self {
            active_tab: initial_tab,
            config: cfg,
            sys_info: SystemInfo::default(),
            motion: MotionState::new(reduced),
            modal: None,
            toast: None,
            winget_bootstrapping: false,

            installed_icons: HashMap::new(),
            installed_name_icons: HashMap::new(),
            installed_catalog_ids: HashSet::new(),
            catalog_native_icons: HashMap::new(),
            catalog_icons,
            startup_icons: HashMap::new(),
            catalog_icons_streaming: streaming,
            catalog_icon_rx: if streaming {
                Some(Arc::new(Mutex::new(icon_rx)))
            } else {
                None
            },

            winget_icon_db: HashMap::new(),
            winget_app_icons: HashMap::new(),
            domain_icons: HashMap::new(),
            winget_icon_requested: HashSet::new(),
            pending_winget_icons: 0,
            icon_req_tx: req_tx,
            icon_done_rx: Arc::new(Mutex::new(done_rx)),

            installer_scroll_id: Id::unique(),
            installer_search: initial_search,
            installer_category: AppCategory::All,
            installer_filter: InstallerFilter::All,
            installer_page: initial_page,
            installer_last_scroll_y: 0.0,
            installer_full_page_max_y: 0.0,
            installer_page_flip_at: None,
            curated_matched: Vec::new(),
            selected_catalog_ids: HashSet::new(),
            selected_winget_ids: HashMap::new(),
            winget_full_index: Vec::new(),
            winget_matched_indices: Vec::new(),
            winget_searching: true,
            install_queue: Vec::new(),
            installing_active: false,
            install_cancel: None,
            install_rx: None,

            installed_apps: Vec::new(),
            uninstaller_search: String::new(),
            uninstaller_sort: UninstallerSort::Name,
            show_system_apps: false,
            selected_uninstall_ids: HashSet::new(),
            uninstalling_active: false,
            last_uninstall_targets: Vec::new(),
            uninstall_rx: None,
            trace_targets: Vec::new(),
            detected_traces: Vec::new(),
            traces_scanning: false,

            updates: Vec::new(),
            updates_checking: false,
            updates_checked_once: false,
            updates_running: false,
            update_rx: None,

            clean_scan: cleaner::initial_categories(),
            cleaner_scanning: true,
            cleaner_cleaning: false,
            last_clean_exec: None,

            bloat_packages: Vec::new(),
            bloat_scanning: false,
            bloat_loaded_once: false,
            bloat_removing: false,
            show_all_uwp: false,
            deep_debloat_busy: None,

            startup_items: Vec::new(),
            startup_search: String::new(),

            tweaks: Vec::new(),
            tweak_filter: None,
            hw: HardwareReport::default(),
            hw_loading: true,
            ram_cleaning: false,
            last_ram_clean: None,
            perf_applying: false,
            perf_actions: Vec::new(),
            game_candidates: Vec::new(),
            game_selected: None,
            game_scanning: false,
            game_boosting: false,
            game_actions: Vec::new(),
            game_boosted_pid: None,
            game_boosted_exe: None,
            preview_modal_on_load,
            has_cli_overrides,
        };

        let mut tasks = vec![
            Task::perform(
                tokio::task::spawn_blocking(winapi::collect_system_info),
                |r| Message::SystemInfoLoaded(r.unwrap_or_default()),
            ),
            Task::perform(
                tokio::task::spawn_blocking(|| uninstaller::scan_installed_apps(false)),
                |r| Message::InstalledAppsLoaded(r.unwrap_or_default()),
            ),
            Task::perform(
                tokio::task::spawn_blocking(|| cleaner::scan_system_junk(None)),
                |r| Message::JunkScanned(r.unwrap_or_default()),
            ),
            Task::perform(
                tokio::task::spawn_blocking(startup::scan_startup_items),
                |r| Message::StartupItemsLoaded(r.unwrap_or_default()),
            ),
            Task::perform(tokio::task::spawn_blocking(tweaks::load_all_tweaks), |r| {
                Message::TweaksReloaded(r.unwrap_or_default())
            }),
            Task::perform(tokio::task::spawn_blocking(specs::collect_hardware), |r| {
                Message::HardwareLoaded(r.unwrap_or_default())
            }),
            Task::perform(
                async {
                    tokio::time::sleep(Duration::from_millis(120)).await;
                },
                |_| Message::SyncDwmTitlebar,
            ),
        ];

        if streaming {
            tasks.push(Task::perform(
                app_icons::stream_missing_web_icons(missing_domains, icon_tx),
                |_| Message::CatalogIconsStreamDone,
            ));
        }

        // Automatically index all 16,000+ Microsoft WinGet packages + 5,960+ icon URL DB in parallel,
        // and run one persistent pooled HTTP/2 on-demand icon worker for visible virtualized rows.
        tasks.push(Task::perform(
            installer::load_full_winget_index(),
            Message::WingetIndexLoaded,
        ));
        tasks.push(Task::perform(
            app_icons::load_icon_url_db(),
            Message::IconUrlDbLoaded,
        ));
        tasks.push(Task::perform(
            app_icons::run_on_demand_icon_worker(req_rx, done_tx),
            |_| Message::IconWorkerClosed,
        ));

        if initial_tab == Tab::Debloater {
            tasks.push(Task::done(Message::ScanBloatware));
        }
        if check_updates_on_load {
            tasks.push(Task::done(Message::CheckUpdates));
        }

        if preview_select_installer {
            app.selected_catalog_ids.insert("claude_desktop");
            app.selected_catalog_ids.insert("lunar_client");
        }
        app.refresh_curated_matches();

        (app, Task::batch(tasks))
    }

    pub fn title(&self) -> String {
        "Reforge".into()
    }

    pub fn theme(&self) -> Theme {
        theme::iced_theme(self.config.theme)
    }

    fn has_live_spinner(&self) -> bool {
        self.installing_active
            || self.uninstalling_active
            || self.updates_checking
            || self.updates_running
            || self.cleaner_scanning
            || self.cleaner_cleaning
            || self.bloat_scanning
            || self.bloat_removing
            || self.deep_debloat_busy.is_some()
            || self.traces_scanning
            || self.winget_searching
            || self.winget_bootstrapping
            || self.ram_cleaning
            || self.perf_applying
            || self.game_scanning
            || self.game_boosting
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![window::close_requests().map(Message::WindowCloseRequested)];
        if self.installing_active
            || self.updates_running
            || self.uninstalling_active
            || self.catalog_icons_streaming
            || self.pending_winget_icons > 0
        {
            subs.push(iced::time::every(Duration::from_millis(65)).map(|_| Message::PollStreams));
        }
        if self.motion.is_animating(self.has_live_spinner()) {
            subs.push(window::frames().map(Message::AnimationTick));
        }
        if self.toast.is_some() {
            subs.push(iced::time::every(Duration::from_millis(250)).map(|_| Message::ToastTick));
        }
        Subscription::batch(subs)
    }

    pub fn installed_icon(&self, app_id: &str) -> Option<&ImageHandle> {
        self.installed_icons.get(app_id)
    }

    pub fn startup_icon(&self, item_id: &str) -> Option<&ImageHandle> {
        self.startup_icons.get(item_id)
    }

    /// O(1) lookup: prefers locally extracted native Win32 logo when installed; falls back to cached vendor logo.
    pub fn catalog_icon(&self, item: &CatalogApp) -> Option<&ImageHandle> {
        self.catalog_native_icons
            .get(item.id)
            .or_else(|| self.catalog_icons.get(item.id))
    }

    /// O(1) zero-allocation lookup for virtualized WinGet rows (direct app icon -> shared publisher logo -> local installed icon).
    pub fn winget_icon(&self, item: &WingetSearchResult) -> Option<&ImageHandle> {
        if let Some(h) = self.winget_app_icons.get(&item.id) {
            return Some(h);
        }
        if let Some(dom) = app_icons::publisher_known_domain(&item.publisher) {
            if let Some(h) = self.domain_icons.get(dom) {
                return Some(h);
            }
        }
        if !item.homepage_domain.is_empty() {
            if let Some(h) = self.domain_icons.get(&item.homepage_domain) {
                return Some(h);
            }
        }
        self.installed_name_icons.get(&item.name)
    }

    pub fn is_catalog_app_installed(&self, app: &CatalogApp) -> bool {
        self.installed_catalog_ids.contains(app.id)
    }

    fn rebuild_installed_lookups(&mut self) {
        self.installed_catalog_ids.clear();
        self.catalog_native_icons.clear();
        self.installed_name_icons.clear();

        let lower_installed: Vec<(&InstalledApp, String)> = self
            .installed_apps
            .iter()
            .map(|a| (a, a.name.to_lowercase()))
            .collect();

        for (inst, _) in &lower_installed {
            if let Some(h) = self.installed_icons.get(&inst.id) {
                self.installed_name_icons
                    .entry(inst.name.clone())
                    .or_insert_with(|| h.clone());
            }
        }

        for cat in catalog() {
            if let Some((inst, _)) = lower_installed.iter().find(|(_, lower)| {
                cat.detect_keywords
                    .iter()
                    .any(|kw| lower.contains(&kw.to_lowercase()))
            }) {
                self.installed_catalog_ids.insert(cat.id);
                if let Some(h) = self.installed_icons.get(&inst.id) {
                    self.catalog_native_icons.insert(cat.id, h.clone());
                }
            }
        }
    }

    fn refresh_curated_matches(&mut self) {
        let q = self.installer_search.trim().to_lowercase();
        let mut list: Vec<&'static CatalogApp> = catalog()
            .iter()
            .filter(|item| {
                let cat_ok = !q.is_empty()
                    || self.installer_category == AppCategory::All
                    || item.category == self.installer_category;
                let inst = self.installed_catalog_ids.contains(item.id);
                let filter_ok = match self.installer_filter {
                    InstallerFilter::All => true,
                    InstallerFilter::Installed => inst,
                    InstallerFilter::NotInstalled => !inst,
                };
                let q_ok = q.is_empty()
                    || item.name.to_lowercase().contains(&q)
                    || item.publisher.to_lowercase().contains(&q)
                    || item.desc_en.to_lowercase().contains(&q)
                    || item.desc_pt.to_lowercase().contains(&q)
                    || item.winget_id.to_lowercase().contains(&q);
                cat_ok && filter_ok && q_ok
            })
            .collect();

        if self.installer_category == AppCategory::All && q.is_empty() {
            list.sort_by_key(|a| featured_rank(a.id));
        }

        self.curated_matched = list;
    }

    fn refresh_unified_winget_matches(&mut self) {
        let curated_ids: HashSet<String> = catalog()
            .iter()
            .map(|c| c.winget_id.to_lowercase())
            .collect();
        let q = self.installer_search.trim().to_lowercase();

        let mut scored: Vec<(u8, usize)> = Vec::with_capacity(if q.is_empty() {
            self.winget_full_index.len()
        } else {
            256
        });

        for (idx, item) in self.winget_full_index.iter().enumerate() {
            let id_l = item.id.to_lowercase();
            if curated_ids.contains(&id_l) {
                continue;
            }
            if q.is_empty() {
                let rank =
                    if app_icons::lookup_icon_db_url(&self.winget_icon_db, &item.id, &item.name)
                        .is_some()
                    {
                        0
                    } else if app_icons::publisher_known_domain(&item.publisher).is_some() {
                        1
                    } else {
                        2
                    };
                scored.push((rank, idx));
            } else {
                let name_l = item.name.to_lowercase();
                let pub_l = item.publisher.to_lowercase();
                let desc_l = item.description.to_lowercase();
                let rank = if name_l == q || id_l == q {
                    0
                } else if name_l.starts_with(&q) || id_l.starts_with(&q) {
                    1
                } else if name_l.contains(&q) || id_l.contains(&q) {
                    2
                } else if pub_l.contains(&q) || desc_l.contains(&q) {
                    3
                } else {
                    continue;
                };
                scored.push((rank, idx));
            }
        }

        scored.sort_by_key(|&(rank, idx)| (rank, idx));

        self.winget_matched_indices = scored.into_iter().map(|(_, idx)| idx).collect();
    }

    pub fn installer_include_winget(&self) -> bool {
        self.installer_filter != InstallerFilter::Installed
            && (self.installer_category == AppCategory::All
                || !self.installer_search.trim().is_empty())
    }

    /// Lazily resolves real logos ONLY for the WinGet rows on the currently active page (max 50 items).
    fn queue_visible_winget_icons(&mut self) {
        if !self.installer_include_winget() || self.winget_matched_indices.is_empty() {
            return;
        }
        let curated_len = self.curated_matched.len();
        let total = curated_len + self.winget_matched_indices.len();
        let max_pages = (total.saturating_sub(1) / INSTALLER_PAGE_SIZE) + 1;
        let page = self.installer_page.clamp(1, max_pages.max(1));
        let start = (page - 1) * INSTALLER_PAGE_SIZE;
        let end = (start + INSTALLER_PAGE_SIZE).min(total);
        if end <= curated_len {
            return;
        }
        let wg_start = start.saturating_sub(curated_len);
        let wg_end = (end - curated_len).min(self.winget_matched_indices.len());

        for &wg_idx in &self.winget_matched_indices[wg_start..wg_end] {
            let Some(item) = self.winget_full_index.get(wg_idx) else {
                continue;
            };
            if self.winget_icon(item).is_some() {
                continue;
            }

            // Direct icon URL from icon DB, falling back to vendor domain and GitHub avatar.
            if let Some(direct_url) =
                app_icons::lookup_icon_db_url(&self.winget_icon_db, &item.id, &item.name)
            {
                let key = format!("wg:{}", item.id);
                if self.winget_icon_requested.insert(key.clone()) {
                    if let Some(cached) = app_icons::load_single_cached_icon(&key) {
                        self.winget_app_icons
                            .insert(item.id.clone(), cached.into_handle());
                    } else {
                        let mut domains = Vec::new();
                        if let Some(dom) = app_icons::publisher_known_domain(&item.publisher) {
                            domains.push(dom.to_string());
                        }
                        if !item.homepage_domain.is_empty() {
                            domains.push(item.homepage_domain.clone());
                        }
                        let pub_clean: String = item
                            .publisher
                            .chars()
                            .filter(|c| c.is_ascii_alphanumeric())
                            .map(|c| c.to_ascii_lowercase())
                            .collect();
                        let pkg_clean: String = item
                            .id
                            .split_once('.')
                            .map(|(_, p)| p)
                            .unwrap_or(&item.name)
                            .chars()
                            .filter(|c| c.is_ascii_alphanumeric())
                            .map(|c| c.to_ascii_lowercase())
                            .collect();
                        if pkg_clean.len() >= 3 {
                            domains.push(format!("{pkg_clean}.com"));
                        }
                        if pub_clean.len() >= 3 && pub_clean != pkg_clean {
                            domains.push(format!("{pub_clean}.com"));
                        }
                        self.pending_winget_icons += 1;
                        let _ = self.icon_req_tx.send(IconFetchRequest {
                            cache_key: key,
                            direct_url: Some(direct_url.to_string()),
                            domains,
                            github_user: Some(item.publisher.clone()),
                        });
                    }
                }
                continue;
            }

            // Shared known publisher domain icon
            if let Some(dom) = app_icons::publisher_known_domain(&item.publisher) {
                let key = format!("dom:{dom}");
                if self.winget_icon_requested.insert(key.clone()) {
                    if let Some(cached) = app_icons::load_single_cached_icon(&key) {
                        self.domain_icons
                            .insert(dom.to_string(), cached.into_handle());
                    } else {
                        self.pending_winget_icons += 1;
                        let _ = self.icon_req_tx.send(IconFetchRequest {
                            cache_key: key,
                            direct_url: None,
                            domains: vec![dom.to_string()],
                            github_user: None,
                        });
                    }
                }
                continue;
            }

            // Heuristic domain and GitHub avatar fallback
            let key = format!("wg:{}", item.id);
            if self.winget_icon_requested.insert(key.clone()) {
                if let Some(cached) = app_icons::load_single_cached_icon(&key) {
                    self.winget_app_icons
                        .insert(item.id.clone(), cached.into_handle());
                } else {
                    let mut domains = Vec::new();
                    if !item.homepage_domain.is_empty() {
                        domains.push(item.homepage_domain.clone());
                    }
                    let pub_clean: String = item
                        .publisher
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric())
                        .map(|c| c.to_ascii_lowercase())
                        .collect();
                    let pkg_clean: String = item
                        .id
                        .split_once('.')
                        .map(|(_, p)| p)
                        .unwrap_or(&item.name)
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric())
                        .map(|c| c.to_ascii_lowercase())
                        .collect();
                    if pkg_clean.len() >= 4 && pkg_clean != pub_clean {
                        domains.push(format!("{pkg_clean}.com"));
                    }
                    if pub_clean.len() >= 4 {
                        domains.push(format!("{pub_clean}.com"));
                    }
                    self.pending_winget_icons += 1;
                    let _ = self.icon_req_tx.send(IconFetchRequest {
                        cache_key: key,
                        direct_url: None,
                        domains,
                        github_user: Some(item.publisher.clone()),
                    });
                }
            }
        }
    }

    pub fn update_icon(&self, upd: &AppUpdate) -> Option<&ImageHandle> {
        if let Some(cid) = upd.catalog_id {
            if let Some(cat) = catalog().iter().find(|c| c.id == cid) {
                if let Some(h) = self.catalog_icon(cat) {
                    return Some(h);
                }
            }
        }
        let ulow = upd.name.to_lowercase();
        if let Some(inst) = self.installed_apps.iter().find(|i| {
            i.name.to_lowercase().contains(&ulow) || ulow.contains(&i.name.to_lowercase())
        }) {
            if let Some(h) = self.installed_icons.get(&inst.id) {
                return Some(h);
            }
        }
        None
    }

    fn open_modal(&mut self, m: ActiveModal) {
        self.motion.clear_hovers();
        self.modal = Some(m);
        self.motion.trigger_modal_enter();
    }

    fn set_toast(&mut self, msg: impl Into<String>, kind: ToastKind) {
        self.toast = Some(Toast::new(msg.into(), kind));
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::SelectTab(tab) => {
                if self.active_tab != tab {
                    self.active_tab = tab;
                    self.motion.clear_hovers();
                    self.motion.trigger_tab_transition();
                }
                if tab == Tab::Debloater && !self.bloat_loaded_once && !self.bloat_scanning {
                    return Task::done(Message::ScanBloatware);
                }
                if tab == Tab::Specs {
                    return Task::batch([
                        Task::done(Message::RefreshHardware),
                        Task::done(Message::ScanGameProcesses),
                    ]);
                }
                Task::none()
            }
            Message::AnimationTick(now) => {
                self.motion.tick(now);
                Task::none()
            }
            Message::HoverEnter(id) => {
                self.motion.set_hover(id, true);
                Task::none()
            }
            Message::HoverExit(id) => {
                self.motion.set_hover(id, false);
                Task::none()
            }
            Message::CycleTheme => {
                self.config.theme = self.config.theme.cycle();
                config::save_config(&self.config);
                winapi::apply_dwm_titlebar_theme(
                    self.config.theme.is_dark(),
                    self.config.theme.titlebar_rgb(),
                );
                Task::none()
            }
            Message::SetTheme(mode) => {
                self.config.theme = mode;
                config::save_config(&self.config);
                winapi::apply_dwm_titlebar_theme(
                    self.config.theme.is_dark(),
                    self.config.theme.titlebar_rgb(),
                );
                Task::none()
            }
            Message::ToggleLanguage => {
                self.config.lang = self.config.lang.toggle();
                config::save_config(&self.config);
                Task::none()
            }
            Message::SetLanguage(lang) => {
                self.config.lang = lang;
                config::save_config(&self.config);
                Task::none()
            }
            Message::SyncDwmTitlebar => {
                winapi::apply_dwm_titlebar_theme(
                    self.config.theme.is_dark(),
                    self.config.theme.titlebar_rgb(),
                );
                Task::none()
            }
            Message::ElevateAsAdmin => {
                match winapi::relaunch_as_admin() {
                    Ok(()) => std::process::exit(0),
                    Err(e) => self.set_toast(e, ToastKind::Error),
                }
                Task::none()
            }
            Message::DismissToast => {
                self.toast = None;
                Task::none()
            }
            Message::ToastTick => {
                if let Some(toast) = &self.toast {
                    if Instant::now() >= toast.expires_at {
                        self.toast = None;
                    }
                }
                Task::none()
            }
            Message::OpenPath(path) => {
                winapi::open_folder_in_explorer(&path);
                Task::none()
            }
            Message::OpenUrl(url) => {
                winapi::open_url(&url);
                Task::none()
            }
            Message::WindowCloseRequested(_id) => {
                if !self.has_cli_overrides {
                    config::save_config(&self.config);
                }
                winapi::hide_main_window();
                std::process::exit(0);
            }

            Message::CloseModal => {
                if !self.uninstalling_active {
                    self.modal = None;
                    self.motion.clear_hovers();
                }
                Task::none()
            }
            Message::ModalToggleCloseProcs(v) => {
                if let Some(ActiveModal::ConfirmUninstall {
                    close_processes, ..
                }) = &mut self.modal
                {
                    *close_processes = v;
                }
                Task::none()
            }
            Message::ModalToggleForceHung(v) => {
                if let Some(ActiveModal::ConfirmUninstall { force_hung, .. }) = &mut self.modal {
                    *force_hung = v;
                }
                Task::none()
            }
            Message::ModalToggleScanTracesAfter(v) => {
                if let Some(ActiveModal::ConfirmUninstall {
                    scan_traces_after, ..
                }) = &mut self.modal
                {
                    *scan_traces_after = v;
                }
                Task::none()
            }
            Message::ModalToggleQuietUninstall(v) => {
                if let Some(ActiveModal::ConfirmUninstall { prefer_quiet, .. }) = &mut self.modal {
                    *prefer_quiet = v;
                }
                Task::none()
            }
            Message::ModalToggleRestorePoint(v) => {
                if let Some(ActiveModal::ConfirmTweaks {
                    create_restore_point,
                    ..
                }) = &mut self.modal
                {
                    *create_restore_point = v;
                }
                Task::none()
            }

            Message::InstalledIconsLoaded(map) => {
                for (k, rgba) in map {
                    self.installed_icons.insert(k, rgba.into_handle());
                }
                self.rebuild_installed_lookups();
                Task::none()
            }
            Message::CatalogIconsStreamDone => {
                let _ = self.update(Message::PollStreams);
                self.catalog_icons_streaming = false;
                self.catalog_icon_rx = None;
                Task::none()
            }
            Message::StartupIconsLoaded(map) => {
                for (k, rgba) in map {
                    self.startup_icons.insert(k, rgba.into_handle());
                }
                Task::none()
            }
            Message::IconUrlDbLoaded(db) => {
                self.winget_icon_db = db;
                // Allow unresolved items to retry now that the 5,960+ direct icon DB is loaded
                self.winget_icon_requested.retain(|k| {
                    if let Some(wg_id) = k.strip_prefix("wg:") {
                        self.winget_app_icons.contains_key(wg_id)
                    } else if let Some(dom) = k.strip_prefix("dom:") {
                        self.domain_icons.contains_key(dom)
                    } else {
                        false
                    }
                });
                if !self.winget_full_index.is_empty() {
                    self.refresh_unified_winget_matches();
                    self.queue_visible_winget_icons();
                }
                Task::none()
            }
            Message::IconWorkerClosed => Task::none(),

            Message::PollStreams => {
                if let Some(rx_arc) = &self.catalog_icon_rx {
                    if let Ok(mut rx) = rx_arc.lock() {
                        while let Ok((key, rgba)) = rx.try_recv() {
                            self.catalog_icons.insert(key, rgba.into_handle());
                        }
                    }
                }
                if let Ok(mut rx) = self.icon_done_rx.lock() {
                    while let Ok((key, maybe_rgba)) = rx.try_recv() {
                        self.pending_winget_icons = self.pending_winget_icons.saturating_sub(1);
                        if let Some(rgba) = maybe_rgba {
                            let h = rgba.into_handle();
                            if let Some(dom) = key.strip_prefix("dom:") {
                                self.domain_icons.insert(dom.to_string(), h);
                            } else if let Some(wg_id) = key.strip_prefix("wg:") {
                                self.winget_app_icons.insert(wg_id.to_string(), h);
                            }
                        }
                    }
                }
                if let Some(rx_arc) = &self.install_rx {
                    if let Ok(mut rx) = rx_arc.lock() {
                        while let Ok(ev) = rx.try_recv() {
                            if let Some(existing) = self
                                .install_queue
                                .iter_mut()
                                .find(|t| t.app_id == ev.app_id)
                            {
                                existing.stage = ev.stage;
                            } else {
                                self.install_queue.push(InstallTaskState {
                                    app_id: ev.app_id,
                                    app_name: ev.app_name,
                                    stage: ev.stage,
                                });
                            }
                        }
                    }
                }
                if let Some(rx_arc) = &self.update_rx {
                    if let Ok(mut rx) = rx_arc.lock() {
                        while let Ok(ev) = rx.try_recv() {
                            if let Some(item) = self.updates.iter_mut().find(|u| u.id == ev.id) {
                                item.status = ev.status;
                            }
                        }
                    }
                }
                if let Some(rx_arc) = &self.uninstall_rx {
                    if let Ok(mut rx) = rx_arc.lock() {
                        while let Ok(ev) = rx.try_recv() {
                            if let Some(ActiveModal::UninstallProgress { items, .. }) =
                                &mut self.modal
                            {
                                if let Some(it) = items.iter_mut().find(|x| x.app_id == ev.app_id) {
                                    it.stage = ev.stage;
                                }
                            }
                        }
                    }
                }
                Task::none()
            }

            Message::RefreshSystemInfo => Task::perform(
                tokio::task::spawn_blocking(winapi::collect_system_info),
                |r| Message::SystemInfoLoaded(r.unwrap_or_default()),
            ),
            Message::SystemInfoLoaded(info) => {
                self.sys_info = info;
                Task::none()
            }
            Message::CreateRestorePoint => {
                self.set_toast("Creating System Restore Point...", ToastKind::Info);
                Task::perform(
                    winapi::create_restore_point("Reforge System Backup"),
                    Message::RestorePointFinished,
                )
            }
            Message::RestorePointFinished(res) => {
                match res {
                    Ok(msg) => self.set_toast(msg, ToastKind::Success),
                    Err(e) => self.set_toast(e, ToastKind::Error),
                }
                Task::none()
            }
            Message::BootstrapWinget => {
                self.winget_bootstrapping = true;
                self.set_toast(
                    "Downloading WinGet from official Microsoft release...",
                    ToastKind::Info,
                );
                Task::perform(
                    installer::bootstrap_winget(),
                    Message::BootstrapWingetFinished,
                )
            }
            Message::BootstrapWingetFinished(res) => {
                self.winget_bootstrapping = false;
                match res {
                    Ok(msg) => {
                        self.set_toast(msg, ToastKind::Success);
                        return Task::done(Message::RefreshSystemInfo);
                    }
                    Err(e) => self.set_toast(e, ToastKind::Error),
                }
                Task::none()
            }

            Message::InstallerSearchChanged(q) => {
                self.installer_search = q;
                self.installer_page = 1;
                self.installer_last_scroll_y = 0.0;
                self.installer_page_flip_at = None;
                self.refresh_curated_matches();
                self.refresh_unified_winget_matches();
                self.queue_visible_winget_icons();
                operation::scroll_to(
                    self.installer_scroll_id.clone(),
                    AbsoluteOffset { x: 0.0, y: 0.0 },
                )
            }
            Message::InstallerCategoryChanged(cat) => {
                self.installer_category = cat;
                self.installer_page = 1;
                self.installer_last_scroll_y = 0.0;
                self.installer_page_flip_at = None;
                self.motion.clear_hovers();
                self.refresh_curated_matches();
                self.queue_visible_winget_icons();
                operation::scroll_to(
                    self.installer_scroll_id.clone(),
                    AbsoluteOffset { x: 0.0, y: 0.0 },
                )
            }
            Message::InstallerFilterChanged(f) => {
                self.installer_filter = f;
                self.installer_page = 1;
                self.installer_last_scroll_y = 0.0;
                self.installer_page_flip_at = None;
                self.motion.clear_hovers();
                self.refresh_curated_matches();
                self.queue_visible_winget_icons();
                operation::scroll_to(
                    self.installer_scroll_id.clone(),
                    AbsoluteOffset { x: 0.0, y: 0.0 },
                )
            }
            Message::InstallerScrolled(vp) => {
                let y = vp.absolute_offset().y;
                let prev_y = self.installer_last_scroll_y;
                self.installer_last_scroll_y = y;

                let scrollable_h = (vp.content_bounds().height - vp.bounds().height).max(0.0);
                if scrollable_h < 20.0 {
                    return Task::none();
                }

                let curated_len = self.curated_matched.len();
                let wg_len = if self.installer_include_winget() {
                    self.winget_matched_indices.len()
                } else {
                    0
                };
                let total = curated_len + wg_len;
                let total_pages = (total.saturating_sub(1) / INSTALLER_PAGE_SIZE) + 1;
                if total_pages <= 1 {
                    return Task::none();
                }

                if self.installer_page < total_pages && scrollable_h > 400.0 {
                    self.installer_full_page_max_y = scrollable_h;
                }

                if self
                    .installer_page_flip_at
                    .is_some_and(|t| t.elapsed() < Duration::from_millis(380))
                {
                    return Task::none();
                }

                if y > prev_y && (scrollable_h - y) <= 2.0 && self.installer_page < total_pages {
                    self.installer_page += 1;
                    self.installer_page_flip_at = Some(Instant::now());
                    self.installer_last_scroll_y = 12.0;
                    self.motion.clear_hovers();
                    self.queue_visible_winget_icons();
                    return operation::scroll_to(
                        self.installer_scroll_id.clone(),
                        AbsoluteOffset { x: 0.0, y: 12.0 },
                    );
                }

                if y < prev_y && y <= 2.0 && self.installer_page > 1 {
                    self.installer_page -= 1;
                    self.installer_page_flip_at = Some(Instant::now());
                    let max_y = if self.installer_full_page_max_y > 100.0 {
                        self.installer_full_page_max_y
                    } else {
                        scrollable_h
                    };
                    let target_y = (max_y - 24.0).max(12.0);
                    self.installer_last_scroll_y = target_y;
                    self.motion.clear_hovers();
                    self.queue_visible_winget_icons();
                    return operation::scroll_to(
                        self.installer_scroll_id.clone(),
                        AbsoluteOffset {
                            x: 0.0,
                            y: target_y,
                        },
                    );
                }

                Task::none()
            }
            Message::InstallerPageChanged(page) => {
                let curated_len = self.curated_matched.len();
                let wg_len = if self.installer_include_winget() {
                    self.winget_matched_indices.len()
                } else {
                    0
                };
                let total = curated_len + wg_len;
                let max_pages = (total.saturating_sub(1) / INSTALLER_PAGE_SIZE) + 1;
                self.installer_page = page.clamp(1, max_pages.max(1));
                self.installer_last_scroll_y = 0.0;
                self.installer_page_flip_at = Some(Instant::now());
                self.motion.clear_hovers();
                self.queue_visible_winget_icons();
                operation::scroll_to(
                    self.installer_scroll_id.clone(),
                    AbsoluteOffset { x: 0.0, y: 0.0 },
                )
            }
            Message::ToggleCatalogApp(id) => {
                if !self.selected_catalog_ids.remove(id) {
                    self.selected_catalog_ids.insert(id);
                }
                Task::none()
            }
            Message::OpenCatalogDetails(app) => {
                self.open_modal(ActiveModal::AppDetailsCatalog(app));
                Task::none()
            }
            Message::ClearInstallSelection => {
                self.selected_catalog_ids.clear();
                self.selected_winget_ids.clear();
                Task::none()
            }
            Message::WingetIndexLoaded(res) => {
                self.winget_searching = false;
                if let Ok(items) = res {
                    self.winget_full_index = items;
                    self.refresh_unified_winget_matches();
                    self.queue_visible_winget_icons();
                }
                Task::none()
            }
            Message::ToggleWingetApp(id, name) => {
                if self.selected_winget_ids.remove(&id).is_none() {
                    self.selected_winget_ids.insert(id, name);
                }
                Task::none()
            }
            Message::StartInstallBatch => {
                if self.installing_active {
                    return Task::none();
                }
                let mut jobs: Vec<InstallJob> = catalog()
                    .iter()
                    .filter(|a| self.selected_catalog_ids.contains(a.id))
                    .map(InstallJob::from)
                    .collect();
                for (wid, wname) in &self.selected_winget_ids {
                    jobs.push(InstallJob {
                        id: format!("wg_{wid}"),
                        name: wname.clone(),
                        winget_id: wid.clone(),
                        direct: None,
                    });
                }
                if jobs.is_empty() {
                    return Task::none();
                }

                self.install_queue = jobs
                    .iter()
                    .map(|j| InstallTaskState {
                        app_id: j.id.clone(),
                        app_name: j.name.clone(),
                        stage: InstallStage::Queued,
                    })
                    .collect();
                self.selected_catalog_ids.clear();
                self.selected_winget_ids.clear();
                self.installing_active = true;

                let cancel = Arc::new(AtomicBool::new(false));
                self.install_cancel = Some(Arc::clone(&cancel));
                let (tx, rx) = mpsc::unbounded_channel();
                self.install_rx = Some(Arc::new(Mutex::new(rx)));

                let conc = self.config.max_concurrent_installs;
                let cleanup = self.config.auto_cleanup_downloads;
                Task::perform(
                    installer::run_install_batch(jobs, conc, cleanup, cancel, tx),
                    |_| Message::InstallBatchDone,
                )
            }
            Message::CancelInstallBatch => {
                if let Some(flag) = &self.install_cancel {
                    flag.store(true, Ordering::Relaxed);
                    self.set_toast("Cancelling remaining downloads...", ToastKind::Info);
                }
                Task::none()
            }
            Message::InstallBatchDone => {
                let _ = self.update(Message::PollStreams);
                self.installing_active = false;
                self.install_rx = None;
                self.install_cancel = None;
                let ok = self
                    .install_queue
                    .iter()
                    .filter(|t| matches!(t.stage, InstallStage::Done { .. }))
                    .count();
                let fail = self
                    .install_queue
                    .iter()
                    .filter(|t| matches!(t.stage, InstallStage::Failed(_)))
                    .count();
                self.set_toast(
                    format!("Install batch finished: {ok} installed, {fail} failed."),
                    if fail == 0 {
                        ToastKind::Success
                    } else {
                        ToastKind::Info
                    },
                );
                Task::done(Message::RefreshInstalledApps)
            }
            Message::ClearInstallQueue => {
                self.install_queue.clear();
                Task::none()
            }

            Message::RefreshInstalledApps => {
                let inc = self.show_system_apps;
                Task::perform(
                    tokio::task::spawn_blocking(move || uninstaller::scan_installed_apps(inc)),
                    |r| Message::InstalledAppsLoaded(r.unwrap_or_default()),
                )
            }
            Message::InstalledAppsLoaded(apps) => {
                let icon_inputs: Vec<(String, String, String, String, String)> = apps
                    .iter()
                    .filter(|a| !self.installed_icons.contains_key(&a.id))
                    .map(|a| {
                        (
                            a.id.clone(),
                            a.name.clone(),
                            a.display_icon.clone(),
                            a.install_location.clone(),
                            a.uninstall_string.clone(),
                        )
                    })
                    .collect();

                // Prune any selections for apps no longer installed
                let valid_ids: HashSet<String> = apps.iter().map(|a| a.id.clone()).collect();
                self.selected_uninstall_ids
                    .retain(|id| valid_ids.contains(id));

                self.installed_apps = apps;
                self.rebuild_installed_lookups();
                self.refresh_curated_matches();

                if self.preview_modal_on_load && self.installed_apps.len() >= 3 {
                    self.preview_modal_on_load = false;
                    let sample: Vec<InstalledApp> =
                        self.installed_apps.iter().take(3).cloned().collect();
                    for a in &sample {
                        self.selected_uninstall_ids.insert(a.id.clone());
                    }
                    self.open_modal(ActiveModal::ConfirmUninstall {
                        apps: sample,
                        close_processes: true,
                        force_hung: false,
                        scan_traces_after: true,
                        prefer_quiet: self.config.prefer_quiet_uninstall,
                    });
                }

                if icon_inputs.is_empty() {
                    Task::none()
                } else {
                    Task::perform(
                        tokio::task::spawn_blocking(move || {
                            app_icons::extract_installed_icons_batch(&icon_inputs)
                        }),
                        |r| Message::InstalledIconsLoaded(r.unwrap_or_default()),
                    )
                }
            }
            Message::UninstallerSearchChanged(q) => {
                self.uninstaller_search = q;
                Task::none()
            }
            Message::UninstallerSortChanged(sort) => {
                self.uninstaller_sort = sort;
                Task::none()
            }
            Message::ToggleSystemApps(val) => {
                self.show_system_apps = val;
                Task::done(Message::RefreshInstalledApps)
            }
            Message::ToggleUninstallSelection(id) => {
                if !self.selected_uninstall_ids.remove(&id) {
                    self.selected_uninstall_ids.insert(id);
                }
                Task::none()
            }
            Message::ClearUninstallSelection => {
                self.selected_uninstall_ids.clear();
                Task::none()
            }
            Message::OpenInstalledDetails(app) => {
                self.open_modal(ActiveModal::AppDetailsInstalled(app));
                Task::none()
            }
            Message::PromptBulkUninstall => {
                let selected: Vec<InstalledApp> = self
                    .installed_apps
                    .iter()
                    .filter(|a| self.selected_uninstall_ids.contains(&a.id))
                    .cloned()
                    .collect();
                if selected.is_empty() {
                    return Task::none();
                }
                self.open_modal(ActiveModal::ConfirmUninstall {
                    apps: selected,
                    close_processes: true,
                    force_hung: false,
                    scan_traces_after: true,
                    prefer_quiet: self.config.prefer_quiet_uninstall,
                });
                Task::none()
            }
            Message::ConfirmBulkUninstall => {
                let Some(ActiveModal::ConfirmUninstall {
                    apps,
                    close_processes,
                    force_hung,
                    scan_traces_after,
                    prefer_quiet,
                }) = self.modal.take()
                else {
                    return Task::none();
                };

                let progress_items: Vec<UninstallTaskState> = apps
                    .iter()
                    .map(|a| UninstallTaskState {
                        app_id: a.id.clone(),
                        app_name: a.name.clone(),
                        stage: UninstallStage::Queued,
                    })
                    .collect();

                self.last_uninstall_targets = apps.clone();
                self.uninstalling_active = true;
                self.open_modal(ActiveModal::UninstallProgress {
                    items: progress_items,
                    finished: false,
                    scan_traces_after,
                });

                let (tx, rx) = mpsc::unbounded_channel();
                self.uninstall_rx = Some(Arc::new(Mutex::new(rx)));

                let opts = UninstallOptions {
                    close_processes,
                    force_terminate_if_hung: force_hung,
                    prefer_quiet,
                };

                Task::perform(
                    uninstaller::run_bulk_uninstall_lifecycle(apps, opts, tx),
                    |_| Message::UninstallBatchDone,
                )
            }
            Message::UninstallBatchDone => {
                let _ = self.update(Message::PollStreams);
                self.uninstalling_active = false;
                self.uninstall_rx = None;
                self.selected_uninstall_ids.clear();
                if let Some(ActiveModal::UninstallProgress { finished, .. }) = &mut self.modal {
                    *finished = true;
                }
                Task::done(Message::RefreshInstalledApps)
            }
            Message::ProceedToBatchTraceScan => {
                self.modal = None;
                let targets = self.last_uninstall_targets.clone();
                Task::done(Message::DeepScanApps(targets))
            }
            Message::ForceRemoveApp(app) => {
                self.modal = None;
                match uninstaller::force_remove_uninstall_entry(&app) {
                    Ok(()) => {
                        self.set_toast(
                            format!("Removed uninstall entry for {}.", app.name),
                            ToastKind::Success,
                        );
                        return Task::batch([
                            Task::done(Message::RefreshInstalledApps),
                            Task::done(Message::DeepScanApps(vec![app])),
                        ]);
                    }
                    Err(e) => self.set_toast(e, ToastKind::Error),
                }
                Task::none()
            }
            Message::DeepScanSelectedApps => {
                let selected: Vec<InstalledApp> = self
                    .installed_apps
                    .iter()
                    .filter(|a| self.selected_uninstall_ids.contains(&a.id))
                    .cloned()
                    .collect();
                if selected.is_empty() {
                    return Task::none();
                }
                Task::done(Message::DeepScanApps(selected))
            }
            Message::DeepScanApps(apps) => {
                self.modal = None;
                if apps.is_empty() {
                    return Task::none();
                }
                self.trace_targets = apps.clone();
                self.detected_traces.clear();
                self.traces_scanning = true;
                Task::perform(
                    tokio::task::spawn_blocking(move || uninstaller::deep_scan_traces_multi(&apps)),
                    |r| Message::DeepScanFinished(r.unwrap_or_default()),
                )
            }
            Message::DeepScanFinished(traces) => {
                self.traces_scanning = false;
                self.detected_traces = traces;
                Task::none()
            }
            Message::ToggleTrace(id) => {
                if let Some(t) = self.detected_traces.iter_mut().find(|x| x.id == id) {
                    t.selected = !t.selected;
                }
                Task::none()
            }
            Message::ToggleAllTraces(val) => {
                for t in &mut self.detected_traces {
                    t.selected = val;
                }
                Task::none()
            }
            Message::SelectHighConfidenceTraces => {
                for t in &mut self.detected_traces {
                    t.selected = t.confidence == TraceConfidence::High;
                }
                Task::none()
            }
            Message::DeleteSelectedTraces => {
                let traces = self.detected_traces.clone();
                Task::perform(
                    tokio::task::spawn_blocking(move || {
                        uninstaller::delete_selected_traces(&traces)
                    }),
                    |r| Message::TracesDeleted(r.unwrap_or_default()),
                )
            }
            Message::TracesDeleted(report) => {
                self.set_toast(
                    format!(
                        "Removed {} traces ({} freed, {} skipped).",
                        report.deleted_count,
                        winapi::format_bytes(report.freed_bytes),
                        report.failed_count
                    ),
                    if report.failed_count == 0 {
                        ToastKind::Success
                    } else {
                        ToastKind::Info
                    },
                );
                let targets = self.trace_targets.clone();
                Task::batch([
                    Task::done(Message::RefreshInstalledApps),
                    Task::done(Message::DeepScanApps(targets)),
                ])
            }
            Message::CloseTraceReview => {
                self.trace_targets.clear();
                self.detected_traces.clear();
                Task::none()
            }

            Message::CheckUpdates => {
                self.updates_checking = true;
                Task::perform(updater::check_for_updates(), Message::UpdatesChecked)
            }
            Message::UpdatesChecked(res) => {
                self.updates_checking = false;
                self.updates_checked_once = true;
                match res {
                    Ok(list) => self.updates = list,
                    Err(e) => self.set_toast(e, ToastKind::Error),
                }
                Task::none()
            }
            Message::ToggleUpdateSelection(id) => {
                if let Some(u) = self.updates.iter_mut().find(|x| x.id == id) {
                    u.selected = !u.selected;
                }
                Task::none()
            }
            Message::RunSelectedUpdates => {
                let ids: Vec<String> = self
                    .updates
                    .iter()
                    .filter(|u| u.selected && u.status == UpdateItemStatus::Available)
                    .map(|u| u.id.clone())
                    .collect();
                self.start_updates(ids)
            }
            Message::RunSingleUpdate(id) => self.start_updates(vec![id]),
            Message::RetryFailedUpdates => {
                let ids: Vec<String> = self
                    .updates
                    .iter()
                    .filter(|u| matches!(u.status, UpdateItemStatus::Failed(_)))
                    .map(|u| u.id.clone())
                    .collect();
                self.start_updates(ids)
            }
            Message::UpdatesBatchDone => {
                let _ = self.update(Message::PollStreams);
                self.updates_running = false;
                self.update_rx = None;
                self.set_toast("Update batch completed.", ToastKind::Success);
                Task::done(Message::RefreshInstalledApps)
            }

            Message::ScanJunk => {
                self.cleaner_scanning = true;
                let prev: Vec<(CleanCategoryId, bool)> = self
                    .clean_scan
                    .categories
                    .iter()
                    .map(|c| (c.id, c.selected))
                    .collect();
                Task::perform(
                    tokio::task::spawn_blocking(move || {
                        cleaner::scan_system_junk(if prev.is_empty() { None } else { Some(&prev) })
                    }),
                    |r| Message::JunkScanned(r.unwrap_or_default()),
                )
            }
            Message::JunkScanned(res) => {
                self.cleaner_scanning = false;
                self.clean_scan = res;
                Task::none()
            }
            Message::ToggleCleanCategory(id) => {
                if let Some(c) = self.clean_scan.categories.iter_mut().find(|x| x.id == id) {
                    c.selected = !c.selected;
                }
                Task::none()
            }
            Message::CleanSelectedJunk => {
                self.cleaner_cleaning = true;
                let cats = self.clean_scan.categories.clone();
                Task::perform(
                    tokio::task::spawn_blocking(move || cleaner::clean_selected_categories(&cats)),
                    |r| Message::JunkCleaned(r.unwrap_or_default()),
                )
            }
            Message::JunkCleaned(res) => {
                self.cleaner_cleaning = false;
                self.set_toast(
                    format!(
                        "Freed {} across {} files in {} ms.",
                        winapi::format_bytes(res.freed_bytes),
                        res.deleted_files,
                        res.elapsed_ms
                    ),
                    ToastKind::Success,
                );
                self.last_clean_exec = Some(res);
                Task::batch([
                    Task::done(Message::ScanJunk),
                    Task::done(Message::RefreshSystemInfo),
                ])
            }

            Message::ScanBloatware => {
                self.bloat_scanning = true;
                let include_all = self.show_all_uwp;
                Task::perform(
                    debloater::scan_bloatware(include_all),
                    Message::BloatwareScanned,
                )
            }
            Message::ToggleShowAllUwp(val) => {
                self.show_all_uwp = val;
                Task::done(Message::ScanBloatware)
            }
            Message::BloatwareScanned(res) => {
                self.bloat_scanning = false;
                self.bloat_loaded_once = true;
                match res {
                    Ok(list) => self.bloat_packages = list,
                    Err(e) => self.set_toast(e, ToastKind::Error),
                }
                Task::none()
            }
            Message::ToggleBloatPackage(full_name) => {
                if let Some(p) = self
                    .bloat_packages
                    .iter_mut()
                    .find(|x| x.package_full_name == full_name)
                {
                    p.selected = !p.selected;
                }
                Task::none()
            }
            Message::SelectSafeBloatOnly => {
                for p in &mut self.bloat_packages {
                    p.selected = p.safety == BloatSafety::Safe;
                }
                Task::none()
            }
            Message::PromptDebloatConfirm => {
                let selected: Vec<BloatPackage> = self
                    .bloat_packages
                    .iter()
                    .filter(|b| b.selected)
                    .cloned()
                    .collect();
                if !selected.is_empty() {
                    self.open_modal(ActiveModal::ConfirmDebloat { packages: selected });
                }
                Task::none()
            }
            Message::ExecuteConfirmedDebloat => {
                let Some(ActiveModal::ConfirmDebloat { packages }) = self.modal.take() else {
                    return Task::none();
                };
                self.bloat_removing = true;
                Task::perform(debloater::remove_bloat_packages(packages), |(ok, fail)| {
                    Message::BloatRemoved(ok, fail)
                })
            }
            Message::BloatRemoved(ok, fail) => {
                self.bloat_removing = false;
                self.set_toast(
                    format!("Removed {ok} packages ({fail} failed)."),
                    if fail == 0 {
                        ToastKind::Success
                    } else {
                        ToastKind::Info
                    },
                );
                Task::done(Message::ScanBloatware)
            }
            Message::RunDeepDebloat(action) => {
                if self.deep_debloat_busy.is_some() {
                    return Task::none();
                }
                self.deep_debloat_busy = Some(action);
                Task::perform(
                    debloater::run_deep_debloat_action(action),
                    Message::DeepDebloatFinished,
                )
            }
            Message::DeepDebloatFinished(res) => {
                self.deep_debloat_busy = None;
                match res {
                    Ok(msg) => self.set_toast(msg, ToastKind::Success),
                    Err(e) => self.set_toast(e, ToastKind::Error),
                }
                Task::done(Message::ScanBloatware)
            }

            Message::RefreshStartupItems => Task::perform(
                tokio::task::spawn_blocking(startup::scan_startup_items),
                |r| Message::StartupItemsLoaded(r.unwrap_or_default()),
            ),
            Message::StartupItemsLoaded(items) => {
                let icon_inputs: Vec<(String, String)> = items
                    .iter()
                    .filter(|i| !self.startup_icons.contains_key(&i.id))
                    .map(|i| (i.id.clone(), i.command.clone()))
                    .collect();
                self.startup_items = items;
                if icon_inputs.is_empty() {
                    Task::none()
                } else {
                    Task::perform(
                        tokio::task::spawn_blocking(move || {
                            app_icons::extract_startup_icons_batch(&icon_inputs)
                        }),
                        |r| Message::StartupIconsLoaded(r.unwrap_or_default()),
                    )
                }
            }
            Message::StartupSearchChanged(q) => {
                self.startup_search = q;
                Task::none()
            }
            Message::ToggleStartupItem(id, enable) => {
                if let Some(item) = self.startup_items.iter_mut().find(|i| i.id == id) {
                    match startup::toggle_startup_item(item, enable) {
                        Ok(()) => item.enabled = enable,
                        Err(e) => self.set_toast(e, ToastKind::Error),
                    }
                }
                Task::none()
            }
            Message::DeleteStartupItem(id) => {
                if let Some(pos) = self.startup_items.iter().position(|i| i.id == id) {
                    let item = self.startup_items[pos].clone();
                    match startup::delete_startup_item(&item) {
                        Ok(()) => {
                            self.startup_items.remove(pos);
                            self.set_toast(
                                format!("Removed '{}' from startup.", item.name),
                                ToastKind::Success,
                            );
                        }
                        Err(e) => self.set_toast(e, ToastKind::Error),
                    }
                }
                Task::none()
            }

            Message::TweakFilterChanged(filter) => {
                self.tweak_filter = filter;
                Task::none()
            }
            Message::ToggleTweak(id, enable) => {
                match tweaks::set_tweak_verified(id, enable) {
                    Ok(actual) => {
                        if let Some(t) = self.tweaks.iter_mut().find(|x| x.id == id) {
                            t.enabled = actual;
                        }
                    }
                    Err(e) => self.set_toast(e, ToastKind::Error),
                }
                Task::none()
            }
            Message::PromptTweaksConfirm(apply_recommended) => {
                let count = if apply_recommended {
                    self.tweaks
                        .iter()
                        .filter(|t| t.recommended && !t.enabled)
                        .count()
                } else {
                    self.tweaks.iter().filter(|t| t.enabled).count()
                };
                if count == 0 {
                    self.set_toast(
                        if apply_recommended {
                            "All recommended optimizations are already enabled."
                        } else {
                            "All optimizations are already at Windows defaults."
                        },
                        ToastKind::Info,
                    );
                    return Task::none();
                }
                self.open_modal(ActiveModal::ConfirmTweaks {
                    apply_recommended,
                    affected_count: count,
                    create_restore_point: self.sys_info.is_admin,
                });
                Task::none()
            }
            Message::ExecuteConfirmedTweaks => {
                let Some(ActiveModal::ConfirmTweaks {
                    apply_recommended,
                    create_restore_point,
                    ..
                }) = self.modal.take()
                else {
                    return Task::none();
                };

                let mut ok = 0;
                let mut err = 0;
                for t in &mut self.tweaks {
                    let should_change = if apply_recommended {
                        t.recommended && !t.enabled
                    } else {
                        t.enabled
                    };
                    if should_change {
                        match tweaks::set_tweak_verified(t.id, apply_recommended) {
                            Ok(actual) => {
                                t.enabled = actual;
                                ok += 1;
                            }
                            Err(_) => err += 1,
                        }
                    }
                }

                self.set_toast(
                    if apply_recommended {
                        format!("Applied {ok} verified settings ({err} required Admin).")
                    } else {
                        format!("Restored {ok} settings to Windows defaults.")
                    },
                    if err == 0 {
                        ToastKind::Success
                    } else {
                        ToastKind::Info
                    },
                );

                if create_restore_point {
                    Task::done(Message::CreateRestorePoint)
                } else {
                    Task::none()
                }
            }
            Message::TweaksReloaded(list) => {
                self.tweaks = list;
                Task::none()
            }

            Message::RefreshHardware => {
                self.hw_loading = true;
                Task::perform(tokio::task::spawn_blocking(specs::collect_hardware), |r| {
                    Message::HardwareLoaded(r.unwrap_or_default())
                })
            }
            Message::HardwareLoaded(hw) => {
                self.hw = hw;
                self.hw_loading = false;
                Task::none()
            }
            Message::OptimizeRam => {
                if self.ram_cleaning {
                    return Task::none();
                }
                self.ram_cleaning = true;
                Task::perform(tokio::task::spawn_blocking(specs::deep_clean_ram), |r| {
                    Message::RamOptimized(r.unwrap_or_default())
                })
            }
            Message::RamOptimized(res) => {
                self.ram_cleaning = false;
                self.set_toast(
                    format!(
                        "Freed {} of RAM ({} processes trimmed{}).",
                        winapi::format_bytes(res.freed_bytes),
                        res.processes_trimmed,
                        if res.standby_purged {
                            ", standby list purged"
                        } else {
                            ""
                        }
                    ),
                    ToastKind::Success,
                );
                self.last_ram_clean = Some(res);
                Task::done(Message::RefreshHardware)
            }
            Message::ApplyMaxPerformance => {
                if self.perf_applying {
                    return Task::none();
                }
                self.perf_applying = true;
                Task::perform(
                    tokio::task::spawn_blocking(specs::apply_max_performance),
                    |r| Message::MaxPerformanceApplied(r.unwrap_or_else(|e| Err(e.to_string()))),
                )
            }
            Message::MaxPerformanceApplied(res) => {
                self.perf_applying = false;
                match res {
                    Ok(actions) => {
                        let count = actions.len();
                        self.perf_actions = actions;
                        self.set_toast(
                            format!(
                                "Performance mode applied ({count} settings). Reboot not required."
                            ),
                            ToastKind::Success,
                        );
                    }
                    Err(e) => self.set_toast(e, ToastKind::Error),
                }
                Task::done(Message::RefreshHardware)
            }
            Message::RestorePowerDefaults => {
                Task::perform(tokio::task::spawn_blocking(specs::restore_balanced), |r| {
                    Message::PowerDefaultsRestored(r.unwrap_or_else(|e| Err(e.to_string())))
                })
            }
            Message::PowerDefaultsRestored(res) => {
                match res {
                    Ok(()) => {
                        self.perf_actions.clear();
                        self.set_toast("Balanced power plan restored.", ToastKind::Success);
                    }
                    Err(e) => self.set_toast(e, ToastKind::Error),
                }
                Task::done(Message::RefreshHardware)
            }
            Message::ToggleGpuScheduling(enabled) => {
                match specs::set_gpu_scheduling(enabled) {
                    Ok(actual) => {
                        self.hw.gpu_scheduling = actual;
                        self.set_toast(
                            if actual {
                                "Hardware-Accelerated GPU Scheduling enabled. Reboot to apply."
                            } else {
                                "Hardware-Accelerated GPU Scheduling disabled. Reboot to apply."
                            },
                            ToastKind::Info,
                        );
                    }
                    Err(e) => self.set_toast(e, ToastKind::Error),
                }
                Task::none()
            }
            Message::ScanGameProcesses => {
                if self.game_scanning {
                    return Task::none();
                }
                self.game_scanning = true;
                Task::perform(tokio::task::spawn_blocking(game::list_candidates), |r| {
                    Message::GameProcessesLoaded(r.unwrap_or_default())
                })
            }
            Message::GameProcessesLoaded(list) => {
                self.game_scanning = false;
                let still_here = self
                    .game_selected
                    .map(|pid| list.iter().any(|c| c.pid == pid))
                    .unwrap_or(false);
                if !still_here {
                    self.game_selected = list.first().map(|c| c.pid);
                }
                self.game_candidates = list;
                Task::none()
            }
            Message::SelectGameProcess(pid) => {
                self.game_selected = Some(pid);
                Task::none()
            }
            Message::BoostGame => {
                if self.game_boosting {
                    return Task::none();
                }
                let Some(cand) = self
                    .game_candidates
                    .iter()
                    .find(|c| Some(c.pid) == self.game_selected)
                    .cloned()
                else {
                    self.set_toast("Select a running app first.", ToastKind::Info);
                    return Task::none();
                };
                self.game_boosting = true;
                let exe = cand.exe_path.clone();
                Task::perform(
                    tokio::task::spawn_blocking(move || game::boost_game(cand.pid, &exe)),
                    |r| Message::GameBoosted(r.unwrap_or_else(|e| Err(e.to_string()))),
                )
            }
            Message::GameBoosted(res) => {
                self.game_boosting = false;
                match res {
                    Ok(actions) => {
                        let count = actions.len();
                        self.game_actions = actions;
                        self.game_boosted_pid = self.game_selected;
                        self.game_boosted_exe = self
                            .game_candidates
                            .iter()
                            .find(|c| Some(c.pid) == self.game_selected)
                            .map(|c| c.exe_path.clone());
                        self.set_toast(
                            format!("Game boost applied ({count} actions)."),
                            ToastKind::Success,
                        );
                    }
                    Err(e) => self.set_toast(e, ToastKind::Error),
                }
                Task::none()
            }
            Message::RestoreGameBoost => {
                let (Some(pid), Some(exe)) = (self.game_boosted_pid, self.game_boosted_exe.clone())
                else {
                    return Task::none();
                };
                Task::perform(
                    tokio::task::spawn_blocking(move || game::restore_game(pid, &exe)),
                    |r| Message::GameBoostRestored(r.unwrap_or_else(|e| Err(e.to_string()))),
                )
            }
            Message::GameBoostRestored(res) => {
                match res {
                    Ok(()) => {
                        self.game_actions.clear();
                        self.game_boosted_pid = None;
                        self.game_boosted_exe = None;
                        self.set_toast("Game boost reverted.", ToastKind::Success);
                    }
                    Err(e) => self.set_toast(e, ToastKind::Error),
                }
                Task::none()
            }

            Message::SetMaxConcurrency(n) => {
                self.config.max_concurrent_installs = n.clamp(1, 6);
                config::save_config(&self.config);
                Task::none()
            }
            Message::SetAutoCleanup(v) => {
                self.config.auto_cleanup_downloads = v;
                config::save_config(&self.config);
                Task::none()
            }
            Message::SetPreferQuietUninstall(v) => {
                self.config.prefer_quiet_uninstall = v;
                config::save_config(&self.config);
                Task::none()
            }
            Message::ExportProfile => {
                let profile = ReforgeProfile {
                    version: "1.0.0".into(),
                    selected_app_ids: self
                        .selected_catalog_ids
                        .iter()
                        .map(|s| s.to_string())
                        .collect(),
                    enabled_tweaks: self
                        .tweaks
                        .iter()
                        .filter(|t| t.enabled)
                        .map(|t| format!("{:?}", t.id))
                        .collect(),
                };
                match config::export_profile(&profile) {
                    Ok(path) => self.set_toast(
                        format!("Exported portable profile to {}", path.display()),
                        ToastKind::Success,
                    ),
                    Err(e) => self.set_toast(e, ToastKind::Error),
                }
                Task::none()
            }
            Message::ImportProfile => {
                match config::import_profile() {
                    Ok(prof) => {
                        self.selected_catalog_ids.clear();
                        for app in catalog() {
                            if prof.selected_app_ids.iter().any(|x| x == app.id) {
                                self.selected_catalog_ids.insert(app.id);
                            }
                        }
                        self.set_toast(
                            format!(
                                "Imported {} apps into Installer selection.",
                                self.selected_catalog_ids.len()
                            ),
                            ToastKind::Success,
                        );
                    }
                    Err(e) => self.set_toast(e, ToastKind::Error),
                }
                Task::none()
            }
        }
    }

    fn start_updates(&mut self, ids: Vec<String>) -> Task<Message> {
        if ids.is_empty() || self.updates_running {
            return Task::none();
        }
        self.updates_running = true;
        let (tx, rx) = mpsc::unbounded_channel();
        self.update_rx = Some(Arc::new(Mutex::new(rx)));
        let conc = self.config.max_concurrent_installs.min(3);
        Task::perform(updater::run_updates_batch(ids, conc, tx), |_| {
            Message::UpdatesBatchDone
        })
    }

    pub fn view(&self) -> Element<'_, Message> {
        let p = theme::palette(self.config.theme);

        let content: Element<'_, Message> = match self.active_tab {
            Tab::Installer => views::installer::view(self, p),
            Tab::Updater => views::updater::view(self, p),
            Tab::Uninstaller => views::uninstaller::view(self, p),
            Tab::Cleaner => views::cleaner::view(self, p),
            Tab::Debloater => views::debloater::view(self, p),
            Tab::Startup => views::startup::view(self, p),
            Tab::Tweaks => views::tweaks::view(self, p),
            Tab::Specs => views::specs::view(self, p),
            Tab::Settings => views::settings::view(self, p),
        };

        let base = container(row![
            views::sidebar::view(self, p),
            container(content)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(theme::canvas_style(p)),
        ])
        .width(Length::Fill)
        .height(Length::Fill)
        .style(theme::canvas_style(p));

        let mut layers: Vec<Element<'_, Message>> = vec![base.into()];

        if let Some(toast) = &self.toast {
            let accent = match toast.kind {
                ToastKind::Info => p.accent,
                ToastKind::Success => p.success,
                ToastKind::Error => p.danger,
            };
            let toast_ic: Element<'_, Message> = match toast.kind {
                ToastKind::Success => icons::check(14.0, accent).into(),
                ToastKind::Error => icons::alert_triangle(14.0, accent).into(),
                ToastKind::Info => icons::info(14.0, accent).into(),
            };

            let icon_tile = container(toast_ic)
                .width(Length::Fixed(28.0))
                .height(Length::Fixed(28.0))
                .center_x(Length::Fixed(28.0))
                .center_y(Length::Fixed(28.0))
                .style(theme::toast_icon_style(accent));

            let toast_bar = container(
                row![
                    icon_tile,
                    text(&toast.message)
                        .font(FONT_MEDIUM)
                        .size(12.5)
                        .color(p.text_primary)
                        .width(Length::Fill),
                    button(icons::close(11.0, p.text_muted))
                        .padding([4, 4])
                        .style(theme::btn_ghost(p))
                        .on_press(Message::DismissToast),
                ]
                .spacing(10)
                .align_y(Vertical::Center),
            )
            .max_width(520.0)
            .padding([9, 11])
            .style(theme::toast_style(p));

            layers.push(
                container(
                    column![
                        Space::new().height(Length::Fill),
                        row![Space::new().width(Length::Fill), toast_bar]
                            .padding(Padding::from(20.0)),
                    ]
                    .width(Length::Fill)
                    .height(Length::Fill),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .into(),
            );
        }

        if let Some(modal) = &self.modal {
            layers.push(views::modals::view(self, modal, p));
        }

        stack(layers).into()
    }
}
