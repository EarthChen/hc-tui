// Derived from herdr src/worktree.rs tests (Apache-2.0).
use super::*;
use std::path::{Path, PathBuf};

#[test]
fn generated_branch_slug_is_worktree_namespaced_and_stable() {
    assert_eq!(generated_branch_slug(0), "worktree/brave-river-0000");
    assert_eq!(generated_branch_slug(9), "worktree/calm-cloud-0009");
}

#[test]
fn branch_to_path_slug_makes_branch_safe_folder_name() {
    assert_eq!(
        branch_to_path_slug("worktree/brave-river"),
        "worktree-brave-river"
    );
    assert_eq!(
        branch_to_path_slug("issue/137 Worktree Spaces"),
        "issue-137-worktree-spaces"
    );
    assert_eq!(branch_to_path_slug("///"), "worktree");
}

#[test]
fn expand_tilde_uses_the_machines_home() {
    assert_eq!(
        expand_tilde("~/.herdr/worktrees", "/home/user"),
        "/home/user/.herdr/worktrees"
    );
    assert_eq!(expand_tilde("~", "/home/user/"), "/home/user");
    assert_eq!(
        expand_tilde("/tmp/worktrees", "/home/user"),
        "/tmp/worktrees"
    );
    assert_eq!(
        expand_tilde("~\\.herdr\\worktrees", "C:\\Users\\alice"),
        "C:/Users/alice/.herdr/worktrees"
    );
}

#[test]
fn checkout_path_style_follows_the_root_not_the_client() {
    assert_eq!(
        checkout_path("/worktrees/", "repo", "feature/a"),
        "/worktrees/repo/feature-a"
    );
    assert_eq!(
        checkout_path(r"C:\worktrees\", "repo", "feature/a"),
        r"C:\worktrees\repo\feature-a"
    );
    assert_eq!(
        checkout_path(r"\\server\share", "repo", "feature/a"),
        r"\\server\share\repo\feature-a"
    );
}

#[test]
fn parses_git_worktree_list_porcelain() {
    let output = "\
worktree /repo/main
HEAD abc
branch refs/heads/main

worktree /repo/issue
HEAD def
branch refs/heads/worktree/issue

worktree /repo/detached
HEAD fed
detached
prunable stale

worktree /repo/locked
HEAD aaa
branch refs/heads/locked-branch
locked reason here

worktree /repo/bare-locked
HEAD bbb
bare
locked
";
    let entries = parse_worktree_list(output);
    assert_eq!(entries.len(), 5);
    assert_eq!(entries[0].path, "/repo/main");
    assert_eq!(entries[0].branch.as_deref(), Some("main"));
    assert_eq!(entries[1].branch.as_deref(), Some("worktree/issue"));
    assert!(entries[2].is_detached && entries[2].is_prunable);
    assert_eq!(entries[2].branch, None);
    assert_eq!(entries[3].locked.as_deref(), Some("reason here"));
    assert_eq!(entries[4].locked.as_deref(), Some(""));
    assert!(entries[4].is_bare);
}

#[test]
fn repo_facts_name_main_and_linked_checkouts() {
    let main = repo_facts("/home/user/acme-shop", "/home/user/acme-shop/.git");
    assert_eq!(main.name, "acme-shop");
    assert_eq!(main.main, "/home/user/acme-shop");
    assert!(!main.linked);
    let linked = repo_facts(
        "/home/user/.herdr/worktrees/acme-shop/feat-x",
        "/home/user/acme-shop/.git",
    );
    assert!(linked.linked);
    assert_eq!(linked.name, "acme-shop");
    assert_eq!(linked.main, "/home/user/acme-shop");
    let bare = repo_facts("/home/user/acme-shop/.bare", "/home/user/acme-shop/.bare");
    assert_eq!(bare.name, "acme-shop");
}

#[test]
fn add_commands_check_out_new_and_existing_branches() {
    assert_eq!(
        add_new_branch_argv("/repo/herdr", "/w/herdr/feat", "feat", "HEAD"),
        [
            "git",
            "-C",
            "/repo/herdr",
            "worktree",
            "add",
            "-b",
            "feat",
            "/w/herdr/feat",
            "HEAD"
        ]
    );
    assert_eq!(
        add_existing_branch_argv("/repo/herdr", "/w/herdr/feat", "feat"),
        [
            "git",
            "-C",
            "/repo/herdr",
            "worktree",
            "add",
            "/w/herdr/feat",
            "feat"
        ]
    );
    assert_eq!(
        show_ref_argv("/repo/herdr", "feat"),
        [
            "git",
            "-C",
            "/repo/herdr",
            "show-ref",
            "--verify",
            "--quiet",
            "refs/heads/feat"
        ]
    );
}

#[test]
fn remove_command_preserves_the_branch_and_forces_only_when_asked() {
    assert_eq!(
        remove_argv("/repo/herdr", "/w/herdr/issue-137", false),
        [
            "git",
            "-C",
            "/repo/herdr",
            "worktree",
            "remove",
            "/w/herdr/issue-137"
        ]
    );
    assert_eq!(
        remove_argv("/repo/herdr", "/w/herdr/issue-137", true),
        [
            "git",
            "-C",
            "/repo/herdr",
            "worktree",
            "remove",
            "--force",
            "/w/herdr/issue-137"
        ]
    );
}

#[test]
fn dirty_remove_error_detection_matches_git_force_hint() {
    assert!(is_dirty_remove_error(
        "fatal: '/w/herdr' contains modified or untracked files, use --force to delete it"
    ));
    assert!(is_dirty_remove_error(
        "fatal: working trees containing submodules cannot be moved or removed"
    ));
    assert!(!is_dirty_remove_error(
        "fatal: '/w/herdr' is a missing but already registered worktree"
    ));
    assert!(!is_dirty_remove_error(
        "fatal: '/w/herdr' contains a locked worktree, use --force only if you know why"
    ));
}

#[test]
fn not_working_tree_error_detection_matches_both_phrasings() {
    assert!(is_not_working_tree_error(
        "fatal: '/w' is not a working tree"
    ));
    assert!(is_not_working_tree_error("fatal: '/w' is not a worktree"));
    assert!(!is_not_working_tree_error("fatal: '/w' is locked"));
}

// Real-git round trips: the argv builders must drive actual git, not just
// compare strings. Repos live in unique temp folders with neutral data.

fn unique_temp_path(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!("hc-tui-{name}-{}-{nanos}", std::process::id()))
}

fn run_argv(repo: &Path, args: &[String]) {
    let status = std::process::Command::new(&args[0])
        .args(&args[1..])
        .current_dir(repo)
        .status()
        .unwrap();
    assert!(status.success(), "command failed: {}", args.join(" "));
}

fn run_git(repo: &Path, args: &[&str]) {
    let mut argv = vec!["git".to_owned()];
    argv.extend(args.iter().map(|s| (*s).to_owned()));
    run_argv(repo, &argv);
}

fn create_committed_repo(name: &str) -> PathBuf {
    let repo = unique_temp_path(name);
    std::fs::create_dir_all(&repo).unwrap();
    // macOS temp dirs sit behind /var -> /private/var; git reports the
    // canonical path, so compare against it.
    let repo = std::fs::canonicalize(&repo).unwrap();
    run_git(&repo, &["init", "--quiet"]);
    run_git(&repo, &["config", "user.email", "alice@example.invalid"]);
    run_git(&repo, &["config", "user.name", "Alice"]);
    std::fs::write(repo.join("README.md"), "test\n").unwrap();
    run_git(&repo, &["add", "README.md"]);
    run_git(&repo, &["commit", "--quiet", "-m", "initial"]);
    repo
}

#[test]
fn add_and_remove_argv_drive_real_git_and_keep_the_branch() {
    let repo = create_committed_repo("worktree-run-repo");
    let checkout = unique_temp_path("worktree-run-checkout");
    let branch = "worktree/test-create-remove";
    let add = add_new_branch_argv(
        repo.to_str().unwrap(),
        checkout.to_str().unwrap(),
        branch,
        "HEAD",
    );
    run_argv(&repo, &add);
    assert!(checkout.join("README.md").exists());
    let checkout = std::fs::canonicalize(&checkout).unwrap();

    let listed = std::process::Command::new("git")
        .args(worktree_list_argv(repo.to_str().unwrap()).iter().skip(1))
        .output()
        .unwrap();
    let entries = parse_worktree_list(&String::from_utf8_lossy(&listed.stdout));
    assert!(entries.iter().any(|e| e.path == checkout.to_str().unwrap()));
    assert!(entries.iter().any(|e| e.branch.as_deref() == Some(branch)));

    let remove = remove_argv(repo.to_str().unwrap(), checkout.to_str().unwrap(), false);
    run_argv(&repo, &remove);
    assert!(!checkout.exists());
    // The branch stays: show-ref still finds it.
    let show = std::process::Command::new("git")
        .args(show_ref_argv(repo.to_str().unwrap(), branch).iter().skip(1))
        .status()
        .unwrap();
    assert!(show.success());
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn status_argv_sees_dirty_files_and_remove_refuses_them_without_force() {
    let repo = create_committed_repo("worktree-dirty-repo");
    let checkout = unique_temp_path("worktree-dirty-checkout");
    let add = add_new_branch_argv(
        repo.to_str().unwrap(),
        checkout.to_str().unwrap(),
        "worktree/dirty",
        "HEAD",
    );
    run_argv(&repo, &add);
    let clean = std::process::Command::new("git")
        .args(status_argv(checkout.to_str().unwrap()).iter().skip(1))
        .output()
        .unwrap();
    assert!(clean.status.success() && clean.stdout.is_empty());

    std::fs::write(checkout.join("README.md"), "dirty\n").unwrap();
    let dirty = std::process::Command::new("git")
        .args(status_argv(checkout.to_str().unwrap()).iter().skip(1))
        .output()
        .unwrap();
    assert!(!dirty.stdout.is_empty());

    let remove = std::process::Command::new("git")
        .args(
            remove_argv(repo.to_str().unwrap(), checkout.to_str().unwrap(), false)
                .iter()
                .skip(1),
        )
        .output()
        .unwrap();
    assert!(!remove.status.success());
    let message = String::from_utf8_lossy(&remove.stderr);
    assert!(is_dirty_remove_error(&message), "{message}");
    assert!(checkout.exists());

    let forced = remove_argv(repo.to_str().unwrap(), checkout.to_str().unwrap(), true);
    run_argv(&repo, &forced);
    assert!(!checkout.exists());
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn rev_parse_argv_feeds_repo_facts_on_a_real_linked_worktree() {
    let repo = create_committed_repo("worktree-facts-repo");
    let checkout = unique_temp_path("worktree-facts-checkout");
    let add = add_new_branch_argv(
        repo.to_str().unwrap(),
        checkout.to_str().unwrap(),
        "worktree/facts",
        "HEAD",
    );
    run_argv(&repo, &add);
    let checkout = std::fs::canonicalize(&checkout).unwrap();
    let out = std::process::Command::new("git")
        .args(rev_parse_argv(checkout.to_str().unwrap()).iter().skip(1))
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines();
    let facts = repo_facts(lines.next().unwrap(), lines.next().unwrap());
    assert!(facts.linked);
    assert_eq!(facts.top, checkout.to_str().unwrap());
    assert_eq!(facts.main, repo.to_str().unwrap());
    assert_eq!(facts.name, repo.file_name().unwrap().to_str().unwrap());
    let _ = std::fs::remove_dir_all(&repo);
    let _ = std::fs::remove_dir_all(&checkout);
}
