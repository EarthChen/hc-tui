// Derived from herdr src/client/shell/worktree_overlays.rs (Apache-2.0).
//! The remove confirmation's rendering (issue #129), split from
//! `worktree_render` for the file-size guideline: red-accented popup
//! with the checkout path, the keep-the-branch line, the wrapped
//! dirty/unpushed warnings and the escalating force button.

use super::dialogs::{button, contrast, row};
use super::palette::Palette;
use super::popup_frame::{PopupChrome, open_centered, overlay_bg};
use super::render::display_width;
use super::worktree::WorktreeRemove;
use super::worktree_render::{WorktreeRender, put_inner};
use ratatui::buffer::Buffer;
use ratatui::style::{Modifier, Style};

pub(super) fn render_remove(
    buf: &mut Buffer,
    remove: &WorktreeRemove,
    p: &Palette,
    shadow: bool,
) -> Option<WorktreeRender> {
    // The warnings name submodules and can run long; wrap them to the
    // popup width and grow the panel by the extra lines.
    let warnings: Vec<String> = remove
        .warnings()
        .iter()
        .flat_map(|warning| wrap_lines(warning, 68))
        .collect();
    let w = warnings.len() as u16;
    let geom = open_centered(
        buf,
        buf.area,
        70,
        8 + w,
        4,
        4,
        p.red,
        PopupChrome::Standard,
        p,
        shadow,
    )?;
    let i = geom.inner;
    let bg = overlay_bg(p);
    let base = Style::default().bg(bg);
    put_inner(
        buf,
        i,
        0,
        " delete worktree checkout?",
        base.fg(p.red).add_modifier(Modifier::BOLD),
    );
    put_inner(
        buf,
        i,
        1,
        " This removes the checkout folder:",
        base.fg(p.text),
    );
    put_inner(buf, i, 2, &format!(" {}", remove.path), base.fg(p.subtext0));
    put_inner(
        buf,
        i,
        3,
        " The branch is not deleted. The workspace will close.",
        base.fg(p.text),
    );
    for (offset, warning) in warnings.iter().enumerate() {
        put_inner(
            buf,
            i,
            4 + offset as u16,
            &format!(" {warning}"),
            base.fg(p.red),
        );
    }
    let status = if remove.removing {
        Some((" removing…".to_owned(), p.accent))
    } else {
        remove
            .error
            .as_ref()
            .map(|error| (format!(" {error}"), p.red))
            .or_else(|| {
                remove
                    .locked_message()
                    .map(|msg| (format!(" {msg}"), p.red))
            })
    };
    if let Some((text, color)) = status {
        put_inner(buf, i, 5 + w, &text, base.fg(color));
    }
    let buttons = row(i, &[18, 12], 2, 7 + w);
    let [primary, cancel] = buttons.as_slice() else {
        return None;
    };
    button(
        buf,
        *primary,
        if remove.force_confirmation {
            " ↵ delete anyway "
        } else {
            " ↵ remove "
        },
        Style::default()
            .fg(contrast(p))
            .bg(p.red)
            .add_modifier(Modifier::BOLD),
    );
    button(
        buf,
        *cancel,
        " esc cancel ",
        Style::default()
            .fg(p.text)
            .bg(p.surface0)
            .add_modifier(Modifier::BOLD),
    );
    Some(WorktreeRender {
        primary: *primary,
        cancel: *cancel,
        cursor: None,
        ..Default::default()
    })
}

/// Word-wrap to `width` columns; a word longer than the width splits
/// hard. Used for the remove warnings, which name submodules.
fn wrap_lines(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split(' ') {
        let mut word = word;
        loop {
            let candidate = if line.is_empty() {
                word.to_owned()
            } else {
                format!("{line} {word}")
            };
            if display_width(&candidate) <= width as u16 {
                line = candidate;
                break;
            }
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
                continue;
            }
            // One overlong word: split it at the width.
            // Cut on char boundaries; always take at least one char so a
            // wide glyph never loops forever.
            let end = word
                .char_indices()
                .map(|(start, c)| start + c.len_utf8())
                .take_while(|&end| display_width(&word[..end]) <= width as u16)
                .last()
                .or_else(|| word.chars().next().map(char::len_utf8))
                .unwrap_or(0);
            lines.push(word[..end].to_owned());
            word = &word[end..];
            if word.is_empty() {
                break;
            }
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}
