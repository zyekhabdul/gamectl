use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Borders, Clear, Gauge, List, ListItem, ListState, Paragraph, Tabs, Wrap,
};

use crate::app::{ActiveTab, App, LibraryFocus, Overlay};
use crate::data::truncate_middle;
use crate::downloads::{DownloadEngine, DownloadState};

const ACCENT: Color = Color::Rgb(189, 147, 249);
const CYAN: Color = Color::Rgb(139, 233, 253);
const GREEN: Color = Color::Rgb(80, 250, 123);
const AMBER: Color = Color::Rgb(241, 250, 140);
const RED: Color = Color::Rgb(255, 85, 85);
const DIM: Color = Color::Rgb(110, 118, 140);
const BORDER_DIM: Color = Color::Rgb(68, 71, 90);
const BG_SEL: Color = Color::Rgb(40, 42, 54);

pub fn render(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    if area.width < 60 || area.height < 16 {
        let warn = Paragraph::new("Terminal too small (min 60x16). Resize window to continue.")
            .style(Style::default().fg(AMBER))
            .wrap(Wrap { trim: true });
        frame.render_widget(warn, area);
        return;
    }

    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(10),
            Constraint::Length(2),
        ])
        .split(area);

    render_tab_bar(frame, app, root[0]);

    match app.tab {
        ActiveTab::Library => render_library(frame, app, root[1]),
        ActiveTab::Downloads => render_downloads(frame, app, root[1]),
        ActiveTab::LiveHud => render_live_hud(frame, app, root[1]),
        _ => render_tab_menu(frame, app, root[1]),
    }

    render_footer(frame, app, root[2]);

    match app.overlay {
        Overlay::WhichKey => render_which_key(frame, app, area),
        Overlay::Help => render_help_modal(frame, area),
        Overlay::None => {}
    }
}

fn render_tab_bar(frame: &mut Frame, app: &App, area: Rect) {
    let titles: Vec<Line> = ActiveTab::ALL
        .iter()
        .map(|t| {
            let style = if *t == app.tab {
                Style::default().fg(CYAN).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(DIM)
            };
            Line::from(Span::styled(t.title(), style))
        })
        .collect();

    let idx = ActiveTab::ALL
        .iter()
        .position(|t| *t == app.tab)
        .unwrap_or(0);

    let tabs = Tabs::new(titles)
        .select(idx)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(BORDER_DIM))
                .title(Span::styled(
                    " gamectl :: Sovereign Cockpit ",
                    Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                )),
        )
        .highlight_style(Style::default().fg(CYAN).add_modifier(Modifier::BOLD))
        .divider(" │ ");

    frame.render_widget(tabs, area);
}

fn render_library(frame: &mut Frame, app: &App, area: Rect) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(44), Constraint::Percentage(56)])
        .split(area);

    render_game_list(frame, app, cols[0]);

    let right = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(10), Constraint::Min(8)])
        .split(cols[1]);

    render_game_detail(frame, app, right[0]);
    render_game_actions(frame, app, right[1]);
}

fn pane_border(focused: bool) -> Style {
    if focused {
        Style::default().fg(CYAN)
    } else {
        Style::default().fg(BORDER_DIM)
    }
}

fn render_game_list(frame: &mut Frame, app: &App, area: Rect) {
    let focused = app.focus == LibraryFocus::GameList;
    let filtered = app.filtered_games();
    let store = app.active_store_filter();

    let title = if app.filter_active || !app.filter_query.is_empty() {
        format!(
            " Library [{store}] ({}) | Filter: {}_ ",
            filtered.len(),
            app.filter_query
        )
    } else {
        format!(
            " Library [{store}] ({}) | / Filter | t Store ",
            filtered.len()
        )
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(pane_border(focused))
        .title(Span::styled(
            title,
            Style::default().fg(if focused { CYAN } else { ACCENT }),
        ));

    if filtered.is_empty() {
        let empty_lines = if app.loading {
            vec![
                Line::from(""),
                Line::from(Span::styled(
                    "  Scanning installed games...",
                    Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
                )),
                Line::from(""),
                Line::from(Span::styled(
                    "  Inspecting local, Steam, GOG, Epic & Amazon libraries.",
                    Style::default().fg(DIM),
                )),
            ]
        } else {
            vec![
                Line::from(""),
                Line::from(Span::styled(
                    "  No games match this view.",
                    Style::default().fg(AMBER).add_modifier(Modifier::BOLD),
                )),
                Line::from(""),
                Line::from("  Quick ways to get started:"),
                Line::from(Span::styled(
                    "  • Press [2] -> Search Steam & install standalone",
                    Style::default().fg(CYAN),
                )),
                Line::from(Span::styled(
                    "  • Press [2] -> Store Hub (Epic / GOG / Freebies)",
                    Style::default().fg(CYAN),
                )),
                Line::from(Span::styled(
                    "  • Press [5] -> Global Settings to add library path",
                    Style::default().fg(CYAN),
                )),
                Line::from(Span::styled(
                    "  • Press [t] -> Cycle Store filter (ALL/STEAM/GOG)",
                    Style::default().fg(DIM),
                )),
            ]
        };
        let p = Paragraph::new(empty_lines)
            .block(block)
            .wrap(Wrap { trim: false });
        frame.render_widget(p, area);
        return;
    }

    let inner_w = area.width.saturating_sub(4) as usize;
    let items: Vec<ListItem> = filtered
        .iter()
        .map(|g| {
            let badge = if g.running_pid.is_some() {
                Span::styled(
                    "[RUN] ",
                    Style::default().fg(GREEN).add_modifier(Modifier::BOLD),
                )
            } else if g.status.contains("GBE") {
                Span::styled("[GBE] ", Style::default().fg(GREEN))
            } else if g.status.contains("VALVE") {
                Span::styled("[DRM] ", Style::default().fg(AMBER))
            } else {
                Span::styled("[STD] ", Style::default().fg(CYAN))
            };
            let store_tag = format!(" [{}]", g.store);
            let max_title = inner_w.saturating_sub(6 + store_tag.len());
            let t = truncate_middle(&g.title, max_title);
            ListItem::new(Line::from(vec![
                badge,
                Span::raw(t),
                Span::styled(store_tag, Style::default().fg(DIM)),
            ]))
        })
        .collect();

    let mut state = ListState::default();
    state.select(Some(app.selected_game));
    let list = List::new(items)
        .block(block)
        .highlight_style(Style::default().bg(BG_SEL).add_modifier(Modifier::BOLD))
        .highlight_symbol("▶ ");

    frame.render_stateful_widget(list, area, &mut state);
}

fn render_game_detail(frame: &mut Frame, app: &App, area: Rect) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(BORDER_DIM))
        .title(Span::styled(" Game Details ", Style::default().fg(ACCENT)));

    let Some(game) = app.current_game() else {
        let p = Paragraph::new("Select a game to inspect runtime status, saves, and actions.")
            .style(Style::default().fg(DIM))
            .block(block);
        frame.render_widget(p, area);
        return;
    };

    let val_w = area.width.saturating_sub(15) as usize;
    let status_line = if let Some(pid) = game.running_pid {
        Span::styled(
            format!("RUNNING (PID {pid})"),
            Style::default().fg(GREEN).add_modifier(Modifier::BOLD),
        )
    } else if game.status.contains("VALVE") {
        Span::styled(
            format!("{} — Press [i] to Inject GBE for offline play", game.status),
            Style::default().fg(AMBER),
        )
    } else {
        Span::styled(game.status.clone(), Style::default().fg(GREEN))
    };

    let platform = if game.is_windows {
        "Windows PE (Proton/Wine)"
    } else {
        "Native Linux"
    };
    let saves = if game.has_saves {
        format!("./saves ({} snapshots)", game.snapshot_count)
    } else {
        "Default OS (not isolated)".to_string()
    };

    let lines = vec![
        Line::from(vec![
            Span::styled("Title   : ", Style::default().fg(CYAN)),
            Span::styled(
                truncate_middle(&game.title, val_w),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!(" ({})", game.appid), Style::default().fg(DIM)),
        ]),
        Line::from(vec![
            Span::styled("Status  : ", Style::default().fg(CYAN)),
            status_line,
        ]),
        Line::from(vec![
            Span::styled("Platform: ", Style::default().fg(CYAN)),
            Span::raw(platform),
        ]),
        Line::from(vec![
            Span::styled("Saves   : ", Style::default().fg(CYAN)),
            Span::raw(saves),
        ]),
        Line::from(vec![
            Span::styled("Binary  : ", Style::default().fg(CYAN)),
            Span::raw(truncate_middle(&game.bin, val_w)),
        ]),
        Line::from(vec![
            Span::styled("Path    : ", Style::default().fg(CYAN)),
            Span::styled(truncate_middle(&game.dir, val_w), Style::default().fg(DIM)),
        ]),
    ];

    let p = Paragraph::new(lines).block(block);
    frame.render_widget(p, area);
}

fn render_game_actions(frame: &mut Frame, app: &App, area: Rect) {
    let focused = app.focus == LibraryFocus::Actions;
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(pane_border(focused))
        .title(Span::styled(
            " Quick Actions (Tab: Focus │ Space: Which-Key) ",
            Style::default().fg(if focused { CYAN } else { ACCENT }),
        ));

    let actions = app.current_actions();
    let inner_w = area.width.saturating_sub(4) as usize;

    let items: Vec<ListItem> = actions
        .iter()
        .map(|a| {
            let prefix = format!("[{}] [{:<11}] ", a.key, a.category);
            let rem = inner_w.saturating_sub(prefix.len() + a.label.len() + 3);
            let desc = if rem > 10 {
                format!(" — {}", truncate_middle(a.description, rem))
            } else {
                String::new()
            };
            ListItem::new(Line::from(vec![
                Span::styled(
                    format!("[{}] ", a.key),
                    Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
                ),
                Span::styled(format!("{:<12} ", a.category), Style::default().fg(ACCENT)),
                Span::styled(a.label, Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(desc, Style::default().fg(DIM)),
            ]))
        })
        .collect();

    let mut state = ListState::default();
    state.select(Some(app.selected_action));
    let list = List::new(items)
        .block(block)
        .highlight_style(Style::default().bg(BG_SEL).add_modifier(Modifier::BOLD))
        .highlight_symbol("▶ ");

    frame.render_stateful_widget(list, area, &mut state);
}

fn render_tab_menu(frame: &mut Frame, app: &App, area: Rect) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(52), Constraint::Percentage(48)])
        .split(area);

    let items = app.tab_menu_items();
    let list_items: Vec<ListItem> = items
        .iter()
        .map(|item| {
            ListItem::new(Line::from(vec![
                Span::styled(
                    format!("[{:<9}] ", item.category),
                    Style::default().fg(ACCENT),
                ),
                Span::styled(item.label, Style::default().add_modifier(Modifier::BOLD)),
            ]))
        })
        .collect();

    let mut state = ListState::default();
    state.select(Some(app.selected_tab_item));

    let left_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(CYAN))
        .title(Span::styled(
            format!(" {} ", app.tab.title()),
            Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
        ));

    let list = List::new(list_items)
        .block(left_block)
        .highlight_style(Style::default().bg(BG_SEL).add_modifier(Modifier::BOLD))
        .highlight_symbol("▶ ");
    frame.render_stateful_widget(list, cols[0], &mut state);

    let selected = items.get(app.selected_tab_item);
    let gbe_span = if app.system.gbe_ready {
        Span::styled("READY", Style::default().fg(GREEN))
    } else {
        Span::styled(
            "PARTIAL / MISSING (Run Setup GBE)",
            Style::default().fg(AMBER),
        )
    };

    let mut detail_lines = vec![
        Line::from(Span::styled(
            selected.map(|s| s.label).unwrap_or("Overview"),
            Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(selected.map(|s| s.description).unwrap_or("")),
        Line::from(""),
        Line::from(Span::styled(
            "── Host Runtime Status ──────────────────────",
            Style::default().fg(BORDER_DIM),
        )),
        Line::from(vec![
            Span::styled("Host OS : ", Style::default().fg(CYAN)),
            Span::raw(&app.system.os_name),
        ]),
        Line::from(vec![
            Span::styled("Display : ", Style::default().fg(CYAN)),
            Span::raw(&app.system.display),
        ]),
        Line::from(vec![
            Span::styled("GBE Fork: ", Style::default().fg(CYAN)),
            gbe_span,
        ]),
        Line::from(vec![
            Span::styled("Active  : ", Style::default().fg(CYAN)),
            Span::raw(&app.system.active_summary),
        ]),
    ];

    if let Some(s) = selected {
        detail_lines.push(Line::from(""));
        detail_lines.push(Line::from(vec![
            Span::styled("CLI Eq  : ", Style::default().fg(DIM)),
            Span::styled(
                format!("gamectl {}", s.args.join(" ")),
                Style::default().fg(DIM),
            ),
        ]));
    }

    let right_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(BORDER_DIM))
        .title(Span::styled(
            " Details & Runtime ",
            Style::default().fg(ACCENT),
        ));
    let p = Paragraph::new(detail_lines)
        .block(right_block)
        .wrap(Wrap { trim: false });
    frame.render_widget(p, cols[1]);
}

fn download_state_color(state: DownloadState) -> Color {
    match state {
        DownloadState::Running => GREEN,
        DownloadState::Starting => CYAN,
        DownloadState::Paused => ACCENT,
        DownloadState::Stalled | DownloadState::UpdatePending => AMBER,
        DownloadState::Completed => GREEN,
        DownloadState::Failed => RED,
        DownloadState::OfflineQueue => DIM,
    }
}

fn render_downloads(frame: &mut Frame, app: &App, area: Rect) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(44), Constraint::Percentage(56)])
        .split(area);

    let list_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(CYAN))
        .title(Span::styled(
            format!(
                " 3 Downloads ({}) │ p Pause │ x Cancel ",
                app.downloads.len()
            ),
            Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
        ));

    if app.downloads.is_empty() {
        let empty = vec![
            Line::from(""),
            Line::from(Span::styled(
                "  No active or queued downloads.",
                Style::default().fg(AMBER).add_modifier(Modifier::BOLD),
            )),
            Line::from(""),
            Line::from("  Live monitoring sources:"),
            Line::from(Span::styled(
                "  • Standalone CDN: $XDG_RUNTIME_DIR/depot_dl_* & staging/*",
                Style::default().fg(CYAN),
            )),
            Line::from(Span::styled(
                "  • Steam ACF: appmanifest_*.acf (StateFlags / BytesDownloaded)",
                Style::default().fg(CYAN),
            )),
            Line::from(""),
            Line::from(Span::styled(
                "  Press [2] Store to search & install a game natively.",
                Style::default().fg(DIM),
            )),
        ];
        frame.render_widget(
            Paragraph::new(empty)
                .block(list_block)
                .wrap(Wrap { trim: false }),
            cols[0],
        );
    } else {
        let inner_w = cols[0].width.saturating_sub(4) as usize;
        let items: Vec<ListItem> = app
            .downloads
            .iter()
            .map(|t| {
                let st_color = download_state_color(t.state);
                let pct_tag = format!(" {:>3}% ", t.percent);
                let eng_tag = format!(" [{}]", t.engine.label());
                let badge = t.state.short_badge();
                let max_title =
                    inner_w.saturating_sub(badge.len() + pct_tag.len() + eng_tag.len() + 2);
                ListItem::new(Line::from(vec![
                    Span::styled(
                        format!("{badge} "),
                        Style::default().fg(st_color).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(pct_tag, Style::default().fg(CYAN)),
                    Span::raw(truncate_middle(&t.title, max_title)),
                    Span::styled(eng_tag, Style::default().fg(DIM)),
                ]))
            })
            .collect();

        let mut state = ListState::default();
        state.select(Some(app.selected_download));
        let list = List::new(items)
            .block(list_block)
            .highlight_style(Style::default().bg(BG_SEL).add_modifier(Modifier::BOLD))
            .highlight_symbol("▶ ");
        frame.render_stateful_widget(list, cols[0], &mut state);
    }

    let right = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(7),
            Constraint::Length(3),
            Constraint::Min(6),
        ])
        .split(cols[1]);

    let detail_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(BORDER_DIM))
        .title(Span::styled(
            " Download Details ",
            Style::default().fg(ACCENT),
        ));

    let Some(task) = app.current_download() else {
        frame.render_widget(
            Paragraph::new("Select a download task to inspect progress, Gauge, and log tail.")
                .style(Style::default().fg(DIM))
                .block(detail_block),
            right[0],
        );
        let idle_gauge = Gauge::default()
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(BORDER_DIM))
                    .title(Span::styled(" Progress ", Style::default().fg(ACCENT))),
            )
            .gauge_style(Style::default().fg(DIM))
            .percent(0)
            .label("0% (Idle)");
        frame.render_widget(idle_gauge, right[1]);
        frame.render_widget(
            Paragraph::new("No download log output yet.")
                .style(Style::default().fg(DIM))
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(BORDER_DIM))
                        .title(Span::styled(
                            " Download Log Tail (last 10) ",
                            Style::default().fg(ACCENT),
                        )),
                ),
            right[2],
        );
        return;
    };

    let val_w = right[0].width.saturating_sub(14) as usize;
    let st_color = download_state_color(task.state);
    let pid_text = task
        .pid
        .map(|p| format!("PID {p}"))
        .unwrap_or_else(|| "Steam ACF".to_string());
    let detail_lines = vec![
        Line::from(vec![
            Span::styled("Title  : ", Style::default().fg(CYAN)),
            Span::styled(
                truncate_middle(&task.title, val_w),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!(" ({})", task.appid), Style::default().fg(DIM)),
        ]),
        Line::from(vec![
            Span::styled("Status : ", Style::default().fg(CYAN)),
            Span::styled(
                task.state.label(),
                Style::default().fg(st_color).add_modifier(Modifier::BOLD),
            ),
            Span::raw(format!("  [{}] ({pid_text})", task.engine.label())),
        ]),
        Line::from(vec![
            Span::styled("Transfer: ", Style::default().fg(CYAN)),
            Span::raw(&task.bytes_info),
        ]),
        Line::from(vec![
            Span::styled("Target : ", Style::default().fg(CYAN)),
            Span::styled(
                truncate_middle(&task.target_dir, val_w),
                Style::default().fg(DIM),
            ),
        ]),
        Line::from(vec![
            Span::styled("Controls: ", Style::default().fg(ACCENT)),
            Span::raw(if task.engine == DownloadEngine::Standalone {
                "[p] Pause/Resume (SIGSTOP/CONT)  [x] Cancel & Clean staging"
            } else {
                "Steam ACF telemetry only (read-only)"
            }),
        ]),
    ];
    frame.render_widget(Paragraph::new(detail_lines).block(detail_block), right[0]);

    let gauge = Gauge::default()
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(st_color))
                .title(Span::styled(
                    format!(" Live Progress ({}) ", task.state.label()),
                    Style::default().fg(st_color).add_modifier(Modifier::BOLD),
                )),
        )
        .gauge_style(
            Style::default()
                .fg(st_color)
                .bg(BG_SEL)
                .add_modifier(Modifier::BOLD),
        )
        .percent(task.percent)
        .label(format!(
            "{}%  {}  [{}]",
            task.percent,
            task.bytes_info,
            task.state.label()
        ));
    frame.render_widget(gauge, right[1]);

    let log_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(BORDER_DIM))
        .title(Span::styled(
            format!(" Download Log Tail (last {}) ", task.log_tail.len()),
            Style::default().fg(ACCENT),
        ));
    let log_w = right[2].width.saturating_sub(2) as usize;
    let log_lines: Vec<Line> = if task.log_tail.is_empty() {
        vec![Line::from(Span::styled(
            task.log_path
                .as_ref()
                .map(|p| format!("Waiting for output in {}", p.display()))
                .unwrap_or_else(|| "Steam ACF task has no standalone download.log.".to_string()),
            Style::default().fg(DIM),
        ))]
    } else {
        task.log_tail
            .iter()
            .map(|l| Line::from(truncate_middle(l, log_w)))
            .collect()
    };
    frame.render_widget(Paragraph::new(log_lines).block(log_block), right[2]);
}

fn render_live_hud(frame: &mut Frame, app: &mut App, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(6), Constraint::Min(6)])
        .split(area);

    let status_area = chunks[0];
    let log_area = chunks[1];
    app.log_viewport_rows = log_area.height.saturating_sub(2).max(1) as usize;
    if app.follow_log {
        app.snap_log_to_bottom();
    } else {
        let max_top = app.log_lines.len().saturating_sub(app.log_viewport_rows);
        if app.log_scroll > max_top {
            app.log_scroll = max_top;
        }
    }

    let header_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(CYAN))
        .title(Span::styled(
            " Live Process Controller ",
            Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
        ));

    let proc_count = app.active_processes.len();
    let val_w = status_area.width.saturating_sub(18) as usize;
    let status_lines = if let Some(p) = app.current_process() {
        let (badge, badge_color) = if p.paused {
            ("[PAUSED]", AMBER)
        } else {
            ("[RUNNING]", GREEN)
        };
        let proc_idx = if proc_count > 1 {
            format!(
                " [{}/{}] ([ / ] switch)",
                app.selected_process + 1,
                proc_count
            )
        } else {
            String::new()
        };
        let rtype = if p.runtime_type.is_empty() {
            "Managed"
        } else {
            &p.runtime_type
        };
        vec![
            Line::from(vec![
                Span::styled("Target  : ", Style::default().fg(CYAN)),
                Span::styled(
                    truncate_middle(&p.title, val_w),
                    Style::default().add_modifier(Modifier::BOLD),
                ),
                Span::styled(proc_idx, Style::default().fg(DIM)),
            ]),
            Line::from(vec![
                Span::styled("Status  : ", Style::default().fg(CYAN)),
                Span::styled(
                    badge,
                    Style::default()
                        .fg(badge_color)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::raw(format!(
                    "  PID: {} ({rtype})  Sandbox: {}",
                    p.pid,
                    if p.sandboxed { "1" } else { "0" }
                )),
            ]),
            Line::from(vec![
                Span::styled("Log File: ", Style::default().fg(CYAN)),
                Span::styled(
                    truncate_middle(&p.log_file, val_w),
                    Style::default().fg(DIM),
                ),
            ]),
            Line::from(vec![
                Span::styled("Controls: ", Style::default().fg(ACCENT)),
                Span::raw(
                    "[p] Pause/Resume  [x] Stop  [K] ForceKill  [f] Follow  [t] Trainer  [e] scanmem",
                ),
            ]),
        ]
    } else if !app.watched_log_path.is_empty() {
        vec![
            Line::from(vec![
                Span::styled("Target  : ", Style::default().fg(CYAN)),
                Span::styled(
                    truncate_middle(&app.watched_title, val_w),
                    Style::default().add_modifier(Modifier::BOLD),
                ),
            ]),
            Line::from(vec![
                Span::styled("Status  : ", Style::default().fg(CYAN)),
                Span::styled(
                    "[EXITED]",
                    Style::default().fg(AMBER).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    " — Process finished; showing final log output below",
                    Style::default().fg(DIM),
                ),
            ]),
            Line::from(vec![
                Span::styled("Log File: ", Style::default().fg(CYAN)),
                Span::styled(
                    truncate_middle(&app.watched_log_path, val_w),
                    Style::default().fg(DIM),
                ),
            ]),
            Line::from(Span::styled(
                "Launch a game from [1] Library to start a new live session.",
                Style::default().fg(DIM),
            )),
        ]
    } else {
        vec![
            Line::from(Span::styled(
                "No active game process running.",
                Style::default().fg(AMBER).add_modifier(Modifier::BOLD),
            )),
            Line::from(""),
            Line::from(Span::styled(
                "Press [1] to open Library and press Enter on any game to launch & auto-tail logs here.",
                Style::default().fg(CYAN),
            )),
        ]
    };

    frame.render_widget(
        Paragraph::new(status_lines).block(header_block),
        status_area,
    );

    let follow_badge = if app.follow_log {
        Span::styled(
            " [FOLLOW: ON] ",
            Style::default().fg(GREEN).add_modifier(Modifier::BOLD),
        )
    } else {
        Span::styled(
            " [FOLLOW: PAUSED - press f] ",
            Style::default().fg(AMBER).add_modifier(Modifier::BOLD),
        )
    };

    let log_title = Line::from(vec![
        Span::styled(
            format!(" Live Auto-Tail Log ({} lines) ", app.log_lines.len()),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        follow_badge,
    ]);

    let log_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(if app.follow_log { GREEN } else { AMBER }))
        .title(log_title);

    if app.log_lines.is_empty() {
        let msg = if app.watched_log_path.is_empty() {
            "Waiting for an active game log..."
        } else {
            "Waiting for log output from process..."
        };
        let p = Paragraph::new(msg)
            .style(Style::default().fg(DIM))
            .block(log_block);
        frame.render_widget(p, log_area);
        return;
    }

    let inner_w = log_area.width.saturating_sub(2) as usize;
    let start = app.log_scroll.min(app.log_lines.len());
    let end = (start + app.log_viewport_rows).min(app.log_lines.len());
    let visible: Vec<Line> = app.log_lines[start..end]
        .iter()
        .map(|l| Line::from(truncate_middle(l, inner_w)))
        .collect();

    let p = Paragraph::new(visible).block(log_block);
    frame.render_widget(p, log_area);
}

fn render_footer(frame: &mut Frame, app: &App, area: Rect) {
    let gbe_badge = if app.system.gbe_ready {
        "GBE:OK"
    } else {
        "GBE:PARTIAL"
    };
    let active_color = if app.system.active_count > 0 {
        GREEN
    } else {
        DIM
    };

    let status_line = Line::from(vec![
        Span::styled(
            " ACTIVE: ",
            Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            &app.system.active_summary,
            Style::default().fg(active_color),
        ),
        Span::styled(format!(" │ {gbe_badge} │ "), Style::default().fg(DIM)),
        Span::styled(&app.status_msg, Style::default().fg(AMBER)),
    ]);

    let help_text = if app.filter_active {
        " Type to filter │ Backspace Delete │ Enter Apply │ Esc Clear Filter "
    } else if app.tab == ActiveTab::Library {
        " ↑↓/jk Move │ Enter Run/HUD │ Tab Pane │ / Filter │ t Store │ h LiveHUD │ Space Actions │ ? Help │ q Quit "
    } else if app.tab == ActiveTab::Downloads {
        " ↑↓/jk Select │ p Pause/Resume │ x Cancel & Clean │ r Refresh │ 1-6 Tab │ ? Help │ q Quit "
    } else if app.tab == ActiveTab::LiveHud {
        " ↑↓/PgUp/PgDn Scroll │ f Follow │ p Pause │ x Stop │ K Kill │ [ ] Switch │ 1-6 Tab │ ? Help │ q Quit "
    } else {
        " ↑↓/jk Move │ Enter Run │ 1-6 Switch Tab │ r Refresh │ ? Help │ q Quit "
    };

    let help_line = Line::from(Span::styled(
        truncate_middle(help_text, area.width as usize),
        Style::default().fg(CYAN),
    ));

    let p = Paragraph::new(vec![status_line, help_line]);
    frame.render_widget(p, area);
}

fn centered_rect(percent_x: u16, percent_y: u16, r: Rect) -> Rect {
    let vert = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vert[1])[1]
}

fn render_which_key(frame: &mut Frame, app: &App, area: Rect) {
    let popup = centered_rect(76, 70, area);
    frame.render_widget(Clear, popup);

    let title = app
        .current_game()
        .map(|g| format!(" Which-Key Actions :: {} (Press key or Esc) ", g.title))
        .unwrap_or_else(|| " Which-Key Actions (Esc to close) ".to_string());

    let actions = app.current_actions();
    let mut lines = vec![Line::from("")];
    for a in actions {
        lines.push(Line::from(vec![
            Span::styled(
                format!("  [{}] ", a.key),
                Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!("{:<12} ", a.category), Style::default().fg(ACCENT)),
            Span::styled(
                format!("{:<24} ", a.label),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::styled(a.description, Style::default().fg(DIM)),
        ]));
    }

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(ACCENT))
        .title(Span::styled(
            title,
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ));
    let p = Paragraph::new(lines)
        .block(block)
        .wrap(Wrap { trim: false });
    frame.render_widget(p, popup);
}

fn render_help_modal(frame: &mut Frame, area: Rect) {
    let popup = centered_rect(74, 72, area);
    frame.render_widget(Clear, popup);

    let lines = vec![
        Line::from(Span::styled(
            "  GLOBAL NAVIGATION",
            Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
        )),
        Line::from(
            "  1 - 6          Switch top tabs (Library, Store, Downloads, Live HUD, Settings, System)",
        ),
        Line::from(
            "  Tab 3 (DL)     p Pause/Resume standalone download │ x Cancel & clean staging",
        ),
        Line::from("  h              Jump directly to Live Process HUD & auto-tailing log"),
        Line::from("  Tab            Toggle focus between Game List and Quick Actions"),
        Line::from("  r              Refresh installed games and active PIDs"),
        Line::from("  ? / Esc        Toggle or close this help window"),
        Line::from("  q              Quit gamectl-tui"),
        Line::from(""),
        Line::from(Span::styled(
            "  LIBRARY & DISCOVERABILITY",
            Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
        )),
        Line::from("  /              Live filter games by title or AppID"),
        Line::from(
            "  s              Cycle store filter (ALL / STEAM / GOG / EPIC / AMAZON / STANDALONE)",
        ),
        Line::from(
            "  Enter          Launch selected game (or manage if running) / run selected action",
        ),
        Line::from(
            "  Space / a      Open Which-Key popup with all per-game actions & descriptions",
        ),
        Line::from(""),
        Line::from(Span::styled(
            "  DIRECT GAME HOTKEYS (Press directly or via Space)",
            Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
        )),
        Line::from("  [i] Inject GBE Fork (offline play)   [w] Wrappers (GameMode/MangoHud/FSR)"),
        Line::from("  [s] Save Backup & Sync               [p] Wine Prefix Manager (Windows)"),
        Line::from("  [x] Community Fixes & OnlineFix      [u] Unpack SteamStub DRM"),
        Line::from("  [n] LAN Persona & P2P Share          [d] Desktop Entry  [b] ProtonDB"),
    ];

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(CYAN))
        .title(Span::styled(
            " gamectl-tui :: Feature & Shortcut Guide (Esc or ? to close) ",
            Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
        ));
    let p = Paragraph::new(lines)
        .block(block)
        .wrap(Wrap { trim: false });
    frame.render_widget(p, popup);
}
