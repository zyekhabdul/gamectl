mod app;
mod data;
mod downloads;
mod store;
mod system;
mod ui;
mod ui_tabs;

use std::io::{self, Write};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{
    Arc,
    mpsc::{self, RecvTimeoutError},
};
use std::thread;
use std::time::{Duration, Instant};

use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers, MouseButton, MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

use app::{ActiveTab, App, AppEvent, InlinePrompt, LibraryFocus, Overlay, PendingCli};

struct InputReader {
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl InputReader {
    fn start(tx: mpsc::Sender<AppEvent>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let handle = thread::spawn(move || {
            while !stop_flag.load(Ordering::Acquire) {
                match event::poll(Duration::from_millis(25)) {
                    Ok(true) => match event::read() {
                        Ok(ev) => {
                            if tx.send(AppEvent::Input(ev)).is_err() {
                                break;
                            }
                        }
                        Err(_) => break,
                    },
                    Ok(false) => {}
                    Err(_) => break,
                }
            }
        });
        Self {
            stop,
            handle: Some(handle),
        }
    }

    /// Stop the stdin reader before handing the TTY to an external subprocess.
    fn stop_and_join(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for InputReader {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

fn dispatch_event(app: &mut App, ev: AppEvent) -> bool {
    match ev {
        AppEvent::Input(Event::Key(key)) if key.kind == KeyEventKind::Press => {
            handle_key(app, key);
            true
        }
        AppEvent::Input(Event::Mouse(mouse)) => match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                app.handle_mouse_click(mouse.column, mouse.row)
            }
            MouseEventKind::ScrollUp => {
                app.handle_mouse_scroll(true);
                true
            }
            MouseEventKind::ScrollDown => {
                app.handle_mouse_scroll(false);
                true
            }
            _ => false,
        },
        AppEvent::Input(Event::Resize(_, _)) => true,
        AppEvent::Input(_) => false,
        AppEvent::GamesLoaded { seq, result } => app.apply_games_loaded(seq, result),
        AppEvent::StoreLoaded {
            seq,
            subview,
            result,
        } => app.apply_store_loaded(seq, subview, result),
        AppEvent::DoctorLoaded { seq, lines } => app.apply_doctor_loaded(seq, lines),
    }
}

fn parse_initial_tab() -> Option<ActiveTab> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let val = if let Some(rest) = arg.strip_prefix("--tab=") {
            Some(rest.to_string())
        } else if arg == "--tab" {
            args.next()
        } else {
            None
        };
        if let Some(tab_name) = val {
            return match tab_name.to_ascii_lowercase().as_str() {
                "library" | "lib" | "1" => Some(ActiveTab::Library),
                "store" | "2" => Some(ActiveTab::Store),
                "downloads" | "dl" | "3" => Some(ActiveTab::Downloads),
                "hud" | "live" | "live-hud" | "4" => Some(ActiveTab::LiveHud),
                "settings" | "config" | "5" => Some(ActiveTab::Settings),
                "system" | "sys" | "6" => Some(ActiveTab::System),
                _ => None,
            };
        }
    }
    None
}

fn main() -> io::Result<()> {
    let (tx, rx) = mpsc::channel::<AppEvent>();
    let mut app = App::new(tx.clone());
    if let Some(tab) = parse_initial_tab() {
        if tab == ActiveTab::LiveHud {
            app.open_live_hud_for_pid(None);
        } else {
            app.switch_tab(tab);
        }
    }

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let res = run_loop(&mut terminal, &mut app, tx, rx);

    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        DisableMouseCapture,
        LeaveAlternateScreen
    )?;
    terminal.show_cursor()?;

    res
}

fn run_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut App,
    tx: mpsc::Sender<AppEvent>,
    rx: mpsc::Receiver<AppEvent>,
) -> io::Result<()> {
    const TICK_INTERVAL: Duration = Duration::from_millis(250);
    let mut input = InputReader::start(tx.clone());
    let mut next_tick = Instant::now() + TICK_INTERVAL;
    let mut dirty = true;

    while !app.should_quit {
        if dirty {
            terminal.draw(|f| ui::render(f, app))?;
            dirty = false;
        }

        if let Some(cmd) = app.pending_cli.take() {
            let open_hud = cmd.open_live_hud_after;
            let target_dir = cmd.target_dir.clone();
            input.stop_and_join();
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    AppEvent::GamesLoaded { seq, result } => {
                        let _ = app.apply_games_loaded(seq, result);
                    }
                    AppEvent::StoreLoaded {
                        seq,
                        subview,
                        result,
                    } => {
                        let _ = app.apply_store_loaded(seq, subview, result);
                    }
                    AppEvent::DoctorLoaded { seq, lines } => {
                        let _ = app.apply_doctor_loaded(seq, lines);
                    }
                    AppEvent::Input(_) => {}
                }
            }
            let ok = run_external_cli(terminal, app, cmd)?;
            app.refresh();
            if ok && open_hud {
                if let Some(dir) = target_dir {
                    app.open_live_hud_for_dir(&dir);
                } else {
                    app.open_live_hud_for_pid(None);
                }
            }
            input = InputReader::start(tx.clone());
            next_tick = Instant::now() + TICK_INTERVAL;
            dirty = true;
            continue;
        }

        let timeout = next_tick.saturating_duration_since(Instant::now());
        match rx.recv_timeout(timeout) {
            Ok(ev) => {
                dirty |= dispatch_event(app, ev);
                while !app.should_quit
                    && let Ok(more) = rx.try_recv()
                {
                    dirty |= dispatch_event(app, more);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }

        if app.should_quit {
            break;
        }

        if Instant::now() >= next_tick {
            app.tick_live_hud();
            if app.tab == ActiveTab::Downloads {
                app.tick_downloads();
            }
            if app.tab == ActiveTab::System {
                app.tick_system_logs();
            }
            next_tick = Instant::now() + TICK_INTERVAL;
            dirty = true;
        }
    }
    Ok(())
}

fn run_external_cli(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut App,
    cmd: PendingCli,
) -> io::Result<bool> {
    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        DisableMouseCapture,
        LeaveAlternateScreen
    )?;
    terminal.show_cursor()?;

    println!("=== gamectl :: {} ===", cmd.title);
    let mut command = Command::new(&app.gamectl_bin);
    command.args(&cmd.args);
    if cmd.env_isolated {
        command.env("GAMECTL_ENGINE_ISOLATED", "1");
    }
    let status = command.status();
    let ok = match status {
        Ok(s) => {
            app.status_msg = format!("{} -> exit {}", cmd.title, s.code().unwrap_or(-1));
            s.success()
        }
        Err(e) => {
            eprintln!("[ERROR] Failed to run {}: {e}", app.gamectl_bin.display());
            app.status_msg = format!("Failed: {e}");
            false
        }
    };

    if cmd.pause_after || !ok {
        print!("\nPress Enter to return to gamectl-tui...");
        let _ = io::stdout().flush();
        let mut buf = String::new();
        let _ = io::stdin().read_line(&mut buf);
    }

    enable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        EnterAlternateScreen,
        EnableMouseCapture
    )?;
    terminal.clear()?;
    app.reload_settings();
    Ok(ok)
}

fn handle_key(app: &mut App, key: KeyEvent) {
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        app.should_quit = true;
        return;
    }

    if app.overlay != Overlay::None {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                app.overlay = Overlay::None;
                return;
            }
            KeyCode::Char('?') if app.overlay == Overlay::Help => {
                app.overlay = Overlay::None;
                return;
            }
            KeyCode::Char(c) if app.overlay == Overlay::WhichKey => {
                let actions = app.current_actions();
                if let Some(found) = actions.iter().find(|a| a.key == c) {
                    let kind = found.cli_action.clone();
                    app.overlay = Overlay::None;
                    app.trigger_game_action(&kind);
                }
                return;
            }
            _ => return,
        }
    }

    if app.prompt != InlinePrompt::None {
        match key.code {
            KeyCode::Esc => {
                app.prompt = InlinePrompt::None;
                app.prompt_buf.clear();
            }
            KeyCode::Enter => app.commit_inline_prompt(),
            KeyCode::Backspace => {
                app.prompt_buf.pop();
            }
            KeyCode::Char(c) => {
                app.prompt_buf.push(c);
            }
            _ => {}
        }
        return;
    }

    if app.filter_active {
        match key.code {
            KeyCode::Esc => {
                app.filter_query.clear();
                app.filter_active = false;
                app.clamp_selection();
            }
            KeyCode::Enter => {
                app.filter_active = false;
            }
            KeyCode::Backspace => {
                app.filter_query.pop();
                app.selected_game = 0;
                app.clamp_selection();
            }
            KeyCode::Char(c) => {
                app.filter_query.push(c);
                app.selected_game = 0;
                app.clamp_selection();
            }
            _ => {}
        }
        return;
    }

    match key.code {
        KeyCode::Char('q') => app.should_quit = true,
        KeyCode::Char('?') => app.overlay = Overlay::Help,
        KeyCode::Char('r') => match app.tab {
            ActiveTab::Store => app.trigger_store_fetch(),
            ActiveTab::Settings => app.reload_settings(),
            ActiveTab::System => match app.system_subview {
                system::SystemSubView::Logs => app.tick_system_logs(),
                system::SystemSubView::Doctor => app.trigger_doctor_audit(),
            },
            _ => app.refresh(),
        },
        KeyCode::Char('1') => app.switch_tab(ActiveTab::Library),
        KeyCode::Char('2') => app.switch_tab(ActiveTab::Store),
        KeyCode::Char('3') => app.switch_tab(ActiveTab::Downloads),
        KeyCode::Char('4') | KeyCode::Char('h') => app.open_live_hud_for_pid(None),
        KeyCode::Char('5') => app.switch_tab(ActiveTab::Settings),
        KeyCode::Char('6') => app.switch_tab(ActiveTab::System),
        KeyCode::Right => app.switch_tab(app.tab.next()),
        KeyCode::Left => app.switch_tab(app.tab.prev()),
        KeyCode::Up | KeyCode::Char('k') => app.move_up(),
        KeyCode::Down | KeyCode::Char('j') => app.move_down(),
        KeyCode::PageUp => app.page_log(true),
        KeyCode::PageDown => app.page_log(false),
        KeyCode::Char('f') if app.tab == ActiveTab::System => {
            app.cycle_log_filter();
        }
        KeyCode::Char('G') if app.tab == ActiveTab::System => {
            app.sys_log_follow = !app.sys_log_follow;
            if app.sys_log_follow {
                app.snap_system_log_to_bottom();
            }
        }
        KeyCode::Char('f') | KeyCode::Char('G') if app.tab == ActiveTab::LiveHud => {
            app.follow_log = !app.follow_log;
            if app.follow_log {
                app.snap_log_to_bottom();
            }
        }
        KeyCode::Char('p') if app.tab == ActiveTab::Downloads => {
            app.toggle_pause_selected_download();
        }
        KeyCode::Char('x') if app.tab == ActiveTab::Downloads => {
            app.cancel_selected_download();
        }
        KeyCode::Char('p') if app.tab == ActiveTab::LiveHud => {
            app.toggle_pause_active_process();
        }
        KeyCode::Char('x') if app.tab == ActiveTab::LiveHud => {
            app.stop_active_process(false);
        }
        KeyCode::Char('K') if app.tab == ActiveTab::LiveHud => {
            app.stop_active_process(true);
        }
        KeyCode::Char(']') if app.tab == ActiveTab::LiveHud => {
            app.cycle_active_process(true);
        }
        KeyCode::Char('[') if app.tab == ActiveTab::LiveHud => {
            app.cycle_active_process(false);
        }
        KeyCode::Char('t') if app.tab == ActiveTab::LiveHud => {
            app.trigger_live_hud_tool(true);
        }
        KeyCode::Char('e') if app.tab == ActiveTab::LiveHud => {
            app.trigger_live_hud_tool(false);
        }
        KeyCode::Tab => match app.tab {
            ActiveTab::Library => {
                app.focus = match app.focus {
                    LibraryFocus::GameList => LibraryFocus::Actions,
                    LibraryFocus::Actions => LibraryFocus::GameList,
                };
            }
            ActiveTab::Store => app.switch_store_subview(app.store_subview.next()),
            ActiveTab::System => app.toggle_system_subview(),
            _ => app.switch_tab(app.tab.next()),
        },
        KeyCode::Char('/') if app.tab == ActiveTab::Library => {
            app.filter_active = true;
        }
        KeyCode::Char('/') if app.tab == ActiveTab::Store => {
            let cur = app.store_query.clone();
            app.open_inline_prompt(InlinePrompt::StoreSearch, cur);
        }
        KeyCode::Char('i') if app.tab == ActiveTab::Store => {
            app.install_selected_store_item();
        }
        KeyCode::Char('a') if app.tab == ActiveTab::Settings => {
            app.open_inline_prompt(InlinePrompt::AddLibrary, String::new());
        }
        KeyCode::Char('d') if app.tab == ActiveTab::Settings => {
            app.delete_selected_library();
        }
        KeyCode::Char(' ') if app.tab == ActiveTab::Settings => {
            app.activate_selected_setting();
        }
        KeyCode::Char('t') if app.tab == ActiveTab::Library => {
            app.cycle_store_filter();
        }
        KeyCode::Char(' ') | KeyCode::Char('a') if app.tab == ActiveTab::Library => {
            app.overlay = Overlay::WhichKey;
        }
        KeyCode::Enter => match app.tab {
            ActiveTab::Library => match app.focus {
                LibraryFocus::GameList => {
                    let actions = app.current_actions();
                    if let Some(first) = actions.first() {
                        let kind = first.cli_action.clone();
                        app.trigger_game_action(&kind);
                    }
                }
                LibraryFocus::Actions => {
                    let actions = app.current_actions();
                    if let Some(sel) = actions.get(app.selected_action) {
                        let kind = sel.cli_action.clone();
                        app.trigger_game_action(&kind);
                    }
                }
            },
            ActiveTab::Store => app.install_selected_store_item(),
            ActiveTab::Settings => app.activate_selected_setting(),
            _ => {}
        },
        KeyCode::Char(c) if app.tab == ActiveTab::Library => {
            let actions = app.current_actions();
            if let Some(found) = actions.iter().find(|a| a.key == c) {
                let kind = found.cli_action.clone();
                app.trigger_game_action(&kind);
            }
        }
        _ => {}
    }
}
