//! The worktree actions (issue #129): `new_worktree`/`open_worktree`
//! keybinds and their context-menu rows open the reference's overlays;
//! git runs through the store's `machine.exec` sequences and the new
//! checkout opens as an unnamed workspace that nests under its repo by
//! checkout facts. The remove action lands separately.
//!
//! Derived from herdr src/client/shell/worktrees.rs (Apache-2.0); the
//! open-or-focus choice and the unnamed space follow herdr-app
//! `defaults/mods/worktree/main.js` (Apache-2.0).

use super::*;
use crate::chrome::worktree::{WorktreeCreate, WorktreeOpen, WorktreeOpenEntry, WorktreeOverlay};
use crate::chrome::worktree_render::{accept_branch, sync_create_path};
use crate::input::KeybindAction;
use crate::operations::{Action, WorktreeKind};
use crossterm::event::{KeyCode, KeyModifiers};

/// The worktree step in flight: a store error routes to the overlay
/// when one is open, else to an Unavailable notice.
pub(super) enum WorktreePending {
    Prepare,
    Add,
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
            // The remove overlay lands with the remove action.
            WorktreeKind::Remove => {
                self.show_notice(
                    "Unavailable",
                    "Worktree actions aren't available in hc-tui yet",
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
        self.worktree_pending = Some(WorktreePending::Prepare);
        self.submit_action(Action::WorktreePrepare {
            kind,
            workspace_id: workspace_id.to_owned(),
            machine: self.workspace_machine(workspace_id),
            folder,
            directory: self.shell.worktree_directory.clone(),
            home: self.branch.home.clone(),
        });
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
        if !self.core_is_current(core) {
            self.show_notice(
                "Action unavailable",
                "Core changed; reopen the worktree action",
            );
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
            // The remove overlay lands with the remove action.
            WorktreeKind::Remove => {}
        }
    }

    /// The checkout exists: open an unnamed workspace on it (herdr-app
    /// `create`/`open` — the space follows the checkout folder and nests
    /// under the repo).
    pub(super) fn on_worktree_added(&mut self, core: &str, path: &str, machine: Option<String>) {
        if !self.core_is_current(core) {
            self.show_notice(
                "Action unavailable",
                "Core changed; reopen the worktree action",
            );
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
            None => {}
        }
    }

    fn core_is_current(&self, core: &str) -> bool {
        self.view.core.as_ref().is_some_and(|c| c.id == core)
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
        self.worktree_pending = Some(WorktreePending::Add);
        self.submit_action(Action::WorktreeAdd {
            machine,
            repo_root,
            path,
            branch,
        });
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

    /// Keys while a worktree overlay is open — the reference's
    /// `route_worktree_overlay_key`.
    pub(super) fn worktree_key(&mut self, key: &input::TerminalKey) {
        let combo = crate::input::terminal_key_of(key);
        let busy = self.worktree.as_ref().is_some_and(WorktreeOverlay::busy);
        if combo.code == KeyCode::Esc {
            if !busy {
                self.worktree = None;
            }
            return;
        }
        if combo.code == KeyCode::Enter {
            match &self.worktree {
                Some(WorktreeOverlay::Create(_)) => self.submit_worktree_create(),
                Some(WorktreeOverlay::Open(_)) => self.submit_worktree_open(),
                None => {}
            }
            return;
        }
        match &mut self.worktree {
            Some(WorktreeOverlay::Create(create)) if !create.creating => {
                create.branch.handle_key(key);
                sync_create_path(create);
            }
            Some(WorktreeOverlay::Open(open)) if !open.opening => {
                if open.search_focused
                    && let Some(changed) = open.query.handle_key(key)
                {
                    if changed && let Some(first) = open.filtered_indices().first().copied() {
                        open.selected = first;
                    }
                    return;
                }
                match combo.code {
                    KeyCode::Up => open.move_selection(-1),
                    KeyCode::Down => open.move_selection(1),
                    KeyCode::Char('n') | KeyCode::Char('p')
                        if combo.modifiers == KeyModifiers::CONTROL =>
                    {
                        open.move_selection(if combo.code == KeyCode::Char('n') {
                            1
                        } else {
                            -1
                        });
                    }
                    KeyCode::Char('/') if !open.search_focused => {
                        open.search_focused = true;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// A text commit (paste/IME) into the overlay's focused editor.
    pub(super) fn insert_worktree_text(&mut self, text: &str) -> bool {
        match &mut self.worktree {
            Some(WorktreeOverlay::Create(create)) if !create.creating => {
                if create.branch.insert(text) {
                    sync_create_path(create);
                }
                true
            }
            Some(WorktreeOverlay::Open(open)) if open.search_focused && !open.opening => {
                if open.query.insert(text)
                    && let Some(first) = open.filtered_indices().first().copied()
                {
                    open.selected = first;
                }
                true
            }
            _ => false,
        }
    }

    /// Pointer while a worktree overlay is open — the reference's mouse
    /// arm: scroll moves the open selection, a row click opens it, the
    /// search row focuses the filter, cancel closes unless busy.
    pub(super) fn worktree_mouse(&mut self, mouse: input::MouseInput) {
        use input::{MouseButton, MouseEventKind};
        let point = (mouse.col, mouse.row);
        let contains = |rect: ratatui::layout::Rect| {
            rect.contains(ratatui::layout::Position::new(point.0, point.1))
        };
        match mouse.kind {
            MouseEventKind::ScrollUp => {
                if let Some(WorktreeOverlay::Open(open)) = &mut self.worktree {
                    open.move_selection(-1);
                }
            }
            MouseEventKind::ScrollDown => {
                if let Some(WorktreeOverlay::Open(open)) = &mut self.worktree {
                    open.move_selection(1);
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                let busy = self.worktree.as_ref().is_some_and(WorktreeOverlay::busy);
                if contains(self.worktree_hits.cancel) {
                    if !busy {
                        self.worktree = None;
                    }
                } else if contains(self.worktree_hits.search) {
                    if let Some(WorktreeOverlay::Open(open)) = &mut self.worktree {
                        open.search_focused = true;
                    }
                } else if let Some((_, index)) = self
                    .worktree_hits
                    .rows
                    .iter()
                    .find(|(rect, _)| contains(*rect))
                    .copied()
                {
                    if let Some(WorktreeOverlay::Open(open)) = &mut self.worktree {
                        open.selected = index;
                    }
                    self.submit_worktree_open();
                } else if contains(self.worktree_hits.primary) {
                    match &self.worktree {
                        Some(WorktreeOverlay::Create(_)) => self.submit_worktree_create(),
                        Some(WorktreeOverlay::Open(_)) => self.submit_worktree_open(),
                        None => {}
                    }
                }
            }
            _ => {}
        }
    }
}
