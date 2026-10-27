use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

use crate::text;

#[derive(Clone, Copy)]
pub struct Md {
    pub text: Color,
    pub dim: Color,
    pub subtle: Color,
    pub accent: Color,
    pub accent2: Color,
    pub code_bg: Color,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Text,
    Strong,
    Em,
    Strike,
    Code,
    Link,
}

struct Piece {
    text: String,
    kind: Kind,
    url: Option<String>,
}

impl Md {
    fn style(&self, kind: Kind) -> Style {
        match kind {
            Kind::Text => Style::new().fg(self.text),
            Kind::Strong => Style::new().fg(self.text).add_modifier(Modifier::BOLD),
            Kind::Em => Style::new().fg(self.text).add_modifier(Modifier::ITALIC),
            Kind::Strike => Style::new().fg(self.subtle).add_modifier(Modifier::CROSSED_OUT),
            Kind::Code => Style::new().fg(self.accent2).bg(self.code_bg),
            Kind::Link => Style::new().fg(self.accent).add_modifier(Modifier::UNDERLINED),
        }
    }
}

/// Render a markdown body into styled lines that fit `width` cells.
pub fn render(body: &str, width: usize, md: &Md) -> Vec<Line<'static>> {
    let width = width.max(8);
    let mut out: Vec<Line<'static>> = Vec::new();
    let mut fence: Option<Vec<String>> = None;
    let rows: Vec<&str> = body.lines().collect();
    let mut index = 0usize;

    while index < rows.len() {
        let raw = rows[index];
        index += 1;
        let line = raw.trim_end();
        let trimmed = line.trim_start();

        if fence.is_none() && is_table_start(&rows, index - 1) {
            let mut table: Vec<Vec<String>> = vec![split_row(trimmed)];
            let mut cursor = index + 1;
            while cursor < rows.len() {
                let next = rows[cursor].trim();
                if next.is_empty() || !next.contains('|') {
                    break;
                }
                table.push(split_row(next));
                cursor += 1;
            }
            index = cursor;
            push_table(&mut out, &table, width, md);
            continue;
        }

        if trimmed.starts_with("```") {
            match fence.take() {
                Some(code) => push_code(&mut out, &code, width, md),
                None => fence = Some(Vec::new()),
            }
            continue;
        }
        if let Some(code) = fence.as_mut() {
            code.push(line.to_string());
            continue;
        }
        if trimmed.is_empty() {
            if out.last().is_some_and(|line| !is_blank(line)) {
                out.push(Line::from(""));
            }
            continue;
        }
        if is_hr(trimmed) {
            out.push(Line::from(Span::styled(
                "─".repeat(width.min(40)),
                Style::new().fg(md.subtle),
            )));
            continue;
        }
        if let Some(rest) = heading(trimmed) {
            let pieces = push_wrapped(parse_inline(rest), width, md);
            out.extend(pieces.into_iter().map(|mut line| {
                line.spans = line
                    .spans
                    .into_iter()
                    .map(|span| {
                        Span::styled(
                            span.content,
                            Style::new().fg(md.accent).add_modifier(Modifier::BOLD),
                        )
                    })
                    .collect();
                line
            }));
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix('>') {
            let rest = rest.trim_start().to_string();
            let inner = push_wrapped(parse_inline(&rest), width.saturating_sub(2), md);
            for mut line in inner {
                line.spans
                    .insert(0, Span::styled("▎ ", Style::new().fg(md.subtle)));
                line.spans = line
                    .spans
                    .into_iter()
                    .map(|span| {
                        let mut style = span.style;
                        style = style.fg(md.dim).add_modifier(Modifier::ITALIC);
                        Span::styled(span.content, style)
                    })
                    .collect();
                out.push(line);
            }
            continue;
        }
        if let Some((marker, rest)) = bullet(trimmed) {
            let hang = text::width(&marker) + 1;
            let inner = parse_inline(rest);
            let wrapped = push_wrapped(inner, width.saturating_sub(hang), md);
            for (i, mut line) in wrapped.into_iter().enumerate() {
                let prefix = if i == 0 {
                    format!("{marker} ")
                } else {
                    " ".repeat(hang)
                };
                line.spans
                    .insert(0, Span::styled(prefix, Style::new().fg(md.subtle)));
                out.push(line);
            }
            continue;
        }
        out.extend(push_wrapped(parse_inline(trimmed), width, md));
    }

    if let Some(code) = fence {
        push_code(&mut out, &code, width, md);
    }
    while out.last().is_some_and(|line| is_blank(line)) {
        out.pop();
    }
    out
}

fn is_table_start(rows: &[&str], index: usize) -> bool {
    let Some(header) = rows.get(index) else {
        return false;
    };
    if !header.contains('|') {
        return false;
    }
    let Some(sep) = rows.get(index + 1) else {
        return false;
    };
    let sep = sep.trim();
    if !sep.contains('-') {
        return false;
    }
    let cells = split_row(sep);
    !cells.is_empty()
        && cells.iter().all(|cell| {
            let cell = cell.trim();
            !cell.is_empty()
                && cell
                    .chars()
                    .all(|c| c == '-' || c == ':' || c == ' ')
                && cell.contains('-')
        })
}

fn split_row(line: &str) -> Vec<String> {
    let trimmed = line.trim();
    let trimmed = trimmed.strip_prefix('|').unwrap_or(trimmed);
    let trimmed = trimmed.strip_suffix('|').unwrap_or(trimmed);
    trimmed.split('|').map(|cell| cell.trim().to_string()).collect()
}

fn push_table(out: &mut Vec<Line<'static>>, table: &[Vec<String>], width: usize, md: &Md) {
    let cols = table.iter().map(Vec::len).max().unwrap_or(0);
    if cols == 0 {
        return;
    }
    let mut widths = vec![3usize; cols];
    for row in table {
        for (c, cell) in row.iter().enumerate() {
            widths[c] = widths[c].max(text::width(cell));
        }
    }
    // Shrink the widest column until the table fits the pane.
    loop {
        let total: usize = widths.iter().sum::<usize>() + 3 * (cols - 1);
        if total <= width {
            break;
        }
        let Some((widest, _)) = widths
            .iter()
            .enumerate()
            .max_by_key(|(_, w)| **w)
        else {
            break;
        };
        if widths[widest] <= 4 {
            break;
        }
        widths[widest] -= 1;
    }

    for (r, row) in table.iter().enumerate() {
        let header = r == 0;
        let mut spans: Vec<Span<'static>> = Vec::new();
        for (c, col_w) in widths.iter().enumerate() {
            let cell = row.get(c).map(String::as_str).unwrap_or("");
            let cell = text::trunc(cell, *col_w);
            let pad = col_w.saturating_sub(text::width(&cell));
            let style = if header {
                Style::new().fg(md.accent).add_modifier(Modifier::BOLD)
            } else {
                Style::new().fg(md.text)
            };
            spans.push(Span::styled(cell, style));
            if c + 1 < cols {
                spans.push(Span::styled(" ".repeat(pad), Style::new()));
                spans.push(Span::styled(" │ ", Style::new().fg(md.subtle)));
            }
        }
        out.push(Line::from(spans));
        if header {
            let mut rule: Vec<Span<'static>> = Vec::new();
            for (c, col_w) in widths.iter().enumerate() {
                rule.push(Span::styled("─".repeat(*col_w), Style::new().fg(md.subtle)));
                if c + 1 < cols {
                    rule.push(Span::styled("─┼─", Style::new().fg(md.subtle)));
                }
            }
            out.push(Line::from(rule));
        }
    }
}

fn is_blank(line: &Line<'_>) -> bool {
    line.spans.iter().all(|span| span.content.trim().is_empty())
}

fn is_hr(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.len() >= 3
        && (trimmed.chars().all(|c| c == '-')
            || trimmed.chars().all(|c| c == '*')
            || trimmed.chars().all(|c| c == '_'))
}

fn heading(line: &str) -> Option<&str> {
    let hashes = line.chars().take_while(|c| *c == '#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let rest = &line[hashes..];
    if !rest.starts_with(' ') {
        return None;
    }
    Some(rest.trim_start().trim_end_matches('#').trim_end())
}

fn bullet(line: &str) -> Option<(String, &str)> {
    for marker in ["- ", "* ", "+ "] {
        if let Some(rest) = line.strip_prefix(marker) {
            return Some(("•".to_string(), rest));
        }
    }
    let digits = line.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && digits <= 3 {
        let rest = &line[digits..];
        if let Some(text) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
            return Some((format!("{}.", &line[..digits]), text));
        }
    }
    None
}

fn push_code(out: &mut Vec<Line<'static>>, code: &[String], width: usize, md: &Md) {
    for line in code {
        out.push(Line::from(vec![
            Span::styled("▏ ", Style::new().fg(md.accent)),
            Span::styled(
                text::trunc(line, width.saturating_sub(2)),
                Style::new().fg(Color::Rgb(201, 209, 217)),
            ),
        ]));
    }
}

fn parse_inline(text: &str) -> Vec<Piece> {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<Piece> = Vec::new();
    let mut buf = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '`' {
            if let Some(end) = chars[i + 1..].iter().position(|v| *v == '`') {
                flush(&mut out, &mut buf);
                let code: String = chars[i + 1..i + 1 + end].iter().collect();
                out.push(Piece {
                    text: code,
                    kind: Kind::Code,
                    url: None,
                });
                i += end + 2;
                continue;
            }
        }
        if c == '[' {
            if let Some(close) = chars[i + 1..].iter().position(|v| *v == ']') {
                let mut j = i + close + 2;
                if chars.get(j.wrapping_sub(1)) == Some(&'(') {
                    if let Some(end) = chars[j..].iter().position(|v| *v == ')') {
                        flush(&mut out, &mut buf);
                        let label: String = chars[i + 1..i + 1 + close].iter().collect();
                        let url: String = chars[j..j + end].iter().collect();
                        out.push(Piece {
                            text: label,
                            kind: Kind::Link,
                            url: Some(url),
                        });
                        j += end + 1;
                        i = j;
                        continue;
                    }
                }
            }
        }
        if c == '*' || c == '_' || c == '~' {
            let run = chars[i..].iter().take_while(|v| **v == c).count();
            let (kind, need) = match (c, run) {
                ('~', 2) => (Kind::Strike, 2),
                (_, 2) => (Kind::Strong, 2),
                (_, 1) => (Kind::Em, 1),
                _ => (Kind::Text, 0),
            };
            if need > 0 {
                let end = find_close(&chars, i + need, c, need);
                if let Some(end) = end {
                    flush(&mut out, &mut buf);
                    let inner: String = chars[i + need..end].iter().collect();
                    out.push(Piece {
                        text: inner,
                        kind,
                        url: None,
                    });
                    i = end + need;
                    continue;
                }
            }
        }
        buf.push(c);
        i += 1;
    }
    flush(&mut out, &mut buf);
    out
}

fn find_close(chars: &[char], from: usize, mark: char, need: usize) -> Option<usize> {
    let mut i = from;
    while i < chars.len() {
        if chars[i] == mark {
            let run = chars[i..].iter().take_while(|v| **v == mark).count();
            if run >= need {
                return Some(i);
            }
            i += run;
            continue;
        }
        i += 1;
    }
    None
}

fn flush(out: &mut Vec<Piece>, buf: &mut String) {
    if !buf.is_empty() {
        out.push(Piece {
            text: std::mem::take(buf),
            kind: Kind::Text,
            url: None,
        });
    }
}

fn push_wrapped(pieces: Vec<Piece>, width: usize, md: &Md) -> Vec<Line<'static>> {
    let width = width.max(4);
    // Flatten to (char, style) so wrapping never loses characters or splits spans.
    let mut cells: Vec<(char, Style)> = Vec::new();
    for piece in pieces {
        let style = md.style(piece.kind);
        for c in piece.text.chars() {
            cells.push((c, style));
        }
        if let Some(url) = piece.url {
            for c in format!(" {url}").chars() {
                cells.push((c, Style::new().fg(md.subtle)));
            }
        }
    }
    if cells.is_empty() {
        return vec![Line::from("")];
    }

    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut start = 0usize;
    let mut last_space: Option<usize> = None;
    let mut used = 0usize;
    let mut i = 0usize;
    while i < cells.len() {
        let cw = unicode_width::UnicodeWidthChar::width(cells[i].0).unwrap_or(0);
        if used + cw > width && i > start {
            let cut = match last_space {
                Some(pos) if pos > start => pos,
                _ => i,
            };
            lines.push(build_line(&cells[start..cut], md));
            start = if cut < cells.len() && cells[cut].0 == ' ' {
                cut + 1
            } else {
                cut
            };
            used = cells[start..i]
                .iter()
                .map(|(c, _)| unicode_width::UnicodeWidthChar::width(*c).unwrap_or(0))
                .sum();
            last_space = cells[start..i]
                .iter()
                .rposition(|(c, _)| *c == ' ')
                .map(|pos| start + pos);
            continue;
        }
        if cells[i].0 == ' ' {
            last_space = Some(i);
        }
        used += cw;
        i += 1;
    }
    if start < cells.len() {
        lines.push(build_line(&cells[start..], md));
    }
    if lines.is_empty() {
        lines.push(Line::from(""));
    }
    lines
}

fn build_line(cells: &[(char, Style)], _md: &Md) -> Line<'static> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut buf = String::new();
    let mut style: Option<Style> = None;
    for (c, cell_style) in cells {
        if style != Some(*cell_style) {
            if !buf.is_empty() {
                spans.push(Span::styled(std::mem::take(&mut buf), style.unwrap_or_default()));
            }
            style = Some(*cell_style);
        }
        buf.push(*c);
    }
    if !buf.is_empty() {
        spans.push(Span::styled(buf, style.unwrap_or_default()));
    }
    if spans.is_empty() {
        spans.push(Span::raw(""));
    }
    Line::from(spans)
}


#[cfg(test)]
mod tests {
    use super::*;

    fn theme() -> Md {
        Md {
            text: Color::Rgb(232, 230, 224),
            dim: Color::Rgb(141, 149, 166),
            subtle: Color::Rgb(94, 102, 115),
            accent: Color::Rgb(125, 161, 222),
            accent2: Color::Rgb(171, 194, 236),
            code_bg: Color::Rgb(36, 43, 58),
        }
    }

    fn plain(lines: &[Line<'static>]) -> Vec<String> {
        lines
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect::<String>()
            })
            .collect()
    }

    #[test]
    fn renders_table_without_pipes_or_dashes() {
        let body = "桌面端\n\n| 平台 | 安装包 |\n| --- | --- |\n| macOS | Apple Silicon 版、Intel 版 |\n| Windows | x64 版、ARM64 版 |";
        let lines = plain(&render(body, 70, &theme()));
        assert_eq!(lines[0], "桌面端");
        assert_eq!(lines[2], "平台    │ 安装包");
        assert!(lines[3].starts_with("────────┼"));
        assert!(lines[4].starts_with("macOS   │ Apple Silicon"));
        assert!(!lines.iter().any(|line| line.contains("---")));
    }

    #[test]
    fn renders_lists_quotes_and_code() {
        let body = "- 一\n- 二\n\n> 引用\n\n```\nlet a = 1;\n```";
        let lines = plain(&render(body, 40, &theme()));
        assert_eq!(lines[0], "• 一");
        assert_eq!(lines[1], "• 二");
        assert_eq!(lines[3], "▎ 引用");
        assert_eq!(lines[5], "▏ let a = 1;");
    }
}
