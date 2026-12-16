//! Multi-endpoint sidebar scroll reveal tests.
use super::endpoint_nav::{app_multi, spaced_term};
use super::*;
use crate::sidebar::fixture::machine;

fn many_workspaces_app() -> App {
    let mut terms = Vec::new();
    for i in 1..=8 {
        terms.push(spaced_term(&format!("t{i}"), &format!("loc-{i}")));
    }
    for i in 1..=3 {
        terms.push(spaced_term(&format!("host-a/t{i}"), &format!("rem-{i}")));
    }
    // `host-z` is connected with zero workspaces so it sits after the last
    // workspace row in the machines sidebar.
    app_multi(
        terms,
        vec![
            machine("host-a", "connected"),
            machine("host-z", "connected"),
        ],
    )
}

#[tokio::test]
async fn revealing_the_first_local_workspace_shows_the_local_header() {
    let mut app = many_workspaces_app();
    app.area = (100, 22);
    // Start scrolled partway down the list, then reveal the first Local workspace.
    app.focused = Some("t1".into());
    app.refresh_projection();
    app.shell_state.workspace_scroll = 5;
    app.shell_state.reveal_focused_workspace = true;

    let screen = screen_lines(&draw_to(&mut app, 100, 22)).join("\n");
    assert_eq!(app.shell_state.workspace_scroll, 0);
    assert!(
        screen.contains("▾ Local"),
        "Local header must be visible:\n{screen}"
    );
    assert!(
        screen.contains("loc-1"),
        "first workspace must be visible:\n{screen}"
    );
}

#[tokio::test]
async fn revealing_the_last_workspace_shows_a_trailing_empty_machine() {
    let mut app = many_workspaces_app();
    app.area = (100, 22);
    // Focus the very last workspace (`rem-3` on `host-a`), directly above
    // the empty connected machine `host-z`.
    app.focused = Some("host-a/t3".into());
    app.refresh_projection();
    app.shell_state.workspace_scroll = 0;
    app.shell_state.reveal_focused_workspace = true;

    let screen = screen_lines(&draw_to(&mut app, 100, 22)).join("\n");
    assert!(
        screen.contains("rem-3"),
        "last workspace must be visible:\n{screen}"
    );
    assert!(
        screen.contains("▾ host-z"),
        "trailing empty machine must be visible:\n{screen}"
    );
}

#[tokio::test]
async fn revealing_on_a_tiny_viewport_keeps_the_focused_workspace_visible() {
    let mut app = many_workspaces_app();
    // Tiny height where only 2 rows fit in the machines body (header + 2-row
    // workspace exceed it): the workspace itself must still be revealed.
    app.area = (100, 8);
    app.focused = Some("t1".into());
    app.refresh_projection();
    app.shell_state.workspace_scroll = 4;
    app.shell_state.reveal_focused_workspace = true;

    let screen = screen_lines(&draw_to(&mut app, 100, 8)).join("\n");
    assert!(
        screen.contains("loc-1"),
        "focused workspace must remain visible:\n{screen}"
    );
}
