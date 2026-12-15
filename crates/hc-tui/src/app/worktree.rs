//! The worktree actions (issue #129): `new_worktree`/`open_worktree`
//! keybinds and their context-menu rows open the reference's overlays;
//! git runs through the store's `machine.exec` sequences and the new
//! checkout opens as an unnamed workspace that nests under its repo by
//! checkout facts. The remove action lives in `worktree_remove`.
//!
//! Derived from herdr src/client/shell/worktrees.rs (Apache-2.0); the
//! open-or-focus choice and the unnamed space follow herdr-app
//! `defaults/mods/worktree/main.js` (Apache-2.0).

use super::*;
use crate::chrome::worktree::{WorktreeCreate, WorktreeOpen, WorktreeOpenEntry, WorktreeOverlay};
use crate::chrome::worktree_render::{accept_branch, sync_create_path};
use crate::input::KeybindAction;
use crate::operations::{Action, WorktreeKind};

/// The worktree step in flight: a store error routes to the overlay
/// when one is open, else to an Unavailable notice.
pub(super) enum WorktreePending {
    Prepare,
    Add,
    Remove,
}

impl App {
    /// The keybind entry: the focused workspace, like the reference's
    /// `begin_worktree_action`.
    pub(super) fn begin_worktree_action(&mut self, action: KeybindAction) {
        let Some(workspace_id) = self.projection.snapshot.focused_workspace_id.clone() else {
            self.show_notice("Unavailable", "Worktree actions need a focused workspace");
            return;
        };
        self.begin_worktree_action_for(action, &workspace_id);
    }

    /// The context-menu entry targets an explicit workspace. New/open
    /// start from the repo parent; remove only applies to a linked
    /// worktree (the reference's gates, herdr-app's linked-only rule).
    pub(super) fn begin_worktree_action_for(&mut self, action: KeybindAction, workspace_id: &str) {
        if self.worktree.is_some() || self.worktree_pending.is_some() {
            return;
        }
        let kind = match action {
            KeybindAction::NewWorktree => WorktreeKind::New,
            KeybindAction::OpenWorktree => WorktreeKind::Open,
            KeybindAction::RemoveWorktree => WorktreeKind::Remove,
            _ => return,
        };
        let linked = self
            .projection
            .endpoints
            .iter()
            .filter_map(|e| e.snapshot.as_deref())
            .flat_map(|s| &s.workspaces)
            .find(|w| w.workspace_id == workspace_id)
            .and_then(|w| w.worktree.as_ref())
            .is_some_and(|w| w.is_linked_worktree);
        match kind {
            WorktreeKind::New | WorktreeKind::Open if linked => {
                self.show_notice(
                    "Unavailable",
                    "New and open worktree actions start from the repo parent workspace.",
                );
                return;
            }
            WorktreeKind::Remove if !linked => {
                self.show_notice(
                    "Unavailable",
                    "This workspace is not a linked worktree checkout.",
                );
                return;
            }
            _ => {}
        }
        let folder = self.workspace_folder(workspace_id);
        if folder.is_empty() {
            self.show_notice(
                "Unavailable",
                "Worktree actions need the workspace's folder",
            );
            return;
        }
        self.submit_worktree_step(
            WorktreePending::Prepare,
            Action::WorktreePrepare {
                kind,
                workspace_id: workspace_id.to_owned(),
                machine: self.workspace_machine(workspace_id),
                folder,
                directory: self.shell.worktree_directory.clone(),
                home: self.branch.home.clone(),
            },
        );
    }

    /// Submit one worktree step and mark it in flight. A refused submit
    /// never produces an outcome, so the busy state clears at once —
    /// otherwise the pending marker blocks every later worktree action
    /// and the busy overlay swallows Esc.
    pub(super) fn submit_worktree_step(
        &mut self,
        pending: WorktreePending,
        action: Action,
    ) -> bool {
        self.worktree_pending = Some(pending);
        let submitted = self.try_submit_action(action);
        if !submitted {
            self.release_worktree_busy();
        }
        submitted
    }

    /// Drop every in-flight worktree marker and reopen the overlay's
    /// input: no outcome is coming for them.
    pub(super) fn release_worktree_busy(&mut self) {
        self.worktree_pending = None;
        self.worktree_remove_wait = None;
        match &mut self.worktree {
            Some(WorktreeOverlay::Create(create)) => create.creating = false,
            Some(WorktreeOverlay::Open(open)) => open.opening = false,
            Some(WorktreeOverlay::Remove(remove)) => remove.removing = false,
            None => {}
        }
    }

    /// The folder the action starts from: the workspace's first
    /// terminal's live folder, else where the workspace was made
    /// (herdr-app `place`).
    fn workspace_folder(&self, workspace_id: &str) -> String {
        for endpoint in &self.projection.endpoints {
            let Some(snapshot) = endpoint.snapshot.as_deref() else {
                continue;
            };
            if !snapshot
                .workspaces
                .iter()
                .any(|w| w.workspace_id == workspace_id)
            {
                continue;
            }
            for pane in snapshot
                .panes
                .iter()
                .filter(|p| p.workspace_id == workspace_id)
            {
                if let Some(term) = self.view.inventory.get(&pane.pane_id)
                    && let Some(folder) = crate::workspace_branch::folder(term)
                {
                    return folder.to_owned();
                }
            }
            return snapshot
                .workspaces
                .iter()
                .find(|w| w.workspace_id == workspace_id)
                .map(|w| w.new_workspace_cwd.clone())
                .unwrap_or_default();
        }
        String::new()
    }

    /// The workspace showing a checkout: an exact checkout-root match
    /// first, else the first workspace whose terminal works inside it.
    /// ceiling: herdr-app's deepest-checkout rule is approximated by the
    /// exact match; nested checkouts opened side by side upgrade this to
    /// a longest-prefix walk.
    fn workspace_at_checkout(&self, path: &str, machine: Option<&str>) -> Option<String> {
        let inside = |folder: &str| folder == path || folder.starts_with(&format!("{path}/"));
        let mut fallback = None;
        for endpoint in &self.projection.endpoints {
            let Some(snapshot) = endpoint.snapshot.as_deref() else {
                continue;
            };
            for workspace in &snapshot.workspaces {
                if self.workspace_machine(&workspace.workspace_id).as_deref() != machine {
                    continue;
                }
                if workspace
                    .checkout
                    .as_ref()
                    .is_some_and(|c| c.repo_root == path)
                {
                    return Some(workspace.workspace_id.clone());
                }
                if fallback.is_none()
                    && snapshot
                        .panes
                        .iter()
                        .filter(|p| p.workspace_id == workspace.workspace_id)
                        .any(|p| {
                            self.view
                                .inventory
                                .get(&p.pane_id)
                                .and_then(crate::workspace_branch::folder)
                                .is_some_and(inside)
                        })
                {
                    fallback = Some(workspace.workspace_id.clone());
                }
            }
        }
        fallback
    }

    /// Prepare facts landed: open the overlay they feed.
    pub(super) fn on_worktree_prepared(
        &mut self,
        core: &str,
        workspace_id: &str,
        prep: crate::operations::WorktreePrep,
    ) {
        if self.worktree_core_changed_notice(core) {
            return;
        }
        // Another modal took the surface while git ran.
        if self.dialog.is_some() || self.navigator.is_some() || self.settings.is_some() {
            return;
        }
        let machine = self.workspace_machine(workspace_id);
        match prep.kind {
            WorktreeKind::New => {
                let seed = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_micros().min(u128::from(u64::MAX)) as u64)
                    .unwrap_or(0);
                let branch = crate::worktree::generated_branch_slug(seed);
                let checkout_path =
                    crate::worktree::checkout_path(&prep.directory, &prep.facts.name, &branch);
                self.worktree = Some(WorktreeOverlay::Create(WorktreeCreate {
                    machine,
                    repo_name: prep.facts.name.clone(),
                    repo_root: prep.facts.main.clone(),
                    directory: prep.directory.clone(),
                    branch: crate::chrome::text_editor::TextEditor::new(&branch, true),
                    checkout_path,
                    error: None,
                    creating: false,
                }));
            }
            WorktreeKind::Open => {
                let entries: Vec<WorktreeOpenEntry> = prep
                    .entries
                    .iter()
                    .filter(|entry| !entry.is_bare && !entry.is_prunable)
                    .map(|entry| WorktreeOpenEntry {
                        path: entry.path.clone(),
                        branch: entry.branch.clone(),
                        is_linked_worktree: entry.path != prep.facts.main,
                        is_detached: entry.is_detached,
                        open_workspace_id: self
                            .workspace_at_checkout(&entry.path, machine.as_deref()),
                        label: entry
                            .branch
                            .clone()
                            .unwrap_or_else(|| prep.facts.name.clone()),
                    })
                    .collect();
                if entries.is_empty() {
                    self.show_notice("Unavailable", "No Git worktrees found for this repo.");
                    return;
                }
                self.worktree = Some(WorktreeOverlay::Open(WorktreeOpen {
                    machine,
                    entries,
                    selected: 0,
                    query: crate::chrome::text_editor::TextEditor::default(),
                    search_focused: false,
                    error: None,
                    opening: false,
                }));
            }
            // The remove confirmation opens with the safety warnings.
            WorktreeKind::Remove => self.open_remove_overlay(workspace_id, &prep),
        }
    }

    /// The checkout exists: open an unnamed workspace on it (herdr-app
    /// `create`/`open` — the space follows the checkout folder and nests
    /// under the repo).
    pub(super) fn on_worktree_added(&mut self, core: &str, path: &str, machine: Option<String>) {
        if self.worktree_core_changed_notice(core) {
            return;
        }
        self.worktree = None;
        self.open_worktree_workspace(machine, path);
    }

    fn open_worktree_workspace(&mut self, machine: Option<String>, path: &str) {
        match self.worktree_workspace_creation(machine.as_deref(), path) {
            Ok(creation) => self.submit_action(Action::Create(Box::new(creation))),
            Err(error) => self.show_notice("New workspace unavailable", &error),
        }
    }

    /// A store error while a worktree step is in flight: the overlay's
    /// error line when one is open, else an Unavailable notice.
    pub(super) fn on_worktree_error(&mut self, error: &str) {
        match self.worktree_pending.take() {
            Some(WorktreePending::Prepare) => self.show_notice("Unavailable", error),
            Some(WorktreePending::Add) => {
                if let Some(WorktreeOverlay::Create(create)) = &mut self.worktree {
                    create.creating = false;
                    create.error = Some(error.to_owned());
                }
            }
            Some(WorktreePending::Remove) => self.on_worktree_remove_error(error),
            None => {}
        }
    }

    pub(super) fn core_is_current(&self, core: &str) -> bool {
        self.view.core.as_ref().is_some_and(|c| c.id == core)
    }

    /// True when the outcome's core no longer matches the connection —
    /// the notice replaces the stale overlay.
    fn worktree_core_changed_notice(&mut self, core: &str) -> bool {
        if self.core_is_current(core) {
            return false;
        }
        self.show_notice(
            "Action unavailable",
            "Core changed; reopen the worktree action",
        );
        true
    }

    pub(super) fn submit_worktree_create(&mut self) {
        let Some(WorktreeOverlay::Create(create)) = &mut self.worktree else {
            return;
        };
        if create.creating {
            return;
        }
        let branch = create.branch.trim().to_owned();
        if branch.is_empty() {
            create.error = Some("branch is required".into());
            return;
        }
        accept_branch(&mut create.branch);
        sync_create_path(create);
        create.creating = true;
        create.error = None;
        let (machine, repo_root, path) = (
            create.machine.clone(),
            create.repo_root.clone(),
            create.checkout_path.clone(),
        );
        self.submit_worktree_step(
            WorktreePending::Add,
            Action::WorktreeAdd {
                machine,
                repo_root,
                path,
                branch,
            },
        );
    }

    pub(super) fn submit_worktree_open(&mut self) {
        let Some(WorktreeOverlay::Open(open)) = &mut self.worktree else {
            return;
        };
        if open.opening {
            return;
        }
        let Some(index) = open.selected_entry_index() else {
            return;
        };
        let entry = open.entries[index].clone();
        let machine = open.machine.clone();
        self.worktree = None;
        if let Some(workspace_id) = entry.open_workspace_id {
            self.focus_workspace_by_id(&workspace_id);
        } else {
            self.open_worktree_workspace(machine, &entry.path);
        }
    }

    /// Focus an existing workspace the way Navigate's Accept does.
    fn focus_workspace_by_id(&mut self, workspace_id: &str) {
        let endpoint_id = self
            .projection
            .endpoints
            .iter()
            .find(|e| {
                e.snapshot
                    .as_deref()
                    .is_some_and(|s| s.workspaces.iter().any(|w| w.workspace_id == workspace_id))
            })
            .map(|e| e.endpoint_id.clone());
        let Some(endpoint_id) = endpoint_id else {
            return;
        };
        let target = crate::chrome::navigate::WorkspaceNavigationTarget {
            endpoint_id,
            workspace_id: workspace_id.to_owned(),
            boot_id: String::new(),
            generation: None,
        };
        if let Some(terminal) = self.workspace_terminal(&target) {
            self.focused = Some(terminal);
            self.reveal_workspace(&target);
            self.refresh_projection();
            self.mark_active_seen();
        }
    }

    /// Enter/primary submits whichever overlay is open. Keys, paste and
    /// mouse routing live in `worktree_input`.
    pub(super) fn submit_worktree_overlay(&mut self) {
        match &self.worktree {
            Some(WorktreeOverlay::Create(_)) => self.submit_worktree_create(),
            Some(WorktreeOverlay::Open(_)) => self.submit_worktree_open(),
            Some(WorktreeOverlay::Remove(_)) => self.submit_worktree_remove(),
            None => {}
        }
    }
}
