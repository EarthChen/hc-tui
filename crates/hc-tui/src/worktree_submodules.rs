// Derived from herdr-app defaults/mods/worktree/main.js (`modules`,
// `submodules`) (Apache-2.0).
//! Pure submodule-check helpers for the worktree remove safety checks:
//! the argv shapes and the `-z` config record parsing. The recursive
//! walk over `machine.exec` lives in `operations::worktree_submodules`.

/// The checkout's absolute git dir (`rev-parse --absolute-git-dir`).
pub(crate) fn absolute_git_dir_argv(top: &str) -> Vec<String> {
    ["git", "-C", top, "rev-parse", "--absolute-git-dir"]
        .map(str::to_owned)
        .to_vec()
}

/// The submodule paths recorded in a `.gitmodules` source: `--file` for
/// the checkout's own, `--blob HEAD:.gitmodules` for a nested one.
pub(crate) fn submodule_config_argv(git_dir: &str, source: &[&str]) -> Vec<String> {
    let mut argv = vec!["git".to_owned(), "--git-dir".to_owned(), git_dir.to_owned()];
    argv.extend(["config"].map(str::to_owned));
    argv.extend(source.iter().map(|s| (*s).to_owned()));
    argv.extend(["-z", "--get-regexp", r"^submodule\..*\.path$"].map(str::to_owned));
    argv
}

/// One `submodule.<name>.path` record: the name and its path. `-z`
/// records are `key\nvalue` ended by NUL, so names and paths may hold
/// spaces.
pub(crate) fn parse_submodule_paths(out: &str) -> Vec<(String, String)> {
    out.split('\0')
        .filter(|record| !record.is_empty())
        .filter_map(|record| {
            let at = record.find('\n')?;
            let key = &record[..at];
            let name = key.strip_prefix("submodule.")?.strip_suffix(".path")?;
            Some((name.to_owned(), record[at + 1..].to_owned()))
        })
        .collect()
}

/// Whether a submodule's git dir exists (never checked out → skip).
pub(crate) fn submodule_exists_argv(module_dir: &str) -> Vec<String> {
    ["git", "--git-dir", module_dir, "rev-parse", "--git-dir"]
        .map(str::to_owned)
        .to_vec()
}

/// The commit the parent pins for a submodule path (`HEAD:<path>`).
pub(crate) fn submodule_pinned_argv(git_dir: &str, path: &str) -> Vec<String> {
    vec![
        "git".to_owned(),
        "--git-dir".to_owned(),
        git_dir.to_owned(),
        "rev-parse".to_owned(),
        format!("HEAD:{path}"),
    ]
}

/// Whether a submodule carries its own `.gitmodules` (nested submodules).
pub(crate) fn submodule_has_modules_argv(module_dir: &str) -> Vec<String> {
    [
        "git",
        "--git-dir",
        module_dir,
        "cat-file",
        "-e",
        "HEAD:.gitmodules",
    ]
    .map(str::to_owned)
    .to_vec()
}

/// Commits that exist nowhere else: not on a remote, and not the commit
/// the parent pins (git fetches that by hash, so it is often on no
/// remote branch here).
pub(crate) fn submodule_unpushed_argv(module_dir: &str, pinned: &str) -> Vec<String> {
    let mut argv = vec![
        "git".to_owned(),
        "--git-dir".to_owned(),
        module_dir.to_owned(),
    ];
    argv.extend(["rev-list", "-n1", "--all", "--not", "--remotes"].map(str::to_owned));
    if !pinned.is_empty() {
        argv.push(pinned.to_owned());
    }
    argv
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nul_records_with_spaces_in_names_and_paths() {
        let out = "submodule.lib core.path\nvendor/lib core\0submodule.sub.path\nsub\0";
        assert_eq!(
            parse_submodule_paths(out),
            vec![
                ("lib core".to_owned(), "vendor/lib core".to_owned()),
                ("sub".to_owned(), "sub".to_owned()),
            ]
        );
        assert!(parse_submodule_paths("").is_empty());
        assert!(parse_submodule_paths("not-a-record\0").is_empty());
    }

    #[test]
    fn unpushed_rev_list_excludes_remotes_and_the_pinned_commit() {
        assert_eq!(
            submodule_unpushed_argv("/repo/.git/modules/sub", "abc123"),
            [
                "git",
                "--git-dir",
                "/repo/.git/modules/sub",
                "rev-list",
                "-n1",
                "--all",
                "--not",
                "--remotes",
                "abc123"
            ]
        );
        assert_eq!(
            submodule_unpushed_argv("/repo/.git/modules/sub", ""),
            [
                "git",
                "--git-dir",
                "/repo/.git/modules/sub",
                "rev-list",
                "-n1",
                "--all",
                "--not",
                "--remotes"
            ]
        );
    }

    #[test]
    fn config_argv_reads_file_or_blob_sources() {
        assert_eq!(
            submodule_config_argv("/repo/.git", &["--file", "/repo/.gitmodules"]),
            [
                "git",
                "--git-dir",
                "/repo/.git",
                "config",
                "--file",
                "/repo/.gitmodules",
                "-z",
                "--get-regexp",
                r"^submodule\..*\.path$"
            ]
        );
        assert_eq!(
            submodule_config_argv("/repo/.git/modules/sub", &["--blob", "HEAD:.gitmodules"]),
            [
                "git",
                "--git-dir",
                "/repo/.git/modules/sub",
                "config",
                "--blob",
                "HEAD:.gitmodules",
                "-z",
                "--get-regexp",
                r"^submodule\..*\.path$"
            ]
        );
    }
}
