//! The remove worktree action end to end on a fake official `hc`: the
//! confirmation, herdr-app's safety checks, the close-and-wait, and the
//! branch-preserving removal (issue #129).
use super::branch_probe::{Answers, publish, ran, serve};
use super::waiting::waiting_app;
use super::worktree::{WORKTREE_METHODS, settle};
use super::*;
use crate::chrome::worktree::WorktreeOverlay;
use crate::input::KeybindAction as A;
use crate::sidebar::fixture::term;
use crate::testcore;
use hc_vt::{Action, Key, Mods};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::sync::mpsc;

const REPO: &str = "/home/user/acme-shop";
const LINKED: &str = "/home/user/.herdr/worktrees/acme-shop/feat-x";
const GIT_DIR: &str = "/home/user/acme-shop/.git/worktrees/feat-x";

fn press(key: Key) -> input::TerminalKey {
    term_key(key, Mods::NONE, Action::Press)
}

/// A linked-worktree workspace (t2) beside its main checkout (t1), the
/// focus on the linked one. Labels give the close membership check a
/// structure it can verify.
fn linked_app() -> (App, mpsc::Receiver<testcore::FakeCore>) {
    let (mut app, rpc_rx) = waiting_app();
    let mut main_t = term("t1");
    main_t.cwd = REPO.into();
    main_t.labels.insert("herdr.space".into(), "space-a".into());
    main_t.labels.insert("herdr.tab".into(), "tab-a".into());
    let mut linked_t = term("t2");
    linked_t.cwd = LINKED.into();
    linked_t.created_ms = 7;
    linked_t
        .labels
        .insert("herdr.space".into(), "space-b".into());
    linked_t.labels.insert("herdr.tab".into(), "tab-b".into());
    publish(&mut app, vec![main_t, linked_t], &[]);
    app.view.core.as_mut().unwrap().id = "core-fake-1".into();
    // A broken directory config must not block remove — the removal
    // never uses the worktrees root (herdr-app resolves it for new
    // only).
    app.shell.worktree_directory = "not-absolute".into();
    app.focused = Some("t2".into());
    app.refresh_projection();
    (app, rpc_rx)
}

/// The remove flow's git answers: linked rev-parse facts, the home, a
/// status answer per call (`status` returns the nth call's output), a
/// worktree list, and the submodule walk. `remove_force` records whether
/// the removal carried --force.
struct RemoveAnswers {
    status: Vec<String>,
    status_calls: AtomicUsize,
    list: String,
    /// The list answer from the second call on (the confirm's re-check):
    /// the checkout got locked while the confirmation was open.
    list_later: Option<String>,
    list_calls: AtomicUsize,
    submodule_config: Option<String>,
    unpushed: bool,
}

impl RemoveAnswers {
    fn new() -> Self {
        Self {
            status: vec![String::new()],
            status_calls: AtomicUsize::new(0),
            list: format!(
                "worktree {REPO}\nHEAD abc\nbranch refs/heads/main\n\nworktree {LINKED}\nHEAD def\nbranch refs/heads/feat-x\n\n"
            ),
            list_later: None,
            list_calls: AtomicUsize::new(0),
            submodule_config: None,
            unpushed: false,
        }
    }

    fn answer(&self, req: &Value) -> Result<Value, Value> {
        let argv: Vec<String> = req["params"]["argv"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|v| v.as_str().unwrap_or("").to_owned())
                    .collect()
            })
            .unwrap_or_default();
        let has = |s: &str| argv.iter().any(|a| a == s);
        if argv.first().is_some_and(|p| p == "sh") {
            return ran(0, false, "/home/user", "");
        }
        if has("status") {
            let n = self.status_calls.fetch_add(1, Ordering::SeqCst);
            let out = self
                .status
                .get(n)
                .or_else(|| self.status.last())
                .cloned()
                .unwrap_or_default();
            return ran(0, false, &out, "");
        }
        if has("list") {
            let n = self.list_calls.fetch_add(1, Ordering::SeqCst);
            let list = match &self.list_later {
                Some(later) if n > 0 => later,
                _ => &self.list,
            };
            return ran(0, false, list, "");
        }
        if has("--absolute-git-dir") {
            return ran(0, false, &format!("{GIT_DIR}\n"), "");
        }
        if has("config") {
            return match &self.submodule_config {
                Some(records) => ran(0, false, records, ""),
                None => ran(1, false, "", ""),
            };
        }
        if has("cat-file") {
            return ran(1, false, "", "");
        }
        if has("rev-list") {
            return ran(0, false, if self.unpushed { "def\n" } else { "" }, "");
        }
        if argv.iter().any(|a| a.starts_with("HEAD:")) {
            return ran(0, false, "abc\n", "");
        }
        if has("rev-parse") && has("--git-dir") {
            return ran(0, false, ".git/modules/sub\n", "");
        }
        if has("remove") {
            return ran(0, false, "", "");
        }
        if has("rev-parse") {
            let cwd = argv.get(2).cloned().unwrap_or_default();
            if cwd == LINKED {
                return ran(0, false, &format!("{LINKED}\n{REPO}/.git\nfeat-x\n"), "");
            }
            return ran(0, false, &format!("{REPO}\n{REPO}/.git\nmain\n"), "");
        }
        ran(0, false, "", "")
    }
}

/// The shared serve answers: the remove git flow plus the close/creation
/// store calls.
fn serve_answers(state: Arc<RemoveAnswers>) -> Answers {
    Arc::new(move |req| match req["method"].as_str() {
        Some("terminal.get") => {
            let mut terminal = testcore::minimal_terminal();
            terminal["address"] = req["params"]["terminal"].clone();
            terminal["created_ms"] = json!(7);
            terminal["cwd"] = json!(LINKED);
            terminal["labels"] = json!({"herdr.space": "space-b", "herdr.tab": "tab-b"});
            Ok(terminal)
        }
        Some("terminal.kill") => {
            let mut terminal = testcore::minimal_terminal();
            terminal["address"] = req["params"]["terminal"].clone();
            terminal["created_ms"] = json!(7);
            Ok(terminal)
        }
        Some("doc.set") => Ok(json!({"version": 2})),
        _ => state.answer(req),
    })
}

/// Open the remove confirmation through the keybind. The probe's
/// checkout facts must land first: the linked-only gate reads them.
async fn open_remove(app: &mut App) {
    super::branch_probe::next_reply(app).await;
    super::branch_probe::next_reply(app).await;
    app.on_action(A::RemoveWorktree, 120);
    assert_eq!(app.pending_actions, 1);
    settle(app).await;
    assert!(matches!(app.worktree, Some(WorktreeOverlay::Remove(_))));
}

/// Publish the view without the linked terminal — its program exited.
/// The core id is set before the reconcile: the publish-driven tick
/// submits the git removal under it.
fn exit_linked(app: &mut App) {
    let mut main_t = term("t1");
    main_t.cwd = REPO.into();
    main_t.labels.insert("herdr.space".into(), "space-a".into());
    main_t.labels.insert("herdr.tab".into(), "tab-a".into());
    app.view = crate::sidebar::fixture::view(
        vec![main_t],
        vec![crate::sidebar::fixture::machine("host-a", "connected")],
    );
    app.view.core.as_mut().unwrap().id = "core-fake-1".into();
    app.reconcile_published_view();
}

#[tokio::test]
async fn remove_opens_the_confirmation_and_removes_after_the_terminals_exit() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, mut recorded) = mpsc::channel(64);
    let state = Arc::new(RemoveAnswers::new());
    let serve = serve(rpc_rx, requests, WORKTREE_METHODS, serve_answers(state));
    open_remove(&mut app).await;
    let screen = screen_lines(&draw_to(&mut app, 120, 40)).join("\n");
    assert!(screen.contains("delete worktree checkout?"), "{screen}");
    assert!(screen.contains(LINKED), "{screen}");
    assert!(
        screen.contains("The branch is not deleted. The workspace will close."),
        "{screen}"
    );
    assert!(screen.contains("↵ remove"), "{screen}");

    // Enter closes the space's terminals first.
    app.worktree_key(&press(Key::Enter));
    assert_eq!(app.pending_actions, 1);
    settle(&mut app).await; // the re-checks pass
    assert_eq!(app.pending_actions, 1, "the Close follows the re-checks");
    settle(&mut app).await; // the Close lands
    assert!(app.worktree_remove_wait.is_some());
    assert!(matches!(&app.worktree, Some(WorktreeOverlay::Remove(r)) if r.removing));
    // Still live: the git removal must not run yet.
    app.tick_worktree_remove(std::time::Instant::now());
    assert_eq!(app.pending_actions, 0);

    // The program exits; the publish-driven tick submits the removal.
    exit_linked(&mut app);
    assert_eq!(app.pending_actions, 1);
    settle(&mut app).await;
    assert!(app.worktree.is_none());
    assert!(app.worktree_remove_wait.is_none());

    let mut killed = false;
    let mut remove_argv = None;
    while let Ok(req) = recorded.try_recv() {
        if req["method"] == "terminal.kill" {
            assert_eq!(req["params"]["terminal"], json!("t2"));
            killed = true;
        }
        let argv: Vec<String> = req["params"]["argv"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|v| v.as_str().unwrap_or("").to_owned())
                    .collect()
            })
            .unwrap_or_default();
        if argv.iter().any(|a| a == "remove") {
            remove_argv = Some(argv);
        }
    }
    assert!(killed, "the space's terminal was killed");
    assert_eq!(
        remove_argv.expect("git worktree remove ran"),
        ["git", "-C", REPO, "worktree", "remove", LINKED],
        "a clean checkout removes without --force and keeps the branch"
    );
    serve.abort();
}

#[tokio::test]
async fn a_dirty_checkout_warns_upfront_and_removes_with_force() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, mut recorded) = mpsc::channel(64);
    let mut state = RemoveAnswers::new();
    state.status = vec![" M README.md\n".into()];
    let serve = serve(
        rpc_rx,
        requests,
        WORKTREE_METHODS,
        serve_answers(Arc::new(state)),
    );
    open_remove(&mut app).await;
    let screen = screen_lines(&draw_to(&mut app, 120, 40)).join("\n");
    assert!(
        screen.contains("It has uncommitted changes: they will be lost."),
        "{screen}"
    );
    assert!(screen.contains("↵ delete anyway"), "{screen}");
    assert!(matches!(&app.worktree, Some(WorktreeOverlay::Remove(r)) if r.force_confirmation));

    app.worktree_key(&press(Key::Enter));
    settle(&mut app).await; // re-checks
    settle(&mut app).await; // Close
    exit_linked(&mut app);
    settle(&mut app).await; // removal
    assert!(app.worktree.is_none());
    let mut forced = false;
    while let Ok(req) = recorded.try_recv() {
        let argv: Vec<String> = req["params"]["argv"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|v| v.as_str().unwrap_or("").to_owned())
                    .collect()
            })
            .unwrap_or_default();
        if argv.iter().any(|a| a == "remove") {
            forced = argv.iter().any(|a| a == "--force");
        }
    }
    assert!(forced, "the consented removal carries --force");
    serve.abort();
}

#[tokio::test]
async fn a_locked_worktree_refuses_the_removal() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, _recorded) = mpsc::channel(64);
    let mut state = RemoveAnswers::new();
    state.list = format!(
        "worktree {REPO}\nHEAD abc\nbranch refs/heads/main\n\nworktree {LINKED}\nHEAD def\nbranch refs/heads/feat-x\nlocked keep until friday\n\n"
    );
    let serve = serve(
        rpc_rx,
        requests,
        WORKTREE_METHODS,
        serve_answers(Arc::new(state)),
    );
    open_remove(&mut app).await;
    let screen = screen_lines(&draw_to(&mut app, 120, 40)).join("\n");
    assert!(
        screen.contains("This worktree is locked: keep until friday"),
        "{screen}"
    );
    app.worktree_key(&press(Key::Enter));
    assert_eq!(app.pending_actions, 0, "locked refuses before any close");
    assert!(app.worktree.is_some());
    serve.abort();
}

#[tokio::test]
async fn unpushed_submodule_commits_warn_and_force() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, _recorded) = mpsc::channel(64);
    let mut state = RemoveAnswers::new();
    state.submodule_config = Some("submodule.sub.path\nsub\0".into());
    state.unpushed = true;
    let serve = serve(
        rpc_rx,
        requests,
        WORKTREE_METHODS,
        serve_answers(Arc::new(state)),
    );
    open_remove(&mut app).await;
    let screen = screen_lines(&draw_to(&mut app, 120, 40)).join("\n");
    // The long warning wraps to the popup width (issue #129).
    assert!(screen.contains("Submodule sub has commits"), "{screen}");
    assert!(screen.contains("aren't pushed anywhere"), "{screen}");
    assert!(screen.contains("lost."), "{screen}");
    assert!(matches!(&app.worktree, Some(WorktreeOverlay::Remove(r)) if r.force_confirmation));
    serve.abort();
}

/// The terminals the recorded requests killed.
fn kills(recorded: &mut mpsc::Receiver<Value>) -> usize {
    let mut kills = 0;
    while let Ok(req) = recorded.try_recv() {
        if req["method"] == "terminal.kill" {
            kills += 1;
        }
    }
    kills
}

#[tokio::test]
async fn risk_appearing_after_open_asks_for_consent_before_any_terminal_closes() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, mut recorded) = mpsc::channel(64);
    let mut state = RemoveAnswers::new();
    // Clean at prepare, dirty at the confirm's re-check.
    state.status = vec![String::new(), " M README.md\n".into()];
    let serve = serve(
        rpc_rx,
        requests,
        WORKTREE_METHODS,
        serve_answers(Arc::new(state)),
    );
    open_remove(&mut app).await;
    assert!(matches!(&app.worktree, Some(WorktreeOverlay::Remove(r)) if !r.force_confirmation));
    app.worktree_key(&press(Key::Enter));
    settle(&mut app).await; // WorktreeRemoveChanged
    let Some(WorktreeOverlay::Remove(remove)) = &app.worktree else {
        panic!("the confirmation stays open for the new consent");
    };
    assert!(!remove.removing);
    assert!(remove.force_confirmation);
    assert_eq!(
        remove.error.as_deref(),
        Some("It changed since this opened. Enter again removes it anyway.")
    );
    assert_eq!(app.pending_actions, 0, "no Close was submitted");
    assert!(app.worktree_remove_wait.is_none());
    assert_eq!(kills(&mut recorded), 0, "the space's terminals stay alive");
    serve.abort();
}

#[tokio::test]
async fn a_checkout_locked_while_the_confirmation_was_open_keeps_its_terminals() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, mut recorded) = mpsc::channel(64);
    let mut state = RemoveAnswers::new();
    state.list_later = Some(format!(
        "worktree {REPO}\nHEAD abc\nbranch refs/heads/main\n\nworktree {LINKED}\nHEAD def\nbranch refs/heads/feat-x\nlocked keep until friday\n\n"
    ));
    let serve = serve(
        rpc_rx,
        requests,
        WORKTREE_METHODS,
        serve_answers(Arc::new(state)),
    );
    open_remove(&mut app).await;
    assert!(matches!(&app.worktree, Some(WorktreeOverlay::Remove(r)) if r.locked.is_none()));
    app.worktree_key(&press(Key::Enter));
    settle(&mut app).await; // the re-check refuses
    let Some(WorktreeOverlay::Remove(remove)) = &app.worktree else {
        panic!("the confirmation stays open");
    };
    assert!(!remove.removing);
    assert!(
        remove
            .error
            .as_deref()
            .is_some_and(|e| e.contains("keep until friday")),
        "{:?}",
        remove.error
    );
    assert_eq!(app.pending_actions, 0, "no Close was submitted");
    assert_eq!(kills(&mut recorded), 0, "the space's terminals stay alive");
    serve.abort();
}

#[tokio::test]
async fn a_refused_submit_releases_the_remove_confirmation() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, _recorded) = mpsc::channel(64);
    let state = Arc::new(RemoveAnswers::new());
    let serve = serve(rpc_rx, requests, WORKTREE_METHODS, serve_answers(state));
    open_remove(&mut app).await;
    // The store went away: submit refuses and no outcome will come.
    app.operations = None;
    app.worktree_key(&press(Key::Enter));
    assert!(app.worktree_pending.is_none());
    let Some(WorktreeOverlay::Remove(remove)) = &app.worktree else {
        panic!("the confirmation stays open");
    };
    assert!(!remove.removing, "Esc must work again");
    assert_eq!(app.pending_actions, 0);
    app.worktree_key(&press(Key::Escape));
    assert!(app.worktree.is_none());
    serve.abort();
}

#[tokio::test]
async fn the_wait_deadline_surfaces_a_retry_and_enter_rearms_it() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, _recorded) = mpsc::channel(64);
    let state = Arc::new(RemoveAnswers::new());
    let serve = serve(rpc_rx, requests, WORKTREE_METHODS, serve_answers(state));
    open_remove(&mut app).await;
    app.worktree_key(&press(Key::Enter));
    settle(&mut app).await; // re-checks
    settle(&mut app).await; // Close; t2 still live
    // Past the 10 s deadline with the program still writing.
    app.tick_worktree_remove(std::time::Instant::now() + std::time::Duration::from_secs(11));
    let Some(WorktreeOverlay::Remove(remove)) = &app.worktree else {
        panic!("the confirmation stays open");
    };
    assert!(!remove.removing);
    assert_eq!(
        remove.error.as_deref(),
        Some("The space's terminals haven't stopped yet. Press Enter to check again.")
    );
    // Enter re-arms the wait; the exit then completes the removal.
    app.worktree_key(&press(Key::Enter));
    assert!(matches!(&app.worktree, Some(WorktreeOverlay::Remove(r)) if r.removing));
    assert_eq!(
        app.pending_actions, 0,
        "the retry waits, it does not re-close"
    );
    exit_linked(&mut app);
    assert_eq!(app.pending_actions, 1);
    settle(&mut app).await;
    assert!(app.worktree.is_none());
    serve.abort();
}

#[tokio::test]
async fn remove_on_the_main_checkout_gets_a_notice() {
    let (mut app, rpc_rx) = linked_app();
    let (requests, _recorded) = mpsc::channel(64);
    let state = Arc::new(RemoveAnswers::new());
    let serve = serve(rpc_rx, requests, WORKTREE_METHODS, serve_answers(state));
    app.focused = Some("t1".into());
    app.refresh_projection();
    app.on_action(A::RemoveWorktree, 120);
    assert_eq!(app.pending_actions, 0);
    assert_eq!(
        app.notice.as_ref().map(|n| n.body.as_str()),
        Some("This workspace is not a linked worktree checkout.")
    );
    serve.abort();
}
