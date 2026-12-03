use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::thread;

use crossterm::event::Event;

use crate::data::{
    ActionItem, ActionKind, ActiveProcess, GameEntry, SystemSummary, build_game_actions,
    load_active_processes, load_games, load_system_summary, read_log_tail_incremental,
    resolve_gamectl_bin, run_live_command,
};
use crate::downloads::{DownloadTask, cancel_download, load_download_tasks, toggle_pause_download};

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

#[derive(Debug, Clone)]
pub struct TabMenuItem {
    pub category: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub args: Vec<String>,
    pub pause_after: bool,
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
}

pub struct App {
    pub gamectl_bin: PathBuf,
    pub tab: ActiveTab,
    pub focus: LibraryFocus,
    pub overlay: Overlay,
    pub games: Vec<GameEntry>,
    pub downloads: Vec<DownloadTask>,
    pub selected_download: usize,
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
    pub selected_tab_item: usize,
    pub store_filter_idx: usize,
    pub filter_active: bool,
    pub filter_query: String,
    pub status_msg: String,
    pub loading: bool,
    pub should_quit: bool,
    pub pending_cli: Option<PendingCli>,
    event_tx: Sender<AppEvent>,
    refresh_seq: u64,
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
            selected_tab_item: 0,
            store_filter_idx: 0,
            filter_active: false,
            filter_query: String::new(),
            status_msg: "Scanning library...".to_string(),
            loading: true,
            should_quit: false,
            pending_cli: None,
            event_tx,
            refresh_seq: 0,
        }
    }

    pub fn new(event_tx: Sender<AppEvent>) -> Self {
        let mut app = Self::base_state(
            resolve_gamectl_bin(),
            load_active_processes(),
            load_system_summary(),
            event_tx,
        );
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
        let tlen = self.tab_menu_items().len();
        if tlen == 0 {
            self.selected_tab_item = 0;
        } else if self.selected_tab_item >= tlen {
            self.selected_tab_item = tlen - 1;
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
            ActiveTab::Downloads => {
                if self.selected_download > 0 {
                    self.selected_download -= 1;
                }
            }
            ActiveTab::LiveHud => {
                self.follow_log = false;
                self.log_scroll = self.log_scroll.saturating_sub(1);
            }
            _ => {
                if self.selected_tab_item > 0 {
                    self.selected_tab_item -= 1;
                }
            }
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
            _ => {
                let len = self.tab_menu_items().len();
                if self.selected_tab_item + 1 < len {
                    self.selected_tab_item += 1;
                }
            }
        }
    }

    pub fn page_log(&mut self, up: bool) {
        if self.tab != ActiveTab::LiveHud {
            return;
        }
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

    pub fn switch_tab(&mut self, tab: ActiveTab) {
        self.tab = tab;
        self.selected_tab_item = 0;
        self.filter_active = false;
        self.overlay = Overlay::None;
        if tab == ActiveTab::Downloads {
            self.tick_downloads();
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

    pub fn trigger_selected_tab_item(&mut self) {
        let items = self.tab_menu_items();
        let Some(item) = items.get(self.selected_tab_item) else {
            return;
        };
        self.pending_cli = Some(PendingCli {
            title: item.label.to_string(),
            args: item.args.clone(),
            pause_after: item.pause_after,
            env_isolated: false,
            open_live_hud_after: false,
            target_dir: None,
        });
    }

    pub fn tab_menu_items(&self) -> Vec<TabMenuItem> {
        match self.tab {
            ActiveTab::Library | ActiveTab::Downloads | ActiveTab::LiveHud => Vec::new(),
            ActiveTab::Store => vec![
                TabMenuItem {
                    category: "SEARCH",
                    label: "Search Steam Catalog & Install",
                    description: "Search Steam Store API + ProtonDB & download standalone",
                    args: vec!["search".into()],
                    pause_after: false,
                },
                TabMenuItem {
                    category: "STORE HUB",
                    label: "Multi-Store Hub (Epic / GOG / Amazon)",
                    description: "Browse owned Epic/GOG libraries, login & cross-store search",
                    args: vec!["store-hub".into()],
                    pause_after: false,
                },
                TabMenuItem {
                    category: "FREEBIES",
                    label: "Epic Weekly Free Games",
                    description: "Check active & upcoming Epic Games Store free promotions",
                    args: vec!["epic".into(), "free".into()],
                    pause_after: true,
                },
                TabMenuItem {
                    category: "FREEBIES",
                    label: "GOG Giveaways & Free Catalog",
                    description: "List free GOG games & claimable giveaways",
                    args: vec!["gog".into(), "free".into()],
                    pause_after: true,
                },
                TabMenuItem {
                    category: "AUTH",
                    label: "Check All Store Auth Status",
                    description: "Verify Epic, GOG, Amazon & LuaTools session status",
                    args: vec!["auth".into(), "status".into()],
                    pause_after: true,
                },
            ],
            ActiveTab::Settings => vec![
                TabMenuItem {
                    category: "CONFIG",
                    label: "Global Settings (Persona, Wrappers, Libraries)",
                    description: "Configure default LAN persona, wrappers, paths & API keys",
                    args: vec!["config".into()],
                    pause_after: false,
                },
                TabMenuItem {
                    category: "RUNNER",
                    label: "List Installed Proton Runners",
                    description: "Inspect GE-Proton & Wine runners detected on host",
                    args: vec!["proton-list".into()],
                    pause_after: true,
                },
                TabMenuItem {
                    category: "RUNNER",
                    label: "Install Latest GE-Proton",
                    description: "Download & install latest GE-Proton compatibility runner",
                    args: vec!["proton-install".into(), "latest".into()],
                    pause_after: true,
                },
                TabMenuItem {
                    category: "TEMPLATES",
                    label: "Setup GBE Fork Templates",
                    description: "Install/update Goldberg Steam Emulator Linux & Windows libs",
                    args: vec!["setup-gbe".into()],
                    pause_after: true,
                },
                TabMenuItem {
                    category: "TEMPLATES",
                    label: "Setup Native Runtime / ScreamAPI",
                    description: "Install Epic ScreamAPI entitlement templates",
                    args: vec!["setup-screamapi".into()],
                    pause_after: true,
                },
            ],
            ActiveTab::System => vec![
                TabMenuItem {
                    category: "AUDIT",
                    label: "System Diagnostics (Doctor)",
                    description: "Audit 7-layer dependencies, runners, GBE & GPU health",
                    args: vec!["doctor".into()],
                    pause_after: true,
                },
                TabMenuItem {
                    category: "LOGS",
                    label: "Activity & Runtime Logs",
                    description: "Browse operational logs & runner error traces",
                    args: vec!["logs".into()],
                    pause_after: false,
                },
                TabMenuItem {
                    category: "LAN MESH",
                    label: "List Discovered LAN Peers",
                    description: "Show local companion hosts & P2P mesh peers",
                    args: vec!["peers".into(), "list".into()],
                    pause_after: true,
                },
                TabMenuItem {
                    category: "BRIDGE",
                    label: "Steam ACF Adoption & Asset Manager (Optional)",
                    description: "Optional Steam Client compatibility bridge",
                    args: vec!["unlock".into()],
                    pause_after: false,
                },
            ],
        }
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

        // Stale sequence must be ignored without clearing loading state
        assert!(!app.apply_games_loaded(1, Ok(vec![sample_game("OldTitle")])));
        assert!(app.loading);
        assert!(app.games.is_empty());

        // Matching sequence applies result and clears loading
        assert!(app.apply_games_loaded(2, Ok(vec![sample_game("FreshTitle")])));
        assert!(!app.loading);
        assert_eq!(app.games.len(), 1);
        assert_eq!(app.games[0].title, "FreshTitle");
        assert_eq!(app.status_msg, "1 titles loaded");
    }
}
