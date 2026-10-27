use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph, Wrap};

use crate::app::{App, Focus, Node, Stage};
use crate::text;

// Palette and role names follow koala's `src/tui/theme.rs` (mist family).
const TEXT: Color = Color::Rgb(232, 230, 224);
const DIM: Color = Color::Rgb(141, 149, 166);
const SUBTLE: Color = Color::Rgb(94, 102, 115);
const ACCENT: Color = Color::Rgb(125, 161, 222);
const ACCENT2: Color = Color::Rgb(171, 194, 236);
const SUCCESS: Color = Color::Rgb(130, 184, 157);
const WARN: Color = Color::Rgb(216, 178, 112);
const BAD: Color = Color::Rgb(218, 138, 147);
const BORDER: Color = Color::Rgb(85, 96, 111);
const INVERSE: Color = Color::Rgb(34, 38, 46);
const CARD: Color = Color::Rgb(36, 43, 58);
/// Warm gold — user messages, matching koala's `USER`.
const USER_TINT: Color = Color::Rgb(255, 223, 128);
const CYAN: Color = ACCENT;
const SEL: Color = ACCENT2;
const SIDE_W: u16 = 28;
const WIDE: u16 = 72;
const MARK: [&str; 2] = ["▛▀▚", "▙▄▞"];

pub fn draw(f: &mut Frame, app: &mut App) {
    if app.stage == Stage::Pair {
        draw_pair(f, app);
        return;
    }
    let area = f.area();
    if let Some(r) = app.ap_box.take() {
        f.render_widget(Clear, r.intersection(area));
    }
    if area.width >= WIDE {
        let cols = Layout::horizontal([
            Constraint::Length(SIDE_W),
            Constraint::Length(1),
            Constraint::Min(30),
        ])
        .split(area);
        draw_tree(f, app, cols[0]);
        draw_chat(f, app, cols[2]);
    } else {
        draw_chat(f, app, area);
        if app.focus == Focus::List {
            draw_tree_overlay(f, app, area);
        }
    }
    if app.ap_open && !app.approvals.is_empty() {
        draw_approval(f, app, area);
    }
    if app.bot_form.is_some() {
        draw_bot_form(f, app, area);
    }
    if app.panel.is_some() {
        draw_panel(f, app, area);
    }
    if app.form.is_some() {
        draw_form(f, app, area);
    }
    if app.palette.is_some() {
        draw_palette(f, app, area);
    }
    if app.prompt.is_some() {
        draw_prompt(f, app, area);
    }
    if app.confirm.is_some() {
        draw_confirm(f, app, area);
    }
}

fn frame(color: Color) -> Block<'static> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(color))
}

fn padded(area: Rect) -> Rect {
    Rect {
        x: area.x + 1,
        width: area.width.saturating_sub(2),
        ..area
    }
}

fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width);
    let h = h.min(area.height);
    Rect {
        x: area.x + (area.width - w) / 2,
        y: area.y + (area.height - h) / 2,
        width: w,
        height: h,
    }
}

fn chat_title(app: &App) -> String {
    app.chats
        .iter()
        .find(|c| Some(c.id.as_str()) == app.view.id.as_deref())
        .map(|c| c.title.clone())
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_default()
}

fn screen_name(app: &App) -> String {
    let bot = app.bot_name();
    if bot.is_empty() {
        "wency".to_string()
    } else {
        bot
    }
}

fn tree_lines(app: &App, width: usize, focused: bool) -> (Vec<Line<'static>>, Option<usize>) {
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut sel_line = None;
    let body = width.saturating_sub(3);
    for (row, node) in app.tree().into_iter().enumerate() {
        let picked = focused && app.sel == row;
        if picked {
            sel_line = Some(lines.len());
        }
        match node {
            Node::Bot(bi) => {
                if row > 0 {
                    lines.push(Line::from(""));
                }
                let bot = &app.bots[bi];
                let current = bot.id == app.bot;
                let (mark, style) = if picked {
                    (
                        Span::styled("› ", Style::new().fg(ACCENT)),
                        Style::new().fg(INVERSE).bg(SEL).add_modifier(Modifier::BOLD),
                    )
                } else if current {
                    (
                        Span::styled("● ", Style::new().fg(ACCENT)),
                        Style::new().fg(TEXT),
                    )
                } else {
                    (
                        Span::styled("○ ", Style::new().fg(SUBTLE)),
                        Style::new().fg(DIM),
                    )
                };
                let name = text::trunc(&bot.name, body);
                let pad = body.saturating_sub(text::width(&name));
                lines.push(Line::from(vec![
                    mark,
                    Span::styled(name, style.add_modifier(Modifier::BOLD)),
                    Span::styled(" ".repeat(pad), style),
                ]));
            }
            Node::Chat(ci) => {
                let chat = &app.chats[ci];
                let open = app.view.id.as_deref() == Some(chat.id.as_str());
                let style = if picked {
                    Style::new().fg(INVERSE).bg(SEL).add_modifier(Modifier::BOLD)
                } else if open {
                    Style::new().fg(TEXT)
                } else {
                    Style::new().fg(DIM)
                };
                let title = if chat.title.trim().is_empty() {
                    "新对话"
                } else {
                    chat.title.as_str()
                };
                let name = text::trunc(title, body);
                let pad = body.saturating_sub(text::width(&name));
                lines.push(Line::from(vec![
                    Span::styled(
                        if picked { "  › " } else { "    " },
                        Style::new().fg(if picked { ACCENT } else { SUBTLE }),
                    ),
                    Span::styled(name, style),
                    Span::styled(" ".repeat(pad), style),
                ]));
            }
        }
    }
    if lines.is_empty() {
        lines.push(Line::from(Span::styled("还没有 Bot", Style::new().fg(SUBTLE))));
    }
    (lines, sel_line)
}

fn window(lines: Vec<Line<'static>>, sel_line: Option<usize>, h: usize) -> Vec<Line<'static>> {
    if h == 0 || lines.len() <= h {
        return lines;
    }
    let offset = match sel_line {
        Some(i) if i >= h => i + 1 - h,
        _ => 0,
    };
    lines.into_iter().skip(offset).take(h).collect()
}

fn tree_hint(focused: bool, wide: bool) -> Line<'static> {
    let hint = if focused {
        " Enter 打开 · a 新 Bot "
    } else if wide {
        " Esc 选择 · Ctrl+n 新对话 "
    } else {
        " Esc 选择 "
    };
    Line::from(Span::styled(hint, Style::new().fg(SUBTLE)))
}

fn draw_tree(f: &mut Frame, app: &App, area: Rect) {
    if area.height < 3 || area.width < 10 {
        return;
    }
    let focused = app.focus == Focus::List;
    let mut lines: Vec<Line<'static>> = Vec::new();
    let (body, sel_line) = tree_lines(app, area.width as usize, focused);
    let row_offset = lines.len();
    let height = area.height.saturating_sub(2) as usize;
    let windowed = window(body, sel_line, height);
    lines.extend(windowed);
    let _ = row_offset;
    f.render_widget(Paragraph::new(lines), area);
}

fn draw_tree_overlay(f: &mut Frame, app: &App, area: Rect) {
    let w = 40.min(area.width.saturating_sub(4));
    let rows = app.tree().len().max(1) as u16;
    let h = (rows + 4).min(area.height.saturating_sub(2));
    let rect = centered(area, w, h);
    f.render_widget(Clear, rect);
    let block = frame(DIM)
        .title_top(Line::from(vec![
            Span::raw(" "),
            Span::styled("Bot", Style::new().fg(SUBTLE)),
            Span::raw(" "),
        ]))
        .title_bottom(tree_hint(true, false));
    let inner = padded(block.inner(rect));
    f.render_widget(block, rect);
    if inner.width == 0 || inner.height == 0 {
        return;
    }
    let (lines, sel_line) = tree_lines(app, inner.width as usize, true);
    let shown = window(lines, sel_line, inner.height as usize);
    f.render_widget(Paragraph::new(shown), inner);
}

fn draw_chat(f: &mut Frame, app: &mut App, area: Rect) {
    if area.height < 6 || area.width < 12 {
        return;
    }
    let pane = Rect {
        x: area.x + 1,
        width: area.width.saturating_sub(2),
        ..area
    };
    let compose_h = input_height(app, pane.width.saturating_sub(4));
    let head = Rect { height: 1, ..pane };
    let foot = Rect {
        y: pane.y + pane.height.saturating_sub(1),
        height: 1,
        ..pane
    };
    let input = Rect {
        y: foot.y.saturating_sub(compose_h),
        height: compose_h,
        ..pane
    };
    let status = Rect {
        y: input.y.saturating_sub(2),
        height: 2,
        ..pane
    };
    let strip = Rect {
        y: status.y.saturating_sub(u16::from(!app.files.is_empty())),
        height: u16::from(!app.files.is_empty()),
        ..pane
    };
    let body = Rect {
        y: head.y + 1,
        height: (status.y.saturating_sub(head.y + 1)),
        ..pane
    };

    draw_head(f, app, head);
    draw_body(f, app, body);
    draw_status_band(f, app, status);
    if strip.height > 0 {
        draw_files(f, app, strip);
    }
    draw_input(f, app, input);
    draw_foot(f, app, foot);
}

fn draw_status_band(f: &mut Frame, app: &App, area: Rect) {
    if area.height == 0 {
        return;
    }
    let mut lines: Vec<Line> = Vec::new();
    if app.view.turn.is_some() {
        lines.push(Line::from(vec![
            Span::styled(
                format!("{} ", spinner(app)),
                Style::new().fg(ACCENT).add_modifier(Modifier::BOLD),
            ),
            Span::styled("Esc 中断", Style::new().fg(SUBTLE)),
        ]));
    } else if !app.approvals.is_empty() {
        lines.push(Line::from(vec![
            Span::styled("● ", Style::new().fg(WARN)),
            Span::styled(
                format!("{} 项待审批", app.approvals.len()),
                Style::new().fg(WARN),
            ),
            Span::styled("  ·  ", Style::new().fg(SUBTLE)),
            Span::styled("Ctrl+A 处理", Style::new().fg(SUBTLE)),
        ]));
    }
    if let Some((msg, _)) = &app.toast {
        lines.push(Line::from(vec![
            Span::styled("· ", Style::new().fg(SUBTLE)),
            Span::styled(
                text::trunc(msg, area.width.saturating_sub(4) as usize),
                Style::new().fg(DIM),
            ),
        ]));
    }
    if lines.is_empty() {
        return;
    }
    let shown: Vec<Line> = lines.into_iter().take(area.height as usize).collect();
    f.render_widget(Paragraph::new(shown), area);
}

fn draw_head(f: &mut Frame, app: &App, area: Rect) {
    if area.height == 0 {
        return;
    }
    let mut left = vec![
        Span::styled("◆ ", Style::new().fg(ACCENT)),
        Span::styled(
            screen_name(app),
            Style::new().fg(TEXT).add_modifier(Modifier::BOLD),
        ),
    ];
    let title = chat_title(app);
    if !title.is_empty() {
        left.push(Span::styled("  ·  ", Style::new().fg(SUBTLE)));
        left.push(Span::styled(
            text::trunc(&title, area.width.saturating_sub(30) as usize),
            Style::new().fg(DIM),
        ));
    }
    let mut right = Vec::new();
    if !app.approvals.is_empty() {
        right.push(Span::styled(
            format!("{} 待审批  ", app.approvals.len()),
            Style::new().fg(WARN),
        ));
    }
    right.push(Span::styled(
        "●",
        Style::new().fg(if app.live { SUCCESS } else { SUBTLE }),
    ));
    let right_w: usize = right.iter().map(|s| text::width(&s.content)).sum();
    f.render_widget(Paragraph::new(Line::from(left)), area);
    if (right_w as u16) < area.width {
        f.render_widget(
            Paragraph::new(Line::from(right)),
            Rect {
                x: area.x + area.width - right_w as u16,
                ..area
            },
        );
    }
}

fn draw_body(f: &mut Frame, app: &mut App, area: Rect) {
    if area.height < 2 || area.width < 4 {
        return;
    }
    let inner = area;
    let w = inner.width as usize;
    let h = inner.height as usize;
    if w == 0 || h == 0 {
        return;
    }

    if app.view.rows.is_empty() && app.view.acts.is_empty() {
        let hint = if !app.booted {
            "连接中…"
        } else if app.view.loading {
            "载入中…"
        } else {
            ""
        };
        if !hint.is_empty() {
            f.render_widget(
                Paragraph::new(Line::from(Span::styled(hint, Style::new().fg(SUBTLE)))),
                inner,
            );
        }
        app.prev_lines = 0;
        app.page_step = h.saturating_sub(1).max(3) as u16;
        return;
    }

    let mut lines = chat_lines(app, w);
    let total = lines.len();
    app.prev_lines = total;
    app.page_step = h.saturating_sub(1).max(3) as u16;

    let max_scroll = total.saturating_sub(h) as u16;
    if app.scroll > max_scroll {
        app.scroll = max_scroll;
    }
    let end = total.saturating_sub(app.scroll as usize);
    let start = end.saturating_sub(h);
    let clipped = start > 0;
    let more = app.scroll > 0;

    let top = u16::from(clipped);
    let bottom = u16::from(more);
    let rows = h.saturating_sub((top + bottom) as usize).max(1);
    let end = end.min(start + rows);
    let mut visible: Vec<Line> = lines.drain(start..end).collect();
    if total < rows && app.scroll == 0 {
        let mut pad = vec![Line::from(""); rows - total];
        pad.extend(visible);
        visible = pad;
    }
    if bottom > 0 {
        visible.push(Line::from(Span::styled("···", Style::new().fg(DIM))));
    }
    if top > 0 {
        visible.insert(0, Line::from(Span::styled("···", Style::new().fg(DIM))));
    }
    f.render_widget(Paragraph::new(visible).wrap(Wrap { trim: false }), inner);
}

fn chat_lines(app: &mut App, w: usize) -> Vec<Line<'static>> {
    let mut lines: Vec<Line<'static>> = Vec::new();
    let bw_max = (w * 9 / 10).max(8);
    for row in &app.view.rows {
        match row.role.as_str() {
            "user" | "human" => {
                gap(&mut lines);
                let (body, files) = split_attachments(&text::clean(&row.text));
                let wrapped = text::wrap(&body, bw_max);
                let file_lines: Vec<String> =
                    files.iter().map(|name| format!("📎 {name}")).collect();
                let longest = wrapped
                    .iter()
                    .map(|l| text::width(l))
                    .chain(file_lines.iter().map(|l| text::width(l)))
                    .max()
                    .unwrap_or(0)
                    .min(w);
                let pad = w.saturating_sub(longest);
                for l in wrapped {
                    lines.push(Line::from(vec![
                        Span::raw(" ".repeat(pad)),
                        Span::styled(
                            l,
                            Style::new().fg(USER_TINT).add_modifier(Modifier::BOLD),
                        ),
                    ]));
                }
                for l in file_lines {
                    lines.push(Line::from(vec![
                        Span::raw(" ".repeat(pad)),
                        Span::styled(l, Style::new().fg(DIM)),
                    ]));
                }
            }
            "assistant" | "bot" => {
                gap(&mut lines);
                let body = text::clean(&row.text);
                let md = crate::md::Md {
                    text: TEXT,
                    dim: DIM,
                    subtle: SUBTLE,
                    accent: ACCENT,
                    accent2: ACCENT2,
                    code_bg: CARD,
                };
                lines.extend(crate::md::render(&body, w, &md));
                if row.streaming {
                    lines.push(Line::from(Span::styled("▍", Style::new().fg(ACCENT2))));
                }
            }
            _ => {}
        }
    }
    for act in &app.view.acts {
        let (mark, state) = if !act.done {
            ("◐", ACCENT)
        } else if act.ok {
            ("✓", SUCCESS)
        } else {
            ("✗", BAD)
        };
        let name = text::trunc(&act.tool, 20);
        let arg = text::trunc(&act.arg, w.saturating_sub(26));
        lines.push(Line::from(vec![
            Span::styled(format!("{mark} "), Style::new().fg(state)),
            Span::styled(name, Style::new().fg(TEXT).add_modifier(Modifier::BOLD)),
            Span::styled(format!("  {arg}"), Style::new().fg(SUBTLE)),
        ]));
    }
    lines
}

fn split_attachments(body: &str) -> (String, Vec<String>) {
    let Some(pos) = body.find("\n\nAttached files:") else {
        return (body.to_string(), Vec::new());
    };
    let text = body[..pos].trim_end().to_string();
    let mut names = Vec::new();
    for line in body[pos..].lines() {
        let line = line.trim();
        if !line.starts_with("- ") {
            continue;
        }
        let rest = &line[2..];
        let name = match rest.find(" (file_id:") {
            Some(end) => &rest[..end],
            None => rest,
        };
        if !name.trim().is_empty() {
            names.push(name.trim().to_string());
        }
    }
    (text, names)
}


fn gap(lines: &mut Vec<Line<'static>>) {
    let blank = match lines.last() {
        Some(l) => l.spans.iter().all(|s| s.content.trim().is_empty()),
        None => true,
    };
    if !blank {
        lines.push(Line::from(""));
    }
}




fn input_height(app: &App, width: u16) -> u16 {
    let inner = width.saturating_sub(4) as usize;
    let text = app.input.text();
    let mut n = 0;
    for para in text.split('\n') {
        n += text::wrap(para, inner.max(1)).len();
    }
    (n.clamp(1, 5) + 2) as u16
}

fn draw_files(f: &mut Frame, app: &App, area: Rect) {
    if area.height == 0 || area.width < 10 {
        return;
    }
    let mut spans = vec![Span::styled(" 📎 ", Style::new().fg(DIM))];
    let shown: Vec<&crate::app::FileUp> = app.files.iter().take(3).collect();
    for (i, file) in shown.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" · ", Style::new().fg(DIM)));
        }
        let name = text::trunc(&file.name, 20);
        let (style, suffix) = if file.err.is_some() {
            (Style::new().fg(BAD), " 失败")
        } else if file.ready() {
            (Style::new(), "")
        } else {
            (Style::new().fg(DIM), " 上传中")
        };
        spans.push(Span::styled(format!("{name}{suffix}"), style));
    }
    if app.files.len() > shown.len() {
        spans.push(Span::styled(
            format!(" +{}", app.files.len() - shown.len()),
            Style::new().fg(DIM),
        ));
    }
    spans.push(Span::styled("   Backspace 移除", Style::new().fg(DIM)));
    f.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn draw_input(f: &mut Frame, app: &App, area: Rect) {
    if area.height < 3 {
        return;
    }
    let busy = app.view.turn.is_some();
    let edge = if !app.approvals.is_empty() {
        WARN
    } else if busy {
        ACCENT
    } else if app.focus == Focus::Input {
        ACCENT2
    } else {
        BORDER
    };
    let block = frame(edge);
    let inner = block.inner(area);
    f.render_widget(block, area);
    if inner.width < 4 || inner.height == 0 {
        return;
    }
    let gutter = Rect {
        x: inner.x,
        width: 2,
        ..inner
    };
    f.render_widget(
        Paragraph::new(Line::from(Span::styled("❯", Style::new().fg(ACCENT)))),
        gutter,
    );
    let field = Rect {
        x: inner.x + 2,
        width: inner.width - 2,
        ..inner
    };
    if app.input.empty() {
        let hint = if busy { "等待中…" } else { "发消息" };
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(hint, Style::new().fg(SUBTLE)))),
            field,
        );
        return;
    }
    let w = field.width as usize;
    let chars = &app.input.buf;
    let mut rows: Vec<Vec<char>> = vec![Vec::new()];
    let mut cursor = (0usize, 0usize);
    let mut used = 0usize;
    for (i, c) in chars.iter().enumerate() {
        if i == app.input.cur {
            cursor = (rows.len() - 1, rows.last().map(|r| r.len()).unwrap_or(0));
        }
        if *c == '\n' {
            rows.push(Vec::new());
            used = 0;
            continue;
        }
        let cw = unicode_width::UnicodeWidthChar::width(*c).unwrap_or(0);
        if used + cw > w {
            rows.push(Vec::new());
            used = 0;
        }
        rows.last_mut().unwrap().push(*c);
        used += cw;
    }
    if app.input.cur >= chars.len() {
        cursor = (rows.len() - 1, rows.last().map(|r| r.len()).unwrap_or(0));
    }

    let max_rows = field.height as usize;
    let skip = (cursor.0 + 1).saturating_sub(max_rows);
    let mut lines: Vec<Line> = Vec::new();
    for (ri, row) in rows.iter().enumerate().skip(skip) {
        if ri == cursor.0 {
            let col = cursor.1.min(row.len());
            let before: String = row[..col].iter().collect();
            let cur = row.get(col).copied().unwrap_or(' ');
            let after: String = row[(col + 1).min(row.len())..].iter().collect();
            lines.push(Line::from(vec![
                Span::styled(before, Style::new().fg(TEXT)),
                Span::styled(cur.to_string(), Style::new().fg(INVERSE).bg(ACCENT2)),
                Span::styled(after, Style::new().fg(TEXT)),
            ]));
        } else {
            lines.push(Line::from(Span::styled(
                row.iter().collect::<String>(),
                Style::new().fg(TEXT),
            )));
        }
    }
    f.render_widget(Paragraph::new(lines), field);
}

fn draw_foot(f: &mut Frame, app: &App, area: Rect) {
    let hint_style = Style::new().fg(SUBTLE).add_modifier(Modifier::DIM);
    let mut right: Vec<Span> = Vec::new();
    let hint = if app.panel.is_some() {
        "Esc 关闭"
    } else if app.focus == Focus::List {
        "↑↓ 移动 · Enter 打开 · Ctrl+p 命令"
    } else if app.view.turn.is_some() {
        "Esc 中断"
    } else {
        "Enter 发送 · Ctrl+p 命令 · Esc 选会话"
    };
    right.push(Span::styled(hint, hint_style));
    let right_w: usize = right.iter().map(|s| text::width(&s.content)).sum();

    let mut left: Vec<Span> = vec![Span::styled(
        text::trunc(&screen_name(app), 16),
        Style::new().fg(DIM),
    )];
    if app.scroll > 0 {
        left.push(Span::styled(" · ", Style::new().fg(SUBTLE)));
        left.push(Span::styled(
            format!("↑{}", app.scroll),
            Style::new().fg(WARN),
        ));
    }
    f.render_widget(Paragraph::new(Line::from(left)), area);
    if (right_w as u16) < area.width {
        f.render_widget(
            Paragraph::new(Line::from(right)),
            Rect {
                x: area.x + area.width - right_w as u16,
                ..area
            },
        );
    }
}

fn spinner(app: &App) -> &'static str {
    const FRAMES: [&str; 8] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧"];
    let ms = app
        .view
        .turn_start
        .map(|t| t.elapsed().as_millis() / 120)
        .unwrap_or(0);
    FRAMES[(ms as usize) % FRAMES.len()]
}

fn overlay_box(f: &mut Frame, area: Rect, w: u16, h: u16, color: Color, title: &str) -> Rect {
    overlay_box_hint(f, area, w, h, color, title, "")
}

fn overlay_box_hint(
    f: &mut Frame,
    area: Rect,
    w: u16,
    h: u16,
    color: Color,
    title: &str,
    hint: &str,
) -> Rect {
    let rect = centered(area, w, h);
    // Clear the whole band so transcript fragments never read as dialog content.
    let top = rect.y.saturating_sub(1).max(area.y);
    let bottom = (rect.y + rect.height + 1).min(area.y + area.height);
    f.render_widget(
        Clear,
        Rect {
            y: top,
            height: bottom.saturating_sub(top),
            ..area
        },
    );
    let mut block = frame(color).title_top(Line::from(vec![
        Span::raw(" "),
        Span::styled(title.to_string(), Style::new().fg(color)),
        Span::raw(" "),
    ]));
    if !hint.is_empty() {
        block = block.title_bottom(
            Line::from(Span::styled(
                format!(" {hint} "),
                Style::new().fg(SUBTLE).add_modifier(Modifier::DIM),
            ))
            .alignment(ratatui::layout::Alignment::Right),
        );
    }
    f.render_widget(block, rect);
    rect
}

fn draw_panel(f: &mut Frame, app: &App, area: Rect) {
    let Some((kind, panel)) = app.panel.as_ref() else {
        return;
    };
    if let Some((title, body)) = &panel.detail {
        let w = (area.width.saturating_sub(6)).min(88);
        let h = (body.len() as u16 + 4).min(area.height.saturating_sub(2));
        let rect = overlay_box(f, area, w, h, DIM, title);
        let inner = padded(
            Block::bordered()
                .border_type(BorderType::Rounded)
                .inner(rect),
        );
        let mut lines: Vec<Line> = body
            .iter()
            .take(inner.height as usize)
            .map(|l| Line::from(Span::styled(l.clone(), Style::new())))
            .collect();
        lines.push(Line::from(Span::styled("Esc 返回", Style::new().fg(DIM))));
        f.render_widget(Paragraph::new(lines), inner);
        return;
    }

    let panel_title = if matches!(kind, crate::panel::Kind::Notifications) && app.unread > 0 {
        format!("通知 · {} 未读", app.unread)
    } else {
        kind.title().to_string()
    };
    let hint = match kind {
        crate::panel::Kind::Files => " Enter 详情 · t 正文 · d · Esc ",
        crate::panel::Kind::Notifications => " Enter 详情 · m 已读 · a 全读 · Esc ",
        crate::panel::Kind::Messages => " Enter 详情 · g 重生成 · d · Esc ",
        crate::panel::Kind::Search => " Enter 打开 · Esc ",
        crate::panel::Kind::Bots => " Enter 详情 · n 新建 · E 编辑 · d 归档 · Esc ",
        crate::panel::Kind::Models => " Enter 详情 · Esc ",
        crate::panel::Kind::Providers => " Enter 详情 · Esc ",
        crate::panel::Kind::Settings => " Enter 详情 · e 修改 · Esc ",
        crate::panel::Kind::Secrets => " Enter 详情 · e 写值 · Esc ",
        crate::panel::Kind::Devices => " Enter 详情 · x 轮换 · d 撤销 · Esc ",
        crate::panel::Kind::Users => " Enter 详情 · c 新建 · d 删除 · Esc ",
        crate::panel::Kind::Audit => " Enter 详情 · Esc ",
        crate::panel::Kind::Metrics => " Enter 详情 · Esc ",
        crate::panel::Kind::Snapshots => " Enter 详情 · R 回滚 · i 差异 · c 新建 · Esc ",
        crate::panel::Kind::Backups => " Enter 详情 · c 备份 · Esc ",
        crate::panel::Kind::Skills => " Enter 详情 · n 新建 · E 编辑 · d 删除 · Esc ",
        crate::panel::Kind::Memories => " Enter 详情 · n 新增 · e 编辑 · d 删除 · Esc ",
        crate::panel::Kind::Goals => " Enter 详情 · x 完成 · d 删除 · Esc ",
        crate::panel::Kind::Jobs => " Enter 详情 · x 运行 · s 取消 · u 历史 · Esc ",
        crate::panel::Kind::Webhooks => " Enter 详情 · E 编辑 · u 投递 · x 轮换 · Esc ",
        crate::panel::Kind::Hooks => " Enter 详情 · E 编辑 · u 投递 · t 测试 · Esc ",
        crate::panel::Kind::Plugins => " Enter 详情 · Esc ",
        crate::panel::Kind::Mcp => " Enter 详情 · E 编辑 · c 调用 · u 工具 · Esc ",
        crate::panel::Kind::Subagents => " Enter 详情 · s 取消 · Esc ",
        crate::panel::Kind::Credentials => " Enter 详情 · n 保存 · Esc ",
        crate::panel::Kind::Config => " Enter 详情 · e 修改 · R 重启 · Esc ",
        crate::panel::Kind::Info => " Esc 关闭 ",
    };
    let w = (area.width.saturating_sub(6)).min(88);
    let h = area.height.saturating_sub(2).max(6);
    let rect = overlay_box_hint(f, area, w, h, ACCENT2, &panel_title, hint.trim());
    let inner = padded(
        Block::bordered()
            .border_type(BorderType::Rounded)
            .inner(rect),
    );
    if inner.height == 0 || inner.width == 0 {
        return;
    }
    let mut lines: Vec<Line> = Vec::new();
    if panel.loading {
        lines.push(Line::from(Span::styled("载入中…", Style::new().fg(DIM))));
    } else if let Some(err) = &panel.err {
        lines.push(Line::from(Span::styled(
            text::trunc(err, inner.width as usize),
            Style::new().fg(BAD),
        )));
    } else if panel.kind_rows.is_empty() {
        lines.push(Line::from(Span::styled("空", Style::new().fg(DIM))));
    }
    let rows_h = inner.height as usize;
    let start = (panel.sel + 1).saturating_sub(rows_h);
    for (i, row) in panel.kind_rows.iter().enumerate().skip(start).take(rows_h) {
        let picked = i == panel.sel;
        let meta = text::trunc(&row.meta, 18);
        let room = (inner.width as usize).saturating_sub(text::width(&meta) + 2);
        let title = text::trunc(&row.title, room);
        let pad = room.saturating_sub(text::width(&title));
        let style = if picked {
            Style::new().fg(INVERSE).bg(SEL).add_modifier(Modifier::BOLD)
        } else {
            Style::new()
        };
        lines.push(Line::from(vec![
            Span::styled(format!("{}{}", title, " ".repeat(pad)), style),
            Span::raw("  "),
            Span::styled(meta, Style::new().fg(SUBTLE)),
        ]));
    }
    f.render_widget(Paragraph::new(lines), inner);
}

fn draw_palette(f: &mut Frame, app: &App, area: Rect) {
    let Some((ed, items)) = app.palette.as_ref() else {
        return;
    };
    let w = 56.min(area.width.saturating_sub(6));
    let needle = ed.text().trim().to_lowercase();
    let matches: Vec<&(String, crate::panel::Act)> = items
        .iter()
        .filter(|(label, _)| needle.is_empty() || label.to_lowercase().contains(&needle))
        .collect();
    let h = (matches.len().min(10) as u16 + 4).min(area.height.saturating_sub(2));
    let rect = overlay_box_hint(f, area, w, h, ACCENT2, "命令", "↑↓ 选择 · Enter 执行 · Esc 关闭");
    let inner = padded(
        Block::bordered()
            .border_type(BorderType::Rounded)
            .inner(rect),
    );
    let mut lines: Vec<Line> = vec![Line::from(vec![
        Span::styled("› ", Style::new().fg(CYAN)),
        Span::styled(ed.text(), Style::new()),
        Span::styled("▏", Style::new().fg(CYAN)),
    ])];
    let room = inner.height.saturating_sub(1) as usize;
    for (i, (label, _)) in matches.iter().enumerate().take(room) {
        let style = if i == 0 {
            Style::new().fg(INVERSE).bg(SEL).add_modifier(Modifier::BOLD)
        } else {
            Style::new()
        };
        lines.push(Line::from(Span::styled(
            text::trunc(label, inner.width as usize),
            style,
        )));
    }
    f.render_widget(Paragraph::new(lines), inner);
}

fn draw_prompt(f: &mut Frame, app: &App, area: Rect) {
    let Some(prompt) = app.prompt.as_ref() else {
        return;
    };
    let rect = overlay_box_hint(
        f,
        area,
        48.min(area.width.saturating_sub(6)),
        7,
        ACCENT2,
        &prompt.label,
        "Enter 确定 · Esc 取消",
    );
    let inner = padded(
        Block::bordered()
            .border_type(BorderType::Rounded)
            .inner(rect),
    );
    let lines = vec![
        Line::from(vec![
            Span::styled("› ", Style::new().fg(CYAN)),
            Span::styled(prompt.ed.text(), Style::new()),
            Span::styled("▏", Style::new().fg(CYAN)),
        ]),
        Line::from(""),
        Line::from(Span::styled("Enter 确定 · Esc 取消", Style::new().fg(DIM))),
    ];
    f.render_widget(Paragraph::new(lines), inner);
}

fn draw_confirm(f: &mut Frame, app: &App, area: Rect) {
    let Some(confirm) = app.confirm.as_ref() else {
        return;
    };
    let rect = overlay_box_hint(
        f,
        area,
        48.min(area.width.saturating_sub(6)),
        7,
        WARN,
        "确认",
        "y 确认 · n 取消",
    );
    let inner = padded(
        Block::bordered()
            .border_type(BorderType::Rounded)
            .inner(rect),
    );
    let lines = vec![
        Line::from(Span::styled(
            text::trunc(&confirm.text, inner.width as usize),
            Style::new().fg(WARN),
        )),
        Line::from(""),
        Line::from(Span::styled("y 确认 · n 取消", Style::new().fg(DIM))),
    ];
    f.render_widget(Paragraph::new(lines), inner);
}

fn draw_form(f: &mut Frame, app: &App, area: Rect) {
    let Some(form) = app.form.as_ref() else {
        return;
    };
    let h = (form.fields.len() as u16 + 5).min(area.height.saturating_sub(2));
    let rect = overlay_box_hint(
        f,
        area,
        60.min(area.width.saturating_sub(6)),
        h,
        ACCENT2,
        &form.title,
        "Tab 切换 · Ctrl+U 清空 · Enter 提交 · Esc 取消",
    );
    let inner = padded(
        Block::bordered()
            .border_type(BorderType::Rounded)
            .inner(rect),
    );
    let mut lines: Vec<Line> = Vec::new();
    for (i, field) in form.fields.iter().enumerate() {
        let active = i == form.cur;
        let label = format!("{}  ", field.label);
        let room = (inner.width as usize).saturating_sub(text::width(&label));
        let mut spans = vec![Span::styled(
            label,
            if active {
                Style::new().fg(CYAN)
            } else {
                Style::new().fg(DIM)
            },
        )];
        spans.push(Span::styled(
            text::trunc(&field.value.text(), room.saturating_sub(1)),
            Style::new(),
        ));
        if active {
            spans.push(Span::styled("▏", Style::new().fg(CYAN)));
        }
        lines.push(Line::from(spans));
    }
    lines.push(Line::from(""));
    let hint = form
        .fields
        .get(form.cur)
        .map(|field| field.hint.clone())
        .unwrap_or_default();
    if hint.is_empty() {
        lines.push(Line::from(Span::styled(
            "Tab 切换 · Ctrl+U 清空本栏 · Enter 提交 · Esc 取消",
            Style::new().fg(DIM),
        )));
    } else {
        lines.push(Line::from(Span::styled(
            text::trunc(&hint, inner.width as usize),
            Style::new().fg(DIM),
        )));
        lines.push(Line::from(Span::styled(
            "Tab 切换 · Ctrl+U 清空本栏 · Enter 提交 · Esc 取消",
            Style::new().fg(DIM),
        )));
    }
    f.render_widget(Paragraph::new(lines), inner);
}

fn draw_bot_form(f: &mut Frame, app: &App, area: Rect) {
    let Some(ed) = app.bot_form.as_ref() else {
        return;
    };
    let w = 52.min(area.width.saturating_sub(4));
    let h = 8.min(area.height.saturating_sub(2));
    if w < 24 || h < 6 {
        return;
    }
    let rect = centered(area, w, h);
    f.render_widget(Clear, rect);
    let block = frame(CYAN);
    let inner = padded(block.inner(rect));
    f.render_widget(block, rect);

    let mut lines: Vec<Line> = vec![
        Line::from(Span::styled(
            "新建 Bot",
            Style::new().fg(CYAN).add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled("名称  ", Style::new().fg(DIM)),
            Span::styled(
                text::trunc(&ed.text(), inner.width.saturating_sub(8) as usize),
                Style::new(),
            ),
            Span::styled("▏", Style::new().fg(CYAN)),
        ]),
        Line::from(""),
    ];
    if let Some(err) = &app.bot_err {
        lines.push(Line::from(Span::styled(
            text::trunc(err, inner.width as usize),
            Style::new().fg(BAD),
        )));
    } else {
        lines.push(Line::from(Span::styled(
            "Enter 创建  ·  Esc 取消",
            Style::new().fg(DIM),
        )));
    }
    f.render_widget(Paragraph::new(lines), inner);
}

fn draw_pair(f: &mut Frame, app: &App) {
    let area = centered(f.area(), 56.min(f.area().width), 11.min(f.area().height));
    if area.width < 30 || area.height < 9 {
        return;
    }
    let block = frame(ACCENT2).title_top(Line::from(Span::styled(
        " wency ",
        Style::new().fg(ACCENT2),
    )));
    let inner = padded(block.inner(area));
    f.render_widget(block, area);

    let mut lines: Vec<Line> = Vec::new();
    lines.push(Line::from(vec![
        Span::styled(MARK[0], Style::new().fg(ACCENT)),
        Span::raw("  "),
        Span::styled("wency", Style::new().add_modifier(Modifier::BOLD)),
    ]));
    lines.push(Line::from(Span::styled(MARK[1], Style::new().fg(CYAN))));
    lines.push(Line::from(""));

    let fw = inner.width.saturating_sub(12) as usize;
    lines.push(Line::from(vec![
        Span::styled("服务器  ", label_style(app.pair.focus == 0)),
        Span::styled(text::trunc(&app.pair.server.text(), fw), Style::new()),
        cursor_span(app.pair.focus == 0),
    ]));
    lines.push(Line::from(vec![
        Span::styled("配对码  ", label_style(app.pair.focus == 1)),
        Span::styled(text::trunc(&app.pair.code.text(), fw), Style::new()),
        cursor_span(app.pair.focus == 1 && !app.pair.busy),
    ]));
    lines.push(Line::from(""));
    if app.pair.busy {
        lines.push(Line::from(Span::styled("配对中…", Style::new().fg(DIM))));
    } else if let Some(err) = &app.pair.err {
        lines.push(Line::from(Span::styled(
            text::trunc(err, inner.width.saturating_sub(1) as usize),
            Style::new().fg(BAD),
        )));
    } else {
        lines.push(Line::from(Span::styled(
            "配对码在控制台「设备 → 添加设备」生成",
            Style::new().fg(DIM),
        )));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "Enter 配对  ·  Tab 切换  ·  Ctrl+c 退出",
        Style::new().fg(DIM),
    )));
    f.render_widget(Paragraph::new(lines), inner);
}

fn label_style(active: bool) -> Style {
    if active {
        Style::new().fg(CYAN).add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(DIM)
    }
}

fn cursor_span(active: bool) -> Span<'static> {
    if active {
        Span::styled("▏", Style::new().fg(CYAN))
    } else {
        Span::raw("")
    }
}

fn draw_approval(f: &mut Frame, app: &mut App, area: Rect) {
    let ap = &app.approvals[0];
    let ask = !ap.questions.is_empty();
    let width = 64.min(area.width.saturating_sub(4));
    let inner_w = width.saturating_sub(2) as usize;

    let mut body: Vec<Line> = Vec::new();
    if ask {
        let n = ap.questions.len();
        let idx = app.ap_idx.min(n - 1);
        let q = &ap.questions[idx];
        let head = if n > 1 {
            format!("{}/{} ", idx + 1, n)
        } else {
            String::new()
        };
        for (i, l) in text::wrap(&text::clean(&q.text), inner_w.saturating_sub(4))
            .into_iter()
            .enumerate()
        {
            body.push(Line::from(vec![
                Span::styled(
                    if i == 0 {
                        format!("  {head}")
                    } else {
                        "  ".into()
                    },
                    Style::new().fg(DIM),
                ),
                Span::styled(l, Style::new()),
            ]));
        }
        for (i, opt) in q.options.iter().enumerate() {
            body.push(Line::from(Span::styled(
                format!(
                    "  {}) {}",
                    i + 1,
                    text::trunc(opt, inner_w.saturating_sub(6))
                ),
                Style::new().fg(CYAN),
            )));
        }
        if q.multi {
            body.push(Line::from(Span::styled("  可多选", Style::new().fg(DIM))));
        }
        let ans = app.ap_ans.text();
        body.push(Line::from(vec![
            Span::styled("  › ", Style::new().fg(CYAN)),
            Span::styled(text::trunc(&ans, inner_w.saturating_sub(6)), Style::new()),
            Span::styled("▏", Style::new().fg(CYAN)),
        ]));
    } else {
        let head = if ap.arg.is_empty() {
            ap.tool.clone()
        } else {
            format!("{} {}", ap.tool, ap.arg)
        };
        for (i, l) in text::wrap(&text::clean(&head), inner_w.saturating_sub(7))
            .into_iter()
            .enumerate()
        {
            let mut spans = Vec::new();
            if i == 0 {
                spans.push(Span::styled("  确认 ", Style::new().fg(WARN)));
            } else {
                spans.push(Span::raw("       "));
            }
            spans.push(Span::styled(
                l,
                Style::new().add_modifier(if i == 0 {
                    Modifier::BOLD
                } else {
                    Modifier::empty()
                }),
            ));
            body.push(Line::from(spans));
        }
        if let Some(reason) = ap.reason.as_deref().filter(|r| !r.trim().is_empty()) {
            body.push(Line::from(""));
            for l in text::wrap(&text::clean(reason), inner_w.saturating_sub(2)) {
                body.push(Line::from(Span::styled(
                    format!("  {l}"),
                    Style::new().fg(DIM),
                )));
            }
        }
    }
    body.push(Line::from(""));
    let keys = if ask {
        let last = app.ap_idx + 1 >= ap.questions.len();
        let mut k = vec![
            if last { "Enter 提交" } else { "Enter 下一个" }.to_string(),
            "Esc 稍后".to_string(),
        ];
        if ap.allow_skip {
            k.insert(1, "Ctrl+G 跳过".to_string());
        }
        k.insert(1, "Ctrl+D 拒绝".to_string());
        k.join(" · ")
    } else {
        "y 允许 · s 总是允许 · n 拒绝 · Esc 稍后".to_string()
    };
    body.push(Line::from(Span::styled(
        format!("  {keys}"),
        Style::new().fg(DIM),
    )));

    let height = (body.len() as u16 + 2).min(area.height.saturating_sub(2));
    let rect = centered(area, width + 2, height);
    f.render_widget(Clear, Rect::new(0, rect.y, area.width, rect.height));
    let block = frame(WARN).title_top(Line::from(Span::styled(
        " 待审批 ",
        Style::new().fg(WARN),
    )));
    let inner = block.inner(rect);
    f.render_widget(block, rect);
    f.render_widget(Paragraph::new(body).wrap(Wrap { trim: false }), inner);
    app.ap_box = Some(rect);
}
