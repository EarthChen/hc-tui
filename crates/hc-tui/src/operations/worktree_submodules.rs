// Derived from herdr-app defaults/mods/worktree/main.js (`modules`,
// `submodules`) (Apache-2.0).
//! The remove action's submodule walk over `machine.exec`: every
//! submodule repo git keeps for a checkout (nested ones too), and the
//! names of those with commits that exist nowhere else.

use super::worktree::Git;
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
    let git_dir = git_dir.stdout.trim().to_owned();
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

/// The submodule repos under `git_dir`, read from `source` (a
/// `.gitmodules` file or blob). Names are only unique within their
/// parent: nested ones carry its name (herdr-app `modules`). The walk
/// is an explicit stack — herdr-app recurses depth-first; the level
/// order here only changes the order names appear in a warning.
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
    )];
    while let Some((dir, source, parent)) = stack.pop() {
        let source: Vec<&str> = source.iter().map(String::as_str).collect();
        let keys = git
            .run(
                &pure::submodule_config_argv(&dir, &source),
                super::worktree::READ,
            )
            .await?;
        if !keys.ok() {
            // No .gitmodules, or no submodules in it.
            continue;
        }
        for (name, path) in pure::parse_submodule_paths(&keys.stdout) {
            let module_dir = format!("{dir}/modules/{name}");
            let exists = git
                .run(
                    &pure::submodule_exists_argv(&module_dir),
                    super::worktree::READ,
                )
                .await?;
            if !exists.ok() {
                // Never checked out.
                continue;
            }
            let pinned = git
                .run(
                    &pure::submodule_pinned_argv(&dir, &path),
                    super::worktree::READ,
                )
                .await?;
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
            if nested.ok() {
                stack.push((
                    module_dir,
                    ["--blob", "HEAD:.gitmodules"].map(str::to_owned).to_vec(),
                    format!("{full_name}/"),
                ));
            }
        }
    }
    Ok(out)
}
