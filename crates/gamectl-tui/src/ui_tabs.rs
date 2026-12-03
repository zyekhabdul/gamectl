use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Tabs, Wrap};

use crate::app::{ActiveTab, App};
use crate::data::truncate_middle;
use crate::store::StoreSubView;
use crate::system::{SettingsEntry, SystemSubView};
use crate::ui::{ACCENT, AMBER, BG_SEL, BORDER_DIM, CYAN, DIM, GREEN, RED};

pub fn render_store(frame: &mut Frame, app: &mut App, area: Rect) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(48), Constraint::Percentage(52)])
        .split(area);

    let left_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(6)])
        .split(cols[0]);
    app.ui_regions.left_list = left_chunks[1];
    app.ui_regions.right_pane = cols[1];

    let sub_titles: Vec<Line> = StoreSubView::ALL
        .iter()
        .map(|s| {
            let style = if *s == app.store_subview {
                Style::default().fg(CYAN).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(DIM)
            };
            Line::from(Span::styled(format!("[{}]", s.label()), style))
        })
        .collect();
    let sub_idx = StoreSubView::ALL
        .iter()
        .position(|s| *s == app.store_subview)
        .unwrap_or(0);
    let sub_tabs = Tabs::new(sub_titles)
        .select(sub_idx)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(CYAN))
                .title(Span::styled(
                    format!(
                        " 2 Store │ Query: {} ",
                        if app.store_query.is_empty() {
                            "<press / to search>"
                        } else {
                            &app.store_query
                        }
                    ),
                    Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
                )),
        )
        .highlight_style(Style::default().fg(CYAN).add_modifier(Modifier::BOLD))
        .divider("  ");
    frame.render_widget(sub_tabs, left_chunks[0]);

    let list_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(CYAN))
        .title(Span::styled(
            format!(
                " {} Results ({}) │ Tab View │ / Search │ i Install ",
                app.store_subview.label(),
                app.store_items.len()
            ),
            Style::default().fg(ACCENT),
        ));

    if app.store_loading {
        let p = Paragraph::new(vec![
            Line::from(""),
            Line::from(Span::styled(
                "  Querying stores in background...",
                Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
            )),
        ])
        .block(list_block);
        frame.render_widget(p, left_chunks[1]);
    } else if app.store_items.is_empty() {
        let mut msg = vec![Line::from("")];
        if let Some(ref err) = app.store_error {
            msg.push(Line::from(Span::styled(
                format!("  {err}"),
                Style::default().fg(AMBER),
            )));
        } else if app.store_subview == StoreSubView::Search {
            msg.push(Line::from(Span::styled(
                "  Press [/] to search Steam / GOG / Epic / Amazon.",
                Style::default().fg(CYAN),
            )));
            msg.push(Line::from(Span::styled(
                "  Press [Tab] to switch to [Freebies] or [Owned].",
                Style::default().fg(DIM),
            )));
        } else {
            msg.push(Line::from(Span::styled(
                "  No entries loaded. Press [r] to refresh or [Tab] to switch view.",
                Style::default().fg(AMBER),
            )));
        }
        frame.render_widget(
            Paragraph::new(msg)
                .block(list_block)
                .wrap(Wrap { trim: false }),
            left_chunks[1],
        );
    } else {
        let inner_w = left_chunks[1].width.saturating_sub(4) as usize;
        let items: Vec<ListItem> = app
            .store_items
            .iter()
            .map(|it| {
                let st_color = if it.status == "INSTALLED" {
                    GREEN
                } else if it.status == "ACTIVE" || it.status == "GIVEAWAY" {
                    AMBER
                } else {
                    CYAN
                };
                let status_badge = format!("[{}]", it.status);
                let type_badge = format!("[{}]", it.item_type);
                let store_badge = format!("[{}] ", it.store);
                let used = store_badge.len() + status_badge.len() + type_badge.len() + 3;
                let max_t = inner_w.saturating_sub(used);
                ListItem::new(Line::from(vec![
                    Span::styled(store_badge, Style::default().fg(ACCENT)),
                    Span::raw(truncate_middle(&it.title, max_t)),
                    Span::raw(" "),
                    Span::styled(type_badge, Style::default().fg(DIM)),
                    Span::raw(" "),
                    Span::styled(
                        status_badge,
                        Style::default().fg(st_color).add_modifier(Modifier::BOLD),
                    ),
                ]))
            })
            .collect();

        let mut state = ListState::default();
        state.select(Some(app.selected_store));
        let list = List::new(items)
            .block(list_block)
            .highlight_style(Style::default().bg(BG_SEL).add_modifier(Modifier::BOLD))
            .highlight_symbol("▶ ");
        frame.render_stateful_widget(list, left_chunks[1], &mut state);
    }

    let right_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(BORDER_DIM))
        .title(Span::styled(
            " Store Item Details ",
            Style::default().fg(ACCENT),
        ));

    let Some(item) = app.current_store_item() else {
        frame.render_widget(
            Paragraph::new("Select a catalog entry to view details and install natively.")
                .style(Style::default().fg(DIM))
                .block(right_block),
            cols[1],
        );
        return;
    };

    let val_w = cols[1].width.saturating_sub(14) as usize;
    let mut lines = vec![
        Line::from(vec![
            Span::styled("Title    : ", Style::default().fg(CYAN)),
            Span::styled(
                truncate_middle(&item.title, val_w),
                Style::default().add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(vec![
            Span::styled("Store    : ", Style::default().fg(CYAN)),
            Span::raw(format!("{} (ID: {})", item.store, item.item_id)),
        ]),
        Line::from(vec![
            Span::styled("Type     : ", Style::default().fg(CYAN)),
            Span::raw(format!("{}  Status: {}", item.item_type, item.status)),
        ]),
        Line::from(vec![
            Span::styled("Platforms: ", Style::default().fg(CYAN)),
            Span::raw(truncate_middle(&item.platforms, val_w)),
        ]),
    ];
    if !item.parent_appid.is_empty() {
        lines.push(Line::from(vec![
            Span::styled("Parent   : ", Style::default().fg(CYAN)),
            Span::raw(format!(
                "{} (DLC redirects to base game)",
                item.parent_appid
            )),
        ]));
    }
    if !item.url.is_empty() {
        lines.push(Line::from(vec![
            Span::styled("URL      : ", Style::default().fg(CYAN)),
            Span::styled(truncate_middle(&item.url, val_w), Style::default().fg(DIM)),
        ]));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled(
            "[i] / [Enter] ",
            Style::default().fg(GREEN).add_modifier(Modifier::BOLD),
        ),
        Span::raw("Install in background & monitor in [3] Downloads"),
    ]));
    lines.push(Line::from(vec![
        Span::styled("[Tab] ", Style::default().fg(ACCENT)),
        Span::raw("Switch [Search] / [Freebies] / [Owned]   [/] New Search"),
    ]));

    frame.render_widget(
        Paragraph::new(lines)
            .block(right_block)
            .wrap(Wrap { trim: false }),
        cols[1],
    );
}

pub fn render_settings(frame: &mut Frame, app: &mut App, area: Rect) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(54), Constraint::Percentage(46)])
        .split(area);
    app.ui_regions.left_list = cols[0];
    app.ui_regions.right_pane = cols[1];

    let entries = app.settings_entries();
    let list_items: Vec<ListItem> = entries
        .iter()
        .map(|entry| match entry {
            SettingsEntry::InstallGeProton => {
                let badge = if app.components.win_runner_ready {
                    Span::styled("[READY]", Style::default().fg(GREEN))
                } else {
                    Span::styled("[MISSING]", Style::default().fg(AMBER))
                };
                ListItem::new(Line::from(vec![
                    Span::styled("[SETUP]   ", Style::default().fg(ACCENT)),
                    Span::styled(
                        "Install GE-Proton Runner ",
                        Style::default().add_modifier(Modifier::BOLD),
                    ),
                    badge,
                ]))
            }
            SettingsEntry::SetupGbe => {
                let badge = if app.components.gbe_ready {
                    Span::styled("[READY]", Style::default().fg(GREEN))
                } else {
                    Span::styled("[PARTIAL]", Style::default().fg(AMBER))
                };
                ListItem::new(Line::from(vec![
                    Span::styled("[SETUP]   ", Style::default().fg(ACCENT)),
                    Span::styled(
                        "Setup GBE Fork Templates ",
                        Style::default().add_modifier(Modifier::BOLD),
                    ),
                    badge,
                ]))
            }
            SettingsEntry::SetupScreamApi => {
                let badge = if app.components.screamapi_ready {
                    Span::styled("[READY]", Style::default().fg(GREEN))
                } else {
                    Span::styled("[MISSING]", Style::default().fg(DIM))
                };
                ListItem::new(Line::from(vec![
                    Span::styled("[SETUP]   ", Style::default().fg(ACCENT)),
                    Span::styled(
                        "Setup ScreamAPI Templates ",
                        Style::default().add_modifier(Modifier::BOLD),
                    ),
                    badge,
                ]))
            }
            SettingsEntry::EditPersonaName => ListItem::new(Line::from(vec![
                Span::styled("[PERSONA] ", Style::default().fg(CYAN)),
                Span::raw("Account Name: "),
                Span::styled(
                    &app.persona.account_name,
                    Style::default().add_modifier(Modifier::BOLD),
                ),
            ])),
            SettingsEntry::EditPersonaSteamId => {
                let sid = if app.persona.account_steamid.is_empty() {
                    "Auto"
                } else {
                    &app.persona.account_steamid
                };
                ListItem::new(Line::from(vec![
                    Span::styled("[PERSONA] ", Style::default().fg(CYAN)),
                    Span::raw("SteamID64   : "),
                    Span::styled(sid, Style::default().add_modifier(Modifier::BOLD)),
                ]))
            }
            SettingsEntry::ToggleWrapper(key) => {
                let on = key.get(&app.wrappers);
                ListItem::new(Line::from(vec![
                    Span::styled("[WRAPPER] ", Style::default().fg(ACCENT)),
                    Span::styled(
                        if on { "[ON ] " } else { "[OFF] " },
                        Style::default()
                            .fg(if on { GREEN } else { DIM })
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::raw(key.label()),
                ]))
            }
            SettingsEntry::AddLibraryPath => ListItem::new(Line::from(vec![
                Span::styled("[LIBRARY] ", Style::default().fg(GREEN)),
                Span::styled(
                    "[+] Add Custom Library Path",
                    Style::default().add_modifier(Modifier::BOLD),
                ),
            ])),
            SettingsEntry::RemoveLibraryPath(idx) => {
                let p = app.libraries.get(*idx).map(String::as_str).unwrap_or("");
                ListItem::new(Line::from(vec![
                    Span::styled("[LIBRARY] ", Style::default().fg(RED)),
                    Span::raw(format!("[DEL] {}", truncate_middle(p, 38))),
                ]))
            }
        })
        .collect();

    let mut state = ListState::default();
    state.select(Some(app.selected_setting));
    let left_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(CYAN))
        .title(Span::styled(
            " 5 Settings │ Enter Toggle/Edit │ a Add Lib │ d Del Lib ",
            Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
        ));
    let list = List::new(list_items)
        .block(left_block)
        .highlight_style(Style::default().bg(BG_SEL).add_modifier(Modifier::BOLD))
        .highlight_symbol("▶ ");
    frame.render_stateful_widget(list, cols[0], &mut state);

    let mut right_lines = Vec::new();
    if !app.components.gbe_ready || !app.components.win_runner_ready {
        right_lines.push(Line::from(Span::styled(
            "ONBOARDING: Essential components missing!",
            Style::default().fg(AMBER).add_modifier(Modifier::BOLD),
        )));
        if !app.components.gbe_ready {
            right_lines.push(Line::from(Span::styled(
                "• GBE:PARTIAL — Select 'Setup GBE Fork Templates' + Enter",
                Style::default().fg(AMBER),
            )));
        }
        if !app.components.win_runner_ready {
            right_lines.push(Line::from(Span::styled(
                "• Win Runner: MISSING — Select 'Install GE-Proton Runner' + Enter",
                Style::default().fg(AMBER),
            )));
        }
        right_lines.push(Line::from(""));
    }

    right_lines.extend([
        Line::from(Span::styled(
            "Component Readiness",
            Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
        )),
        Line::from(format!("  Host OS    : {}", app.system.os_name)),
        Line::from(format!("  Display    : {}", app.system.display)),
        Line::from(vec![
            Span::raw("  GBE Fork   : "),
            Span::styled(
                if app.components.gbe_ready {
                    "READY"
                } else {
                    "PARTIAL"
                },
                Style::default().fg(if app.components.gbe_ready {
                    GREEN
                } else {
                    AMBER
                }),
            ),
        ]),
        Line::from(vec![
            Span::raw("  Win Runner : "),
            Span::styled(
                if app.components.win_runner_ready {
                    "READY"
                } else {
                    "MISSING"
                },
                Style::default().fg(if app.components.win_runner_ready {
                    GREEN
                } else {
                    AMBER
                }),
            ),
        ]),
        Line::from(vec![
            Span::raw("  ScreamAPI  : "),
            Span::styled(
                if app.components.screamapi_ready {
                    "READY"
                } else {
                    "NOT INSTALLED"
                },
                Style::default().fg(if app.components.screamapi_ready {
                    GREEN
                } else {
                    DIM
                }),
            ),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "Config Files (~/.config/gamectl/)",
            Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
        )),
        Line::from(format!("  • persona   : {}", app.persona.account_name)),
        Line::from("  • wrappers  : atomic instant toggle"),
        Line::from(format!(
            "  • libraries : {} custom paths",
            app.libraries.len()
        )),
        Line::from(""),
        Line::from(Span::styled(
            "Press [Enter] or [Space] on selected row to configure natively.",
            Style::default().fg(DIM),
        )),
    ]);

    let right_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(BORDER_DIM))
        .title(Span::styled(
            " Guided Setup & Readiness ",
            Style::default().fg(ACCENT),
        ));
    frame.render_widget(
        Paragraph::new(right_lines)
            .block(right_block)
            .wrap(Wrap { trim: false }),
        cols[1],
    );
}

pub fn render_system(frame: &mut Frame, app: &mut App, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(6)])
        .split(area);
    let header_area = chunks[0];
    let body_area = chunks[1];
    app.ui_regions.log_area = body_area;
    app.sys_log_viewport_rows = body_area.height.saturating_sub(2).max(1) as usize;

    let sub_label = app.system_subview.label();
    let header_line = Line::from(vec![
        Span::styled(" View: ", Style::default().fg(DIM)),
        Span::styled(
            if app.system_subview == SystemSubView::Logs {
                "[Logs]"
            } else {
                "Logs"
            },
            Style::default()
                .fg(if app.system_subview == SystemSubView::Logs {
                    CYAN
                } else {
                    DIM
                })
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        Span::styled(
            if app.system_subview == SystemSubView::Doctor {
                "[Doctor]"
            } else {
                "Doctor"
            },
            Style::default()
                .fg(if app.system_subview == SystemSubView::Doctor {
                    CYAN
                } else {
                    DIM
                })
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw("  │  "),
        Span::styled(
            format!("Filter: [{}]", app.sys_log_filter.label()),
            Style::default().fg(AMBER),
        ),
        Span::styled(
            format!(
                "  │  Tab: Switch Logs/Doctor │ f: Filter Level │ r: Refresh │ PgUp/PgDn Scroll ({})",
                sub_label
            ),
            Style::default().fg(DIM),
        ),
    ]);
    let header_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(CYAN))
        .title(Span::styled(
            format!(" 6 System :: {} ", sub_label),
            Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
        ));
    frame.render_widget(Paragraph::new(header_line).block(header_block), header_area);

    let inner_w = body_area.width.saturating_sub(2) as usize;
    match app.system_subview {
        SystemSubView::Logs => {
            let total = app.filtered_system_logs().len();
            if app.sys_log_follow {
                app.sys_log_scroll = total.saturating_sub(app.sys_log_viewport_rows);
            } else {
                let max_top = total.saturating_sub(app.sys_log_viewport_rows);
                if app.sys_log_scroll > max_top {
                    app.sys_log_scroll = max_top;
                }
            }
            let filtered = app.filtered_system_logs();
            let log_block = Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(if app.sys_log_follow { GREEN } else { AMBER }))
                .title(Span::styled(
                    format!(
                        " Activity Log [{}] ({} lines) │ Follow: {} ",
                        app.sys_log_filter.label(),
                        filtered.len(),
                        if app.sys_log_follow { "ON" } else { "OFF" }
                    ),
                    Style::default().fg(ACCENT),
                ));
            if filtered.is_empty() {
                frame.render_widget(
                    Paragraph::new("No matching log entries in $XDG_RUNTIME_DIR/gamectl.log.")
                        .style(Style::default().fg(DIM))
                        .block(log_block),
                    body_area,
                );
                return;
            }
            let start = app.sys_log_scroll.min(filtered.len());
            let end = (start + app.sys_log_viewport_rows).min(filtered.len());
            let visible: Vec<Line> = filtered[start..end]
                .iter()
                .map(|l| {
                    let color = if l.contains("[ERROR") {
                        RED
                    } else if l.contains("[WARN") {
                        AMBER
                    } else {
                        CYAN
                    };
                    Line::from(Span::styled(
                        truncate_middle(l, inner_w),
                        Style::default().fg(color),
                    ))
                })
                .collect();
            frame.render_widget(Paragraph::new(visible).block(log_block), body_area);
        }
        SystemSubView::Doctor => {
            let doc_block = Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(CYAN))
                .title(Span::styled(
                    format!(
                        " 7-Layer System Diagnostics (gamectl doctor) │ {} lines ",
                        app.doctor_lines.len()
                    ),
                    Style::default().fg(CYAN).add_modifier(Modifier::BOLD),
                ));
            if app.doctor_loading {
                frame.render_widget(
                    Paragraph::new("Running gamectl doctor diagnostics...")
                        .style(Style::default().fg(CYAN))
                        .block(doc_block),
                    body_area,
                );
                return;
            }
            if app.doctor_lines.is_empty() {
                frame.render_widget(
                    Paragraph::new("Press [r] to run gamectl doctor audit.")
                        .style(Style::default().fg(DIM))
                        .block(doc_block),
                    body_area,
                );
                return;
            }
            let start = app.doctor_scroll.min(app.doctor_lines.len());
            let end = (start + app.sys_log_viewport_rows).min(app.doctor_lines.len());
            let visible: Vec<Line> = app.doctor_lines[start..end]
                .iter()
                .map(|l| Line::from(truncate_middle(l, inner_w)))
                .collect();
            frame.render_widget(Paragraph::new(visible).block(doc_block), body_area);
        }
    }
    let _ = ActiveTab::System;
}
