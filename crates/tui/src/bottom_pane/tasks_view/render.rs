//! Rendering logic for the unified Claude Code-aligned `/tasks` bottom-pane view.

use codex_app_server_protocol::McpTaskStatus;
use codex_app_server_protocol::SubagentTaskStatus;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Stylize;
use ratatui::text::Line;
use ratatui::text::Span;
use ratatui::widgets::Paragraph;
use ratatui::widgets::Widget;

use super::TaskDetailScreen;
use super::TaskRowId;
use super::TasksView;
use super::TasksViewScreen;
use super::TasksViewTab;
use crate::bottom_pane::selection_popup_common::render_menu_surface;
use crate::history_cell::format_compact_duration_ms;
use crate::history_cell::format_compact_tokens;
use crate::line_truncation::truncate_line_with_ellipsis_if_overflow;
use crate::text_formatting::truncate_text;

pub(super) const MAX_VISIBLE_ROWS: usize = 10;
const MAX_VIEW_HEIGHT: u16 = 22;
const MAX_CONTENT_ROWS: usize = (MAX_VIEW_HEIGHT as usize).saturating_sub(2);

pub(super) fn desired_height(view: &TasksView, width: u16) -> u16 {
    let lines = build_lines(view, width.saturating_sub(4) as usize, MAX_CONTENT_ROWS);
    (lines.len() as u16).saturating_add(2).min(MAX_VIEW_HEIGHT)
}

pub(super) fn render(view: &TasksView, area: Rect, buf: &mut Buffer) {
    if area.height == 0 || area.width == 0 {
        return;
    }
    let content_area = render_menu_surface(area, buf);
    if content_area.height == 0 || content_area.width == 0 {
        return;
    }
    let lines = build_lines(
        view,
        content_area.width as usize,
        content_area.height as usize,
    );
    Paragraph::new(lines).render(content_area, buf);
}

fn build_lines(view: &TasksView, max_width: usize, max_rows: usize) -> Vec<Line<'static>> {
    match &view.screen {
        TasksViewScreen::List => build_list_lines(view, max_width),
        TasksViewScreen::Detail(detail) => build_detail_lines(view, detail, max_width, max_rows),
    }
}

fn tab_span(label: String, active: bool) -> Span<'static> {
    if active {
        format!("[{label}]").cyan().bold()
    } else {
        label.dim()
    }
}

fn format_elapsed_ms(started_at_ms: i64, ended_at_ms: Option<i64>) -> String {
    let end = ended_at_ms.unwrap_or_else(|| chrono::Utc::now().timestamp_millis());
    let delta = end.saturating_sub(started_at_ms).max(0);
    format_compact_duration_ms(delta)
}

fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

fn build_list_lines(view: &TasksView, max_width: usize) -> Vec<Line<'static>> {
    let shell_n = view.shells.len();
    let agent_n = view.running_agent_count();
    let mcp_n = view.running_mcp_count();
    let total_active = shell_n + agent_n + mcp_n;

    let all_label = if total_active > 0 {
        format!("All ({total_active})")
    } else {
        "All".to_string()
    };
    let shells_label = if shell_n > 0 {
        format!("Shells ({shell_n})")
    } else {
        "Shells".to_string()
    };
    let agents_label = if agent_n > 0 {
        format!("Agents ({agent_n})")
    } else {
        "Agents".to_string()
    };
    let mcp_label = if mcp_n > 0 {
        format!("MCP ({mcp_n})")
    } else {
        "MCP".to_string()
    };

    let mut lines = vec![
        truncate_line_with_ellipsis_if_overflow(
            Line::from(vec![
                "Background tasks".bold(),
                "  ".into(),
                tab_span(all_label, view.active_tab == TasksViewTab::All),
                "  ".into(),
                tab_span(shells_label, view.active_tab == TasksViewTab::Shells),
                "  ".into(),
                tab_span(agents_label, view.active_tab == TasksViewTab::Agents),
                "  ".into(),
                tab_span(mcp_label, view.active_tab == TasksViewTab::Mcp),
            ]),
            max_width,
        ),
        Line::from(""),
    ];

    let rows = view.visible_row_ids();
    if rows.is_empty() {
        let empty_msg = match view.active_tab {
            TasksViewTab::All => "  No running or recent background tasks in this session.",
            TasksViewTab::Shells => "  No running background shells.",
            TasksViewTab::Agents => "  No running or recent subagents.",
            TasksViewTab::Mcp => "  No running or recent background MCP tasks.",
        };
        lines.push(Line::from(empty_msg.dim()));
        lines.push(Line::from(
            "  Press Ctrl+B while a shell, agent, or MCP tool is running to move it to background."
                .dim(),
        ));
    } else {
        let selected = view.scroll.selected_idx.unwrap_or(0);
        let visible_start = view.scroll.scroll_top.min(rows.len());
        let visible_end = (visible_start + MAX_VISIBLE_ROWS).min(rows.len());
        let show_sections = view.active_tab == TasksViewTab::All;
        let mut last_section: Option<&'static str> = None;

        for (idx, row_id) in rows
            .iter()
            .enumerate()
            .skip(visible_start)
            .take(visible_end - visible_start)
        {
            let section = match row_id {
                TaskRowId::Shell(_) => "Shells",
                TaskRowId::Agent(_) => "Local agents",
                TaskRowId::Mcp(_) => "MCP tasks",
            };
            if show_sections && last_section != Some(section) {
                if last_section.is_some() {
                    lines.push(Line::from(""));
                }
                lines.push(Line::from(format!("  {section}").dim().bold()));
                last_section = Some(section);
            }

            let is_selected = idx == selected;
            let prefix = if is_selected {
                "› ".cyan().bold()
            } else {
                "  ".into()
            };

            let row_line = match row_id {
                TaskRowId::Shell(pid) => render_shell_row(view, pid, prefix, is_selected),
                TaskRowId::Agent(id) => render_agent_row(view, id, prefix, is_selected),
                TaskRowId::Mcp(id) => render_mcp_row(view, id, prefix, is_selected),
            };
            lines.push(truncate_line_with_ellipsis_if_overflow(row_line, max_width));
        }
    }

    lines.push(Line::from(""));
    lines.push(truncate_line_with_ellipsis_if_overflow(
        Line::from(vec![
            "Tab".bold(),
            " switch tab · ".dim(),
            "Enter".bold(),
            " inspect · ".dim(),
            "x".bold(),
            " stop · ".dim(),
            "r".bold(),
            " refresh · ".dim(),
            "Esc".bold(),
            " close".dim(),
        ]),
        max_width,
    ));

    lines
}

fn render_shell_row(
    view: &TasksView,
    process_id: &str,
    prefix: Span<'static>,
    is_selected: bool,
) -> Line<'static> {
    let Some(shell) = view.shells.iter().find(|s| s.process_id == process_id) else {
        return Line::from(vec![prefix, format!("shell #{process_id}").dim()]);
    };
    let cmd = truncate_text(
        &shell
            .command
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
        48,
    );
    let elapsed = shell
        .started_at_ms
        .map(|ts| format_elapsed_ms(ts, /*ended_at_ms*/ None));
    let mut spans = vec![
        prefix,
        "▶".cyan(),
        " ".into(),
        if is_selected { cmd.bold() } else { cmd.into() },
        format!(" · pid {}", shell.process_id).dim(),
    ];
    if let Some(elapsed) = elapsed {
        spans.push(format!(" · {elapsed}").dim());
    }
    spans.push(" (running)".cyan());
    Line::from(spans)
}

fn render_agent_row(
    view: &TasksView,
    agent_id: &str,
    prefix: Span<'static>,
    is_selected: bool,
) -> Line<'static> {
    let Some(task) = view.agents.iter().find(|t| t.agent_id == agent_id) else {
        return Line::from(vec![prefix, format!("agent {agent_id}").dim()]);
    };
    let icon = match task.status {
        SubagentTaskStatus::Running => "▶".cyan(),
        SubagentTaskStatus::Completed => "✓".green(),
        SubagentTaskStatus::Failed => "✗".red(),
        SubagentTaskStatus::Killed => "■".dim(),
    };
    let label = match task.name.as_deref() {
        Some(name) if !name.trim().is_empty() && name != task.agent_type => {
            format!("{name} ({})", task.agent_type)
        }
        _ => task.agent_type.clone(),
    };
    let elapsed = format_elapsed_ms(task.started_at_ms, task.ended_at_ms);
    let stats = format!(
        "{} tools · {} tok · {elapsed}",
        task.tool_use_count,
        format_compact_tokens(task.total_tokens)
    );
    Line::from(vec![
        prefix,
        icon,
        " ".into(),
        if is_selected {
            label.bold()
        } else {
            label.into()
        },
        " ".into(),
        truncate_text(&task.description, 32).into(),
        " · ".dim(),
        stats.dim(),
    ])
}

fn render_mcp_row(
    view: &TasksView,
    task_id: &str,
    prefix: Span<'static>,
    is_selected: bool,
) -> Line<'static> {
    let Some(task) = view.mcp_tasks.iter().find(|t| t.task_id == task_id) else {
        return Line::from(vec![prefix, format!("mcp {task_id}").dim()]);
    };
    let icon = match task.status {
        McpTaskStatus::Running => "▶".cyan(),
        McpTaskStatus::Completed => "✓".green(),
        McpTaskStatus::Failed => "✗".red(),
        McpTaskStatus::Killed => "■".dim(),
    };
    let name = format!("{}/{}", task.server, task.tool);
    let elapsed = format_elapsed_ms(task.started_at_ms, task.ended_at_ms);
    let mut spans = vec![
        prefix,
        icon,
        " ".into(),
        if is_selected {
            name.bold()
        } else {
            name.into()
        },
        format!(" · {elapsed}").dim(),
    ];
    if let Some(progress) = task.progress_message.as_deref()
        && task.status == McpTaskStatus::Running
    {
        spans.push(format!(" · {}", truncate_text(progress, 32)).cyan());
    } else {
        let status_label = match task.status {
            McpTaskStatus::Running => " (running)".cyan(),
            McpTaskStatus::Completed => " (done)".green(),
            McpTaskStatus::Failed => " (failed)".red(),
            McpTaskStatus::Killed => " (stopped)".dim(),
        };
        spans.push(status_label);
    }
    Line::from(spans)
}

fn build_detail_lines(
    view: &TasksView,
    detail: &TaskDetailScreen,
    max_width: usize,
    max_rows: usize,
) -> Vec<Line<'static>> {
    match detail {
        TaskDetailScreen::Shell {
            process_id,
            loading,
            output,
            total_bytes,
            truncated,
            error,
            scroll,
            ..
        } => build_shell_detail_lines(
            view,
            process_id,
            *loading,
            output,
            *total_bytes,
            *truncated,
            error.as_deref(),
            *scroll,
            max_width,
            max_rows,
        ),
        TaskDetailScreen::Agent {
            agent_id,
            loading,
            transcript,
            error,
            scroll,
        } => build_agent_detail_lines(
            view,
            agent_id,
            *loading,
            transcript,
            error.as_deref(),
            *scroll,
            max_width,
            max_rows,
        ),
        TaskDetailScreen::Mcp {
            task_id,
            loading,
            output,
            total_bytes,
            truncated,
            error,
            scroll,
        } => build_mcp_detail_lines(
            view,
            task_id,
            *loading,
            output,
            *total_bytes,
            *truncated,
            error.as_deref(),
            *scroll,
            max_width,
            max_rows,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn build_shell_detail_lines(
    view: &TasksView,
    process_id: &str,
    loading: bool,
    output: &str,
    total_bytes: u64,
    truncated: bool,
    error: Option<&str>,
    scroll: usize,
    max_width: usize,
    max_rows: usize,
) -> Vec<Line<'static>> {
    let shell = view.shells.iter().find(|s| s.process_id == process_id);
    let mut header = vec![truncate_line_with_ellipsis_if_overflow(
        Line::from(vec![
            "Shell details · ".bold(),
            format!("pid {process_id}").dim(),
            " · ".dim(),
            if shell.is_some() {
                "running".cyan().bold()
            } else {
                "exited".dim().bold()
            },
        ]),
        max_width,
    )];

    if let Some(shell) = shell {
        header.push(truncate_line_with_ellipsis_if_overflow(
            Line::from(vec![
                "Command: ".dim(),
                shell
                    .command
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .into(),
            ]),
            max_width,
        ));
        let mut meta = vec![format!("cwd {}", shell.cwd.render_for_ui())];
        if let Some(started_at) = shell.started_at_ms {
            meta.push(format!(
                "runtime {}",
                format_elapsed_ms(started_at, /*ended_at_ms*/ None)
            ));
        }
        if total_bytes > 0 {
            meta.push(format!("output {}", format_bytes(total_bytes)));
        }
        header.push(truncate_line_with_ellipsis_if_overflow(
            Line::from(meta.join(" · ").dim()),
            max_width,
        ));
        if let Some(path) = shell.output_file.as_deref() {
            header.push(truncate_line_with_ellipsis_if_overflow(
                Line::from(vec!["Log: ".dim(), path.to_string().dim()]),
                max_width,
            ));
        }
    }
    header.push(Line::from(""));

    let mut body = Vec::new();
    if let Some(err) = error {
        body.push(truncate_line_with_ellipsis_if_overflow(
            Line::from(vec!["Error: ".red(), err.to_string().red()]),
            max_width,
        ));
    } else if loading && output.is_empty() {
        body.push(Line::from("Loading output…".dim()));
    } else if output.trim().is_empty() {
        body.push(Line::from("No output recorded yet.".dim()));
    } else {
        if truncated {
            body.push(Line::from(
                format!("… showing tail of {} …", format_bytes(total_bytes)).dim(),
            ));
        }
        for line in output.lines() {
            body.push(truncate_line_with_ellipsis_if_overflow(
                Line::from(line.to_string()),
                max_width,
            ));
        }
    }

    finalize_detail_screen(
        view,
        header,
        body,
        scroll,
        shell.is_some(),
        max_width,
        max_rows,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_agent_detail_lines(
    view: &TasksView,
    agent_id: &str,
    loading: bool,
    transcript: &[codex_app_server_protocol::SubagentTranscriptEntry],
    error: Option<&str>,
    scroll: usize,
    max_width: usize,
    max_rows: usize,
) -> Vec<Line<'static>> {
    let Some(task) = view.agents.iter().find(|t| t.agent_id == agent_id) else {
        view.last_detail_max_scroll.set(0);
        return vec![
            Line::from("Subagent not found.".red()),
            Line::from("Press Esc to go back.".dim()),
        ];
    };
    let is_running = task.status == SubagentTaskStatus::Running;
    let status_span = match task.status {
        SubagentTaskStatus::Running => "running".cyan().bold(),
        SubagentTaskStatus::Completed => "completed".green().bold(),
        SubagentTaskStatus::Failed => "failed".red().bold(),
        SubagentTaskStatus::Killed => "stopped".dim().bold(),
    };
    let title = task.name.as_deref().unwrap_or(task.agent_type.as_str());
    let mut header = vec![
        truncate_line_with_ellipsis_if_overflow(
            Line::from(vec![
                "Agent details · ".bold(),
                title.to_string().bold(),
                format!(" ({}) · ", task.agent_type).dim(),
                status_span,
            ]),
            max_width,
        ),
        truncate_line_with_ellipsis_if_overflow(
            Line::from(vec!["Task: ".dim(), task.description.clone().into()]),
            max_width,
        ),
        truncate_line_with_ellipsis_if_overflow(
            Line::from(
                format!(
                    "{} tools · {} tokens · {}",
                    task.tool_use_count,
                    format_compact_tokens(task.total_tokens),
                    format_elapsed_ms(task.started_at_ms, task.ended_at_ms)
                )
                .dim(),
            ),
            max_width,
        ),
        Line::from(""),
    ];

    let mut body = Vec::new();
    if let Some(err) = error {
        body.push(truncate_line_with_ellipsis_if_overflow(
            Line::from(vec!["Error: ".red(), err.to_string().red()]),
            max_width,
        ));
    } else if loading && transcript.is_empty() && task.recent_activities.is_empty() {
        body.push(Line::from("Loading transcript…".dim()));
    } else {
        if !task.recent_activities.is_empty() && is_running {
            body.push(Line::from("Progress".dim().bold()));
            let count = task.recent_activities.len();
            for (idx, act) in task.recent_activities.iter().enumerate() {
                let is_latest = idx + 1 == count;
                let line = if is_latest {
                    Line::from(vec!["  › ".cyan(), act.clone().into()])
                } else {
                    Line::from(vec!["    ".into(), act.clone().dim()])
                };
                body.push(truncate_line_with_ellipsis_if_overflow(line, max_width));
            }
            body.push(Line::from(""));
        }
        if !transcript.is_empty() {
            body.push(Line::from("Transcript".dim().bold()));
            for entry in transcript {
                let role_label = if entry.role == "assistant" {
                    "assistant: ".cyan()
                } else {
                    "user: ".dim()
                };
                for (idx, line_str) in entry.text.lines().take(6).enumerate() {
                    let prefix = if idx == 0 {
                        role_label.clone()
                    } else {
                        "  ".into()
                    };
                    body.push(truncate_line_with_ellipsis_if_overflow(
                        Line::from(vec![prefix, line_str.to_string().into()]),
                        max_width,
                    ));
                }
            }
        } else if let Some(result) = task.result_preview.as_deref() {
            body.push(Line::from("Result".dim().bold()));
            for line_str in result.lines().take(10) {
                body.push(truncate_line_with_ellipsis_if_overflow(
                    Line::from(line_str.to_string()),
                    max_width,
                ));
            }
        } else if let Some(err) = task.error.as_deref() {
            body.push(truncate_line_with_ellipsis_if_overflow(
                Line::from(vec!["Error: ".red(), err.to_string().red()]),
                max_width,
            ));
        } else if !is_running {
            body.push(Line::from("No transcript entries recorded.".dim()));
        }
    }

    if let Some(wt) = task.worktree_path.as_deref() {
        header.insert(
            header.len().saturating_sub(1),
            truncate_line_with_ellipsis_if_overflow(
                Line::from(vec!["Worktree: ".dim(), wt.to_string().cyan()]),
                max_width,
            ),
        );
    }

    finalize_detail_screen(view, header, body, scroll, is_running, max_width, max_rows)
}

#[allow(clippy::too_many_arguments)]
fn build_mcp_detail_lines(
    view: &TasksView,
    task_id: &str,
    loading: bool,
    output: &str,
    total_bytes: u64,
    truncated: bool,
    error: Option<&str>,
    scroll: usize,
    max_width: usize,
    max_rows: usize,
) -> Vec<Line<'static>> {
    let Some(task) = view.mcp_tasks.iter().find(|t| t.task_id == task_id) else {
        view.last_detail_max_scroll.set(0);
        return vec![
            Line::from("MCP task not found.".red()),
            Line::from("Press Esc to go back.".dim()),
        ];
    };
    let is_running = task.status == McpTaskStatus::Running;
    let status_span = match task.status {
        McpTaskStatus::Running => "running".cyan().bold(),
        McpTaskStatus::Completed => "completed".green().bold(),
        McpTaskStatus::Failed => "failed".red().bold(),
        McpTaskStatus::Killed => "stopped".dim().bold(),
    };
    let mut header = vec![truncate_line_with_ellipsis_if_overflow(
        Line::from(vec![
            "MCP task details · ".bold(),
            format!("{}/{}", task.server, task.tool).cyan().bold(),
            " · ".dim(),
            status_span,
        ]),
        max_width,
    )];

    let mut meta = vec![
        format!("id {}", truncate_text(&task.task_id, 16)),
        format!(
            "runtime {}",
            format_elapsed_ms(task.started_at_ms, task.ended_at_ms)
        ),
    ];
    if total_bytes > 0 {
        meta.push(format!("output {}", format_bytes(total_bytes)));
    }
    header.push(truncate_line_with_ellipsis_if_overflow(
        Line::from(meta.join(" · ").dim()),
        max_width,
    ));

    if let Some(args) = task.arguments_preview.as_deref()
        && !args.trim().is_empty()
    {
        header.push(truncate_line_with_ellipsis_if_overflow(
            Line::from(vec!["Args: ".dim(), truncate_text(args, 100).dim()]),
            max_width,
        ));
    }

    if let Some(progress) = task.progress_message.as_deref()
        && is_running
    {
        header.push(truncate_line_with_ellipsis_if_overflow(
            Line::from(vec!["Progress: ".dim(), progress.to_string().cyan()]),
            max_width,
        ));
    }

    if let Some(path) = task.output_file.as_deref() {
        header.push(truncate_line_with_ellipsis_if_overflow(
            Line::from(vec!["Log: ".dim(), path.to_string().dim()]),
            max_width,
        ));
    }
    header.push(Line::from(""));

    let mut body = Vec::new();
    if let Some(err) = error {
        body.push(truncate_line_with_ellipsis_if_overflow(
            Line::from(vec!["Error: ".red(), err.to_string().red()]),
            max_width,
        ));
    } else if loading && output.is_empty() {
        body.push(Line::from("Loading MCP task output…".dim()));
    } else if !output.trim().is_empty() {
        if truncated {
            body.push(Line::from(
                format!("… showing tail of {} …", format_bytes(total_bytes)).dim(),
            ));
        }
        for line in output.lines() {
            body.push(truncate_line_with_ellipsis_if_overflow(
                Line::from(line.to_string()),
                max_width,
            ));
        }
    } else if let Some(err) = task.error.as_deref() {
        body.push(truncate_line_with_ellipsis_if_overflow(
            Line::from(vec!["Error: ".red(), err.to_string().red()]),
            max_width,
        ));
    } else if is_running {
        body.push(Line::from("Waiting for MCP server response…".dim()));
    } else {
        body.push(Line::from("No output recorded.".dim()));
    }

    finalize_detail_screen(view, header, body, scroll, is_running, max_width, max_rows)
}

fn finalize_detail_screen(
    view: &TasksView,
    mut lines: Vec<Line<'static>>,
    body: Vec<Line<'static>>,
    scroll: usize,
    can_stop: bool,
    max_width: usize,
    max_rows: usize,
) -> Vec<Line<'static>> {
    let footer_rows = 2usize;
    let body_budget = max_rows
        .min(MAX_CONTENT_ROWS)
        .saturating_sub(lines.len())
        .saturating_sub(footer_rows)
        .max(1);
    let max_scroll = body.len().saturating_sub(body_budget);
    view.last_detail_max_scroll.set(max_scroll);
    let clamped_scroll = scroll.min(max_scroll);

    lines.extend(body.into_iter().skip(clamped_scroll).take(body_budget));
    lines.push(Line::from(""));

    let mut hints = vec!["↑/↓".bold(), " scroll · ".dim()];
    if can_stop {
        hints.extend(["x".bold(), " stop · ".dim()]);
    }
    hints.extend([
        "r".bold(),
        " refresh · ".dim(),
        "←/Esc".bold(),
        " back · ".dim(),
        "q".bold(),
        " close".dim(),
    ]);
    lines.push(truncate_line_with_ellipsis_if_overflow(
        Line::from(hints),
        max_width,
    ));
    lines
}
