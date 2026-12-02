mod app;
mod data;
mod ui;

use std::io::{self, Write};
use std::process::Command;
use std::time::Duration;

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

use app::{ActiveTab, App, LibraryFocus, Overlay, PendingCli};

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
    let mut app = App::new();
    if let Some(tab) = parse_initial_tab() {
        if tab == ActiveTab::LiveHud {
            app.open_live_hud_for_pid(None);
        } else {
            app.switch_tab(tab);
        }
    }

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let res = run_loop(&mut terminal, &mut app);

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;

    res
}

fn run_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut App,
) -> io::Result<()> {
    while !app.should_quit {
        app.poll_refresh();
        app.tick_live_hud();
        terminal.draw(|f| ui::render(f, app))?;

        if let Some(cmd) = app.pending_cli.take() {
            let open_hud = cmd.open_live_hud_after;
            let target_dir = cmd.target_dir.clone();
            let ok = run_external_cli(terminal, app, cmd)?;
            app.refresh();
            if ok && open_hud {
                if let Some(dir) = target_dir {
                    app.open_live_hud_for_dir(&dir);
                } else {
                    app.open_live_hud_for_pid(None);
                }
            }
            continue;
        }

        if event::poll(Duration::from_millis(250))?
            && let Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
        {
            handle_key(app, key);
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
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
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
    execute!(terminal.backend_mut(), EnterAlternateScreen)?;
    terminal.clear()?;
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
        KeyCode::Char('r') => app.refresh(),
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
        KeyCode::Char('f') | KeyCode::Char('G') if app.tab == ActiveTab::LiveHud => {
            app.follow_log = !app.follow_log;
            if app.follow_log {
                app.snap_log_to_bottom();
            }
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
        KeyCode::Tab => {
            if app.tab == ActiveTab::Library {
                app.focus = match app.focus {
                    LibraryFocus::GameList => LibraryFocus::Actions,
                    LibraryFocus::Actions => LibraryFocus::GameList,
                };
            } else {
                app.switch_tab(app.tab.next());
            }
        }
        KeyCode::Char('/') if app.tab == ActiveTab::Library => {
            app.filter_active = true;
        }
        KeyCode::Char('t') if app.tab == ActiveTab::Library => {
            app.cycle_store_filter();
        }
        KeyCode::Char(' ') | KeyCode::Char('a') if app.tab == ActiveTab::Library => {
            app.overlay = Overlay::WhichKey;
        }
        KeyCode::Enter => {
            if app.tab == ActiveTab::Library {
                match app.focus {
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
                }
            } else {
                app.trigger_selected_tab_item();
            }
        }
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
