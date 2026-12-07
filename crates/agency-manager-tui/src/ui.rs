//! Ratatui rendering for the agency-manager dashboard.

use promptui_core::theme::Theme;
use promptui_core::widgets::scrollbar::Scrollbar;
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{
    Block, Borders, Cell, Clear, Paragraph, Row, Table, TableState, Widget, Wrap,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use agency_manager_core::install::LinkState;
use agency_manager_core::ops::UpstreamGroup;
use agency_manager_core::registry::Origin;
use agency_manager_core::status::AssetStatus;

use crate::app::{App, ConfirmAction, FieldKind, Form, Mode, Tab, origin_label};
use crate::viewer::Viewer;

/// Full-width heavy rule used between major dashboard sections.
const HEAVY_RULE: &str = "━";
/// Light rule used inside the viewer modal.
const LIGHT_RULE: &str = "─";
/// Horizontal space between tab labels.
const TAB_GAP: u16 = 2;
/// Height of the detail pane, including its title rule.
const DETAIL_HEIGHT: u16 = 10;
/// How many wrapped description lines the compact detail pane shows.
const DESCRIPTION_LINES: usize = 3;
/// How many rows stay visible below the selected row so the next assets can
/// be previewed before the selection reaches them.
const TABLE_LOOKAHEAD: usize = 3;

pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    if app.mode == Mode::Init {
        draw_init(frame, app, area);
        frame.render_widget(&app.notice, area);
        return;
    }

    let filter_height = if app.mode == Mode::Filter { 1 } else { 0 };
    let tab_labels = app.tab_labels();
    let tab_height = tab_bar_height(&tab_labels, area.width);
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(tab_height),
            Constraint::Length(filter_height),
            Constraint::Length(1),
            Constraint::Min(5),
            Constraint::Length(DETAIL_HEIGHT),
            Constraint::Length(1),
            Constraint::Length(2),
        ])
        .split(area);

    draw_header(frame, app, chunks[0]);
    draw_tabs(frame, app, &tab_labels, chunks[1]);
    if app.mode == Mode::Filter {
        app.filter.set_focused(true);
        frame.render_widget(&app.filter, chunks[2]);
        // promptui's TextField paints its own element background. The
        // dashboard is intentionally transparent so the terminal background
        // shows through; keep the field's text and cursor, drop only its bg.
        reset_background(frame.buffer_mut(), chunks[2]);
    }
    draw_rule(frame, chunks[3], app.theme, None);
    draw_table(frame, app, chunks[4]);
    draw_detail(frame, app, chunks[5]);
    draw_rule(frame, chunks[6], app.theme, None);
    draw_keybar(frame, app, chunks[7]);

    match app.mode {
        Mode::Help => draw_help(frame, app, area),
        Mode::Form => {
            if let Some(form) = &app.form {
                draw_form(frame, app, form, area);
            }
        }
        Mode::Confirm => {
            if let Some(confirm) = &app.confirm {
                let wizard = matches!(confirm.action, ConfirmAction::Wizard(_));
                draw_confirm(frame, app, &confirm.prompt, wizard, area);
            }
        }
        Mode::Upstreams => draw_upstreams(frame, app, area),
        Mode::Viewer => draw_viewer(frame, app, area),
        _ => {}
    }

    frame.render_widget(&app.notice, area);
}

fn draw_header(frame: &mut Frame, app: &App, area: Rect) {
    let spans = vec![
        Span::styled(
            "agency-manager",
            Style::default()
                .fg(app.theme.primary)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("  ", Style::default()),
        Span::styled(
            app.ctx.paths.root().display().to_string(),
            Style::default().fg(app.theme.text_muted),
        ),
        Span::styled("  →  ", Style::default().fg(app.theme.border)),
        Span::styled(
            app.ctx.paths.dest().display().to_string(),
            Style::default().fg(app.theme.text_muted),
        ),
        Span::styled(
            if app.ctx.offline { "  offline" } else { "" },
            Style::default().fg(app.theme.warning),
        ),
    ];
    let mut spans = spans;
    if let Some(network) = &app.network {
        let meter = network_meter(network.frame, 12);
        spans.push(Span::styled(
            format!(
                "  {} {} [{}] {}s",
                app.spinner.frame(),
                network.label,
                meter,
                network.elapsed_secs()
            ),
            Style::default().fg(app.theme.info),
        ));
    } else if app.busy {
        spans.push(Span::styled(
            format!("  {} working", app.spinner.frame()),
            Style::default().fg(app.theme.info),
        ));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// A moving block in a trough, indicating indeterminate network progress.
fn network_meter(frame: u64, width: usize) -> String {
    let cycle = width + 6;
    let head = (frame as usize) % cycle;
    let mut meter = String::with_capacity(width);
    for position in 0..width {
        let block = position < head.min(width) && position + 4 >= head;
        meter.push(if block { '█' } else { '░' });
    }
    meter
}

/// How many rows the tab bar needs at this terminal width.
fn tab_bar_height(labels: &[(Tab, String)], width: u16) -> u16 {
    if width == 0 {
        return 1;
    }
    let total: u16 = labels
        .iter()
        .map(|(_, label)| UnicodeWidthStr::width(label.as_str()) as u16)
        .sum::<u16>()
        + TAB_GAP * labels.len().saturating_sub(1) as u16;
    total.div_ceil(width).clamp(1, 2)
}

fn draw_tabs(frame: &mut Frame, app: &App, labels: &[(Tab, String)], area: Rect) {
    if area.height == 0 || area.width == 0 {
        return;
    }
    let buffer = frame.buffer_mut();
    let mut x = area.x;
    let mut y = area.y;
    for (tab, label) in labels {
        let width = UnicodeWidthStr::width(label.as_str()) as u16;
        if x > area.x && x.saturating_add(width) > area.right() {
            x = area.x;
            y = y.saturating_add(1);
            if y >= area.bottom() {
                break;
            }
        }
        let style = if *tab == app.tab {
            Style::default()
                .fg(app.theme.primary)
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
        } else {
            Style::default().fg(app.theme.text_muted)
        };
        buffer.set_stringn(x, y, label, width as usize, style);
        x = x.saturating_add(width).saturating_add(TAB_GAP);
    }
}

/// Draw a full-width horizontal rule, optionally with a title in the rule.
fn draw_rule(frame: &mut Frame, area: Rect, theme: Theme, title: Option<&str>) {
    if area.height == 0 || area.width == 0 {
        return;
    }
    let rule_style = Style::default().fg(theme.border);
    let mut spans = Vec::new();
    let mut used = 0u16;

    if let Some(title) = title {
        spans.push(Span::styled(format!("{HEAVY_RULE} "), rule_style));
        used = used.saturating_add(2);
        let title = truncate_display(title, area.width.saturating_sub(4) as usize);
        let title_width = UnicodeWidthStr::width(title.as_str()) as u16;
        spans.push(Span::styled(
            title,
            Style::default()
                .fg(theme.primary)
                .add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::styled(format!(" {HEAVY_RULE}"), rule_style));
        used = used.saturating_add(title_width).saturating_add(2);
    }

    let remaining = area.width.saturating_sub(used);
    if remaining > 0 {
        spans.push(Span::styled(
            HEAVY_RULE.repeat(remaining as usize),
            rule_style,
        ));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// The first visible row, keeping up to `lookahead` rows below the selection
/// in view.
///
/// The view never scrolls past the end of the list, so the last rows fill the
/// bottom of the viewport instead of leaving blank space below them.
fn first_visible_row(selected: usize, rows: usize, viewport: usize, lookahead: usize) -> usize {
    if viewport == 0 || rows <= viewport {
        return 0;
    }
    let selected = selected.min(rows - 1);
    let lookahead = lookahead.min(viewport - 1);
    let last_visible = selected.saturating_add(1).saturating_add(lookahead);
    last_visible.saturating_sub(viewport).min(rows - viewport)
}

fn draw_table(frame: &mut Frame, app: &App, area: Rect) {
    let visible = app.visible_indices();
    if visible.is_empty() {
        let text = if app.statuses.is_empty() {
            "No assets yet. Press a to vendor one, n to author one, o to adopt an existing one."
                .to_string()
        } else if app.tab == Tab::All {
            "No asset matches the filter.".to_string()
        } else {
            "No assets in this tab. Press Tab to see all kinds.".to_string()
        };
        frame.render_widget(
            Paragraph::new(text)
                .style(Style::default().fg(app.theme.text_muted))
                .alignment(Alignment::Center),
            area,
        );
        return;
    }

    let header = Row::new([
        Cell::from("KIND"),
        Cell::from("NAME"),
        Cell::from("ORIGIN"),
        Cell::from("LINK"),
        Cell::from("REV"),
        Cell::from("BEHIND"),
        Cell::from("PATH"),
    ])
    .style(
        Style::default()
            .fg(app.theme.text_muted)
            .add_modifier(Modifier::BOLD),
    );

    let rows: Vec<Row> = visible
        .iter()
        .filter_map(|index| app.statuses.get(*index))
        .map(|status| row_for(status, app.theme))
        .collect();
    let row_count = rows.len();

    let widths = [
        Constraint::Length(7),
        Constraint::Length(26),
        Constraint::Length(12),
        Constraint::Length(13),
        Constraint::Length(9),
        Constraint::Length(10),
        Constraint::Min(16),
    ];

    let table = Table::new(rows, widths)
        .header(header)
        .row_highlight_style(
            Style::default()
                .bg(Color::Black)
                .fg(app.theme.primary)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("› ");

    let mut state = TableState::default();
    state.select(Some(app.selected));
    // The table renders its header as one row above the rows area.
    let viewport = area.height.saturating_sub(1) as usize;
    *state.offset_mut() = first_visible_row(app.selected, row_count, viewport, TABLE_LOOKAHEAD);
    frame.render_stateful_widget(table, area, &mut state);
}

fn row_for(status: &AssetStatus, theme: Theme) -> Row<'static> {
    let origin = if !status.registered {
        ("unregistered", theme.warning)
    } else if status.is_repo() {
        if status.repo_error().is_some() {
            ("faulty", theme.error)
        } else if status.repo_status().is_some() {
            ("empty", theme.warning)
        } else {
            ("repo", theme.warning)
        }
    } else if status.is_vendored() {
        ("vendored", theme.secondary)
    } else {
        ("authored", theme.success)
    };

    let (link, link_color) = if status.is_repo() {
        ("-", theme.text_muted)
    } else {
        match &status.link {
            LinkState::Linked => ("linked", theme.success),
            LinkState::Unlinked => ("unlinked", theme.warning),
            LinkState::Broken => ("broken", theme.error),
            LinkState::ForeignDir => ("foreign-dir", theme.error),
            LinkState::ForeignSymlink => ("foreign-link", theme.error),
        }
    };

    let rev = match &status.origin {
        Origin::Vendored { rev, .. } => rev.chars().take(7).collect::<String>(),
        Origin::Repo { .. } | Origin::Authored => "-".to_string(),
    };

    let behind = status.behind_label();
    let behind_color = if behind == "0/0" || behind == "-" {
        theme.text_muted
    } else if behind.ends_with("/0") {
        theme.warning
    } else {
        theme.error
    };

    let path = match &status.origin {
        Origin::Vendored { repo, path, .. } | Origin::Repo { repo, path, .. } => {
            if path == "." {
                repo.clone()
            } else {
                format!("{repo}:{path}")
            }
        }
        Origin::Authored => status.source.clone(),
    };

    let name = if status.logical_name() == status.id {
        status.id.clone()
    } else {
        format!("{} ({})", status.id, status.logical_name())
    };

    Row::new([
        Cell::from(Span::styled(
            status.kind.to_string(),
            Style::default().fg(theme.primary),
        )),
        Cell::from(name),
        Cell::from(Span::styled(origin.0, Style::default().fg(origin.1))),
        Cell::from(Span::styled(link, Style::default().fg(link_color))),
        Cell::from(rev),
        Cell::from(Span::styled(behind, Style::default().fg(behind_color))),
        Cell::from(Span::styled(path, Style::default().fg(theme.text_muted))),
    ])
}

fn draw_detail(frame: &mut Frame, app: &App, area: Rect) {
    if area.height == 0 || area.width == 0 {
        return;
    }
    let title_row = Rect::new(area.x, area.y, area.width, 1);
    let content = Rect::new(
        area.x.saturating_add(1),
        area.y.saturating_add(1),
        area.width.saturating_sub(2),
        area.height.saturating_sub(1),
    );

    let Some(status) = app.selected_status() else {
        draw_rule(frame, title_row, app.theme, Some("details"));
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "No asset selected.",
                Style::default().fg(app.theme.text_muted),
            ))),
            content,
        );
        return;
    };

    let title = format!("details · {} · {}", status.label(), origin_label(status));
    draw_rule(frame, title_row, app.theme, Some(&title));

    let paragraph = Paragraph::new(detail_text(status, app.theme, content.width as usize))
        .wrap(Wrap { trim: false });
    frame.render_widget(paragraph, content);
}

/// The compact detail pane: a short description plus the essential facts.
///
/// Repository, path, branch, revision and managed path are intentionally kept
/// in the viewer modal, not here, so a long description cannot push the facts
/// out of the pane.
fn detail_text(status: &AssetStatus, theme: Theme, width: usize) -> Text<'static> {
    let mut lines: Vec<Line<'static>> = description_lines(status.description.as_deref(), width)
        .into_iter()
        .map(|line| Line::from(Span::styled(line, Style::default().fg(theme.text))))
        .collect();
    lines.push(Line::from(""));

    let (origin, origin_color) = origin_badge(status, theme);
    let (link, link_color) = link_badge(&status.link, theme);
    lines.push(Line::from(vec![
        Span::styled("origin  ", Style::default().fg(theme.text_muted)),
        Span::styled(origin, Style::default().fg(origin_color)),
        Span::styled("    link  ", Style::default().fg(theme.text_muted)),
        Span::styled(link, Style::default().fg(link_color)),
    ]));

    lines.push(fact_line(
        theme,
        "source",
        truncate_display(&status.source, width.saturating_sub(8)),
        theme.text,
    ));

    let mut version_spans = Vec::new();
    if let Some(version) = &status.version {
        version_spans.push(Span::styled(
            "version  ",
            Style::default().fg(theme.text_muted),
        ));
        version_spans.push(Span::styled(
            truncate_display(version, width.saturating_sub(9)),
            Style::default().fg(theme.text),
        ));
    }
    if status.is_vendored() {
        if !version_spans.is_empty() {
            version_spans.push(Span::styled("    ", Style::default()));
        }
        version_spans.push(Span::styled(
            "upstream  ",
            Style::default().fg(theme.text_muted),
        ));
        version_spans.push(Span::styled(
            truncate_display(&status.behind_label(), width.saturating_sub(10)),
            Style::default().fg(if status.is_outdated() {
                theme.warning
            } else {
                theme.text
            }),
        ));
    }
    if !version_spans.is_empty() {
        lines.push(Line::from(version_spans));
    }

    if let Some(note) = &status.note {
        lines.push(fact_line(
            theme,
            "note",
            truncate_display(note, width.saturating_sub(6)),
            theme.warning,
        ));
    }

    Text::from(lines)
}

fn fact_line(theme: Theme, label: &str, value: String, color: Color) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{label:<8}"), Style::default().fg(theme.text_muted)),
        Span::styled(value, Style::default().fg(color)),
    ])
}

fn origin_badge(status: &AssetStatus, theme: Theme) -> (&'static str, Color) {
    if !status.registered {
        ("unregistered", theme.warning)
    } else if status.is_repo() {
        if status.repo_error().is_some() {
            ("faulty", theme.error)
        } else if status.repo_status().is_some() {
            ("empty", theme.warning)
        } else {
            ("repo", theme.warning)
        }
    } else if status.is_vendored() {
        ("vendored", theme.secondary)
    } else {
        ("authored", theme.success)
    }
}

fn link_badge(link: &LinkState, theme: Theme) -> (&'static str, Color) {
    match link {
        LinkState::Linked => ("linked", theme.success),
        LinkState::Unlinked => ("unlinked", theme.warning),
        LinkState::Broken => ("broken", theme.error),
        LinkState::ForeignDir => ("foreign directory", theme.error),
        LinkState::ForeignSymlink => ("foreign symlink", theme.error),
    }
}

/// Wrap a description, keeping at most [`DESCRIPTION_LINES`] visual lines.
fn description_lines(description: Option<&str>, width: usize) -> Vec<String> {
    let text = description.unwrap_or("(no description)");
    let mut lines = wrapped_text(text, width);
    if lines.len() > DESCRIPTION_LINES {
        lines.truncate(DESCRIPTION_LINES);
        if let Some(last) = lines.pop() {
            lines.push(with_ellipsis(&last, width));
        }
    }
    lines
}

/// Collapse whitespace, then word-wrap to `width` columns.
fn wrapped_text(text: &str, width: usize) -> Vec<String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return vec![String::new()];
    }
    let width = width.max(1) as u16;
    promptui_core::widgets::word_wrap::wrap_line_strs(&text, width)
        .into_iter()
        .map(|line| line.trim_end().to_string())
        .collect()
}

/// Wrap one logical line without collapsing its internal spacing.
fn wrapped_line(line: &str, width: usize) -> Vec<String> {
    if line.is_empty() {
        return vec![String::new()];
    }
    let width = width.max(1) as u16;
    promptui_core::widgets::word_wrap::wrap_line_strs(line, width)
        .into_iter()
        .map(|segment| segment.trim_end().to_string())
        .collect()
}

fn with_ellipsis(line: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    let line = line.trim_end();
    if UnicodeWidthStr::width(line) < width {
        return format!("{line}…");
    }
    let mut out = String::new();
    let mut used = 0usize;
    for ch in line.chars() {
        let char_width = ch.width().unwrap_or(0);
        if used + char_width > width.saturating_sub(1) {
            break;
        }
        out.push(ch);
        used += char_width;
    }
    out.push('…');
    out
}

fn truncate_display(text: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    if UnicodeWidthStr::width(text) <= width {
        return text.to_string();
    }
    let mut out = String::new();
    let mut used = 0usize;
    for ch in text.chars() {
        let char_width = ch.width().unwrap_or(0);
        if used + char_width > width.saturating_sub(1) {
            break;
        }
        out.push(ch);
        used += char_width;
    }
    out.push('…');
    out
}

/// promptui widgets such as TextField paint their own background. Keep their
/// glyphs and foreground styles but let the terminal background show through.
fn reset_background(buffer: &mut Buffer, area: Rect) {
    for y in area.y..area.y + area.height {
        for x in area.x..area.x + area.width {
            if let Some(cell) = buffer.cell_mut((x, y)) {
                cell.set_bg(Color::Reset);
            }
        }
    }
}

fn draw_keybar(frame: &mut Frame, app: &App, area: Rect) {
    let lines = if app.mode == Mode::Filter {
        vec![Line::from(vec![
            Span::styled("Enter", key_style(app.theme)),
            Span::raw(" apply filter   "),
            Span::styled("Esc", key_style(app.theme)),
            Span::raw(" clear filter"),
        ])]
    } else if app.mode == Mode::Viewer {
        vec![Line::from(vec![
            Span::raw(" "),
            Span::styled("j/k", key_style(app.theme)),
            Span::raw(" scroll   "),
            Span::styled("PgUp/PgDn", key_style(app.theme)),
            Span::raw(" page   "),
            Span::styled("g/G", key_style(app.theme)),
            Span::raw(" top / bottom   "),
            Span::styled("q/Esc", key_style(app.theme)),
            Span::raw(" close"),
        ])]
    } else {
        vec![
            Line::from(vec![
                Span::raw(" "),
                Span::styled("a", key_style(app.theme)),
                Span::raw(" add   "),
                Span::styled("n", key_style(app.theme)),
                Span::raw(" new   "),
                Span::styled("u", key_style(app.theme)),
                Span::raw(" update   "),
                Span::styled("U", key_style(app.theme)),
                Span::raw(" all   "),
                Span::styled("s", key_style(app.theme)),
                Span::raw(" sync   "),
                Span::styled("S", key_style(app.theme)),
                Span::raw(" all   "),
                Span::styled("i", key_style(app.theme)),
                Span::raw(" install   "),
                Span::styled("I", key_style(app.theme)),
                Span::raw(" all"),
            ]),
            Line::from(vec![
                Span::raw(" "),
                Span::styled("x", key_style(app.theme)),
                Span::raw(" uninstall   "),
                Span::styled("o", key_style(app.theme)),
                Span::raw(" adopt   "),
                Span::styled("d", key_style(app.theme)),
                Span::raw(" remove   "),
                Span::styled("e", key_style(app.theme)),
                Span::raw(" edit   "),
                Span::styled("Enter", key_style(app.theme)),
                Span::raw(" view   "),
                Span::styled("Tab", key_style(app.theme)),
                Span::raw(" tabs   "),
                Span::styled("/", key_style(app.theme)),
                Span::raw(" filter   "),
                Span::styled("v", key_style(app.theme)),
                Span::raw(" upstreams   "),
                Span::styled("?", key_style(app.theme)),
                Span::raw(" help   "),
                Span::styled("q", key_style(app.theme)),
                Span::raw(" quit"),
            ]),
        ]
    };
    frame.render_widget(Paragraph::new(lines), area);
}

fn key_style(theme: Theme) -> Style {
    Style::default()
        .fg(theme.primary)
        .add_modifier(Modifier::BOLD)
}

fn draw_help(frame: &mut Frame, app: &App, area: Rect) {
    let rect = centered(area, 80, 24);
    frame.render_widget(Clear, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.primary))
        .title(" agency-manager keys ");
    let text = vec![
        Line::from(""),
        Line::from("  a          vendor assets                n   new authored asset"),
        Line::from("  u / U      update selected / scope      s / S   sync selected / scope"),
        Line::from("  i / I      link selected / scope        x   unlink selected"),
        Line::from("  d          remove selected              o   adopt an existing asset"),
        Line::from("  e          edit primary file            Enter  open the asset viewer"),
        Line::from("  Tab        next tab (All, Skills, Plugins, Agents)"),
        Line::from("  r          refresh status               /   text filter"),
        Line::from("  v          upstream overview            ?   this help"),
        Line::from("  j/k ↑/↓    move                         g/G top / bottom"),
        Line::from("  q          quit"),
        Line::from(""),
        Line::from("  In the viewer: j/k or ↑/↓ scroll, PgUp/PgDn page, g/G top/bottom,"),
        Line::from("  q/Esc close. The detail pane keeps the essentials; the viewer shows"),
        Line::from("  the primary file and its full path."),
        Line::from(""),
        Line::from("  Tabs scope U/S/I to the active kind; All covers every kind."),
        Line::from("  Kinds: skills (SKILL.md), agents (*.md), plugins (package.json)."),
        Line::from("  BEHIND is repo/path: commits on the branch, and those touching the asset."),
        Line::from(""),
        Line::from("  Press any key to close."),
    ];
    frame.render_widget(Paragraph::new(text).block(block), rect);
}

fn draw_upstreams(frame: &mut Frame, app: &App, area: Rect) {
    let height = (app.upstreams.len() as u16 + 8).clamp(10, area.height);
    let rect = centered(area, 100, height);
    frame.render_widget(Clear, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.primary))
        .title(format!(" upstreams · {} ", app.upstreams.len()));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(3), Constraint::Length(2)])
        .split(inner);

    if app.upstreams.is_empty() {
        frame.render_widget(
            Paragraph::new("No upstream repositories yet.")
                .style(Style::default().fg(app.theme.text_muted))
                .alignment(Alignment::Center),
            chunks[0],
        );
    } else {
        let rows: Vec<Row> = app
            .upstreams
            .iter()
            .map(|group| upstream_row(group, app.theme))
            .collect();
        let table = Table::new(
            rows,
            [
                Constraint::Min(40),
                Constraint::Length(8),
                Constraint::Length(8),
            ],
        )
        .header(
            Row::new([
                Cell::from("REPO"),
                Cell::from("ASSETS"),
                Cell::from("LINKED"),
            ])
            .style(
                Style::default()
                    .fg(app.theme.text_muted)
                    .add_modifier(Modifier::BOLD),
            ),
        )
        .row_highlight_style(
            Style::default()
                .bg(Color::Black)
                .fg(app.theme.primary)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("› ");

        let mut state = TableState::default();
        state.select(Some(app.upstream_selected));
        frame.render_stateful_widget(table, chunks[0], &mut state);
    }

    let hint = if app.upstreams.is_empty() {
        "Esc close"
    } else {
        "Enter unlink every asset from the selected upstream · r refresh · Esc close"
    };
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            hint,
            Style::default().fg(app.theme.text_muted),
        )))
        .alignment(Alignment::Center),
        chunks[1],
    );
}

fn upstream_row(group: &UpstreamGroup, theme: Theme) -> Row<'static> {
    let linked = group.linked_count();
    let linked_color = if linked > 0 {
        theme.success
    } else {
        theme.text_muted
    };
    Row::new([
        Cell::from(Span::styled(
            group.repo.clone(),
            Style::default().fg(theme.text),
        )),
        Cell::from(group.asset_count().to_string()),
        Cell::from(Span::styled(
            linked.to_string(),
            Style::default().fg(linked_color),
        )),
    ])
}

fn draw_form(frame: &mut Frame, app: &App, form: &Form, area: Rect) {
    let height = (form.fields.len() as u16 + 6).min(area.height);
    let rect = centered(area, 78, height);
    frame.render_widget(Clear, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.primary))
        .title(format!(" {} ", form.title));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let mut lines = Vec::new();
    for (index, field) in form.fields.iter().enumerate() {
        let active = index == form.active;
        let cursor = if active { "›" } else { " " };
        let value = if field.kind == FieldKind::Toggle {
            let check = if field.is_on() { "x" } else { " " };
            let label = if field.is_on() {
                field.placeholder
            } else {
                "vendor only; do not link (default)"
            };
            Span::styled(
                format!("[{check}] {label}"),
                Style::default().fg(app.theme.text),
            )
        } else if field.value.is_empty() {
            Span::styled(field.placeholder, Style::default().fg(app.theme.text_muted))
        } else {
            Span::styled(field.value.clone(), Style::default().fg(app.theme.text))
        };
        lines.push(Line::from(vec![
            Span::styled(
                format!("{cursor} {:<12}", field.label),
                Style::default().fg(if active {
                    app.theme.primary
                } else {
                    app.theme.text_muted
                }),
            ),
            value,
            if active && field.kind == FieldKind::Text {
                Span::styled("_", Style::default().fg(app.theme.primary))
            } else {
                Span::raw("")
            },
        ]));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        form.hint,
        Style::default().fg(app.theme.text_muted),
    )));

    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
}

fn draw_confirm(frame: &mut Frame, app: &App, prompt: &str, wizard: bool, area: Rect) {
    let rect = centered(area, 72, 7);
    frame.render_widget(Clear, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.warning))
        .title(if wizard { " setup " } else { " confirm " });
    let text = vec![
        Line::from(""),
        Line::from(prompt.to_string()),
        Line::from(""),
        Line::from(vec![
            Span::styled("y", key_style(app.theme)),
            Span::raw(" yes     "),
            Span::styled("n", key_style(app.theme)),
            Span::raw(" no"),
        ]),
    ];
    frame.render_widget(
        Paragraph::new(text).block(block).wrap(Wrap { trim: false }),
        rect,
    );
}

fn draw_init(frame: &mut Frame, app: &App, area: Rect) {
    let rect = centered(area, 76, 11);
    frame.render_widget(Clear, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.primary))
        .title(" agency-manager ");
    let text = vec![
        Line::from(""),
        Line::from(Span::styled(
            "No managed asset directory yet.",
            Style::default()
                .fg(app.theme.text)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(format!("  {}", app.ctx.paths.root().display())),
        Line::from(""),
        Line::from(vec![
            Span::styled("i", key_style(app.theme)),
            Span::raw(" initialize with agency.toml and a git repository     "),
            Span::styled("q", key_style(app.theme)),
            Span::raw(" quit"),
        ]),
        Line::from(Span::styled(
            "  You can install the agency-manager skill after initializing.",
            Style::default().fg(app.theme.text_muted),
        )),
    ];
    frame.render_widget(Paragraph::new(text).block(block), rect);
}

fn draw_viewer(frame: &mut Frame, app: &mut App, area: Rect) {
    let theme = app.theme;
    let Some(viewer) = &mut app.viewer else {
        return;
    };
    let width = area.width.saturating_sub(6);
    let height = area.height.saturating_sub(4);
    let rect = centered(area, width, height);
    frame.render_widget(Clear, rect);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.primary))
        .title(format!(" viewer · {} ", viewer.title));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(2),
            Constraint::Length(1),
        ])
        .split(inner);

    let facts = truncate_display(&viewer.facts, chunks[0].width as usize);
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            facts,
            Style::default().fg(theme.text).add_modifier(Modifier::BOLD),
        ))),
        chunks[0],
    );

    let path = truncate_display(
        &format!("managed  {}", viewer.managed_path.display()),
        chunks[1].width as usize,
    );
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            path,
            Style::default().fg(theme.text_muted),
        ))),
        chunks[1],
    );

    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            LIGHT_RULE.repeat(chunks[2].width as usize),
            Style::default().fg(theme.border),
        ))),
        chunks[2],
    );

    let viewport = chunks[3].height as usize;
    let mut body = viewer_body(viewer, chunks[3].width as usize);
    let needs_scrollbar = chunks[3].width > 1 && body.len() > viewport;
    if needs_scrollbar {
        body = viewer_body(viewer, chunks[3].width.saturating_sub(1) as usize);
    }
    let content_height = body.len();
    viewer.update_layout(content_height, viewport);

    let lines: Vec<Line> = body.into_iter().map(Line::from).collect();
    let scroll = viewer.scroll.min(u16::MAX as usize) as u16;
    frame.render_widget(
        Paragraph::new(Text::from(lines)).scroll((scroll, 0)),
        chunks[3],
    );

    if needs_scrollbar {
        let scrollbar = Scrollbar::new(
            content_height.min(u16::MAX as usize) as u16,
            chunks[3].height,
            scroll,
        )
        .track_bg(Color::Reset)
        .thumb_fg(theme.primary);
        let bar_area = Rect::new(
            chunks[3].right().saturating_sub(1),
            chunks[3].y,
            1,
            chunks[3].height,
        );
        scrollbar.render(bar_area, frame.buffer_mut());
    }

    let hint = Line::from(vec![
        Span::styled(" j/k", key_style(theme)),
        Span::raw(" scroll   "),
        Span::styled("PgUp/PgDn", key_style(theme)),
        Span::raw(" page   "),
        Span::styled("g/G", key_style(theme)),
        Span::raw(" top / bottom   "),
        Span::styled("q/Esc", key_style(theme)),
        Span::raw(" close"),
    ]);
    let position = if content_height == 0 {
        "0/0".to_string()
    } else {
        let start = viewer.scroll.min(viewer.max_scroll);
        let end = (start + viewport).min(content_height);
        format!("{}-{}/{}", start + 1, end, content_height)
    };
    let footer = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Min(10),
            Constraint::Length(position.len() as u16),
        ])
        .split(chunks[4]);
    frame.render_widget(Paragraph::new(hint), footer[0]);
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            position,
            Style::default().fg(theme.text_muted),
        )))
        .alignment(Alignment::Right),
        footer[1],
    );
}

fn viewer_body(viewer: &Viewer, width: usize) -> Vec<String> {
    let mut body = Vec::new();
    if let Some(message) = &viewer.message {
        body.extend(wrapped_text(message, width));
        if !viewer.content.is_empty() {
            body.push(String::new());
        }
    }
    for line in &viewer.content {
        body.extend(wrapped_line(line, width));
    }
    if body.is_empty() {
        body.push(String::new());
    }
    body
}

fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect {
        x: area.x + (area.width.saturating_sub(width)) / 2,
        y: area.y + (area.height.saturating_sub(height)) / 2,
        width,
        height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agency_manager_core::Kind;
    use agency_manager_core::git::Upstream;
    use agency_manager_core::status::AssetStatus;
    use std::path::PathBuf;

    fn status() -> AssetStatus {
        AssetStatus {
            kind: Kind::Skill,
            id: "alpha".to_string(),
            name: None,
            source: "sshine/skills".to_string(),
            origin: Origin::Vendored {
                repo: "sshine/skills".to_string(),
                path: "skills/alpha".to_string(),
                branch: "main".to_string(),
                rev: "0123456789abcdef".to_string(),
            },
            registered: true,
            link: LinkState::Linked,
            managed_path: PathBuf::from("/managed/skills/vendored/alpha"),
            description: Some("Alpha description.".to_string()),
            version: Some("1.2.3".to_string()),
            upstream: Some(Upstream::Behind { repo: 3, path: 1 }),
            note: None,
        }
    }

    fn flat(text: &Text<'static>) -> String {
        text.lines
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn a_long_description_is_three_wrapped_lines_with_an_ellipsis() {
        let description = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu";
        let lines = description_lines(Some(description), 18);
        assert_eq!(lines.len(), DESCRIPTION_LINES);
        assert!(lines.last().expect("last line").ends_with('…'));
        assert!(
            lines
                .iter()
                .all(|line| UnicodeWidthStr::width(line.as_str()) <= 18)
        );
        assert!(!lines.join(" ").contains("lambda"));
    }

    #[test]
    fn the_detail_keeps_the_essentials() {
        let text = detail_text(&status(), Theme::default(), 100);
        let text = flat(&text);
        assert!(text.contains("origin"));
        assert!(text.contains("vendored"));
        assert!(text.contains("link"));
        assert!(text.contains("linked"));
        assert!(text.contains("source"));
        assert!(text.contains("sshine/skills"));
        assert!(text.contains("version"));
        assert!(text.contains("1.2.3"));
        assert!(text.contains("upstream"));
        assert!(text.contains("3/1"));
        assert!(!text.contains("/managed/skills/vendored/alpha"));
        assert!(!text.contains("branch"));
        assert!(!text.contains("0123456"));
    }

    #[test]
    fn a_short_description_is_not_padded_or_ellipsized() {
        let lines = description_lines(Some("Short."), 20);
        assert_eq!(lines, vec!["Short."]);
    }

    #[test]
    fn tab_bar_height_grows_for_narrow_terminals() {
        let labels = vec![
            (Tab::All, "All (10 vendored, 10 authored)".to_string()),
            (Tab::Skills, "Skills (5 vendored, 5 authored)".to_string()),
            (Tab::Plugins, "Plugins (5 vendored, 5 authored)".to_string()),
            (Tab::Agents, "Agents (0 vendored, 0 authored)".to_string()),
        ];
        assert_eq!(tab_bar_height(&labels, 200), 1);
        assert_eq!(tab_bar_height(&labels, 60), 2);
    }

    #[test]
    fn the_table_keeps_three_rows_below_the_selection_in_view() {
        // A selection in the middle leaves three rows below it.
        assert_eq!(first_visible_row(5, 20, 10, 3), 0);
        assert_eq!(first_visible_row(7, 20, 10, 3), 1);
        assert_eq!(first_visible_row(10, 20, 10, 3), 4);
        // The view stops at the end of the list rather than leaving blank rows.
        assert_eq!(first_visible_row(19, 20, 10, 3), 10);
        // A short list does not scroll at all.
        assert_eq!(first_visible_row(4, 5, 10, 3), 0);
        // A viewport shorter than the lookahead keeps at least the selection
        // and one row below it visible.
        assert_eq!(first_visible_row(5, 20, 2, 3), 5);
        assert_eq!(first_visible_row(0, 20, 0, 3), 0);
    }
}
