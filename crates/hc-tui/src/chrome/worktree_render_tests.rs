//! Worktree overlay rendering on tiny and narrow terminals (issue #129):
//! no overlay may index past the buffer, and a wide-glyph path must wrap
//! without splitting a character.
use super::palette::Palette;
use super::text_editor::TextEditor;
use super::worktree::{
    WorktreeCreate, WorktreeOpen, WorktreeOpenEntry, WorktreeOverlay, WorktreeRemove,
};
use super::worktree_render::render_worktree_overlay_with_shadow;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

fn create() -> WorktreeOverlay {
    WorktreeOverlay::Create(WorktreeCreate {
        machine: None,
        repo_name: "acme".into(),
        repo_root: "/home/user/acme".into(),
        directory: "/home/user/.herdr/worktrees".into(),
        branch: TextEditor::new("worktree/clear-river", true),
        checkout_path: "/home/user/.herdr/worktrees/acme/clear-river".into(),
        error: Some("branch is required".into()),
        creating: false,
    })
}

fn open() -> WorktreeOverlay {
    let entry = |label: &str| WorktreeOpenEntry {
        path: format!("/home/user/{label}"),
        branch: Some(label.into()),
        is_linked_worktree: true,
        is_detached: false,
        open_workspace_id: None,
        label: label.into(),
    };
    WorktreeOverlay::Open(WorktreeOpen {
        machine: None,
        entries: vec![entry("main"), entry("feat-x"), entry("feat-y")],
        selected: 0,
        query: TextEditor::default(),
        search_focused: true,
        error: Some("could not open".into()),
        opening: false,
    })
}

fn remove() -> WorktreeOverlay {
    WorktreeOverlay::Remove(WorktreeRemove {
        workspace_id: "w1".into(),
        machine: None,
        repo_root: "/home/user/acme".into(),
        path: "/home/user/.herdr/worktrees/acme/feat-x".into(),
        dirty: true,
        unpushed: vec!["sub".into()],
        locked: None,
        force_confirmation: true,
        error: Some("It changed since this opened.".into()),
        removing: false,
    })
}

#[test]
fn every_overlay_draws_on_every_small_terminal_size() {
    let palette = Palette::catppuccin();
    for overlay in [create(), open(), remove()] {
        for width in 1..=100 {
            for height in 1..=30 {
                let mut buf = Buffer::empty(Rect::new(0, 0, width, height));
                // A panic here fails the test: an index past the buffer.
                let _ = render_worktree_overlay_with_shadow(&mut buf, &overlay, &palette, true);
            }
        }
    }
}

#[test]
fn a_wide_glyph_warning_wraps_on_char_boundaries() {
    let palette = Palette::catppuccin();
    let mut overlay = remove();
    if let WorktreeOverlay::Remove(remove) = &mut overlay {
        // One unbroken 100-column word of double-width glyphs.
        remove.unpushed = vec!["模块".repeat(25)];
    }
    let mut buf = Buffer::empty(Rect::new(0, 0, 120, 40));
    let render = render_worktree_overlay_with_shadow(&mut buf, &overlay, &palette, true);
    assert!(render.is_some());
}

fn screen(buf: &Buffer) -> String {
    (0..buf.area.height)
        .map(|y| {
            (0..buf.area.width)
                .map(|x| buf[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn a_short_terminal_clips_rows_it_cannot_fit_and_keeps_the_buttons() {
    let palette = Palette::catppuccin();
    for overlay in [create(), open(), remove()] {
        for height in 4..=12 {
            let mut buf = Buffer::empty(Rect::new(0, 0, 100, height));
            let render = render_worktree_overlay_with_shadow(&mut buf, &overlay, &palette, false);
            assert!(render.is_some());
            let screen = screen(&buf);
            let rows: Vec<&str> = screen.lines().collect();
            let top = rows
                .iter()
                .position(|r| r.contains('╭'))
                .expect("frame top");
            let bottom = rows
                .iter()
                .rposition(|r| r.contains('╰'))
                .expect("frame bottom");
            assert!(screen.contains("esc cancel"), "{screen}");
            // The host behind the popup was blank: text outside the
            // frame's rows leaked from an unclipped inner row.
            // Neither border row carries text from an unclipped inner row.
            for y in [top, bottom] {
                assert!(
                    !rows[y].chars().any(char::is_alphanumeric),
                    "height {height}, border row {y}:\n{screen}"
                );
            }
            for (y, row) in rows.iter().enumerate() {
                if y < top || y > bottom {
                    assert!(row.trim().is_empty(), "height {height}, row {y}:\n{screen}");
                }
            }
        }
    }
}
