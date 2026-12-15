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
const READ: Duration = Duration::from_secs(5);
const MUTATE: Duration = Duration::from_secs(120);

/// One finished `machine.exec`.
struct Ran {
    code: i64,
    timed_out: bool,
    stdout: String,
    stderr: String,
}

impl Ran {
    fn ok(&self) -> bool {
        self.code == 0 && !self.timed_out
    }

    /// Git's own diagnostic, else the fallback (herdr `run_worktree_command`).
    fn error(&self, fallback: &str) -> String {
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

struct Git<'a> {
    conn: &'a Client,
    machine: &'a Option<String>,
}

impl Git<'_> {
    async fn run(&self, argv: &[String], timeout: Duration) -> Result<Ran, String> {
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
/// `home_of`).
async fn home_of(git: &Git<'_>, known: Option<&str>) -> Result<String, String> {
    if git.machine.is_none()
        && let Some(home) = known.filter(|home| !home.is_empty())
    {
        return Ok(home.to_owned());
    }
    let argv = ["sh", "-c", "printf %s \"$HOME\""].map(str::to_owned);
    let ran = git.run(&argv, READ).await?;
    let home = ran.stdout.trim().to_owned();
    if !ran.ok() || home.is_empty() {
        return Err("Could not find the machine's home folder".into());
    }
    Ok(home)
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
/// safety checks with the remove action.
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
    let home = home_of(&git, known_home).await?;
    let directory = resolve_directory(directory, &home)?;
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
        // The remove safety checks land with the remove action.
        WorktreeKind::Remove => {}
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
