//! Rendering for the agentmux TUI.

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Wrap};

use crate::backends::is_image_path;
use crate::sessions::{ContextMode, IdeKind, format_relative_age};
use super::activity::ActivityKind;
use super::app::{
    App, FieldId, ImportFocus, MsgKind, PickerTarget, RoleField, RunFocus, Tab,
};
use super::text::TextInput;

const ACCENT: Color = Color::Cyan;
const DIM: Color = Color::DarkGray;
const OK: Color = Color::Green;
const WARN: Color = Color::Yellow;
const ERR: Color = Color::Red;
const SELECT_BG: Color = Color::Indexed(238);
const LABEL_W: usize = 14;
const SPINNER: [&str; 8] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧"];

pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    let rows = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(4),
        Constraint::Length(1),
    ])
    .split(area);

    draw_header(frame, rows[0], app);
    draw_tabs(frame, rows[1], app);
    if app.diff_modal.is_some() {
        draw_diff_modal(frame, rows[2], app);
    } else if app.session_picker.is_some() {
        draw_session_picker(frame, rows[2], app);
    } else {
        match app.tab {
            Tab::Backends => draw_backends(frame, rows[2], app),
            Tab::Roles => {
                if app.role_draft.is_some() {
                    draw_role_editor(frame, rows[2], app);
                } else if app.template_picker.is_some() {
                    draw_template_picker(frame, rows[2], app);
                } else if app.import_modal.is_some() {
                    draw_import_modal(frame, rows[2], app);
                } else {
                    draw_roles(frame, rows[2], app);
                }
            }
            Tab::Run => draw_run(frame, rows[2], app),
            Tab::History => draw_history(frame, rows[2], app),
        }
    }
    draw_footer(frame, rows[3], app);
}

fn draw_header(frame: &mut Frame, area: Rect, app: &App) {
    if area.width == 0 {
        return;
    }
    let cols = Layout::horizontal([Constraint::Min(10), Constraint::Length(48)]).split(area);

    let title = Line::from(vec![
        Span::styled(
            " agentmux ",
            Style::default()
                .fg(Color::Black)
                .bg(ACCENT)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
        Span::styled(
            format!("v{}", env!("CARGO_PKG_VERSION")),
            Style::default().fg(ACCENT),
        ),
        Span::styled(
            "  external subagent orchestrator",
            Style::default().fg(DIM),
        ),
    ]);
    frame.render_widget(Paragraph::new(title), cols[0]);

    let cfg = app
        .cfg
        .loaded_from
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "no config file (defaults)".to_string());
    let cfg_line = Line::from(Span::styled(
        truncate_end(&cfg, cols[1].width as usize),
        Style::default().fg(DIM),
    ));
    frame.render_widget(Paragraph::new(cfg_line).alignment(Alignment::Right), cols[1]);
}

fn draw_tabs(frame: &mut Frame, area: Rect, app: &App) {
    if area.width == 0 {
        return;
    }
    let cols = Layout::horizontal([Constraint::Min(44), Constraint::Percentage(50)]).split(area);

    let mut spans = Vec::new();
    for (i, tab) in Tab::all().iter().enumerate() {
        let active = *tab == app.tab;
        let label = format!(" F{} {} ", i + 1, tab.title());
        let style = if active {
            Style::default()
                .fg(Color::Black)
                .bg(ACCENT)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(DIM)
        };
        spans.push(Span::styled(label, style));
        spans.push(Span::raw(" "));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), cols[0]);

    let width = cols[1].width as usize;
    let line = if let Some(active) = &app.active {
        let secs = active.started.elapsed().as_secs_f32();
        let text = format!(
            "{} running {} ({}) {:.1}s",
            SPINNER[app.tick % SPINNER.len()],
            active.label,
            active.backend,
            secs
        );
        Line::from(Span::styled(
            truncate_end(&text, width),
            Style::default().fg(WARN).add_modifier(Modifier::BOLD),
        ))
    } else if let Some(msg) = &app.status {
        let color = match msg.kind {
            MsgKind::Info => DIM,
            MsgKind::Ok => OK,
            MsgKind::Warn => WARN,
            MsgKind::Error => ERR,
        };
        Line::from(Span::styled(
            truncate_end(&msg.text, width),
            Style::default().fg(color),
        ))
    } else {
        Line::from(Span::styled("", Style::default()))
    };
    frame.render_widget(Paragraph::new(line).alignment(Alignment::Right), cols[1]);
}

fn draw_footer(frame: &mut Frame, area: Rect, app: &App) {
    if area.width == 0 {
        return;
    }
    let hints = if app.diff_modal.is_some() {
        "↑↓/PgUp/PgDn/wheel scroll · a/Enter Apply · x Discard · c copy path · o open folder · Esc close"
    } else if app.session_picker.is_some() {
        "Type to search · ↑↓ select · F2 IDE filter · F3/Ctrl+O Chat only/Full trace · Enter attach · Ctrl+R refresh · Tab preview · Esc close"
    } else {
        match app.tab {
            Tab::Backends => {
                "↑↓ select · r re-detect · Enter use backend · Ctrl+G attach IDE session · F1-F4 tabs · q quit"
            }
            Tab::Roles => {
                if app.role_draft.is_some() {
                    "Tab/↑↓ field · Ctrl+A select all · Ctrl+W/Bksp word · Ctrl+D clear · Ctrl+S save · Esc cancel"
                } else if app.template_picker.is_some() {
                    "↑↓ select · ←→ backend · a add now · Enter edit & save · Tab preview · Esc close"
                } else if app.import_modal.is_some() {
                    "Tab section · Enter scan/edit · ←→ backend · a import one · A import all · Esc close"
                } else if app.confirm_delete.is_some() {
                    "d confirm delete · Esc cancel"
                } else {
                    "n new · t templates · i import .md · e edit · d delete · Ctrl+G IDE session · q quit"
                }
            }
            Tab::Run => {
                if app.file_picker.is_some() {
                    "↑↓ select file/image · Enter/Tab insert · type to filter · Esc close"
                } else if app
                    .result
                    .as_ref()
                    .and_then(|r| r.worktree.as_ref())
                    .is_some()
                {
                    "Enter run · Shift+Enter/Ctrl+J newline · F6 diff (Apply/Discard) · Ctrl+Y copy path"
                } else if matches!(
                    app.run_focus,
                    RunFocus::Field(FieldId::Files | FieldId::Prompt)
                ) {
                    "Enter run · Shift+Enter/Ctrl+J newline · @ file · Alt+↑ last · Ctrl+G session · Ctrl+N new thread"
                } else {
                    "Tab/↑↓ field · Ctrl+G session · Ctrl+N new thread · Enter/Ctrl+R run · Ctrl+Q quit"
                }
            }
            Tab::History => {
                "↑↓ select · s continue session · w write file · Ctrl+G IDE session · Tab detail · q quit"
            }
        }
    };
    let line = Line::from(Span::styled(
        format!(" {}", truncate_end(hints, area.width as usize - 1)),
        Style::default().fg(DIM),
    ));
    frame.render_widget(Paragraph::new(line), area);
}

fn draw_diff_modal(frame: &mut Frame, area: Rect, app: &mut App) {
    let Some(modal) = app.diff_modal.as_mut() else {
        return;
    };

    let rows = Layout::vertical([Constraint::Length(4), Constraint::Min(6)]).split(area);
    let header_block = Block::default()
        .borders(Borders::ALL)
        .title(" Worktree Diff Review (isolated git worktree · main repo untouched) ")
        .border_style(Style::default().fg(ACCENT));
    let header_inner = header_block.inner(rows[0]);
    frame.render_widget(header_block, rows[0]);

    if header_inner.height >= 2 {
        let info_lines = vec![
            Line::from(vec![
                Span::styled(" Changes: ", Style::default().fg(DIM)),
                Span::styled(
                    format!("{} file(s) ", modal.diff.files_changed),
                    Style::default()
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("+{} ", modal.diff.insertions),
                    Style::default().fg(OK).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("-{} ", modal.diff.deletions),
                    Style::default().fg(ERR).add_modifier(Modifier::BOLD),
                ),
                Span::styled("  Repo: ", Style::default().fg(DIM)),
                Span::raw(modal.diff.repo_root.clone()),
            ]),
            Line::from(vec![
                Span::styled(" Actions: ", Style::default().fg(DIM)),
                Span::styled(
                    " [a / Enter] Apply patch ",
                    Style::default()
                        .fg(Color::Black)
                        .bg(OK)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::raw("  "),
                Span::styled(
                    " [x] Discard ",
                    Style::default()
                        .fg(Color::White)
                        .bg(ERR)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::raw("  "),
                Span::styled(
                    " [c] Copy path ",
                    Style::default()
                        .fg(Color::Black)
                        .bg(ACCENT)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::raw("  "),
                Span::styled(
                    " [o] Open folder ",
                    Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                ),
                Span::raw("  "),
                Span::styled(" [Esc] Close ", Style::default().fg(DIM)),
            ]),
        ];
        frame.render_widget(Paragraph::new(info_lines), header_inner);
    }

    let mut diff_lines: Vec<Line<'static>> = Vec::new();
    if !modal.diff.stat.is_empty() {
        for line in modal.diff.stat.lines() {
            diff_lines.push(Line::from(Span::styled(
                line.to_string(),
                Style::default().fg(DIM),
            )));
        }
        diff_lines.push(Line::from(""));
    }
    for line in modal.diff.diff.lines() {
        let style = if line.starts_with("diff --git") || line.starts_with("+++") || line.starts_with("---") {
            Style::default().fg(WARN).add_modifier(Modifier::BOLD)
        } else if line.starts_with("@@") {
            Style::default().fg(ACCENT)
        } else if line.starts_with('+') {
            Style::default().fg(OK)
        } else if line.starts_with('-') {
            Style::default().fg(ERR)
        } else {
            Style::default().fg(Color::White)
        };
        diff_lines.push(Line::from(Span::styled(line.to_string(), style)));
    }

    app.hits.diff_view = Some(rows[1]);
    let mut scroll = modal.scroll;
    render_scrollable(
        frame,
        rows[1],
        format!(" Unified Diff ({}) ", modal.diff.worktree_path),
        diff_lines,
        &mut scroll,
        true,
    );
    modal.scroll = scroll;
}

fn draw_session_picker(frame: &mut Frame, area: Rect, app: &mut App) {
    let Some(picker) = app.session_picker.as_mut() else {
        return;
    };

    let rows = Layout::vertical([Constraint::Length(4), Constraint::Min(6)]).split(area);

    // Top bar: IDE filter pills + live search input
    let filter_block = Block::default()
        .borders(Borders::ALL)
        .title(" Attach IDE Session Context (0 IDE credits · local parse & secret redaction) ")
        .border_style(Style::default().fg(ACCENT));
    let filter_inner = filter_block.inner(rows[0]);
    frame.render_widget(filter_block, rows[0]);

    let top_rows =
        Layout::vertical([Constraint::Length(1), Constraint::Length(1)]).split(filter_inner);

    let options: [(Option<IdeKind>, &str); 5] = [
        (None, " All "),
        (Some(IdeKind::Antigravity), " Antigravity "),
        (Some(IdeKind::Claude), " Claude Code "),
        (Some(IdeKind::Codex), " Codex "),
        (Some(IdeKind::Agentmux), " agentmux "),
    ];
    let mut filter_spans = vec![Span::styled(" Filter (F2 / Alt+←→): ", Style::default().fg(DIM))];
    for (opt, label) in options {
        let active = picker.filter == opt;
        let style = if active {
            Style::default()
                .fg(Color::Black)
                .bg(ACCENT)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(DIM)
        };
        filter_spans.push(Span::styled(label, style));
        filter_spans.push(Span::raw(" "));
    }
    filter_spans.push(Span::styled("  Mode (F3): ", Style::default().fg(DIM)));
    for mode in [ContextMode::ChatOnly, ContextMode::FullTrace] {
        let active = picker.mode == mode;
        let style = if active {
            Style::default()
                .fg(Color::Black)
                .bg(OK)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(DIM)
        };
        filter_spans.push(Span::styled(format!(" {} ", mode.label()), style));
        filter_spans.push(Span::raw(" "));
    }
    filter_spans.push(Span::styled(
        format!(" ({}/{})", picker.filtered.len(), picker.all_sessions.len()),
        Style::default().fg(DIM),
    ));
    frame.render_widget(Paragraph::new(Line::from(filter_spans)), top_rows[0]);

    // Live search bar
    render_text_row(
        frame,
        top_rows[1],
        " Search",
        &picker.search,
        !picker.preview_focus,
        Some("(filter by title, id, or cwd)"),
    );

    // Split: left session list, right clean context preview
    let cols = Layout::horizontal([Constraint::Percentage(48), Constraint::Percentage(52)])
        .split(rows[1]);

    let list_block = Block::default()
        .borders(Borders::ALL)
        .title(" Recent Sessions ")
        .border_style(border_style(!picker.preview_focus));
    let list_inner = list_block.inner(cols[0]);
    frame.render_widget(list_block, cols[0]);
    let preview_rect = cols[1];

    if list_inner.width > 0 && list_inner.height > 0 {
        let visible = list_inner.height as usize;
        picker.ensure_list_visible(visible);
        let width = list_inner.width as usize;

        let list_lines: Vec<Line> = if picker.filtered.is_empty() {
            vec![Line::from(Span::styled(
                " No local IDE sessions found. Press r to refresh or ←/→ to change filter.",
                Style::default().fg(DIM),
            ))]
        } else {
            picker
                .filtered
                .iter()
                .enumerate()
                .skip(picker.list_scroll)
                .take(visible)
                .filter_map(|(row_i, &sess_idx)| {
                    let s = picker.all_sessions.get(sess_idx)?;
                    let selected = row_i == picker.selected;
                    let prefix = if selected { "▸ " } else { "  " };
                    let age = format_relative_age(s.modified_unix);
                    let tag = match s.ide {
                        IdeKind::Antigravity => "AGY",
                        IdeKind::Claude => "CLD",
                        IdeKind::Codex => "CDX",
                        IdeKind::Agentmux => "MUX",
                    };
                    let meta = format!("{prefix}[{tag}] {} {:>7}  ", s.short_id, age);
                    let title_w = width.saturating_sub(meta.chars().count());
                    let title = truncate_end(&s.title, title_w);
                    let row_bg = if selected {
                        Style::default().bg(SELECT_BG)
                    } else {
                        Style::default()
                    };
                    let tag_fg = match s.ide {
                        IdeKind::Antigravity => ACCENT,
                        IdeKind::Claude => WARN,
                        IdeKind::Codex => OK,
                        IdeKind::Agentmux => Color::Magenta,
                    };
                    Some(Line::from(vec![
                        Span::styled(prefix, row_bg.fg(ACCENT)),
                        Span::styled(format!("[{tag}] "), row_bg.fg(tag_fg).add_modifier(Modifier::BOLD)),
                        Span::styled(format!("{} ", s.short_id), row_bg.fg(Color::White)),
                        Span::styled(format!("{age:>7}  "), row_bg.fg(DIM)),
                        Span::styled(
                            title,
                            if selected {
                                row_bg.fg(Color::White).add_modifier(Modifier::BOLD)
                            } else {
                                row_bg.fg(Color::Gray)
                            },
                        ),
                    ]))
                })
                .collect()
        };
        frame.render_widget(Paragraph::new(list_lines), list_inner);
    }

    // Right: clean extracted context preview
    let mut scroll = picker.preview_scroll;
    let preview_lines: Vec<Line> = picker
        .preview_text
        .lines()
        .map(|l| {
            let style = if l.starts_with("## ") && l.ends_with(". User") {
                Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)
            } else if l.starts_with("## ") && l.ends_with(". Assistant") {
                Style::default().fg(OK).add_modifier(Modifier::BOLD)
            } else if l.starts_with("## ") && (l.ends_with(". Tool") || l.ends_with(". Tool Output")) {
                Style::default().fg(WARN).add_modifier(Modifier::BOLD)
            } else if l.starts_with("# ") {
                Style::default().fg(Color::White).add_modifier(Modifier::BOLD)
            } else if l.starts_with("- ") || l == "---" || l.starts_with("_(") {
                Style::default().fg(DIM)
            } else {
                Style::default().fg(Color::Gray)
            };
            Line::from(Span::styled(l.to_string(), style))
        })
        .collect();
    render_scrollable(
        frame,
        cols[1],
        format!(" Preview · {} (F3 switch · Enter attach) ", picker.mode.label()),
        preview_lines,
        &mut scroll,
        picker.preview_focus,
    );
    picker.preview_scroll = scroll;
    app.hits.session_list = Some(list_inner);
    app.hits.session_preview = Some(preview_rect);
}

// ----- Backends -------------------------------------------------------------

fn draw_backends(frame: &mut Frame, area: Rect, app: &mut App) {
    let rows = Layout::vertical([Constraint::Min(8), Constraint::Length(7)]).split(area);

    let block = Block::default()
        .borders(Borders::ALL)
        .title(" Backends ")
        .border_style(border_style(true));
    let inner = block.inner(rows[0]);
    frame.render_widget(block, rows[0]);

    let width = inner.width as usize;
    let mut lines = vec![Line::from(Span::styled(
        format!(
            "  {:<11}{:<9}{:<24}{}",
            "BACKEND", "STATUS", "RESOLUTION", "COMMAND"
        ),
        Style::default().fg(DIM),
    ))];

    for (i, b) in app.backends.iter().enumerate() {
        let selected = i == app.backend_sel;
        let status = if b.available { "ready" } else { "missing" };
        let status_color = if b.available { OK } else { ERR };
        let resolution = b
            .resolution_kind
            .map(|r| format!("{r:?}"))
            .unwrap_or_else(|| "-".to_string());
        let command = match (&b.program, b.prefix_args.is_empty()) {
            (Some(p), true) => p.clone(),
            (Some(p), false) => format!("{p} {}", b.prefix_args.join(" ")),
            (None, _) => "-".to_string(),
        };
        let cmd_width = width.saturating_sub(1 + 2 + 11 + 9 + 24 + 1);
        lines.push(
            Line::from(vec![
                Span::styled(
                    format!(" {} ", if b.available { "●" } else { "○" }),
                    Style::default().fg(status_color),
                ),
                Span::styled(
                    format!("{:<11}", b.backend),
                    Style::default().add_modifier(bold_if(selected)),
                ),
                Span::styled(
                    format!("{:<9}", status),
                    Style::default().fg(status_color),
                ),
                Span::styled(
                    format!("{:<24}", resolution),
                    Style::default().fg(DIM),
                ),
                Span::styled(truncate_end(&command, cmd_width), Style::default().fg(DIM)),
            ])
            .style(row_style(selected)),
        );
    }
    frame.render_widget(Paragraph::new(lines), inner);

    let detail = backend_detail_lines(app);
    let mut scroll = 0usize;
    render_scrollable(frame, rows[1], " Detail ".to_string(), detail, &mut scroll, false);
}

fn backend_detail_lines(app: &App) -> Vec<Line<'static>> {
    let Some(b) = app.backends.get(app.backend_sel) else {
        return Vec::new();
    };
    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                format!("{} ", b.backend),
                Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                if b.available { "ready" } else { "missing" },
                Style::default().fg(if b.available { OK } else { ERR }),
            ),
        ]),
        kv("resolution", b.resolution_kind.map(|r| format!("{r:?}")).unwrap_or_else(|| "-".to_string())),
        kv("program", b.program.clone().unwrap_or_else(|| "-".to_string())),
        kv(
            "prefix args",
            if b.prefix_args.is_empty() {
                "-".to_string()
            } else {
                b.prefix_args.join(" ")
            },
        ),
    ];
    if !b.available {
        lines.push(Line::from(Span::styled(
            format!("'{}' was not found on PATH.", b.backend),
            Style::default().fg(WARN),
        )));
    }
    lines
}

// ----- Roles ----------------------------------------------------------------

fn draw_roles(frame: &mut Frame, area: Rect, app: &mut App) {
    let cols = Layout::horizontal([Constraint::Length(32), Constraint::Min(20)]).split(area);
    app.hits.roles_detail = Some(cols[1]);

    let block = Block::default()
        .borders(Borders::ALL)
        .title(" Roles ")
        .border_style(border_style(!app.roles_detail_focus));
    let inner = block.inner(cols[0]);
    frame.render_widget(block, cols[0]);

    let height = inner.height as usize;
    let mut lines = Vec::new();
    if app.roles.is_empty() {
        lines.push(Line::from(Span::styled(
            " (none configured)",
            Style::default().fg(DIM),
        )));
    }
    for (i, (name, role)) in app.roles.iter().enumerate() {
        let selected = i == app.role_sel;
        lines.push(
            Line::from(vec![
                Span::styled(
                    format!(" {:<17}", truncate_end(name, 16)),
                    Style::default().add_modifier(bold_if(selected)),
                ),
                Span::styled(role.backend.to_string(), Style::default().fg(DIM)),
            ])
            .style(row_style(selected)),
        );
    }
    let start = if height > 0 && app.role_sel >= height {
        app.role_sel + 1 - height
    } else {
        0
    };
    let visible: Vec<Line> = lines.into_iter().skip(start).take(height).collect();
    frame.render_widget(Paragraph::new(visible), inner);

    let detail = role_detail_lines(app);
    let mut scroll = app.roles_detail_scroll;
    render_scrollable(
        frame,
        cols[1],
        " Role detail ".to_string(),
        detail,
        &mut scroll,
        app.roles_detail_focus,
    );
    app.roles_detail_scroll = scroll;
}

fn role_detail_lines(app: &App) -> Vec<Line<'static>> {
    let Some((name, role)) = app.roles.get(app.role_sel) else {
        return vec![
            Line::from(Span::styled(
                "No agent roles configured.",
                Style::default().fg(WARN),
            )),
            Line::from(""),
            Line::from(Span::styled(
                "Press t for built-in templates, i to import .md roles, or n to create one.",
                Style::default().fg(ACCENT),
            )),
            Line::from(""),
            Line::from(Span::styled(
                "Or add them to agentmux.toml:",
                Style::default().fg(DIM),
            )),
            Line::from(Span::styled(
                "[agents.reviewer]",
                Style::default().fg(ACCENT),
            )),
            Line::from(Span::styled(
                "backend = \"opencode\"",
                Style::default().fg(ACCENT),
            )),
            Line::from(Span::styled(
                "model = \"opencode/big-pickle\"",
                Style::default().fg(ACCENT),
            )),
            Line::from(Span::styled(
                "prompt_file = \"agents/reviewer.md\"",
                Style::default().fg(ACCENT),
            )),
        ];
    };

    let mut lines = vec![Line::from(Span::styled(
        name.clone(),
        Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
    ))];
    if let Some(desc) = &role.description {
        lines.push(Line::from(Span::raw(desc.clone())));
    }
    lines.push(Line::from(""));
    lines.push(kv("backend", role.backend.to_string()));
    lines.push(kv(
        "model",
        role.model.clone().unwrap_or_else(|| "(default)".to_string()),
    ));
    lines.push(kv(
        "permission",
        role.permission
            .map(|p| p.to_string())
            .unwrap_or_else(|| format!("(default: {})", app.cfg.defaults.permission)),
    ));
    lines.push(kv(
        "timeout",
        role.timeout_sec
            .map(|t| format!("{t}s"))
            .unwrap_or_else(|| format!("(default: {}s)", app.cfg.defaults.timeout_sec)),
    ));
    lines.push(kv(
        "isolate_state",
        role.isolate_state
            .map(|b| b.to_string())
            .unwrap_or_else(|| format!("(default: {})", app.cfg.defaults.isolate_state)),
    ));
    if let Some(cli_agent) = &role.cli_agent {
        lines.push(kv("cli_agent", cli_agent.clone()));
    }
    if let Some(variant) = &role.variant {
        lines.push(kv("variant", variant.clone()));
    }
    if let Some(prompt_file) = &role.prompt_file {
        lines.push(kv("prompt_file", prompt_file.display().to_string()));
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "system prompt",
        Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
    )));
    match app.cfg.resolve_role_prompt(role) {
        Ok(Some(prompt)) => {
            for line in prompt.lines() {
                lines.push(Line::from(Span::raw(line.to_string())));
            }
        }
        Ok(None) => lines.push(Line::from(Span::styled(
            "(none)",
            Style::default().fg(DIM),
        ))),
        Err(e) => lines.push(Line::from(Span::styled(
            format!("failed to load prompt: {e}"),
            Style::default().fg(ERR),
        ))),
    }
    lines
}

fn draw_role_editor(frame: &mut Frame, area: Rect, app: &mut App) {
    let Some(draft) = app.role_draft.as_mut() else {
        return;
    };

    let title = match &draft.original {
        Some(name) => format!(" Edit role: {name} "),
        None => " New role ".to_string(),
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .title(title)
        .border_style(border_style(true));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let field_count = RoleField::ALL.len();
    let mut constraints = vec![Constraint::Length(1); field_count - 1];
    constraints.push(Constraint::Min(3));
    let rows = Layout::vertical(constraints).split(inner);

    for (i, field) in RoleField::ALL.iter().enumerate() {
        if *field == RoleField::SystemPrompt {
            continue;
        }
        let row = rows[i];
        if row.height == 0 {
            continue;
        }
        let focused = draft.focus == *field;
        if field.is_selector() {
            let value = draft.selector_value(*field);
            render_selector_row(frame, row, field.label(), &value, focused);
        } else if let Some(input) = draft.text_field(*field) {
            let placeholder = match field {
                RoleField::Model => Some("(auto · CLI default)"),
                RoleField::CliAgent | RoleField::Variant | RoleField::PromptFile => {
                    Some("(optional)")
                }
                _ => None,
            };
            render_text_row(frame, row, field.label(), input, focused, placeholder);
        }
    }

    let prompt_area = rows[field_count - 1];
    let focused = draft.focus == RoleField::SystemPrompt;
    let selected_all = focused && draft.system_prompt.is_all_selected();
    let prompt_title = match (draft.system_prompt.line_count(), selected_all) {
        (1, false) => " System prompt ".to_string(),
        (n, false) => format!(" System prompt · {n} lines "),
        (1, true) => " System prompt · ALL SELECTED ".to_string(),
        (n, true) => format!(" System prompt · {n} lines · ALL SELECTED "),
    };
    let prompt_block = Block::default()
        .borders(Borders::ALL)
        .title(prompt_title)
        .border_style(border_style(focused));
    let prompt_inner = prompt_block.inner(prompt_area);
    frame.render_widget(prompt_block, prompt_area);
    if prompt_inner.width == 0 || prompt_inner.height == 0 {
        return;
    }

    let height = prompt_inner.height as usize;
    let width = prompt_inner.width as usize;
    let (wrapped, cur_y, cur_x) = draft.system_prompt.wrapped_view(width, height);
    let text_style = if selected_all {
        Style::default().bg(ACCENT).fg(Color::Black)
    } else {
        Style::default()
    };
    let lines: Vec<Line> = wrapped
        .into_iter()
        .map(|l| Line::from(Span::styled(l, text_style)))
        .collect();
    frame.render_widget(Paragraph::new(lines), prompt_inner);

    if focused {
        let cy = prompt_inner.y + cur_y as u16;
        let cx = prompt_inner.x + cur_x as u16;
        frame.set_cursor_position((cx, cy));
    }
}

fn draw_template_picker(frame: &mut Frame, area: Rect, app: &mut App) {
    app.hits.roles_detail = None;
    let Some(picker) = app.template_picker.as_mut() else {
        return;
    };

    let rows = Layout::vertical([Constraint::Length(3), Constraint::Min(4)]).split(area);

    // Top backend selector strip.
    let backend = picker.backend();
    let header_block = Block::default()
        .borders(Borders::ALL)
        .title(" Built-in Role Templates ")
        .border_style(border_style(true));
    let header_inner = header_block.inner(rows[0]);
    frame.render_widget(header_block, rows[0]);
    if header_inner.height > 0 {
        let line = Line::from(vec![
            Span::styled(" Target backend: ", Style::default().fg(DIM)),
            Span::styled(
                format!("{backend}"),
                Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
            ),
            Span::styled(" ◂ ▸   ", Style::default().fg(ACCENT)),
            Span::styled(
                "(a: add immediately · Enter: customize in editor)",
                Style::default().fg(DIM),
            ),
        ]);
        frame.render_widget(Paragraph::new(line), header_inner);
    }

    let cols = Layout::horizontal([Constraint::Length(34), Constraint::Min(20)]).split(rows[1]);
    let list_block = Block::default()
        .borders(Borders::ALL)
        .title(format!(" Templates ({}) ", picker.templates.len()))
        .border_style(border_style(!picker.detail_focus));
    let list_inner = list_block.inner(cols[0]);
    frame.render_widget(list_block, cols[0]);

    let height = list_inner.height as usize;
    let lines: Vec<Line> = picker
        .templates
        .iter()
        .enumerate()
        .map(|(i, tpl)| {
            let selected = i == picker.selected;
            let exists = app.cfg.agents.contains_key(tpl.name);
            let mut spans = vec![
                Span::styled(
                    format!(" {:<19}", truncate_end(tpl.name, 18)),
                    Style::default().add_modifier(bold_if(selected)),
                ),
                Span::styled(
                    format!("{}", tpl.permission),
                    Style::default().fg(if matches!(
                        tpl.permission,
                        crate::backends::PermissionMode::ReadOnly
                    ) {
                        OK
                    } else {
                        WARN
                    }),
                ),
            ];
            if exists {
                spans.push(Span::styled(" *", Style::default().fg(DIM)));
            }
            Line::from(spans).style(row_style(selected))
        })
        .collect();
    let start = if height > 0 && picker.selected >= height {
        picker.selected + 1 - height
    } else {
        0
    };
    let visible: Vec<Line> = lines.into_iter().skip(start).take(height).collect();
    frame.render_widget(Paragraph::new(visible), list_inner);

    let mut preview = Vec::new();
    if let Some(tpl) = picker.templates.get(picker.selected) {
        preview.push(Line::from(Span::styled(
            tpl.name.to_string(),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        )));
        preview.push(Line::from(Span::raw(tpl.description.to_string())));
        preview.push(Line::from(""));
        preview.push(kv("backend", backend.to_string()));
        preview.push(kv("permission", tpl.permission.to_string()));
        if app.cfg.agents.contains_key(tpl.name) {
            preview.push(Line::from(Span::styled(
                format!(
                    "Note: '{}' already exists — adding will create a unique copy.",
                    tpl.name
                ),
                Style::default().fg(WARN),
            )));
        }
        preview.push(Line::from(""));
        preview.push(Line::from(Span::styled(
            "System prompt preview:",
            Style::default().fg(DIM),
        )));
        for line in tpl.system_prompt.lines() {
            preview.push(Line::from(Span::raw(line.to_string())));
        }
    }

    let mut scroll = picker.detail_scroll;
    render_scrollable(
        frame,
        cols[1],
        " Template preview ".to_string(),
        preview,
        &mut scroll,
        picker.detail_focus,
    );
    picker.detail_scroll = scroll;
}

fn draw_import_modal(frame: &mut Frame, area: Rect, app: &mut App) {
    app.hits.roles_detail = None;
    let Some(modal) = app.import_modal.as_mut() else {
        return;
    };

    let rows = Layout::vertical([Constraint::Length(5), Constraint::Min(4)]).split(area);

    // Top controls: Path input + Default backend selector + optional error/hint line.
    let top_block = Block::default()
        .borders(Borders::ALL)
        .title(" Import Roles from Markdown (.md file or folder) ")
        .border_style(border_style(matches!(
            modal.focus,
            ImportFocus::Path | ImportFocus::Backend
        )));
    let top_inner = top_block.inner(rows[0]);
    frame.render_widget(top_block, rows[0]);

    if top_inner.height >= 3 {
        let top_rows = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(top_inner);

        render_text_row(
            frame,
            top_rows[0],
            "Path (.md/dir)",
            &modal.path,
            modal.focus == ImportFocus::Path,
            Some("(file.md or directory)"),
        );
        let backend_label = modal.backend().to_string();
        render_selector_row(
            frame,
            top_rows[1],
            "Default backend",
            &backend_label,
            modal.focus == ImportFocus::Backend,
        );

        let info_line = if let Some(err) = &modal.error {
            Line::from(Span::styled(
                truncate_end(err, top_rows[2].width as usize),
                Style::default().fg(ERR),
            ))
        } else {
            Line::from(Span::styled(
                "Paste/type a .md file or directory path and press Enter to scan.",
                Style::default().fg(DIM),
            ))
        };
        frame.render_widget(Paragraph::new(info_line), top_rows[2]);
    }

    let cols = Layout::horizontal([Constraint::Length(34), Constraint::Min(20)]).split(rows[1]);
    let list_block = Block::default()
        .borders(Borders::ALL)
        .title(format!(" Discovered ({}) ", modal.candidates.len()))
        .border_style(border_style(modal.focus == ImportFocus::List));
    let list_inner = list_block.inner(cols[0]);
    frame.render_widget(list_block, cols[0]);

    let height = list_inner.height as usize;
    let mut list_lines = Vec::new();
    if modal.candidates.is_empty() {
        list_lines.push(Line::from(Span::styled(
            " (no files scanned yet)",
            Style::default().fg(DIM),
        )));
    }
    for (i, cand) in modal.candidates.iter().enumerate() {
        let selected = i == modal.selected;
        let exists = app.cfg.agents.contains_key(&cand.name);
        let mut spans = vec![
            Span::styled(
                format!(" {:<18}", truncate_end(&cand.name, 17)),
                Style::default().add_modifier(bold_if(selected)),
            ),
            Span::styled(cand.role.backend.to_string(), Style::default().fg(DIM)),
        ];
        if exists {
            spans.push(Span::styled(" *", Style::default().fg(WARN)));
        }
        list_lines.push(Line::from(spans).style(row_style(selected)));
    }
    let start = if height > 0 && modal.selected >= height {
        modal.selected + 1 - height
    } else {
        0
    };
    let visible: Vec<Line> = list_lines.into_iter().skip(start).take(height).collect();
    frame.render_widget(Paragraph::new(visible), list_inner);

    let mut preview = Vec::new();
    if let Some(cand) = modal.candidates.get(modal.selected) {
        preview.push(Line::from(Span::styled(
            cand.name.clone(),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        )));
        if let Some(desc) = &cand.role.description {
            preview.push(Line::from(Span::raw(desc.clone())));
        }
        preview.push(Line::from(""));
        preview.push(kv("source", cand.source_path.display().to_string()));
        preview.push(kv("backend", cand.role.backend.to_string()));
        preview.push(kv(
            "model",
            cand.role
                .model
                .clone()
                .unwrap_or_else(|| "(default)".to_string()),
        ));
        preview.push(kv(
            "permission",
            cand.role
                .permission
                .map(|p| p.to_string())
                .unwrap_or_else(|| "(default)".to_string()),
        ));
        if app.cfg.agents.contains_key(&cand.name) {
            preview.push(Line::from(Span::styled(
                format!(
                    "Note: '{}' already exists — importing will create a unique copy.",
                    cand.name
                ),
                Style::default().fg(WARN),
            )));
        }
        if let Some(prompt) = &cand.role.system_prompt {
            preview.push(Line::from(""));
            preview.push(Line::from(Span::styled(
                "System prompt preview:",
                Style::default().fg(DIM),
            )));
            for line in prompt.lines() {
                preview.push(Line::from(Span::raw(line.to_string())));
            }
        }
    } else {
        preview.push(Line::from(Span::styled(
            "Supported formats:",
            Style::default().fg(ACCENT),
        )));
        preview.push(Line::from("• Single .md file or directory of .md files"));
        preview.push(Line::from(
            "• Optional YAML frontmatter (name, description, backend, model, permission, tools)",
        ));
        preview.push(Line::from(
            "• Plain Markdown files (filename becomes role name, body becomes system prompt)",
        ));
    }

    let mut scroll = modal.preview_scroll;
    render_scrollable(
        frame,
        cols[1],
        " Import preview ".to_string(),
        preview,
        &mut scroll,
        modal.focus == ImportFocus::Preview,
    );
    modal.preview_scroll = scroll;
}

// ----- Run ------------------------------------------------------------------

fn draw_run(frame: &mut Frame, area: Rect, app: &mut App) {
    let cols = Layout::horizontal([Constraint::Length(46), Constraint::Min(20)]).split(area);
    draw_form(frame, cols[0], app);
    let panes = Layout::vertical([Constraint::Percentage(45), Constraint::Percentage(55)])
        .split(cols[1]);
    draw_activity(frame, panes[0], app);
    draw_result(frame, panes[1], app);
    if matches!(
        app.run_focus,
        RunFocus::Field(FieldId::Files | FieldId::Prompt)
    ) && app.file_picker.is_some()
    {
        draw_file_picker(frame, area, app);
    } else {
        app.hits.file_picker = None;
    }
}

fn draw_file_picker(frame: &mut Frame, area: Rect, app: &mut App) {
    let target = match app.file_picker.as_ref() {
        Some(p) => p.target,
        None => return,
    };
    let top_y = match target {
        PickerTarget::Files => area.y.saturating_add(7),
        PickerTarget::Prompt { .. } => area.y.saturating_add(10),
    };
    let avail_h = area.bottom().saturating_sub(top_y);
    if avail_h < 3 || area.width < 20 {
        return;
    }
    let popup_w = area.width.saturating_sub(2).min(76);
    let popup_h = avail_h.min(14);
    let popup = Rect {
        x: area.x.saturating_add(1),
        y: top_y,
        width: popup_w,
        height: popup_h,
    };

    frame.render_widget(Clear, popup);

    let Some(picker) = app.file_picker.as_mut() else {
        return;
    };
    let title = if picker.query.is_empty() {
        format!(" @ Files & Images · {} ", picker.matches.len())
    } else {
        format!(" @{} · {} ", picker.query, picker.matches.len())
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .title(title)
        .border_style(Style::default().fg(ACCENT));
    let inner = block.inner(popup);
    frame.render_widget(block, popup);
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let visible_rows = inner.height as usize;
    picker.ensure_visible(visible_rows);

    let width = inner.width as usize;
    let lines: Vec<Line> = if picker.matches.is_empty() {
        vec![Line::from(Span::styled(
            truncate_end(
                &format!(" No files matching \"{}\" in {}", picker.query, picker.root.display()),
                width,
            ),
            Style::default().fg(DIM),
        ))]
    } else {
        picker
            .matches
            .iter()
            .enumerate()
            .skip(picker.scroll)
            .take(visible_rows)
            .map(|(i, path)| {
                let selected = i == picker.selected;
                let prefix = if selected { "▸ " } else { "  " };
                let badge = if is_image_path(path) { "[IMG] " } else { "" };
                let text = truncate_end(&format!("{prefix}{badge}{path}"), width);
                let style = if selected {
                    Style::default()
                        .fg(ACCENT)
                        .bg(SELECT_BG)
                        .add_modifier(Modifier::BOLD)
                } else if is_image_path(path) {
                    Style::default().fg(WARN)
                } else {
                    Style::default().fg(Color::White)
                };
                Line::from(Span::styled(text, style))
            })
            .collect()
    };

    frame.render_widget(Paragraph::new(lines), inner);
    app.hits.file_picker = Some(inner);
}

fn draw_form(frame: &mut Frame, area: Rect, app: &mut App) {
    let block = Block::default()
        .borders(Borders::ALL)
        .title(" Run ")
        .border_style(border_style(true));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let header_fields = FieldId::ALL.len() - 1;
    let mut constraints = vec![Constraint::Length(1); header_fields];
    constraints.push(Constraint::Min(3));
    let rows = Layout::vertical(constraints).split(inner);

    for (i, field) in FieldId::ALL.iter().take(header_fields).enumerate() {
        let row = rows[i];
        if row.height == 0 {
            continue;
        }
        let focused = app.run_focus == RunFocus::Field(*field);
        if field.is_selector() {
            let value = selector_value(app, *field);
            render_selector_row(frame, row, field.label(), &value, focused);
        } else if *field == FieldId::IdeContext {
            render_ide_context_row(frame, row, field.label(), app.ide_context.as_ref(), focused);
        } else {
            let model_ph = if *field == FieldId::Model {
                Some(app.model_placeholder())
            } else {
                None
            };
            let (input, placeholder) = match field {
                FieldId::Model => (&app.model, model_ph.as_deref()),
                FieldId::Cwd => (&app.cwd, None),
                FieldId::Files => (&app.files, Some("(optional · @ pick)")),
                FieldId::Session => (&app.session, Some("(optional · new)")),
                _ => continue,
            };
            render_text_row(frame, row, field.label(), input, focused, placeholder);
        }
    }

    render_prompt(frame, rows[header_fields], app);
}

fn render_ide_context_row(
    frame: &mut Frame,
    row: Rect,
    label: &str,
    ctx: Option<&super::app::AttachedIdeContext>,
    focused: bool,
) {
    let width = (row.width as usize).saturating_sub(LABEL_W);
    let (text, style) = match ctx {
        Some(c) => (
            format!("[{}] {} ({}) · {}", c.ide_label, c.short_id, c.mode_label, c.title),
            if focused {
                Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(OK)
            },
        ),
        None => (
            "(none · Ctrl+G)".to_string(),
            if focused {
                Style::default().fg(ACCENT)
            } else {
                Style::default().fg(DIM)
            },
        ),
    };
    let line = Line::from(vec![
        Span::styled(format!("{label:<LABEL_W$}"), label_style(focused)),
        Span::styled(truncate_end(&text, width), style),
    ]);
    frame.render_widget(Paragraph::new(line).style(row_style(focused)), row);
}

fn selector_value(app: &App, field: FieldId) -> String {
    match field {
        FieldId::Role => app
            .role_options()
            .get(app.role_idx)
            .cloned()
            .unwrap_or_default(),
        FieldId::Backend => app
            .backend_options()
            .get(app.backend_idx)
            .cloned()
            .unwrap_or_default(),
        FieldId::Permission => app
            .perm_options()
            .get(app.perm_idx)
            .cloned()
            .unwrap_or_default(),
        FieldId::Worktree => if app.worktree_enabled {
            "on (isolated diff)".to_string()
        } else {
            "off".to_string()
        },
        FieldId::Memory => {
            let n = app.thread.turns.len();
            match app.memory_mode {
                crate::memory::MemoryMode::Off => "off".to_string(),
                crate::memory::MemoryMode::Thread => {
                    if n == 0 {
                        "thread (new · cross-CLI)".to_string()
                    } else {
                        format!("thread ({n} turn{} · cross-CLI)", if n == 1 { "" } else { "s" })
                    }
                }
                crate::memory::MemoryMode::ThreadAndProject => {
                    let has_proj = crate::memory::project_memory_path(std::path::Path::new(
                        app.cwd.value().trim(),
                    ))
                    .is_file();
                    let proj_tag = if has_proj { "+memory.md" } else { "no memory.md" };
                    format!("thread + project ({n} · {proj_tag})")
                }
            }
        }
        _ => String::new(),
    }
}

fn render_selector_row(frame: &mut Frame, row: Rect, label: &str, value: &str, focused: bool) {
    let width = (row.width as usize).saturating_sub(LABEL_W);
    let arrow = if focused { " ◂ ▸" } else { "" };
    let value_width = width.saturating_sub(arrow.chars().count());
    let line = Line::from(vec![
        Span::styled(format!("{label:<LABEL_W$}"), label_style(focused)),
        Span::styled(truncate_end(value, value_width), value_style(focused)),
        Span::styled(arrow.to_string(), Style::default().fg(ACCENT)),
    ]);
    frame.render_widget(Paragraph::new(line).style(row_style(focused)), row);
}

fn render_text_row(
    frame: &mut Frame,
    row: Rect,
    label: &str,
    input: &TextInput,
    focused: bool,
    placeholder: Option<&str>,
) {
    let width = (row.width as usize).saturating_sub(LABEL_W);
    let offset = if focused { input.scroll_offset(width) } else { 0 };
    let is_empty = input.value().is_empty();
    let (display_text, val_style) = if is_empty && let Some(ph) = placeholder {
        (truncate_end(ph, width), Style::default().fg(DIM))
    } else {
        let style = if focused && input.is_all_selected() {
            Style::default().bg(ACCENT).fg(Color::Black)
        } else {
            value_style(focused)
        };
        (input.visible(offset, width), style)
    };
    let line = Line::from(vec![
        Span::styled(format!("{label:<LABEL_W$}"), label_style(focused)),
        Span::styled(display_text, val_style),
    ]);
    frame.render_widget(Paragraph::new(line).style(row_style(focused)), row);
    if focused {
        let cx = row.x + LABEL_W as u16 + (input.cursor() - offset) as u16;
        frame.set_cursor_position((cx, row.y));
    }
}

fn render_prompt(frame: &mut Frame, area: Rect, app: &mut App) {
    let focused = app.run_focus == RunFocus::Field(FieldId::Prompt);
    let selected_all = focused && app.prompt.is_all_selected();
    let attached = app.attached_file_count();
    let mut parts = vec!["Prompt".to_string()];
    let lines = app.prompt.line_count();
    if lines > 1 {
        parts.push(format!("{lines} lines"));
    }
    if attached > 0 {
        parts.push(if attached == 1 {
            "1 attached".to_string()
        } else {
            format!("{attached} attached")
        });
    }
    if selected_all {
        parts.push("ALL SELECTED".to_string());
    }
    let title = format!(" {} ", parts.join(" · "));
    let block = Block::default()
        .borders(Borders::ALL)
        .title(title)
        .border_style(border_style(focused));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let height = inner.height as usize;
    let width = inner.width as usize;
    let (wrapped, cur_y, cur_x) = app.prompt.wrapped_view(width, height);
    if app.prompt.is_empty() && !app.last_prompt.is_empty() {
        let mut hint_lines = vec![Line::from(Span::styled(
            truncate_end("Last prompt (Alt+↑ to recall):", width),
            Style::default().fg(DIM).add_modifier(Modifier::ITALIC),
        ))];
        for l in app.last_prompt.lines().take(height.saturating_sub(1)) {
            hint_lines.push(Line::from(Span::styled(
                truncate_end(l, width),
                Style::default().fg(DIM),
            )));
        }
        frame.render_widget(Paragraph::new(hint_lines), inner);
    } else {
        let text_style = if selected_all {
            Style::default().bg(ACCENT).fg(Color::Black)
        } else {
            Style::default()
        };
        let lines: Vec<Line> = wrapped
            .into_iter()
            .map(|l| Line::from(Span::styled(l, text_style)))
            .collect();
        frame.render_widget(Paragraph::new(lines), inner);
    }

    if focused {
        let cy = inner.y + cur_y as u16;
        let cx = inner.x + cur_x as u16;
        frame.set_cursor_position((cx, cy));
    }
}

fn draw_activity(frame: &mut Frame, area: Rect, app: &mut App) {
    let focused = app.run_focus == RunFocus::Activity;
    app.hits.activity = Some(area);

    let block = Block::default()
        .borders(Borders::ALL)
        .title(" Activity ")
        .border_style(border_style(focused));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let height = inner.height as usize;
    let width = inner.width as usize;
    if height == 0 || width == 0 {
        return;
    }

    let total = app.activity.len();
    let max_back = total.saturating_sub(height);
    if app.activity_back > max_back {
        app.activity_back = max_back;
    }
    let start = total.saturating_sub(height + app.activity_back);
    let lines: Vec<Line> = app.activity[start..]
        .iter()
        .map(|l| {
            Line::from(Span::styled(
                truncate_end(&l.text, width),
                kind_style(l.kind),
            ))
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_result(frame: &mut Frame, area: Rect, app: &mut App) {
    let focused = app.run_focus == RunFocus::Result;
    app.hits.result = Some(area);

    let title = match &app.result {
        Some(r) => format!(
            " Result · {} · {:.1}s ",
            r.status,
            r.execution_time_ms as f64 / 1000.0
        ),
        None => " Result ".to_string(),
    };
    let lines = result_lines(app);
    let mut scroll = app.result_scroll;
    render_scrollable(frame, area, title, lines, &mut scroll, focused);
    app.result_scroll = scroll;
}

fn result_lines(app: &App) -> Vec<Line<'static>> {
    let Some(res) = &app.result else {
        if let Some(active) = &app.active {
            let mut lines = vec![
                kv("status", format!("running {}…", active.label)),
                kv("backend", active.backend.to_string()),
            ];
            if let Some(wt) = &app.last_worktree_path {
                lines.push(kv("worktree", format!("{wt} (Ctrl+Y copy)")));
            }
            lines.push(Line::from(""));
            if !app.result_prompt.is_empty() {
                lines.push(Line::from(Span::styled(
                    "prompt",
                    Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                )));
                for line in app.result_prompt.lines().take(8) {
                    lines.push(Line::from(Span::styled(
                        line.to_string(),
                        Style::default().fg(Color::White),
                    )));
                }
            }
            return lines;
        }
        return vec![Line::from(Span::styled(
            "No result yet — press Enter in Prompt (or Ctrl+R) to run.",
            Style::default().fg(DIM),
        ))];
    };

    let mut lines = vec![
        kv("status", res.status.clone()),
        kv("backend", res.backend.to_string()),
        kv(
            "model",
            res.model.clone().unwrap_or_else(|| "(default)".to_string()),
        ),
        kv(
            "elapsed",
            format!("{:.1}s", res.execution_time_ms as f64 / 1000.0),
        ),
        kv(
            "session",
            res.session_id.clone().unwrap_or_else(|| "-".to_string()),
        ),
    ];

    if let Some(orig) = res.fallback_from {
        lines.push(Line::from(vec![
            Span::styled(format!("{:<12}", "fallback"), Style::default().fg(DIM)),
            Span::styled(
                format!("{orig} -> {} (auto-recovered)", res.backend),
                Style::default().fg(WARN).add_modifier(Modifier::BOLD),
            ),
        ]));
    }

    if let Some(wt) = &res.worktree {
        lines.push(Line::from(vec![
            Span::styled(format!("{:<12}", "worktree"), Style::default().fg(DIM)),
            Span::styled(
                format!(
                    "{} file(s) (+{} -{}) · F6 review & Apply/Discard · Ctrl+Y copy path",
                    wt.files_changed, wt.insertions, wt.deletions
                ),
                Style::default().fg(OK).add_modifier(Modifier::BOLD),
            ),
        ]));
        lines.push(kv("wt path", wt.worktree_path.clone()));
    }

    lines.push(Line::from(""));

    if !app.result_prompt.is_empty() {
        lines.push(Line::from(Span::styled(
            "prompt",
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        )));
        for line in app.result_prompt.lines().take(8) {
            lines.push(Line::from(Span::styled(
                line.to_string(),
                Style::default().fg(DIM),
            )));
        }
        lines.push(Line::from(""));
    }

    lines.push(Line::from(Span::styled(
        "result",
        Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
    )));
    for line in res.result.lines() {
        lines.push(Line::from(Span::raw(line.to_string())));
    }
    lines
}

// ----- History --------------------------------------------------------------

fn draw_history(frame: &mut Frame, area: Rect, app: &mut App) {
    let cols = Layout::horizontal([Constraint::Length(44), Constraint::Min(20)]).split(area);
    app.hits.history_detail = Some(cols[1]);

    let block = Block::default()
        .borders(Borders::ALL)
        .title(" History ")
        .border_style(border_style(!app.history_detail_focus));
    let inner = block.inner(cols[0]);
    frame.render_widget(block, cols[0]);

    let height = inner.height as usize;
    let mut lines = Vec::new();
    if app.history.is_empty() {
        lines.push(Line::from(Span::styled(
            " no runs yet",
            Style::default().fg(DIM),
        )));
    }
    for (i, entry) in app.history.iter().enumerate() {
        let selected = i == app.history_sel;
        let status_color = match entry.status.as_str() {
            "success" => OK,
            "timeout" | "cancelled" => WARN,
            _ => ERR,
        };
        lines.push(
            Line::from(vec![
                Span::styled(
                    format!(" #{:<3}", entry.index),
                    Style::default().fg(DIM),
                ),
                Span::styled(
                    format!("{:<15}", truncate_end(&entry.label, 14)),
                    Style::default().add_modifier(bold_if(selected)),
                ),
                Span::styled(
                    format!("{:<10}", entry.status),
                    Style::default().fg(status_color),
                ),
                Span::styled(
                    format!("{:>7.1}s", entry.elapsed_ms as f64 / 1000.0),
                    Style::default().fg(DIM),
                ),
            ])
            .style(row_style(selected)),
        );
    }
    let start = if height > 0 && app.history_sel >= height {
        app.history_sel + 1 - height
    } else {
        0
    };
    let visible: Vec<Line> = lines.into_iter().skip(start).take(height).collect();
    frame.render_widget(Paragraph::new(visible), inner);

    let detail = history_detail_lines(app);
    let mut scroll = app.history_detail_scroll;
    render_scrollable(
        frame,
        cols[1],
        " Run detail ".to_string(),
        detail,
        &mut scroll,
        app.history_detail_focus,
    );
    app.history_detail_scroll = scroll;
}

fn history_detail_lines(app: &App) -> Vec<Line<'static>> {
    let Some(entry) = app.history.get(app.history_sel) else {
        return vec![Line::from(Span::styled(
            "No runs yet — start one in the Run tab with Ctrl+R.",
            Style::default().fg(DIM),
        ))];
    };

    let mut lines = vec![
        Line::from(Span::styled(
            format!("#{} {}", entry.index, entry.label),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        )),
        kv("backend", entry.backend.to_string()),
        kv(
            "model",
            entry
                .model
                .clone()
                .unwrap_or_else(|| "(default)".to_string()),
        ),
        kv("status", entry.status.clone()),
        kv(
            "elapsed",
            format!("{:.1}s", entry.elapsed_ms as f64 / 1000.0),
        ),
        kv(
            "session",
            entry
                .session_id
                .clone()
                .unwrap_or_else(|| "-".to_string()),
        ),
        Line::from(""),
        Line::from(Span::styled(
            "prompt",
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        )),
    ];
    for line in entry.prompt.lines() {
        lines.push(Line::from(Span::raw(line.to_string())));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "result",
        Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
    )));
    for line in entry.result.lines() {
        lines.push(Line::from(Span::raw(line.to_string())));
    }
    lines
}

// ----- helpers --------------------------------------------------------------

fn kv(key: &str, value: String) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{key:<13}"), Style::default().fg(DIM)),
        Span::raw(value),
    ])
}

fn render_scrollable(
    frame: &mut Frame,
    area: Rect,
    title: String,
    lines: Vec<Line<'static>>,
    scroll: &mut usize,
    focused: bool,
) {
    let block = Block::default()
        .borders(Borders::ALL)
        .title(title)
        .border_style(border_style(focused));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let width = inner.width as usize;
    let height = inner.height as usize;
    let rows: usize = lines.iter().map(|l| wrapped_rows(l, width)).sum();
    let max = rows.saturating_sub(height);
    if *scroll > max {
        *scroll = max;
    }
    let paragraph = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .scroll((*scroll as u16, 0));
    frame.render_widget(paragraph, inner);
}

fn wrapped_rows(line: &Line, width: usize) -> usize {
    if width == 0 {
        return 1;
    }
    let len: usize = line.spans.iter().map(|s| s.content.chars().count()).sum();
    len.div_ceil(width).max(1)
}

fn truncate_end(s: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    if s.chars().count() <= width {
        return s.to_string();
    }
    let mut out: String = s.chars().take(width.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn border_style(focused: bool) -> Style {
    if focused {
        Style::default().fg(ACCENT)
    } else {
        Style::default().fg(DIM)
    }
}

fn row_style(selected: bool) -> Style {
    if selected {
        Style::default().bg(SELECT_BG)
    } else {
        Style::default()
    }
}

fn label_style(focused: bool) -> Style {
    if focused {
        Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(DIM)
    }
}

fn value_style(focused: bool) -> Style {
    if focused {
        Style::default().fg(Color::White)
    } else {
        Style::default().fg(Color::Gray)
    }
}

fn bold_if(cond: bool) -> Modifier {
    if cond {
        Modifier::BOLD
    } else {
        Modifier::empty()
    }
}

fn kind_style(kind: ActivityKind) -> Style {
    let color = match kind {
        ActivityKind::Info => DIM,
        ActivityKind::Event => Color::Gray,
        ActivityKind::Text => Color::White,
        ActivityKind::Tool => WARN,
        ActivityKind::Warn => WARN,
        ActivityKind::Error => ERR,
    };
    Style::default().fg(color)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use tokio::sync::mpsc;

    use crate::backends::{BackendKind, RunResult};
    use crate::config::AppConfig;
    use crate::tui::app::RunEvent;

    fn test_app() -> App {
        let (tx, _rx) = mpsc::unbounded_channel();
        App::new(AppConfig::default(), tx)
    }

    fn render(app: &mut App, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| draw(frame, app)).unwrap();
        terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|cell| cell.symbol())
            .collect()
    }

    #[test]
    fn renders_every_tab() {
        let mut app = test_app();
        for tab in Tab::all() {
            app.tab = *tab;
            let text = render(&mut app, 120, 40);
            assert!(text.contains(tab.title()), "missing title for {tab:?}");
        }
    }

    #[test]
    fn run_tab_shows_form_and_panes() {
        let mut app = test_app();
        app.tab = Tab::Run;
        let text = render(&mut app, 120, 40);
        for needle in [
            "Role",
            "Backend",
            "Model",
            "Permission",
            "Cwd",
            "Files",
            "Session",
            "Prompt",
            "Activity",
            "Result",
        ] {
            assert!(text.contains(needle), "missing {needle}");
        }
    }

    #[test]
    fn finished_run_renders_result_and_history() {
        let mut app = test_app();
        let result = RunResult {
            status: "success".to_string(),
            backend: BackendKind::Opencode,
            agent: None,
            model: Some("opencode/big-pickle".to_string()),
            result: "all good".to_string(),
            session_id: Some("ses_1".to_string()),
            exit_code: Some(0),
            execution_time_ms: 1500,
            stderr_excerpt: None,
            fallback_from: None,
            attempted_backends: Vec::new(),
            worktree: None,
        };
        app.handle_run_event(RunEvent::Finished(Ok(result)));

        app.tab = Tab::Run;
        let text = render(&mut app, 120, 40);
        assert!(text.contains("all good"));
        assert!(text.contains("ses_1"));

        app.tab = Tab::History;
        let text = render(&mut app, 120, 40);
        assert!(text.contains("all good"));
        assert!(text.contains("success"));
    }

    #[test]
    fn role_editor_renders_all_fields() {
        let mut app = test_app();
        app.open_new_role();
        app.tab = Tab::Roles;
        let text = render(&mut app, 120, 40);
        for needle in [
            "New role",
            "Name",
            "Description",
            "Backend",
            "Model",
            "CLI agent",
            "Variant",
            "Permission",
            "Timeout",
            "Isolate state",
            "Prompt file",
            "System prompt",
        ] {
            assert!(text.contains(needle), "missing {needle}");
        }
    }

    #[test]
    fn small_terminal_does_not_panic() {
        let mut app = test_app();
        for tab in Tab::all() {
            app.tab = *tab;
            render(&mut app, 40, 12);
        }
    }

    #[test]
    fn template_picker_and_import_modal_render() {
        let mut app = test_app();
        app.tab = Tab::Roles;
        app.open_template_picker();
        let text = render(&mut app, 120, 40);
        assert!(text.contains("Built-in Role Templates"));
        assert!(text.contains("reviewer"));
        assert!(text.contains("security-auditor"));

        app.open_import_modal();
        let text = render(&mut app, 120, 40);
        assert!(text.contains("Import Roles from Markdown"));
        assert!(text.contains("Path (.md/dir)"));
    }
}
