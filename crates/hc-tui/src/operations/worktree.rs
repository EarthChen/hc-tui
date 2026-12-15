//! The worktree actions' git sequences (issue #129): read-only prepare
//! facts and `git worktree add`, every command one `machine.exec` on the
//! workspace's machine (`on` unset for the connected core's own). The
//! command shapes follow herdr `src/worktree.rs` and herdr-app
//! `defaults/mods/worktree/main.js` (Apache-2.0); hc-tui runs them
//! through the core instead of a local server.

use super::{Outcome, WorktreeKind, WorktreePrep};
use crate::selection::base64_decode;
use crate::worktree;
use hc_proto::client::{CallError, Client};
use hc_proto::jsonrpc::error_kind;
use serde_json::json;
use std::time::Duration;

/// Read-only probes stay bound like the branch probe's; a checkout can
/// take a while on a big repo, so the mutation borrows the protocol
/// call-timeout scale (herdr-app allows 600 s; 120 s matches `PutImage`).
pub(super) const READ: Duration = Duration::from_secs(5);
const MUTATE: Duration = Duration::from_secs(120);

/// One finished `machine.exec`.
pub(super) struct Ran {
    code: i64,
    timed_out: bool,
    pub stdout: String,
    pub stderr: String,
}

impl Ran {
    pub(super) fn ok(&self) -> bool {
        self.code == 0 && !self.timed_out
    }

    /// Git's own diagnostic, else the fallback (herdr `run_worktree_command`).
    pub(super) fn error(&self, fallback: &str) -> String {
        if self.timed_out {
            return "git timed out".into();
        }
        let stderr = self.stderr.trim();
        let stdout = self.stdout.trim();
        if !stderr.is_empty() {
            stderr.to_owned()
        } else if !stdout.is_empty() {
            stdout.to_owned()
        } else {
            fallback.to_owned()
        }
    }
}

/// The exec text streams arrive base64, lossy like the branch probe's.
fn text(value: &serde_json::Value) -> String {
    value
        .as_str()
        .and_then(base64_decode)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default()
}

/// A refusal that holds for the whole call: the core does not offer
/// exec, denies it, or rejects the fixed params. Anything else is the
/// machine's momentary state and reads as its own error text.
fn exec_error(error: CallError) -> String {
    match error {
        CallError::Unsupported { .. } => "This core does not offer machine.exec".into(),
        CallError::Rpc(rpc) if rpc.is_kind(error_kind::DENIED) => {
            "This core denied machine.exec".into()
        }
        CallError::Rpc(rpc) if rpc.is_kind(error_kind::UNKNOWN_METHOD) => {
            "This core does not offer machine.exec".into()
        }
        other => other.to_string(),
    }
}

pub(super) struct Git<'a> {
    conn: &'a Client,
    machine: &'a Option<String>,
}

impl Git<'_> {
    pub(super) async fn run(&self, argv: &[String], timeout: Duration) -> Result<Ran, String> {
        let params = json!({
            "argv": argv,
            "on": self.machine,
            "timeout": timeout.as_secs_f64(),
        });
        let result = self
            .conn
            .call_timeout("machine.exec", Some(params), timeout)
            .await
            .map_err(exec_error)?;
        Ok(Ran {
            code: result["code"].as_i64().unwrap_or(-1),
            timed_out: result["timed_out"].as_bool().unwrap_or(false),
            stdout: text(&result["stdout"]),
            stderr: text(&result["stderr"]),
        })
    }
}

/// The machine's home: this client's when the core runs here and the
/// caller knows it, else probed once (herdr-app `init`, waiting_wire
/// `home_of`). Windows machines have no `sh`; fall back to PowerShell
/// like herdr-app.
async fn home_of(git: &Git<'_>, known: Option<&str>) -> Result<String, String> {
    if git.machine.is_none()
        && let Some(home) = known.filter(|home| !home.is_empty())
    {
        return Ok(home.to_owned());
    }
    let probes: &[&[&str]] = &[
        &["sh", "-c", "printf %s \"$HOME\""],
        &[
            "powershell.exe",
            "-NoProfile",
            "-Command",
            "[Console]::Write($HOME)",
        ],
    ];
    for probe in probes {
        let argv: Vec<String> = probe.iter().map(|part| part.to_string()).collect();
        let ran = git.run(&argv, READ).await?;
        let home = ran.stdout.trim().to_owned();
        if ran.ok() && !home.is_empty() {
            return Ok(home);
        }
    }
    Err("Could not find the machine's home folder".into())
}

/// The configured worktrees root, expanded and validated (herdr-app
/// `root`): a non-empty absolute path or `~/…`, no trailing separator.
fn resolve_directory(directory: &str, home: &str) -> Result<String, String> {
    if directory.trim().is_empty() {
        return Err("worktrees.directory must be a non-empty path".into());
    }
    let path = worktree::expand_tilde(directory, home);
    if !path.starts_with('/') && !path.contains(":/") {
        return Err("worktrees.directory must be an absolute path or start with ~/".into());
    }
    Ok(path.trim_end_matches('/').to_owned())
}

/// The read-only facts the overlays open with. `New` needs the repo and
/// the directory; `Open` also lists the checkouts; `Remove` adds the
/// dirty/locked/unpushed-submodule safety checks (herdr-app).
pub(super) async fn prepare(
    conn: &Client,
    machine: &Option<String>,
    folder: &str,
    directory: &str,
    known_home: Option<&str>,
    kind: WorktreeKind,
    workspace_id: &str,
) -> Result<Outcome, String> {
    let git = Git { conn, machine };
    let rev = git.run(&worktree::rev_parse_argv(folder), READ).await?;
    if !rev.ok() {
        if rev.stderr.to_lowercase().contains("not a git repository") {
            return Err("Worktree actions require a workspace inside a Git work tree".into());
        }
        return Err(rev.error("git rev-parse failed"));
    }
    let mut lines = rev.stdout.lines();
    let top = lines.next().unwrap_or_default();
    let common = lines.next().unwrap_or_default();
    if top.is_empty() || common.is_empty() {
        return Err("git rev-parse failed".into());
    }
    let facts = worktree::repo_facts(top, common);
    // Only `New` resolves the directory root (herdr-app): open and
    // remove never use it and must not fail on a broken directory
    // config or an unresolvable remote home.
    let directory = if kind == WorktreeKind::New {
        let home = home_of(&git, known_home).await?;
        resolve_directory(directory, &home)?
    } else {
        String::new()
    };
    let mut prep = WorktreePrep {
        kind,
        facts,
        directory,
        entries: Vec::new(),
        dirty: false,
        locked: None,
        unpushed: Vec::new(),
    };
    match kind {
        WorktreeKind::New => {}
        WorktreeKind::Open => {
            let list = git
                .run(&worktree::worktree_list_argv(&prep.facts.main), READ)
                .await?;
            if !list.ok() {
                return Err(list.error("git worktree list failed"));
            }
            prep.entries = worktree::parse_worktree_list(&list.stdout);
        }
        // The remove safety checks: dirty status, the lock, and
        // submodule commits that exist nowhere else (herdr-app).
        WorktreeKind::Remove => {
            let status = git
                .run(&worktree::status_argv(&prep.facts.top), READ)
                .await?;
            if !status.ok() {
                return Err(status.error("git status failed"));
            }
            prep.dirty = !status.stdout.trim().is_empty();
            let list = git
                .run(&worktree::worktree_list_argv(&prep.facts.main), READ)
                .await?;
            if !list.ok() {
                return Err(list.error("git worktree list failed"));
            }
            prep.locked = worktree::parse_worktree_list(&list.stdout)
                .into_iter()
                .find(|entry| entry.path == prep.facts.top)
                .and_then(|entry| entry.locked);
            let (_, unpushed) =
                super::worktree_submodules::unpushed_submodules(&git, &prep.facts.top).await?;
            prep.unpushed = unpushed;
        }
    }
    Ok(Outcome::WorktreePrepared {
        core: conn.core().id.clone(),
        workspace_id: workspace_id.to_owned(),
        prep: Box::new(prep),
    })
}

/// `git worktree add`: an existing local branch is checked out, a new
/// one starts from `HEAD` (herdr `run_worktree_add_command`).
pub(super) async fn add(
    conn: &Client,
    machine: &Option<String>,
    repo_root: &str,
    path: &str,
    branch: &str,
) -> Result<Outcome, String> {
    let git = Git { conn, machine };
    let show = git
        .run(&worktree::show_ref_argv(repo_root, branch), READ)
        .await?;
    if show.timed_out {
        return Err(show.error("git show-ref failed"));
    }
    let argv = match show.code {
        0 => worktree::add_existing_branch_argv(repo_root, path, branch),
        1 => worktree::add_new_branch_argv(repo_root, path, branch, "HEAD"),
        _ => return Err(show.error("git show-ref failed")),
    };
    let ran = git.run(&argv, MUTATE).await?;
    if !ran.ok() {
        return Err(ran.error("git worktree add failed"));
    }
    Ok(Outcome::WorktreeAdded {
        core: conn.core().id.clone(),
        path: path.to_owned(),
        machine: machine.clone(),
    })
}

/// `git worktree remove` with herdr-app's safety re-checks: risk that
/// appeared since the overlay opened asks for consent again, a locked
/// worktree refuses, and the removal forces only what the consent
/// covers. The caller closes the space's terminals and waits for them
/// to exit before submitting this.
pub(super) async fn remove(
    conn: &Client,
    machine: &Option<String>,
    repo_root: &str,
    path: &str,
    force: bool,
    dirty_at_open: bool,
    unpushed_at_open: &[String],
) -> Result<Outcome, String> {
    let git = Git { conn, machine };
    let status = git.run(&worktree::status_argv(path), READ).await?;
    if !status.ok() {
        return Err(status.error("git status failed"));
    }
    let dirty = !status.stdout.trim().is_empty();
    let (mods, unpushed) = super::worktree_submodules::unpushed_submodules(&git, path).await?;
    let changed =
        (dirty && !dirty_at_open) || unpushed.iter().any(|name| !unpushed_at_open.contains(name));
    if changed {
        return Ok(Outcome::WorktreeRemoveChanged {
            core: conn.core().id.clone(),
            dirty,
            unpushed,
        });
    }
    let list = git
        .run(&worktree::worktree_list_argv(repo_root), READ)
        .await?;
    if !list.ok() {
        return Err(list.error("git worktree list failed"));
    }
    if let Some(lock) = worktree::parse_worktree_list(&list.stdout)
        .into_iter()
        .find(|entry| entry.path == path)
        .and_then(|entry| entry.locked)
    {
        return Err(worktree::locked_message(&lock));
    }
    // git refuses a dirty checkout or one with submodules unless forced;
    // the overlay already showed what is at risk.
    let force = force || dirty || mods > 0;
    let ran = git
        .run(&worktree::remove_argv(repo_root, path, force), MUTATE)
        .await?;
    if !ran.ok() {
        return Err(ran.error("git worktree remove failed"));
    }
    Ok(Outcome::WorktreeRemoved {
        core: conn.core().id.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_expands_tilde_and_rejects_relative_paths() {
        assert_eq!(
            resolve_directory("~/.herdr/worktrees", "/home/user").unwrap(),
            "/home/user/.herdr/worktrees"
        );
        assert_eq!(
            resolve_directory("/tmp/worktrees/", "/home/user").unwrap(),
            "/tmp/worktrees"
        );
        assert!(resolve_directory("relative/path", "/home/user").is_err());
        assert!(resolve_directory("  ", "/home/user").is_err());
    }

    #[test]
    fn ran_error_prefers_stderr_then_stdout_then_fallback() {
        let ran = Ran {
            code: 1,
            timed_out: false,
            stdout: "out".into(),
            stderr: "err".into(),
        };
        assert_eq!(ran.error("fallback"), "err");
        let ran = Ran {
            stderr: String::new(),
            ..ran
        };
        assert_eq!(ran.error("fallback"), "out");
        let ran = Ran {
            stdout: String::new(),
            ..ran
        };
        assert_eq!(ran.error("fallback"), "fallback");
        let ran = Ran {
            timed_out: true,
            ..ran
        };
        assert_eq!(ran.error("fallback"), "git timed out");
    }
}
