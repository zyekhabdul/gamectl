use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::thread;

use crossterm::event::Event;
use ratatui::layout::Rect;

use crate::data::{
    ActionItem, ActionKind, ActiveProcess, GameEntry, SystemSummary, build_game_actions,
    load_active_processes, load_games, load_system_summary, read_log_tail_incremental,
    resolve_gamectl_bin, run_live_command,
};
use crate::downloads::{DownloadTask, cancel_download, load_download_tasks, toggle_pause_download};
use crate::store::{
    StoreItem, StoreSubView, fetch_store_freebies, fetch_store_owned, fetch_store_search,
    spawn_background_install,
};
use crate::system::{
    HostComponents, LogLevelFilter, PersonaConfig, SettingsEntry, SystemSubView, WrapperConfig,
    WrapperKey, add_library, config_dir, detect_host_components, home_dir, load_libraries,
    load_persona, load_wrappers, remove_library, run_doctor_capture, runtime_log_path,
    save_persona, save_wrappers,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveTab {
    Library,
    Store,
    Downloads,
    LiveHud,
    Settings,
    System,
}

impl ActiveTab {
    pub const ALL: [ActiveTab; 6] = [
        ActiveTab::Library,
        ActiveTab::Store,
        ActiveTab::Downloads,
        ActiveTab::LiveHud,
        ActiveTab::Settings,
        ActiveTab::System,
    ];

    pub fn title(self) -> &'static str {
        match self {
            ActiveTab::Library => "1 Library",
            ActiveTab::Store => "2 Store",
            ActiveTab::Downloads => "3 Downloads",
            ActiveTab::LiveHud => "4 Live HUD",
            ActiveTab::Settings => "5 Settings",
            ActiveTab::System => "6 System",
        }
    }

    pub fn next(self) -> Self {
        match self {
            ActiveTab::Library => ActiveTab::Store,
            ActiveTab::Store => ActiveTab::Downloads,
            ActiveTab::Downloads => ActiveTab::LiveHud,
            ActiveTab::LiveHud => ActiveTab::Settings,
            ActiveTab::Settings => ActiveTab::System,
            ActiveTab::System => ActiveTab::Library,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            ActiveTab::Library => ActiveTab::System,
            ActiveTab::Store => ActiveTab::Library,
            ActiveTab::Downloads => ActiveTab::Store,
            ActiveTab::LiveHud => ActiveTab::Downloads,
            ActiveTab::Settings => ActiveTab::LiveHud,
            ActiveTab::System => ActiveTab::Settings,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryFocus {
    GameList,
    Actions,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overlay {
    None,
    WhichKey,
    Help,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InlinePrompt {
    None,
    StoreSearch,
    PersonaName,
    PersonaSteamId,
    AddLibrary,
}

impl InlinePrompt {
    pub fn title(self) -> &'static str {
        match self {
            InlinePrompt::None => "",
            InlinePrompt::StoreSearch => "Search Store Catalog (Steam / GOG / Epic / Amazon)",
            InlinePrompt::PersonaName => "Edit Global LAN Persona Name",
            InlinePrompt::PersonaSteamId => "Edit Global SteamID64 (blank for Auto)",
            InlinePrompt::AddLibrary => "Register Custom Game Library Path (e.g. ~/Games)",
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct UiRegions {
    pub tab_bar: Rect,
    pub left_list: Rect,
    pub right_pane: Rect,
    pub log_area: Rect,
}

#[derive(Debug, Clone)]
pub struct PendingCli {
    pub title: String,
    pub args: Vec<String>,
    pub pause_after: bool,
    pub env_isolated: bool,
    pub open_live_hud_after: bool,
    pub target_dir: Option<String>,
}

pub const STORE_FILTERS: [&str; 6] = ["ALL", "STEAM", "GOG", "EPIC", "AMAZON", "STANDALONE"];

pub enum AppEvent {
    Input(Event),
    GamesLoaded {
        seq: u64,
        result: Result<Vec<GameEntry>, String>,
    },
    StoreLoaded {
        seq: u64,
        subview: StoreSubView,
        result: Result<Vec<StoreItem>, String>,
    },
    DoctorLoaded {
        seq: u64,
        lines: Vec<String>,
    },
}

pub struct App {
    pub gamectl_bin: PathBuf,
    pub tab: ActiveTab,
    pub focus: LibraryFocus,
    pub overlay: Overlay,
    pub games: Vec<GameEntry>,
    pub downloads: Vec<DownloadTask>,
    pub selected_download: usize,
    pub store_subview: StoreSubView,
    pub store_query: String,
    pub store_items: Vec<StoreItem>,
    pub selected_store: usize,
    pub store_loading: bool,
    pub store_error: Option<String>,
    pub components: HostComponents,
    pub persona: PersonaConfig,
    pub wrappers: WrapperConfig,
    pub libraries: Vec<String>,
    pub selected_setting: usize,
    pub system_subview: SystemSubView,
    pub sys_log_lines: Vec<String>,
    pub sys_log_offset: u64,
    pub sys_log_scroll: usize,
    pub sys_log_follow: bool,
    pub sys_log_filter: LogLevelFilter,
    pub sys_log_viewport_rows: usize,
    pub doctor_lines: Vec<String>,
    pub doctor_scroll: usize,
    pub doctor_loading: bool,
    pub prompt: InlinePrompt,
    pub prompt_buf: String,
    pub ui_regions: UiRegions,
    pub active_processes: Vec<ActiveProcess>,
    pub selected_process: usize,
    pub watched_log_path: String,
    pub watched_title: String,
    pub log_lines: Vec<String>,
    pub log_offset: u64,
    pub log_scroll: usize,
    pub log_viewport_rows: usize,
    pub follow_log: bool,
    pub system: SystemSummary,
    pub selected_game: usize,
    pub selected_action: usize,
    pub store_filter_idx: usize,
    pub filter_active: bool,
    pub filter_query: String,
    pub status_msg: String,
    pub loading: bool,
    pub should_quit: bool,
    pub pending_cli: Option<PendingCli>,
    event_tx: Sender<AppEvent>,
    refresh_seq: u64,
    store_seq: u64,
    doctor_seq: u64,
}

impl App {
    fn base_state(
        gamectl_bin: PathBuf,
        active_processes: Vec<ActiveProcess>,
        system: SystemSummary,
        event_tx: Sender<AppEvent>,
    ) -> Self {
        Self {
            gamectl_bin,
            tab: ActiveTab::Library,
            focus: LibraryFocus::GameList,
            overlay: Overlay::None,
            games: Vec::new(),
            downloads: Vec::new(),
            selected_download: 0,
            store_subview: StoreSubView::Search,
            store_query: String::new(),
            store_items: Vec::new(),
            selected_store: 0,
            store_loading: false,
            store_error: None,
            components: HostComponents {
                gbe_ready: system.gbe_ready,
                win_runner_ready: true,
                screamapi_ready: false,
            },
            persona: PersonaConfig {
                account_name: "Player".to_string(),
                account_steamid: String::new(),
            },
            wrappers: WrapperConfig::default(),
            libraries: Vec::new(),
            selected_setting: 0,
            system_subview: SystemSubView::Logs,
            sys_log_lines: Vec::new(),
            sys_log_offset: 0,
            sys_log_scroll: 0,
            sys_log_follow: true,
            sys_log_filter: LogLevelFilter::All,
            sys_log_viewport_rows: 20,
            doctor_lines: Vec::new(),
            doctor_scroll: 0,
            doctor_loading: false,
            prompt: InlinePrompt::None,
            prompt_buf: String::new(),
            ui_regions: UiRegions::default(),
            active_processes,
            selected_process: 0,
            watched_log_path: String::new(),
            watched_title: String::new(),
            log_lines: Vec::new(),
            log_offset: 0,
            log_scroll: 0,
            log_viewport_rows: 20,
            follow_log: true,
            system,
            selected_game: 0,
            selected_action: 0,
            store_filter_idx: 0,
            filter_active: false,
            filter_query: String::new(),
            status_msg: "Scanning library...".to_string(),
            loading: true,
            should_quit: false,
            pending_cli: None,
            event_tx,
            refresh_seq: 0,
            store_seq: 0,
            doctor_seq: 0,
        }
    }

    pub fn new(event_tx: Sender<AppEvent>) -> Self {
        let mut app = Self::base_state(
            resolve_gamectl_bin(),
            load_active_processes(),
            load_system_summary(),
            event_tx,
        );
        app.reload_settings();
        app.tick_live_hud();
        app.refresh();
        app
    }

    pub fn tick_live_hud(&mut self) {
        let procs = load_active_processes();
        self.system.active_count = procs.len();
        self.system.active_summary = if procs.is_empty() {
            "None".to_string()
        } else {
            procs
                .iter()
                .map(|p| {
                    let tag = if p.paused { "PAUSED" } else { "PID" };
                    format!("{} [{}:{}]", p.title, tag, p.pid)
                })
                .collect::<Vec<_>>()
                .join(", ")
        };

        for g in &mut self.games {
            g.running_pid = procs.iter().find(|p| p.dir == g.dir).map(|p| p.pid);
        }

        self.active_processes = procs;
        if self.selected_process >= self.active_processes.len() {
            self.selected_process = 0;
        }

        if let Some(proc_item) = self.active_processes.get(self.selected_process) {
            if self.watched_log_path != proc_item.log_file && !proc_item.log_file.is_empty() {
                self.watched_log_path = proc_item.log_file.clone();
                self.watched_title = proc_item.title.clone();
                self.log_lines.clear();
                self.log_offset = 0;
                self.log_scroll = 0;
                self.follow_log = true;
            } else if self.watched_title.is_empty() {
                self.watched_title = proc_item.title.clone();
            }
        }

        if !self.watched_log_path.is_empty()
            && read_log_tail_incremental(
                &self.watched_log_path,
                &mut self.log_offset,
                &mut self.log_lines,
                2000,
            )
            && self.follow_log
        {
            self.snap_log_to_bottom();
        }
    }

    pub fn snap_log_to_bottom(&mut self) {
        let max_top = self
            .log_lines
            .len()
            .saturating_sub(self.log_viewport_rows.max(1));
        self.log_scroll = max_top;
    }

    pub fn current_process(&self) -> Option<&ActiveProcess> {
        self.active_processes.get(self.selected_process)
    }

    pub fn open_live_hud_for_pid(&mut self, pid: Option<u32>) {
        self.tick_live_hud();
        if let Some(target_pid) = pid
            && let Some(idx) = self
                .active_processes
                .iter()
                .position(|p| p.pid == target_pid)
        {
            self.selected_process = idx;
            self.tick_live_hud();
        }
        self.follow_log = true;
        self.snap_log_to_bottom();
        self.switch_tab(ActiveTab::LiveHud);
    }

    pub fn open_live_hud_for_dir(&mut self, dir: &str) {
        self.tick_live_hud();
        if let Some(idx) = self.active_processes.iter().position(|p| p.dir == dir) {
            self.selected_process = idx;
            self.tick_live_hud();
        }
        self.follow_log = true;
        self.snap_log_to_bottom();
        self.switch_tab(ActiveTab::LiveHud);
    }

    pub fn cycle_active_process(&mut self, forward: bool) {
        if self.active_processes.len() <= 1 {
            return;
        }
        let len = self.active_processes.len();
        self.selected_process = if forward {
            (self.selected_process + 1) % len
        } else {
            (self.selected_process + len - 1) % len
        };
        self.tick_live_hud();
    }

    pub fn toggle_pause_active_process(&mut self) {
        let Some(proc_item) = self.active_processes.get(self.selected_process) else {
            self.status_msg = "No running game to pause/resume".to_string();
            return;
        };
        let pid_str = proc_item.pid.to_string();
        match run_live_command(&self.gamectl_bin, &["toggle-pause", &pid_str]) {
            Ok(msg) => {
                self.status_msg = msg;
                self.tick_live_hud();
            }
            Err(err) => {
                self.status_msg = err;
            }
        }
    }

    pub fn stop_active_process(&mut self, force: bool) {
        let Some(proc_item) = self.active_processes.get(self.selected_process) else {
            self.status_msg = "No running game to stop".to_string();
            return;
        };
        let pid_str = proc_item.pid.to_string();
        let sub = if force { "kill" } else { "stop" };
        match run_live_command(&self.gamectl_bin, &["live", sub, &pid_str]) {
            Ok(msg) => {
                self.status_msg = msg;
                self.tick_live_hud();
            }
            Err(err) => {
                self.status_msg = err;
            }
        }
    }

    pub fn trigger_live_hud_tool(&mut self, trainer: bool) {
        let Some(proc_item) = self.active_processes.get(self.selected_process) else {
            self.status_msg = "No running game selected".to_string();
            return;
        };
        if trainer {
            self.pending_cli = Some(PendingCli {
                title: format!("Launch Trainer ({})", proc_item.title),
                args: vec!["trainer".into(), proc_item.dir.clone()],
                pause_after: true,
                env_isolated: false,
                open_live_hud_after: true,
                target_dir: Some(proc_item.dir.clone()),
            });
        } else {
            self.pending_cli = Some(PendingCli {
                title: format!("Attach scanmem ({})", proc_item.title),
                args: vec![
                    "live".into(),
                    "attach".into(),
                    proc_item.pid.to_string(),
                    "scanmem".into(),
                ],
                pause_after: true,
                env_isolated: false,
                open_live_hud_after: true,
                target_dir: Some(proc_item.dir.clone()),
            });
        }
    }

    pub fn tick_downloads(&mut self) {
        self.downloads = load_download_tasks();
        if self.selected_download >= self.downloads.len() {
            self.selected_download = self.downloads.len().saturating_sub(1);
        }
    }

    pub fn current_download(&self) -> Option<&DownloadTask> {
        self.downloads.get(self.selected_download)
    }

    pub fn toggle_pause_selected_download(&mut self) {
        let Some(task) = self.downloads.get(self.selected_download).cloned() else {
            self.status_msg = "No download selected".to_string();
            return;
        };
        match toggle_pause_download(&task) {
            Ok(msg) => {
                self.status_msg = msg;
                self.tick_downloads();
            }
            Err(err) => {
                self.status_msg = err;
            }
        }
    }

    pub fn cancel_selected_download(&mut self) {
        let Some(task) = self.downloads.get(self.selected_download).cloned() else {
            self.status_msg = "No download selected".to_string();
            return;
        };
        match cancel_download(&task) {
            Ok(msg) => {
                self.status_msg = msg;
                self.tick_downloads();
            }
            Err(err) => {
                self.status_msg = err;
            }
        }
    }

    pub fn refresh(&mut self) {
        self.system = load_system_summary();
        if self.tab == ActiveTab::Downloads {
            self.tick_downloads();
        }
        self.loading = true;
        self.status_msg = "Scanning library...".to_string();
        self.refresh_seq = self.refresh_seq.wrapping_add(1);
        let seq = self.refresh_seq;
        let tx = self.event_tx.clone();
        let bin = self.gamectl_bin.clone();
        thread::spawn(move || {
            let _ = tx.send(AppEvent::GamesLoaded {
                seq,
                result: load_games(&bin),
            });
        });
    }

    pub fn apply_games_loaded(&mut self, seq: u64, result: Result<Vec<GameEntry>, String>) -> bool {
        if seq != self.refresh_seq {
            return false;
        }
        match result {
            Ok(list) => {
                self.games = list;
                self.status_msg = format!("{} titles loaded", self.games.len());
                self.loading = false;
                self.clamp_selection();
            }
            Err(err) => {
                self.status_msg = err;
                self.loading = false;
            }
        }
        true
    }

    pub fn active_store_filter(&self) -> &'static str {
        STORE_FILTERS[self.store_filter_idx % STORE_FILTERS.len()]
    }

    pub fn cycle_store_filter(&mut self) {
        self.store_filter_idx = (self.store_filter_idx + 1) % STORE_FILTERS.len();
        self.selected_game = 0;
        self.clamp_selection();
    }

    pub fn filtered_games(&self) -> Vec<&GameEntry> {
        let store = self.active_store_filter();
        let q = self.filter_query.trim().to_ascii_lowercase();
        self.games
            .iter()
            .filter(|g| store == "ALL" || g.store == store)
            .filter(|g| {
                q.is_empty()
                    || g.title.to_ascii_lowercase().contains(&q)
                    || g.appid.to_ascii_lowercase().contains(&q)
            })
            .collect()
    }

    pub fn current_game(&self) -> Option<GameEntry> {
        let list = self.filtered_games();
        list.get(self.selected_game).map(|g| (*g).clone())
    }

    pub fn current_actions(&self) -> Vec<ActionItem> {
        let game = self.current_game();
        build_game_actions(game.as_ref())
    }

    pub fn clamp_selection(&mut self) {
        let len = self.filtered_games().len();
        if len == 0 {
            self.selected_game = 0;
        } else if self.selected_game >= len {
            self.selected_game = len - 1;
        }
        let alen = self.current_actions().len();
        if alen == 0 {
            self.selected_action = 0;
        } else if self.selected_action >= alen {
            self.selected_action = alen - 1;
        }
        let slen = self.settings_entries().len();
        if slen == 0 {
            self.selected_setting = 0;
        } else if self.selected_setting >= slen {
            self.selected_setting = slen - 1;
        }
        if self.selected_store >= self.store_items.len() {
            self.selected_store = self.store_items.len().saturating_sub(1);
        }
    }

    pub fn switch_store_subview(&mut self, sub: StoreSubView) {
        self.store_subview = sub;
        self.selected_store = 0;
        self.store_error = None;
        match sub {
            StoreSubView::Search => {
                if !self.store_query.trim().is_empty() {
                    self.trigger_store_fetch();
                } else {
                    self.store_items.clear();
                    self.status_msg = "Press [/] to enter Store search query".to_string();
                }
            }
            StoreSubView::Freebies | StoreSubView::Owned => {
                self.trigger_store_fetch();
            }
        }
    }

    pub fn trigger_store_fetch(&mut self) {
        let subview = self.store_subview;
        let query = self.store_query.clone();
        if subview == StoreSubView::Search && query.trim().is_empty() {
            self.store_items.clear();
            self.store_loading = false;
            return;
        }
        self.store_loading = true;
        self.store_error = None;
        self.store_seq = self.store_seq.wrapping_add(1);
        let seq = self.store_seq;
        let tx = self.event_tx.clone();
        let bin = self.gamectl_bin.clone();
        self.status_msg = match subview {
            StoreSubView::Search => format!("Searching stores for '{query}'..."),
            StoreSubView::Freebies => "Fetching Epic & GOG weekly freebies...".to_string(),
            StoreSubView::Owned => "Loading owned Epic & GOG catalog...".to_string(),
        };
        thread::spawn(move || {
            let result = match subview {
                StoreSubView::Search => fetch_store_search(&bin, &query),
                StoreSubView::Freebies => fetch_store_freebies(&bin),
                StoreSubView::Owned => fetch_store_owned(&bin),
            };
            let _ = tx.send(AppEvent::StoreLoaded {
                seq,
                subview,
                result,
            });
        });
    }

    pub fn apply_store_loaded(
        &mut self,
        seq: u64,
        subview: StoreSubView,
        result: Result<Vec<StoreItem>, String>,
    ) -> bool {
        if seq != self.store_seq || subview != self.store_subview {
            return false;
        }
        self.store_loading = false;
        match result {
            Ok(items) => {
                self.store_items = items;
                self.store_error = None;
                self.selected_store = 0;
                self.status_msg = format!(
                    "Store [{}]: {} entries",
                    subview.label(),
                    self.store_items.len()
                );
            }
            Err(err) => {
                self.store_items.clear();
                self.store_error = Some(err.clone());
                self.status_msg = err;
            }
        }
        true
    }

    pub fn current_store_item(&self) -> Option<&StoreItem> {
        self.store_items.get(self.selected_store)
    }

    pub fn install_selected_store_item(&mut self) {
        let Some(item) = self.store_items.get(self.selected_store).cloned() else {
            self.status_msg = "No store item selected".to_string();
            return;
        };
        match spawn_background_install(&self.gamectl_bin, &item) {
            Ok(msg) => {
                self.switch_tab(ActiveTab::Downloads);
                self.status_msg = msg;
            }
            Err(err) => {
                self.status_msg = err;
            }
        }
    }

    pub fn reload_settings(&mut self) {
        let home = home_dir();
        let cfg = config_dir();
        self.components = detect_host_components(&home);
        self.system.gbe_ready = self.components.gbe_ready;
        self.persona = load_persona(&cfg.join("persona"));
        self.wrappers = load_wrappers(&cfg.join("wrappers"));
        self.libraries = load_libraries(&cfg.join("libraries"));
        self.clamp_selection();
    }

    pub fn settings_entries(&self) -> Vec<SettingsEntry> {
        let mut entries = vec![
            SettingsEntry::InstallGeProton,
            SettingsEntry::SetupGbe,
            SettingsEntry::SetupScreamApi,
            SettingsEntry::EditPersonaName,
            SettingsEntry::EditPersonaSteamId,
            SettingsEntry::ToggleWrapper(WrapperKey::GameMode),
            SettingsEntry::ToggleWrapper(WrapperKey::MangoHud),
            SettingsEntry::ToggleWrapper(WrapperKey::Gamescope),
            SettingsEntry::ToggleWrapper(WrapperKey::Fsr),
            SettingsEntry::ToggleWrapper(WrapperKey::MesaGlThread),
            SettingsEntry::ToggleWrapper(WrapperKey::Prime),
            SettingsEntry::ToggleWrapper(WrapperKey::Sandbox),
            SettingsEntry::ToggleWrapper(WrapperKey::SystemdScope),
            SettingsEntry::AddLibraryPath,
        ];
        for i in 0..self.libraries.len() {
            entries.push(SettingsEntry::RemoveLibraryPath(i));
        }
        entries
    }

    pub fn open_inline_prompt(&mut self, kind: InlinePrompt, initial: String) {
        self.prompt = kind;
        self.prompt_buf = initial;
    }

    pub fn activate_selected_setting(&mut self) {
        let entries = self.settings_entries();
        let Some(entry) = entries.get(self.selected_setting).cloned() else {
            return;
        };
        let cfg = config_dir();
        match entry {
            SettingsEntry::InstallGeProton => {
                self.pending_cli = Some(PendingCli {
                    title: "Install Latest GE-Proton".to_string(),
                    args: vec!["proton-install".into(), "latest".into()],
                    pause_after: true,
                    env_isolated: false,
                    open_live_hud_after: false,
                    target_dir: None,
                });
            }
            SettingsEntry::SetupGbe => {
                self.pending_cli = Some(PendingCli {
                    title: "Setup GBE Fork Templates".to_string(),
                    args: vec!["setup-gbe".into()],
                    pause_after: true,
                    env_isolated: false,
                    open_live_hud_after: false,
                    target_dir: None,
                });
            }
            SettingsEntry::SetupScreamApi => {
                self.pending_cli = Some(PendingCli {
                    title: "Setup ScreamAPI Templates".to_string(),
                    args: vec!["setup-screamapi".into()],
                    pause_after: true,
                    env_isolated: false,
                    open_live_hud_after: false,
                    target_dir: None,
                });
            }
            SettingsEntry::EditPersonaName => {
                self.open_inline_prompt(
                    InlinePrompt::PersonaName,
                    self.persona.account_name.clone(),
                );
            }
            SettingsEntry::EditPersonaSteamId => {
                self.open_inline_prompt(
                    InlinePrompt::PersonaSteamId,
                    self.persona.account_steamid.clone(),
                );
            }
            SettingsEntry::ToggleWrapper(key) => {
                let on = key.toggle(&mut self.wrappers);
                match save_wrappers(&cfg.join("wrappers"), &self.wrappers) {
                    Ok(()) => {
                        self.status_msg =
                            format!("{} -> {}", key.label(), if on { "ON" } else { "OFF" });
                    }
                    Err(err) => {
                        let _ = key.toggle(&mut self.wrappers);
                        self.status_msg = err;
                    }
                }
            }
            SettingsEntry::AddLibraryPath => {
                self.open_inline_prompt(InlinePrompt::AddLibrary, String::new());
            }
            SettingsEntry::RemoveLibraryPath(idx) => {
                match remove_library(&cfg.join("libraries"), idx) {
                    Ok(removed) => {
                        self.libraries = load_libraries(&cfg.join("libraries"));
                        self.clamp_selection();
                        self.status_msg = format!("Removed library path: {removed}");
                        self.refresh();
                    }
                    Err(err) => {
                        self.status_msg = err;
                    }
                }
            }
        }
    }

    pub fn delete_selected_library(&mut self) {
        let entries = self.settings_entries();
        if let Some(SettingsEntry::RemoveLibraryPath(idx)) = entries.get(self.selected_setting) {
            match remove_library(&config_dir().join("libraries"), *idx) {
                Ok(removed) => {
                    self.libraries = load_libraries(&config_dir().join("libraries"));
                    self.clamp_selection();
                    self.status_msg = format!("Removed library path: {removed}");
                    self.refresh();
                }
                Err(err) => self.status_msg = err,
            }
        }
    }

    pub fn commit_inline_prompt(&mut self) {
        let kind = self.prompt;
        let value = self.prompt_buf.trim().to_string();
        self.prompt = InlinePrompt::None;
        self.prompt_buf.clear();
        let cfg = config_dir();

        match kind {
            InlinePrompt::None => {}
            InlinePrompt::StoreSearch => {
                self.store_query = value;
                self.switch_store_subview(StoreSubView::Search);
            }
            InlinePrompt::PersonaName => {
                if value.is_empty() {
                    self.status_msg = "Persona name cannot be empty".to_string();
                    return;
                }
                self.persona.account_name = value.clone();
                match save_persona(&cfg.join("persona"), &self.persona) {
                    Ok(()) => self.status_msg = format!("Saved LAN persona name: {value}"),
                    Err(err) => self.status_msg = err,
                }
            }
            InlinePrompt::PersonaSteamId => {
                self.persona.account_steamid = value.clone();
                match save_persona(&cfg.join("persona"), &self.persona) {
                    Ok(()) => {
                        let shown = if value.is_empty() { "Auto" } else { &value };
                        self.status_msg = format!("Saved SteamID64: {shown}");
                    }
                    Err(err) => self.status_msg = err,
                }
            }
            InlinePrompt::AddLibrary => {
                let home = home_dir().to_string_lossy().into_owned();
                match add_library(&cfg.join("libraries"), &home, &value) {
                    Ok(added) => {
                        self.libraries = load_libraries(&cfg.join("libraries"));
                        self.clamp_selection();
                        self.status_msg = format!("Added library path: {added}");
                        self.refresh();
                    }
                    Err(err) => self.status_msg = err,
                }
            }
        }
    }

    pub fn tick_system_logs(&mut self) {
        let path = runtime_log_path();
        let path_str = path.to_string_lossy();
        if read_log_tail_incremental(
            &path_str,
            &mut self.sys_log_offset,
            &mut self.sys_log_lines,
            2000,
        ) && self.sys_log_follow
        {
            self.snap_system_log_to_bottom();
        }
    }

    pub fn filtered_system_logs(&self) -> Vec<&String> {
        self.sys_log_lines
            .iter()
            .filter(|l| self.sys_log_filter.matches(l))
            .collect()
    }

    pub fn snap_system_log_to_bottom(&mut self) {
        let total = self.filtered_system_logs().len();
        self.sys_log_scroll = total.saturating_sub(self.sys_log_viewport_rows.max(1));
    }

    pub fn cycle_log_filter(&mut self) {
        self.sys_log_filter = self.sys_log_filter.next();
        if self.sys_log_follow {
            self.snap_system_log_to_bottom();
        } else {
            self.sys_log_scroll = 0;
        }
        self.status_msg = format!("System Log Filter: {}", self.sys_log_filter.label());
    }

    pub fn trigger_doctor_audit(&mut self) {
        self.doctor_loading = true;
        self.doctor_scroll = 0;
        self.doctor_seq = self.doctor_seq.wrapping_add(1);
        let seq = self.doctor_seq;
        let tx = self.event_tx.clone();
        let bin = self.gamectl_bin.clone();
        self.status_msg = "Running 7-layer gamectl doctor diagnostics...".to_string();
        thread::spawn(move || {
            let lines = match run_doctor_capture(&bin) {
                Ok(l) => l,
                Err(e) => vec![format!("[ERROR] {e}")],
            };
            let _ = tx.send(AppEvent::DoctorLoaded { seq, lines });
        });
    }

    pub fn apply_doctor_loaded(&mut self, seq: u64, lines: Vec<String>) -> bool {
        if seq != self.doctor_seq {
            return false;
        }
        self.doctor_loading = false;
        self.doctor_lines = lines;
        self.doctor_scroll = 0;
        self.status_msg = format!("Doctor audit complete ({} lines)", self.doctor_lines.len());
        true
    }

    pub fn toggle_system_subview(&mut self) {
        self.system_subview = self.system_subview.toggle();
        match self.system_subview {
            SystemSubView::Logs => self.tick_system_logs(),
            SystemSubView::Doctor => {
                if self.doctor_lines.is_empty() && !self.doctor_loading {
                    self.trigger_doctor_audit();
                }
            }
        }
    }

    pub fn move_up(&mut self) {
        match self.tab {
            ActiveTab::Library => match self.focus {
                LibraryFocus::GameList => {
                    if self.selected_game > 0 {
                        self.selected_game -= 1;
                        self.selected_action = 0;
                    }
                }
                LibraryFocus::Actions => {
                    if self.selected_action > 0 {
                        self.selected_action -= 1;
                    }
                }
            },
            ActiveTab::Store => {
                if self.selected_store > 0 {
                    self.selected_store -= 1;
                }
            }
            ActiveTab::Downloads => {
                if self.selected_download > 0 {
                    self.selected_download -= 1;
                }
            }
            ActiveTab::LiveHud => {
                self.follow_log = false;
                self.log_scroll = self.log_scroll.saturating_sub(1);
            }
            ActiveTab::Settings => {
                if self.selected_setting > 0 {
                    self.selected_setting -= 1;
                }
            }
            ActiveTab::System => match self.system_subview {
                SystemSubView::Logs => {
                    self.sys_log_follow = false;
                    self.sys_log_scroll = self.sys_log_scroll.saturating_sub(1);
                }
                SystemSubView::Doctor => {
                    self.doctor_scroll = self.doctor_scroll.saturating_sub(1);
                }
            },
        }
    }

    pub fn move_down(&mut self) {
        match self.tab {
            ActiveTab::Library => match self.focus {
                LibraryFocus::GameList => {
                    let len = self.filtered_games().len();
                    if self.selected_game + 1 < len {
                        self.selected_game += 1;
                        self.selected_action = 0;
                    }
                }
                LibraryFocus::Actions => {
                    let len = self.current_actions().len();
                    if self.selected_action + 1 < len {
                        self.selected_action += 1;
                    }
                }
            },
            ActiveTab::Store => {
                if self.selected_store + 1 < self.store_items.len() {
                    self.selected_store += 1;
                }
            }
            ActiveTab::Downloads => {
                if self.selected_download + 1 < self.downloads.len() {
                    self.selected_download += 1;
                }
            }
            ActiveTab::LiveHud => {
                let max_top = self
                    .log_lines
                    .len()
                    .saturating_sub(self.log_viewport_rows.max(1));
                if self.log_scroll < max_top {
                    self.log_scroll += 1;
                }
                if self.log_scroll >= max_top {
                    self.follow_log = true;
                }
            }
            ActiveTab::Settings => {
                let len = self.settings_entries().len();
                if self.selected_setting + 1 < len {
                    self.selected_setting += 1;
                }
            }
            ActiveTab::System => match self.system_subview {
                SystemSubView::Logs => {
                    let max_top = self
                        .filtered_system_logs()
                        .len()
                        .saturating_sub(self.sys_log_viewport_rows.max(1));
                    if self.sys_log_scroll < max_top {
                        self.sys_log_scroll += 1;
                    }
                    if self.sys_log_scroll >= max_top {
                        self.sys_log_follow = true;
                    }
                }
                SystemSubView::Doctor => {
                    let max_top = self
                        .doctor_lines
                        .len()
                        .saturating_sub(self.sys_log_viewport_rows.max(1));
                    if self.doctor_scroll < max_top {
                        self.doctor_scroll += 1;
                    }
                }
            },
        }
    }

    pub fn page_log(&mut self, up: bool) {
        match self.tab {
            ActiveTab::LiveHud => {
                let step = self.log_viewport_rows.saturating_sub(2).max(5);
                if up {
                    self.follow_log = false;
                    self.log_scroll = self.log_scroll.saturating_sub(step);
                } else {
                    let max_top = self
                        .log_lines
                        .len()
                        .saturating_sub(self.log_viewport_rows.max(1));
                    self.log_scroll = (self.log_scroll + step).min(max_top);
                    if self.log_scroll >= max_top {
                        self.follow_log = true;
                    }
                }
            }
            ActiveTab::System => {
                let step = self.sys_log_viewport_rows.saturating_sub(2).max(5);
                match self.system_subview {
                    SystemSubView::Logs => {
                        if up {
                            self.sys_log_follow = false;
                            self.sys_log_scroll = self.sys_log_scroll.saturating_sub(step);
                        } else {
                            let max_top = self
                                .filtered_system_logs()
                                .len()
                                .saturating_sub(self.sys_log_viewport_rows.max(1));
                            self.sys_log_scroll = (self.sys_log_scroll + step).min(max_top);
                            if self.sys_log_scroll >= max_top {
                                self.sys_log_follow = true;
                            }
                        }
                    }
                    SystemSubView::Doctor => {
                        if up {
                            self.doctor_scroll = self.doctor_scroll.saturating_sub(step);
                        } else {
                            let max_top = self
                                .doctor_lines
                                .len()
                                .saturating_sub(self.sys_log_viewport_rows.max(1));
                            self.doctor_scroll = (self.doctor_scroll + step).min(max_top);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    pub fn handle_mouse_scroll(&mut self, up: bool) {
        match self.tab {
            ActiveTab::LiveHud | ActiveTab::System => {
                for _ in 0..3 {
                    if up {
                        self.move_up();
                    } else {
                        self.move_down();
                    }
                }
            }
            _ => {
                if up {
                    self.move_up();
                } else {
                    self.move_down();
                }
            }
        }
    }

    pub fn handle_mouse_click(&mut self, col: u16, row: u16) -> bool {
        let tb = self.ui_regions.tab_bar;
        if tb.width > 2
            && col >= tb.x
            && col < tb.x + tb.width
            && row >= tb.y
            && row < tb.y + tb.height
        {
            let mut cursor = tb.x.saturating_add(1);
            for (idx, t) in ActiveTab::ALL.iter().enumerate() {
                let width = t.title().len() as u16 + 2;
                let end = if idx + 1 < ActiveTab::ALL.len() {
                    cursor + width + 2
                } else {
                    cursor + width
                };
                if col < end {
                    self.switch_tab(*t);
                    return true;
                }
                cursor += width + 3;
            }
            return false;
        }

        let left = self.ui_regions.left_list;
        if left.width > 2
            && left.height > 2
            && col > left.x
            && col + 1 < left.x + left.width
            && row > left.y
            && row + 1 < left.y + left.height
        {
            let row_idx = (row - left.y - 1) as usize;
            match self.tab {
                ActiveTab::Library => {
                    self.focus = LibraryFocus::GameList;
                    let len = self.filtered_games().len();
                    if row_idx < len {
                        self.selected_game = row_idx;
                        self.selected_action = 0;
                    }
                    return true;
                }
                ActiveTab::Store => {
                    if row_idx < self.store_items.len() {
                        self.selected_store = row_idx;
                    }
                    return true;
                }
                ActiveTab::Downloads => {
                    if row_idx < self.downloads.len() {
                        self.selected_download = row_idx;
                    }
                    return true;
                }
                ActiveTab::Settings => {
                    let len = self.settings_entries().len();
                    if row_idx < len {
                        self.selected_setting = row_idx;
                    }
                    return true;
                }
                _ => {}
            }
        }

        let right = self.ui_regions.right_pane;
        if right.width > 2
            && right.height > 2
            && col > right.x
            && col + 1 < right.x + right.width
            && row > right.y
            && row + 1 < right.y + right.height
            && self.tab == ActiveTab::Library
        {
            self.focus = LibraryFocus::Actions;
            let row_idx = (row - right.y - 1) as usize;
            let len = self.current_actions().len();
            if row_idx < len {
                self.selected_action = row_idx;
            }
            return true;
        }

        false
    }

    pub fn switch_tab(&mut self, tab: ActiveTab) {
        self.tab = tab;
        self.filter_active = false;
        self.overlay = Overlay::None;
        self.prompt = InlinePrompt::None;
        match tab {
            ActiveTab::Downloads => self.tick_downloads(),
            ActiveTab::Settings => self.reload_settings(),
            ActiveTab::System => {
                self.tick_system_logs();
                if self.system_subview == SystemSubView::Doctor
                    && self.doctor_lines.is_empty()
                    && !self.doctor_loading
                {
                    self.trigger_doctor_audit();
                }
            }
            ActiveTab::Store
                if self.store_items.is_empty()
                    && !self.store_loading
                    && self.store_subview != StoreSubView::Search =>
            {
                self.trigger_store_fetch();
            }
            _ => {}
        }
    }

    pub fn trigger_game_action(&mut self, kind: &ActionKind) {
        let Some(game) = self.current_game() else {
            self.status_msg = "No game selected".to_string();
            return;
        };
        if *kind == ActionKind::LaunchOrManage
            && let Some(pid) = game.running_pid
        {
            self.open_live_hud_for_pid(Some(pid));
            return;
        }
        let (title, args, pause_after, env_isolated, open_live_hud_after, target_dir) = match kind {
            ActionKind::LaunchOrManage => (
                format!("Launch {}", game.title),
                vec!["run".into(), game.dir.clone(), "--no-hud".into()],
                false,
                true,
                true,
                Some(game.dir.clone()),
            ),
            ActionKind::InjectGbe => (
                format!("Inject GBE Fork ({})", game.title),
                vec![
                    "inject".into(),
                    game.dir.clone(),
                    game.appid.clone(),
                    "--no-sync".into(),
                ],
                true,
                false,
                false,
                None,
            ),
            ActionKind::UnpackStub => (
                format!("Unpack SteamStub ({})", game.title),
                vec!["unpack".into(), format!("{}/{}", game.dir, game.bin)],
                true,
                false,
                false,
                None,
            ),
            ActionKind::Wrappers => (
                format!("Wrappers ({})", game.title),
                vec![
                    "configure-wrappers".into(),
                    game.dir.clone(),
                    game.title.clone(),
                ],
                false,
                false,
                false,
                None,
            ),
            ActionKind::SavesAndSync => (
                format!("Save Backup ({})", game.title),
                vec!["backup".into(), game.dir.clone()],
                true,
                false,
                false,
                None,
            ),
            ActionKind::WinePrefix => (
                format!("Wine Prefix ({})", game.title),
                vec!["pfx".into(), game.dir.clone()],
                false,
                false,
                false,
                None,
            ),
            ActionKind::Fixes => (
                format!("Community Fixes ({})", game.title),
                vec![
                    "fixes".into(),
                    game.appid.clone(),
                    game.title.clone(),
                    game.dir.clone(),
                ],
                false,
                false,
                false,
                None,
            ),
            ActionKind::LanAndPersona => (
                format!("LAN Persona ({})", game.title),
                vec![
                    "set-id-interactive".into(),
                    game.dir.clone(),
                    game.title.clone(),
                ],
                false,
                false,
                false,
                None,
            ),
            ActionKind::DesktopAndShortcut => (
                format!("Create Desktop Entry ({})", game.title),
                vec!["make-desktop".into(), game.dir.clone(), game.title.clone()],
                true,
                false,
                false,
                None,
            ),
            ActionKind::ProtonDb => (
                format!("ProtonDB ({})", game.title),
                vec!["protondb".into(), game.appid.clone()],
                true,
                false,
                false,
                None,
            ),
        };
        self.pending_cli = Some(PendingCli {
            title,
            args,
            pause_after,
            env_isolated,
            open_live_hud_after,
            target_dir,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn sample_game(title: &str) -> GameEntry {
        GameEntry {
            appid: "123".to_string(),
            title: title.to_string(),
            status: "STANDALONE".to_string(),
            dir: format!("/tmp/{title}"),
            bin: "game.sh".to_string(),
            store: "STANDALONE".to_string(),
            is_windows: false,
            has_saves: false,
            snapshot_count: 0,
            running_pid: None,
        }
    }

    #[test]
    fn apply_games_loaded_drops_stale_seq_and_applies_current_seq() {
        let (tx, _rx) = mpsc::channel();
        let mut app = App::base_state(
            PathBuf::from("gamectl"),
            Vec::new(),
            SystemSummary::default(),
            tx,
        );
        app.refresh_seq = 2;

        assert!(!app.apply_games_loaded(1, Ok(vec![sample_game("OldTitle")])));
        assert!(app.loading);
        assert!(app.games.is_empty());

        assert!(app.apply_games_loaded(2, Ok(vec![sample_game("FreshTitle")])));
        assert!(!app.loading);
        assert_eq!(app.games.len(), 1);
        assert_eq!(app.games[0].title, "FreshTitle");
        assert_eq!(app.status_msg, "1 titles loaded");
    }

    #[test]
    fn mouse_click_switches_tabs_and_selects_rows_and_scrolls() {
        let (tx, _rx) = mpsc::channel();
        let mut app = App::base_state(
            PathBuf::from("gamectl"),
            Vec::new(),
            SystemSummary::default(),
            tx,
        );
        app.games = vec![
            sample_game("Alpha"),
            sample_game("Beta"),
            sample_game("Gamma"),
        ];
        app.ui_regions = UiRegions {
            tab_bar: Rect::new(0, 0, 100, 3),
            left_list: Rect::new(0, 3, 44, 20),
            right_pane: Rect::new(44, 13, 56, 10),
            log_area: Rect::default(),
        };

        // Click on left list row 1 (y=5 inside bordered rect at y=3) -> selects "Beta"
        assert!(app.handle_mouse_click(5, 5));
        assert_eq!(app.selected_game, 1);

        // Scroll down moves selection to "Gamma", scroll up returns to "Beta"
        app.handle_mouse_scroll(false);
        assert_eq!(app.selected_game, 2);
        app.handle_mouse_scroll(true);
        assert_eq!(app.selected_game, 1);

        // Click tab bar around x=16, y=1 -> "2 Store", x=5, y=1 -> "1 Library"
        assert!(app.handle_mouse_click(16, 1));
        assert_eq!(app.tab, ActiveTab::Store);
        assert!(app.handle_mouse_click(5, 1));
        assert_eq!(app.tab, ActiveTab::Library);
    }
}
