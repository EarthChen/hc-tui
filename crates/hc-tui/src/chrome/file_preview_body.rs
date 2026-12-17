//! Code-viewport line painting (line-number gutter, target highlight, search
//! match highlights, horizontal pan, scrollbar) and `Ctrl+Hover` link bar.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use unicode_width::UnicodeWidthChar;

use super::super::dialogs::contrast;
use super::super::palette::Palette;
use super::super::render::put_text;
use super::super::scroll::{ScrollMetrics, scrollbar_thumb};
use super::{FilePreviewView, SearchMatch};

/// Tab stop width used when expanding tabs inside the code preview.
const TAB_WIDTH: usize = 4;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_code_body(
    buf: &mut Buffer,
    body: Rect,
    view: &FilePreviewView<'_>,
    first_line: usize,
    total_lines: usize,
    lines: &[String],
    palette: &Palette,
    bg: ratatui::style::Color,
) -> (Rect, Option<ScrollMetrics>, usize, usize) {
    let viewport_rows = usize::from(body.height.max(1));
    if lines.is_empty() {
        put_text(
            buf,
            body.x,
            body.y,
            body.width,
            "(empty file)",
            Style::default().fg(palette.overlay0).bg(bg),
        );
        return (Rect::default(), None, 0, viewport_rows);
    }
    let needs_scrollbar = lines.len() > viewport_rows;
    let content_w = if needs_scrollbar {
        body.width.saturating_sub(1)
    } else {
        body.width
    };
    let max_scroll = lines.len().saturating_sub(viewport_rows);
    let scroll = view.scroll.min(max_scroll);
    let metrics = ScrollMetrics {
        offset_from_bottom: max_scroll.saturating_sub(scroll),
        max_offset_from_bottom: max_scroll,
        viewport_rows,
    };
    let max_line_no = first_line
        .saturating_add(lines.len().saturating_sub(1))
        .max(total_lines)
        .max(1);
    let num_digits = max_line_no.to_string().len().max(3);
    let gutter_w = u16::try_from(num_digits + 3)
        .unwrap_or(8)
        .min(content_w.saturating_sub(4));
    let code_x = body.x + gutter_w;
    let code_w = usize::from(content_w.saturating_sub(gutter_w));
    let target_bg = match palette.selection_bg {
        ratatui::style::Color::Reset => palette.surface0,
        color => color,
    };

    for row in 0..usize::from(body.height) {
        let idx = scroll + row;
        if idx >= lines.len() {
            break;
        }
        let y = body.y + row as u16;
        let line_no = first_line + idx;
        let is_target = view
            .target_start
            .is_some_and(|start| line_no >= start && line_no <= view.target_end.unwrap_or(start));
        let row_bg = if is_target { target_bg } else { bg };
        if is_target {
            for col in body.x..body.x + content_w {
                buf[(col, y)]
                    .set_symbol(" ")
                    .set_style(Style::default().bg(row_bg));
            }
        }
        let bar = if is_target { "\u{258e}" } else { "\u{2502}" };
        let gutter_text = format!("{line_no:>num_digits$} {bar} ");
        let gutter_style = if is_target {
            Style::default()
                .fg(palette.accent)
                .bg(row_bg)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(palette.overlay0).bg(row_bg)
        };
        put_text(buf, body.x, y, gutter_w, &gutter_text, gutter_style);

        paint_code_line(
            buf,
            code_x,
            y,
            code_w,
            &lines[idx],
            view.horiz_scroll,
            idx,
            view.matches,
            view.active_match,
            Style::default().fg(palette.text).bg(row_bg),
            palette,
        );
    }

    let scrollbar = if needs_scrollbar {
        let track = Rect::new(body.right().saturating_sub(1), body.y, 1, body.height);
        if let Some(thumb) = scrollbar_thumb(metrics, track) {
            for y in track.y..track.bottom() {
                buf[(track.x, y)]
                    .set_symbol("\u{2590}")
                    .set_style(Style::default().fg(palette.overlay0).bg(bg));
            }
            for y in thumb.top..thumb.top.saturating_add(thumb.len) {
                buf[(track.x, y)]
                    .set_symbol("\u{2590}")
                    .set_style(Style::default().fg(palette.overlay1).bg(bg));
            }
        }
        track
    } else {
        Rect::default()
    };
    (scrollbar, Some(metrics), max_scroll, viewport_rows)
}

#[allow(clippy::too_many_arguments)]
fn paint_code_line(
    buf: &mut Buffer,
    start_x: u16,
    y: u16,
    width: usize,
    raw: &str,
    horiz_scroll: usize,
    line_idx: usize,
    matches: &[SearchMatch],
    active_match: Option<usize>,
    base_style: Style,
    palette: &Palette,
) {
    if width == 0 {
        return;
    }
    let active_style = Style::default()
        .fg(contrast(palette))
        .bg(palette.yellow)
        .add_modifier(Modifier::BOLD);
    let match_style = Style::default()
        .fg(palette.yellow)
        .bg(palette.surface1)
        .add_modifier(Modifier::BOLD);

    let mut visual_col = 0usize;
    let mut clipped_right = false;
    for (byte_idx, ch) in raw.char_indices() {
        let style = match_style_for_byte(
            line_idx,
            byte_idx,
            matches,
            active_match,
            base_style,
            match_style,
            active_style,
        );
        if ch == '\t' {
            let spaces = TAB_WIDTH - (visual_col % TAB_WIDTH);
            for _ in 0..spaces {
                if visual_col >= horiz_scroll {
                    let dx = visual_col - horiz_scroll;
                    if dx >= width {
                        clipped_right = true;
                        break;
                    }
                    buf[(start_x + dx as u16, y)]
                        .set_symbol(" ")
                        .set_style(style);
                }
                visual_col += 1;
            }
            if clipped_right {
                break;
            }
            continue;
        }
        if ch.is_control() {
            continue;
        }
        let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
        if cw == 0 {
            continue;
        }
        if visual_col + cw <= horiz_scroll {
            visual_col += cw;
            continue;
        }
        if visual_col < horiz_scroll {
            buf[(start_x, y)].set_symbol(" ").set_style(style);
            visual_col += cw;
            continue;
        }
        let dx = visual_col - horiz_scroll;
        if dx + cw > width {
            clipped_right = true;
            break;
        }
        let mut s = [0u8; 4];
        buf[(start_x + dx as u16, y)]
            .set_symbol(ch.encode_utf8(&mut s))
            .set_style(style);
        if cw == 2 && dx + 1 < width {
            buf[(start_x + dx as u16 + 1, y)]
                .set_symbol("")
                .set_style(style);
        }
        visual_col += cw;
    }
    if clipped_right && width > 1 {
        buf[(start_x + (width - 1) as u16, y)]
            .set_symbol("\u{203a}")
            .set_style(
                Style::default()
                    .fg(palette.overlay0)
                    .bg(base_style.bg.unwrap_or(palette.panel_bg)),
            );
    }
}

fn match_style_for_byte(
    line_idx: usize,
    byte_idx: usize,
    matches: &[SearchMatch],
    active_match: Option<usize>,
    base_style: Style,
    match_style: Style,
    active_style: Style,
) -> Style {
    if matches.is_empty() {
        return base_style;
    }
    let start = matches.partition_point(|m| m.line_idx < line_idx);
    for (offset, m) in matches[start..].iter().enumerate() {
        if m.line_idx != line_idx {
            break;
        }
        if byte_idx >= m.byte_start && byte_idx < m.byte_end {
            return if active_match == Some(start + offset) {
                active_style
            } else {
                match_style
            };
        }
    }
    base_style
}
