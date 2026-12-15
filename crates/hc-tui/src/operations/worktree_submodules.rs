// Derived from herdr-app defaults/mods/worktree/main.js (`modules`,
// `submodules`) (Apache-2.0).
//! The remove action's submodule walk over `machine.exec`: every
//! submodule repo git keeps for a checkout (nested ones too), and the
//! names of those with commits that exist nowhere else.

use super::worktree::{Git, Ran};
use crate::worktree_submodules as pure;

/// One submodule repo git keeps for the checkout.
struct Module {
    name: String,
    dir: String,
    pinned: String,
}

/// The worktree's submodules and the names of those with unpushed
/// commits. A failed check propagates — the remove must not proceed
/// without knowing what is at risk (herdr-app `submodules`).
pub(super) async fn unpushed_submodules(
    git: &Git<'_>,
    top: &str,
) -> Result<(usize, Vec<String>), String> {
    let git_dir = git
        .run(&pure::absolute_git_dir_argv(top), super::worktree::READ)
        .await?;
    if !git_dir.ok() {
        return Err(git_dir.error("git rev-parse failed"));
    }
    let git_dir = git_dir.stdout.trim_end_matches(['\r', '\n']).to_owned();
    let mods = modules(
        git,
        &git_dir,
        &["--file", &format!("{top}/.gitmodules")],
        "",
    )
    .await?;
    let mut unpushed = Vec::new();
    for m in &mods {
        let local = git
            .run(
                &pure::submodule_unpushed_argv(&m.dir, &m.pinned),
                super::worktree::READ,
            )
            .await?;
        if !local.ok() {
            return Err(local.error(&format!("Couldn't check submodule {}.", m.name)));
        }
        if !local.stdout.trim().is_empty() {
            unpushed.push(m.name.clone());
        }
    }
    Ok((mods.len(), unpushed))
}

/// Upper bounds on the walk: a checkout with more submodules, or nested
/// deeper, is refused instead of checked partially.
const MAX_MODULES: usize = 256;
const MAX_DEPTH: usize = 8;

/// Whether a failed `git` call says "there is nothing here" (as opposed
/// to a real failure). `codes` are the exit codes that mean "no"; a
/// `stderr` marker narrows exit 128, which git also uses for fatal
/// errors.
fn absent(ran: &Ran, codes: &[i64], marker: Option<&str>) -> Result<bool, String> {
    let code = ran.exit()?;
    if code == 0 {
        return Ok(false);
    }
    let marked = marker.is_none_or(|m| ran.stderr.to_lowercase().contains(m));
    if codes.contains(&code) && marked {
        Ok(true)
    } else {
        Err(ran.error("git failed"))
    }
}

/// The submodule repos under `git_dir`, read from `source` (a
/// `.gitmodules` file or blob). Names are only unique within their
/// parent: nested ones carry its name (herdr-app `modules`). The walk
/// is an explicit stack — herdr-app recurses depth-first; the level
/// order here only changes the order names appear in a warning. Every
/// unexpected git answer fails the walk: the remove must not proceed on
/// a guess.
async fn modules(
    git: &Git<'_>,
    git_dir: &str,
    source: &[&str],
    parent: &str,
) -> Result<Vec<Module>, String> {
    let mut out = Vec::new();
    let mut stack = vec![(
        git_dir.to_owned(),
        source.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>(),
        parent.to_owned(),
        0usize,
    )];
    while let Some((dir, source, parent, depth)) = stack.pop() {
        if depth > MAX_DEPTH {
            return Err("Submodules are nested too deeply to check safely.".into());
        }
        let source: Vec<&str> = source.iter().map(String::as_str).collect();
        let keys = git
            .run(
                &pure::submodule_config_argv(&dir, &source),
                super::worktree::READ,
            )
            .await?;
        // Exit 1: no submodule keys. A missing `.gitmodules` file exits
        // 128 with git's "no such file" text. Anything else is a failure.
        let code = keys.exit()?;
        let no_file = code == 128 && keys.stderr.to_lowercase().contains("no such file");
        if code == 1 || no_file {
            continue;
        }
        if code != 0 {
            return Err(keys.error("git config failed"));
        }
        for (name, path) in pure::parse_submodule_paths(&keys.stdout) {
            if out.len() >= MAX_MODULES {
                return Err("Too many submodules to check safely.".into());
            }
            let module_dir = format!("{dir}/modules/{name}");
            let exists = git
                .run(
                    &pure::submodule_exists_argv(&module_dir),
                    super::worktree::READ,
                )
                .await?;
            // Never checked out: git has no repo for it.
            if absent(&exists, &[128], Some("not a git repository"))? {
                continue;
            }
            let pinned = git
                .run(
                    &pure::submodule_pinned_argv(&dir, &path),
                    super::worktree::READ,
                )
                .await?;
            // A pin that cannot be read (not committed yet) leaves the
            // exclusion empty: more commits count as unpushed, the safe
            // direction. A cut or timed-out answer is not a pin at all.
            pinned.exit()?;
            let full_name = format!("{parent}{name}");
            out.push(Module {
                name: full_name.clone(),
                dir: module_dir.clone(),
                pinned: if pinned.ok() {
                    pinned.stdout.trim().to_owned()
                } else {
                    String::new()
                },
            });
            let nested = git
                .run(
                    &pure::submodule_has_modules_argv(&module_dir),
                    super::worktree::READ,
                )
                .await?;
            if !absent(&nested, &[1, 128], None)? {
                stack.push((
                    module_dir,
                    ["--blob", "HEAD:.gitmodules"].map(str::to_owned).to_vec(),
                    format!("{full_name}/"),
                    depth + 1,
                ));
            }
        }
    }
    Ok(out)
}
