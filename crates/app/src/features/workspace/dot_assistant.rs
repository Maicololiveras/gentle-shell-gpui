//! Global Dot is an ordinary workspace in the app's data folder. Build its
//! agent in place, without activating a tab or changing the host's selection.

mod follow;
mod phone;
mod sidebar;
mod startup;

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use gentle_core::backend::Backend;
use gentle_core::sessions::SessionSummary;
use gpui_kit::{App, Context, Entity, Task, Window};
use sha2::{Digest, Sha256};

use super::{
    PaneId, PaneKind, PaneTree, SavedPane, SavedTab, SessionView, Workspace, WorkspaceEvent,
    workspaces,
};
use crate::features::sessions::{newest_unopened, project_sessions, resolved_open_paths};
use crate::shared::themes;

pub(crate) fn is_dot_workspace(path: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    let Some(data) = crate::shared::data_dir::app().filter(|dir| dir.is_absolute()) else {
        return false;
    };
    let Ok(data) = dunce::canonicalize(data) else {
        return false;
    };
    // Resolve the candidate, but never follow a redirected DOT directory as the expected root.
    dunce::canonicalize(path)
        .is_ok_and(|actual| actual == data.join("dot-workspace") && actual.is_dir())
}

pub(super) struct Assistant {
    root: PathBuf,
    pane: PaneId,
    backend: Backend,
    conversation: u64,
    file: Option<PathBuf>,
    saved: bool,
    mcp_generation: u64,
    welcome: startup::ProviderCheck,
    phone: Option<serde_json::Value>,
    activity: phone::Activity,
    watches: follow::Watches,
}

// A bookmark can identify a conversation, never supply a launch path.
fn bookmark(root: &Path) -> PathBuf {
    root.with_file_name("dot-assistant.sha256")
}

fn read_bookmark(root: &Path) -> io::Result<Option<[u8; 32]>> {
    let path = bookmark(root);
    if !path.try_exists()? {
        return Ok(None);
    }
    let value = themes::read_key(&path, "fingerprint")
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData))?;
    serde_json::from_value(value)
        .map(Some)
        .map_err(io::Error::other)
}

fn fingerprint(backend: &Backend, file: &Path) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(backend.to_json().unwrap_or_default().to_string());
    hash.update([0]);
    hash.update(file.as_os_str().as_encoded_bytes());
    hash.finalize().into()
}

fn conversation_file(view: &SessionView) -> Option<PathBuf> {
    view.session_file()
        .or_else(|| view.launching_session().cloned())
}

impl Assistant {
    fn matches(&self, view: &SessionView) -> bool {
        !view.is_remote()
            && view.credential_backend() == self.backend
            && view.conversation() == self.conversation
            && self
                .file
                .as_ref()
                .is_none_or(|file| conversation_file(view).as_ref() == Some(file))
    }
}

/// Only the host history listing constructs a recovery candidate. The
/// companion can hold it across the privacy check, not choose its path.
pub(crate) struct Recovery {
    session: SessionSummary,
    backend: Backend,
    resolved: HashMap<PathBuf, PathBuf>,
    expected: [u8; 32],
}

// Keep the host path for open-session checks, but resume with the spelling Pi saved.
fn bookmarked_path(backend: &Backend, file: &Path, expected: [u8; 32]) -> Option<PathBuf> {
    if fingerprint(backend, file) == expected {
        return Some(file.to_owned());
    }
    #[cfg(windows)]
    if *backend == Backend::Local
        && let Some(std::path::Component::Prefix(prefix)) = file.components().next()
        && matches!(prefix.kind(), std::path::Prefix::VerbatimDisk(_))
    {
        // Discovery can retain the verbatim prefix for long local paths.
        let plain = Path::new(file.to_str()?.strip_prefix(r"\\?\")?);
        return (plain.is_absolute()
            && fingerprint(backend, plain) == expected
            && std::fs::canonicalize(plain).is_ok_and(|actual| actual == file))
        .then(|| plain.to_owned());
    }
    let path = PathBuf::from(backend.path(&file.to_string_lossy())?);
    (fingerprint(backend, &path) == expected).then_some(path)
}

impl Recovery {
    fn find(agent: &Path, root: &Path, expected: [u8; 32], open: &[PathBuf]) -> Option<Self> {
        let (history, backend) = project_sessions(agent, root);
        let mut matching = history.into_iter().filter(|session| {
            session.cwd == root
                && session.path.is_absolute()
                && bookmarked_path(&backend, &session.path, expected).is_some()
        });
        let session = matching.next()?;
        if matching.next().is_some() || !session.path.is_file() {
            return None;
        }
        let resolved = resolved_open_paths(open, &backend);
        Some(Self {
            session,
            backend,
            resolved,
            expected,
        })
    }
}

impl Workspace {
    /// Leave changes pending while busy. Only the dedicated assistant may
    /// restart automatically, even if another pane shares its directory.
    pub(super) fn check_dot_connectors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let generation = crate::features::settings::mcp_generation(cx);
        for (index, space) in self.spaces.iter().enumerate() {
            let Some(bound) = &space.dot_assistant else {
                continue;
            };
            if bound.mcp_generation == generation || bound.backend != Backend::Local {
                continue;
            }
            let Some(session) = self.panes.get(&bound.pane).and_then(|p| p.session.as_ref()) else {
                continue;
            };
            if !self.is_dot_assistant(session, cx) {
                continue;
            }
            let fresh = session
                .read(cx)
                .served()
                .is_some_and(|id| crate::features::settings::dot_agent_current(id, cx));
            if fresh || session.update(cx, |view, cx| view.refresh_dot_connectors(window, cx)) {
                self.spaces[index]
                    .dot_assistant
                    .as_mut()
                    .unwrap()
                    .mcp_generation = generation;
                return;
            }
        }
    }

    /// A bound pane that lost focus or failed validation cannot fall back to GPUI.
    pub(crate) fn attached_dot_origin(
        &self,
        session: &Entity<SessionView>,
        cx: &App,
    ) -> Option<bool> {
        let bound = self
            .spaces
            .iter()
            .filter_map(|s| s.dot_assistant.as_ref())
            .find(|a| self.panes.get(&a.pane).and_then(|p| p.session.as_ref()) == Some(session));
        let Some(bound) = bound else {
            return Some(false);
        };
        (self.focused_pane() == Some(bound.pane) && self.is_dot_assistant(session, cx))
            .then_some(true)
    }

    /// The global assistant, not another tab pointed at the same directory.
    pub(crate) fn is_dot_assistant(&self, session: &Entity<SessionView>, cx: &App) -> bool {
        self.spaces.iter().enumerate().any(|(index, space)| {
            let Some(bound) = &space.dot_assistant else {
                return false;
            };
            if self.panes.get(&bound.pane).and_then(|p| p.session.as_ref()) != Some(session)
                || self.pane_location(bound.pane).map(|(i, _)| i) != Some(index)
                || bound.root != space.root
                || !is_dot_workspace(&space.root)
            {
                return false;
            }
            let view = session.read(cx);
            if view.cwd() != &space.root || !bound.matches(view) {
                return false;
            }
            match read_bookmark(&bound.root) {
                Ok(Some(expected)) => conversation_file(view)
                    .is_some_and(|file| fingerprint(&bound.backend, &file) == expected),
                Ok(None) => !bound.saved,
                Err(_) => false,
            }
        })
    }

    /// Like Continue Last, scan off the UI thread, only if the conversation
    /// isn't already present (including an unbuilt tab or a launch in flight).
    pub(crate) fn dot_recovery(&self, cx: &App) -> Option<Task<Option<Recovery>>> {
        let data = crate::shared::data_dir::app()?;
        if !data.is_absolute() {
            return None;
        }
        let root = dunce::canonicalize(data).ok()?.join("dot-workspace");
        let expected = read_bookmark(&root).ok()??;
        if dunce::canonicalize(&root).ok()? != root {
            return None;
        }
        let backend = crate::features::backend::for_tab(&root);
        let open: Vec<_> = self
            .open_conversations(cx)
            .into_iter()
            .map(|t| t.file)
            .collect();
        if open
            .iter()
            .any(|file| fingerprint(&backend, file) == expected)
            || self
                .spaces
                .iter()
                .filter_map(|s| s.dot_assistant.as_ref())
                .any(|bound| self.panes.contains_key(&bound.pane))
        {
            return None;
        }
        Some(cx.background_executor().spawn(async move {
            Recovery::find(&pi_rpc::resolve_homes().agent, &root, expected, &open)
        }))
    }

    /// Return the real host agent for Dot's own window. On failure the
    /// caller must not substitute the current project or its focused agent.
    pub(crate) fn open_dot_assistant(
        &mut self,
        recovery: Option<Recovery>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<SessionView>> {
        self.open_dot_in(&crate::shared::data_dir::app()?, recovery, window, cx)
    }

    fn open_dot_in(
        &mut self,
        data: &Path,
        recovery: Option<Recovery>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<SessionView>> {
        if !data.is_absolute() {
            return None;
        }
        std::fs::create_dir_all(data).ok()?;
        let root = dunce::canonicalize(data).ok()?.join("dot-workspace");
        std::fs::create_dir_all(&root).ok()?;
        if dunce::canonicalize(&root).ok()? != root {
            return None; // Never follow a link into a project.
        }
        let backend = crate::features::backend::for_tab(&root);
        let mut spaces = self
            .spaces
            .iter()
            .enumerate()
            .filter(|(_, space)| workspaces::root_key(space.root.clone()) == root);
        let found = spaces.next().map(|(i, _)| i);
        if spaces.next().is_some()
            || self
                .spaces
                .iter()
                .any(|space| space.dot_assistant.is_some() && space.root != root)
        {
            return None;
        }
        if let Some(index) = found
            && let Some(bound) = &self.spaces[index].dot_assistant
            && self.panes.contains_key(&bound.pane)
        {
            let session = self.panes.get(&bound.pane)?.session.clone()?;
            let view = session.read(cx);
            if recovery.as_ref().is_some_and(|candidate| {
                candidate.backend != backend
                    || candidate.session.cwd != root
                    || conversation_file(view)
                        .is_none_or(|file| fingerprint(&backend, &file) != candidate.expected)
            }) || bound.root != root
                || self.pane_location(bound.pane)?.0 != index
                || view.cwd() != &root
                || bound.backend != backend
                || !bound.matches(view)
            {
                return None;
            }
            self.spaces[index].dot_assistant.as_mut()?.file = conversation_file(view);
            session.update(cx, |view, cx| view.ensure_started(window, cx));
            return Some(session);
        }

        let expected = read_bookmark(&root).ok()?;
        if recovery.as_ref().is_some_and(|candidate| {
            Some(candidate.expected) != expected
                || candidate.backend != backend
                || candidate.session.cwd != root
        }) {
            return None;
        }
        if let Some(index) = found {
            let space = &self.spaces[index];
            if space.root != root {
                return None;
            }
            if let Some(bound) = &space.dot_assistant
                && (bound.backend != backend
                    || bound.root != root
                    || bound
                        .file
                        .as_ref()
                        .is_some_and(|file| expected != Some(fingerprint(&backend, file))))
            {
                return None;
            }
        }
        let open: Vec<_> = self
            .open_conversations(cx)
            .into_iter()
            .map(|t| t.file)
            .collect();
        let (file, restore) = if let Some(expected) = expected {
            let mut matches = open
                .iter()
                .filter(|file| fingerprint(&backend, file) == expected);
            if let Some(file) = matches.next() {
                if matches.next().is_some() || found.is_none() {
                    return None;
                }
                (Some(file.clone()), false)
            } else {
                let recovery = recovery?;
                let session =
                    newest_unopened(&[recovery.session], &open, &recovery.resolved, &backend)?;
                if !session.path.is_file() {
                    return None;
                }
                let file = bookmarked_path(&backend, &session.path, expected)?;
                (Some(file), true)
            }
        } else {
            (None, found.is_none_or(|i| self.spaces[i].tabs.is_empty()))
        };
        let first = self.spaces.is_empty();
        let index = found.unwrap_or_else(|| self.push_space(None, root.clone()));
        if restore {
            // Restore in place: open_tab would activate Dot in the project window.
            let tab = self.restore_tab(SavedTab {
                layout: PaneTree::Leaf(SavedPane {
                    kind: PaneKind::Agent,
                    cwd: root.clone(),
                    path: None,
                    session: file.clone(),
                    title: None,
                    served: None,
                }),
                pinned: false,
                focused: 0,
                stamps: Default::default(),
            });
            self.spaces[index].tabs.push(tab);
            if first {
                cx.emit(WorkspaceEvent::RootChanged(root.clone()));
            }
            self.schedule_save(cx);
            cx.notify();
        }
        // Before the first conversation is saved only the original blank
        // single-agent workspace is eligible. Never pick the active tab.
        let space = &self.spaces[index];
        if space.root != root || (file.is_none() && space.tabs.len() != 1) {
            return None;
        }
        if let Some(tab) = space.tabs.iter().position(|tab| {
            tab.state.unbuilt().is_some_and(|saved| {
                saved.layout.leaves().iter().any(|pane| {
                    pane.kind == PaneKind::Agent && pane.cwd == root && pane.session == file
                })
            })
        }) {
            if !matches!(backend, Backend::Wsl { .. })
                && file.as_ref().is_some_and(|p| !p.is_file())
            {
                return None;
            }
            self.ensure_tab_built(index, tab, window, cx);
        }
        let mut candidates = self.spaces[index]
            .tabs
            .iter()
            .flat_map(super::Tab::leaves)
            .filter_map(|id| {
                let session = self.panes.get(&id)?.session.as_ref()?;
                let view = session.read(cx);
                (!view.is_remote()
                    && view.cwd() == &root
                    && view.credential_backend() == backend
                    && conversation_file(view) == file)
                    .then(|| (id, session.clone()))
            });
        let (pane, session) = candidates.next()?;
        if candidates.next().is_some() {
            return None;
        }
        self.spaces[index].dot_assistant = Some(Assistant {
            root,
            pane,
            backend,
            conversation: session.read(cx).conversation(),
            file,
            saved: expected.is_some(),
            welcome: Default::default(),
            phone: None,
            activity: Default::default(),
            watches: Default::default(),
            // A served tab can attach without starting a new agent. Check
            // its actual launch on the tick, once the server ID is settled.
            mcp_generation: if session.read(cx).served().is_some() {
                0
            } else {
                crate::features::settings::mcp_generation(cx)
            },
        });
        session.update(cx, |view, cx| view.ensure_started(window, cx));
        Some(session)
    }

    // Reuse the workspace clock, even when the bubble is collapsed. A
    // change to the conversation invalidates the old file on the server.
    pub(super) fn refresh_dot_phone(&mut self, cx: &App) {
        let Some((index, bound)) = self.spaces.iter().enumerate().find_map(|(i, s)| {
            s.dot_assistant
                .as_ref()
                .filter(|a| a.saved && a.backend == Backend::Local)
                .map(|a| (i, a))
        }) else {
            return;
        };
        let Some(session) = self.panes.get(&bound.pane).and_then(|p| p.session.as_ref()) else {
            return;
        };
        let view = session.read(cx);
        let (Some(id), Some(file)) = (view.served(), view.session_file()) else {
            return;
        };
        if !view.dot_local_ready() || !self.is_dot_assistant(session, cx) {
            return;
        }
        let (desktop, mut events) = view.phone_events(cx);
        for deadline in crate::features::companion::memory::phone_deadlines(cx) {
            events.insert((deadline.to_string(), "reminder"));
        }
        let Some(bound) = self.spaces[index].dot_assistant.as_mut() else {
            return;
        };
        bound.activity.observe(desktop, events);
        let activity = serde_json::json!({
            "session": id,
            "fingerprint": fingerprint(&bound.backend, &file),
            "counts": bound.activity.counts,
        });
        if bound.phone.as_ref() == Some(&activity) {
            return;
        }
        let path = bound.root.with_file_name("dot-phone.json");
        if themes::write_key(&path, "activity", activity.clone()).is_ok() {
            bound.phone = Some(activity);
        }
    }

    pub(super) fn save_dot_assistants(&mut self, cx: &App) -> io::Result<()> {
        for space in &mut self.spaces {
            let Some(bound) = &mut space.dot_assistant else {
                continue;
            };
            if bound.saved
                || bound.root != space.root
                || !space.tabs.iter().any(|tab| tab.state.contains(&bound.pane))
            {
                continue;
            }
            let Some(session) = self.panes.get(&bound.pane).and_then(|p| p.session.as_ref()) else {
                continue;
            };
            let view = session.read(cx);
            if view.cwd() != &space.root || !bound.matches(view) {
                continue;
            }
            let Some(file) = view.session_file() else {
                continue;
            };
            bound.file = Some(file.clone());
            let digest = fingerprint(&bound.backend, &file);
            match read_bookmark(&bound.root)? {
                Some(existing) if existing != digest => {
                    return Err(io::ErrorKind::AlreadyExists.into());
                }
                Some(_) => {}
                None => themes::write_key(
                    &bookmark(&bound.root),
                    "fingerprint",
                    serde_json::json!(digest),
                )?,
            }
            bound.saved = true;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use gentle_core::workspace_commands::{Command, Output};
    use gpui_kit::{AppContext as _, TestAppContext};

    use super::super::render::tests::drawn_workspaces;
    use super::super::{PaneKind, Space, Workspace, workspaces};

    impl Workspace {
        pub(crate) fn drawn_dot_project(
            cx: &mut TestAppContext,
        ) -> (gpui_kit::Entity<Self>, gpui_kit::VisualTestContext) {
            let project = crate::shared::data_dir::app().unwrap().join("project");
            std::fs::create_dir_all(&project).unwrap();
            let space = Space::new("Project".into(), project.clone());
            let (workspace, mut cx) = drawn_workspaces(cx, vec![space], 0, 1000., 1.);
            cx.update(|window, cx| {
                let _setup = crate::features::onboarding::hold_setup(cx);
                workspace.update(cx, |ws, cx| {
                    ws.open_tab(
                        super::super::PaneKind::Agent,
                        project,
                        None,
                        None,
                        window,
                        cx,
                    );
                    assert!(ws.active_session().is_some());
                });
            });
            (workspace, cx)
        }
    }

    fn memory_workspaces(
        cx: &mut TestAppContext,
    ) -> (gpui_kit::Entity<Workspace>, gpui_kit::VisualTestContext) {
        let data = crate::shared::data_dir::app().unwrap();
        let space = |name: &str, path: &str| {
            let folder = data.join(path);
            std::fs::create_dir_all(&folder).unwrap();
            Space::new(name.into(), dunce::canonicalize(folder).unwrap())
        };
        // Saved names are independent of which root owns the dedicated memory.
        let other = space("gentle-dot", "other/dot-workspace");
        let dot = space("Notes", "dot-workspace");
        drawn_workspaces(cx, vec![other, dot], 0, 1280., 1.)
    }

    fn open_brain(
        workspace: &gpui_kit::Entity<Workspace>,
        index: usize,
        cx: &mut gpui_kit::VisualTestContext,
    ) -> gpui_kit::Entity<super::super::MemoryView> {
        cx.update(|window, cx| {
            workspace.update(cx, |ws, cx| {
                ws.switch_workspace(index, window, cx);
                ws.open_memory(None, Default::default(), window, cx);
                let Some((super::super::Overlay::Memory(view), _)) = &ws.overlay else {
                    panic!("missing memory screen");
                };
                view.update(cx, |view, _| view.without_engram());
                view.clone()
            })
        })
    }

    #[gpui::test]
    fn dot_brain_follows_the_local_root_not_the_saved_name(cx: &mut TestAppContext) {
        if super::super::view::tests::isolated(
            "features::workspace::dot_assistant::tests::dot_brain_follows_the_local_root_not_the_saved_name",
        ) {
            return;
        }
        let (workspace, mut cx) = memory_workspaces(cx);
        for (index, header) in [(0, "Engram"), (1, "Engram · gentle-dot")] {
            let memory = open_brain(&workspace, index, &mut cx);
            cx.update(|window, cx| {
                let _ = window.draw(cx);
                assert_eq!(memory.read(cx).test_header(cx), header);
            });
            assert!(cx.debug_bounds("memory-refresh").is_some());
            assert_eq!(cx.debug_bounds("memory-scope").is_some(), index == 0);
            cx.update(|window, cx| workspace.update(cx, |ws, cx| ws.close_overlay(window, cx)));
        }
    }

    #[gpui::test]
    fn dot_brain_recent_and_search_never_fall_back(cx: &mut TestAppContext) {
        if super::super::view::tests::isolated(
            "features::workspace::dot_assistant::tests::dot_brain_recent_and_search_never_fall_back",
        ) {
            return;
        }
        let (workspace, mut cx) = memory_workspaces(cx);
        let memory = open_brain(&workspace, 1, &mut cx);
        super::super::MemoryView::check_dot_reads(&memory, &mut cx);
    }

    #[gpui::test]
    fn dot_brain_dock_restores_ordinary_scope(cx: &mut TestAppContext) {
        if super::super::view::tests::isolated(
            "features::workspace::dot_assistant::tests::dot_brain_dock_restores_ordinary_scope",
        ) {
            return;
        }
        let (workspace, mut cx) = memory_workspaces(cx);
        let mut headers = Vec::new();
        for index in [0, 1, 0] {
            cx.update(|window, cx| {
                workspace.update(cx, |ws, cx| {
                    ws.switch_workspace(index, window, cx);
                    ws.reveal_right_tool(super::super::LayoutTool::Engram, window, cx);
                    ws.sync_docked(window, cx);
                    let memory = &ws.sidebar_memory.as_ref().unwrap().0;
                    memory.update(cx, |view, _| view.without_engram());
                    assert_eq!(memory.read(cx).folder().path(), ws.root());
                    headers.push(memory.read(cx).test_header(cx));
                });
            });
        }
        assert_eq!(headers, ["Engram", "Engram · gentle-dot", "Engram"]);
    }

    fn data_dir() -> crate::TestDir {
        let mut data = crate::TestDir::new();
        data.0 = dunce::canonicalize(&data.0).unwrap();
        data
    }

    fn drag_a_onto_b(cx: &mut TestAppContext, dot_index: usize) {
        let data = crate::shared::data_dir::app().unwrap();
        let dot = data.join("dot-workspace");
        std::fs::create_dir_all(&dot).unwrap();
        let dot = dunce::canonicalize(dot).unwrap();
        let mut spaces = vec![
            Space::new("A".into(), data.join("a")),
            Space::new("B".into(), data.join("b")),
        ];
        spaces.insert(dot_index, Space::new("My Dot".into(), dot.clone()));
        let (workspace, mut main) = drawn_workspaces(cx, spaces, 0, 1000., 1.);
        workspace.update_in(&mut main, |ws, window, cx| {
            let b = ws.workspace_sidebar_order()[1];
            assert_eq!(ws.spaces[b].name, "B");
            ws.drop_workspace_on_row(0, b, window, cx);

            let saved = ws.snapshot(cx);
            assert_eq!(saved.workspaces.len(), 3);
            let retained = saved.workspaces.iter().find(|w| w.root == dot).unwrap();
            assert_eq!(retained.name, "My Dot");
            let rows: Vec<_> = ws
                .workspace_sidebar_order()
                .iter()
                .map(|&i| ws.spaces[i].name.as_str())
                .collect();
            assert_eq!(rows, ["B", "A"]);
            assert_eq!(ws.space().unwrap().name, "A");
            assert_eq!(saved.workspaces[saved.current].name, "A");
        });
    }

    #[gpui::test]
    fn dot_sidebar_drag_retains_middle_dot(cx: &mut TestAppContext) {
        if super::super::view::tests::isolated(
            "features::workspace::dot_assistant::tests::dot_sidebar_drag_retains_middle_dot",
        ) {
            return;
        }
        drag_a_onto_b(cx, 1);
    }

    #[gpui::test]
    fn dot_sidebar_drag_retains_trailing_dot(cx: &mut TestAppContext) {
        if super::super::view::tests::isolated(
            "features::workspace::dot_assistant::tests::dot_sidebar_drag_retains_trailing_dot",
        ) {
            return;
        }
        drag_a_onto_b(cx, 2);
    }

    #[gpui::test]
    fn dot_launch_reuses_the_renamed_assistant(cx: &mut TestAppContext) {
        if super::super::view::tests::isolated(
            "features::workspace::dot_assistant::tests::dot_launch_reuses_the_renamed_assistant",
        ) {
            return;
        }
        let project = crate::shared::data_dir::app().unwrap().join("project");
        std::fs::create_dir_all(&project).unwrap();
        let project = dunce::canonicalize(project).unwrap();
        let space = Space::new("A".into(), project.clone());
        let (workspace, mut main) = drawn_workspaces(cx, vec![space], 0, 1000., 1.);
        workspace.update_in(&mut main, |ws, window, cx| {
            let _setup = crate::features::onboarding::hold_setup(cx);
            ws.show_initial(None, None, false, window, cx);
            let assistant = ws.active_session().expect("central Dot chat");
            assert!(ws.is_dot_assistant(&assistant, cx));
            ws.rename_workspace(ws.current, "My Dot".into(), cx);
            let saved = ws.snapshot(cx);

            // Rebuild only the saved placeholders, without running app startup or a launcher.
            ws.panes.clear();
            ws.spaces.clear();
            for entry in saved.workspaces {
                let mut space = Space::new(entry.name, entry.root);
                space.last_active = entry.last_active;
                space.active = entry.active_tab;
                space.tabs = entry
                    .tabs
                    .into_iter()
                    .map(|tab| ws.restore_tab(tab))
                    .collect();
                ws.spaces.push(space);
            }
            ws.current = saved.current;
            ws.show_initial(None, None, true, window, cx);
            assert_eq!(ws.root(), project);
            assert!(ws.active_session().is_none());
            ws.show_initial(None, None, false, window, cx);
            assert!(ws.home.is_none());
            assert_eq!(ws.spaces.len(), 2);
            assert_eq!(ws.space().unwrap().name, "My Dot");
            assert_eq!(ws.space().unwrap().tabs.len(), 1);
            assert!(ws.is_dot_assistant(&ws.active_session().unwrap(), cx));
        });
    }

    #[gpui::test]
    fn dot_workspace_direct_launch_and_memory(cx: &mut TestAppContext) {
        if super::super::view::tests::isolated(
            "features::workspace::dot_assistant::tests::dot_workspace_direct_launch_and_memory",
        ) {
            return;
        }
        let data = crate::shared::data_dir::app().unwrap();
        let root = data.join("dot-workspace");
        let other = data.join("other/dot-workspace");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let root = dunce::canonicalize(root).unwrap();
        let other = dunce::canonicalize(other).unwrap();
        let (workspace, mut cx) = drawn_workspaces(cx, vec![], 0, 1000., 1.);
        cx.update(|window, cx| {
            let mut saved = workspace.update(cx, |ws, cx| {
                ws.show_launch(Some(other.clone()), None, window, cx);
                assert_eq!(ws.snapshot(cx).workspaces[ws.current].name, "dot-workspace");
                ws.show_launch(Some(root.clone()), None, window, cx);
                ws.snapshot(cx)
            });
            assert_eq!(saved.workspaces[saved.current].name, "gentle-dot");

            // Generate a collision before saving; restoration must keep both names.
            saved = workspace.update(cx, |ws, cx| {
                ws.rename_workspace(1, "Notes".into(), cx);
                ws.rename_workspace(0, "gentle-dot".into(), cx);
                ws.set_root(data.clone(), cx);
                ws.set_root(root.clone(), cx);
                ws.snapshot(cx)
            });
            assert_eq!(saved.workspaces[1].name, "gentle-dot 2");
            saved.workspaces[1].root = data.join("other/../dot-workspace");
            workspaces::save(&saved).unwrap();
            let restored = cx.new(|cx| Workspace::new(None, None, None, window, cx));
            let state = restored.read(cx).snapshot(cx);
            assert_eq!(state.workspaces[0].root, other);
            assert_eq!(state.workspaces[0].name, "gentle-dot");
            assert_eq!(
                dunce::canonicalize(&state.workspaces[1].root).unwrap(),
                root
            );
            assert_eq!(state.workspaces[1].name, "gentle-dot 2");
        });
    }

    #[gpui::test]
    fn explicit_dot_workspace_name_survives_restart(cx: &mut TestAppContext) {
        if super::super::view::tests::isolated(
            "features::workspace::dot_assistant::tests::explicit_dot_workspace_name_survives_restart",
        ) {
            return;
        }
        let root = crate::shared::data_dir::app()
            .unwrap()
            .join("dot-workspace");
        std::fs::create_dir_all(&root).unwrap();
        let (workspace, mut cx) = drawn_workspaces(cx, vec![], 0, 1000., 1.);
        cx.update(|window, cx| {
            workspace.update(cx, |ws, cx| {
                let create = Command::Create {
                    name: "dot-workspace".into(),
                    root,
                };
                assert_eq!(
                    ws.workspace_command(create, window, cx).unwrap(),
                    Output::Message("Created workspace 'dot-workspace'".into())
                );
            });
            let restored = cx.new(|cx| Workspace::new(None, None, None, window, cx));
            let state = restored.read(cx).snapshot(cx);
            assert_eq!(state.workspaces[state.current].name, "dot-workspace");
        });
    }

    #[gpui::test]
    fn dot_workspace_direct_launch_avatar_and_memory(cx: &mut TestAppContext) {
        if super::super::view::tests::isolated(
            "features::workspace::dot_assistant::tests::dot_workspace_direct_launch_avatar_and_memory",
        ) {
            return;
        }
        let data = crate::shared::data_dir::app().unwrap();
        let root = data.join("dot-workspace");
        let other = data.join("other/dot-workspace");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let (workspace, mut cx) = drawn_workspaces(cx, vec![], 0, 1000., 1.);
        let source = data.join("fixture.png");
        ::image::RgbaImage::from_pixel(18, 18, ::image::Rgba([210, 100, 120, 255]))
            .save(&source)
            .unwrap();
        cx.update(|window, cx| {
            use crate::features::companion::{avatar, install, presentation};
            install(window.window_handle(), Some(workspace.downgrade()), cx);
            let rose = avatar::workspace_image(cx);
            assert_eq!(
                avatar::cli(vec![
                    "create".into(),
                    source.display().to_string(),
                    data.join("gentle-dot.themedot").display().to_string(),
                ]),
                0
            );
            presentation(false, cx);
            assert_ne!(avatar::workspace_image(cx).bytes, rose.bytes);
            presentation(true, cx);
            assert_eq!(avatar::workspace_image(cx).bytes, rose.bytes);
        });
        for (folder, name, dot) in [(other, "dot-workspace", false), (root, "gentle-dot", true)] {
            cx.update(|window, cx| {
                workspace.update(cx, |ws, cx| {
                    ws.show_launch(Some(dunce::canonicalize(folder).unwrap()), None, window, cx);
                    assert!(ws.active_session().is_none());
                    assert_eq!(ws.snapshot(cx).workspaces[ws.current].name, name);
                    ws.open_memory(None, Default::default(), window, cx);
                    let Some((super::super::Overlay::Memory(view), _)) = &ws.overlay else {
                        panic!("missing memory screen");
                    };
                    view.update(cx, |view, _| view.without_engram());
                });
                let _ = window.draw(cx);
            });
            assert_eq!(cx.debug_bounds("memory-scope").is_none(), dot);
            assert_eq!(cx.debug_bounds("memory-gentle-dot").is_some(), dot);
            cx.update(|window, cx| {
                workspace.update(cx, |ws, cx| ws.close_overlay(window, cx));
                let _ = window.draw(cx);
            });
            assert_eq!(cx.debug_bounds("dot-workspace-avatar").is_some(), dot);
        }
    }

    #[gpui::test]
    fn dot_workspace_replacing_a_folder_updates_the_name(cx: &mut TestAppContext) {
        if super::super::view::tests::isolated(
            "features::workspace::dot_assistant::tests::dot_workspace_replacing_a_folder_updates_the_name",
        ) {
            return;
        }
        let data = crate::shared::data_dir::app().unwrap();
        let dot = data.join("dot-workspace");
        let other = data.join("other");
        std::fs::create_dir_all(&dot).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let dot = dunce::canonicalize(dot).unwrap();
        let space = Space::new("My project".into(), data.clone());
        let (workspace, mut cx) = drawn_workspaces(cx, vec![space], 0, 1000., 1.);
        cx.update(|window, cx| {
            workspace.update(cx, |ws, cx| {
                ws.set_root(other.clone(), cx);
                assert_eq!(ws.snapshot(cx).workspaces[0].name, "My project");
                ws.set_root(dot.clone(), cx);
                assert_eq!(ws.snapshot(cx).workspaces[0].name, "gentle-dot");
                ws.set_root(other.clone(), cx);
                assert_eq!(ws.snapshot(cx).workspaces[0].name, "other");

                ws.push_space(Some("Background".into()), data);
                let command = Command::SetRoot {
                    name: "Background".into(),
                    root: dot.clone(),
                };
                assert_eq!(
                    ws.workspace_command(command, window, cx).unwrap(),
                    Output::Message(format!("Workspace 'Background' root: {}", dot.display()))
                );
                let saved = workspaces::load();
                assert_eq!(saved.current, 0);
                assert_eq!(saved.workspaces[0].root, other);
                assert_eq!(saved.workspaces[0].name, "other");
                assert_eq!(saved.workspaces[1].root, dot);
                assert_eq!(saved.workspaces[1].name, "gentle-dot");

                let create = Command::Create {
                    name: "Research".into(),
                    root: dot.clone(),
                };
                assert_eq!(
                    ws.workspace_command(create, window, cx).unwrap(),
                    Output::Message("Created workspace 'Research'".into())
                );
                let saved = workspaces::load();
                assert_eq!(saved.workspaces[saved.current].name, "Research");
                let rename = Command::Rename {
                    name: "Research".into(),
                    new_name: "Notes".into(),
                };
                assert_eq!(
                    ws.workspace_command(rename, window, cx).unwrap(),
                    Output::Message("Renamed workspace 'Research' to 'Notes'".into())
                );
                let restored = cx.new(|cx| Workspace::new(None, None, None, window, cx));
                let state = restored.read(cx).snapshot(cx);
                // Ambiguous Dot roots must not select an arbitrary assistant.
                // Fall back to the ordinary workspace, retaining both names.
                assert_eq!(state.workspaces[state.current].root, other);
                let notes = state.workspaces.len() - 1;
                assert_eq!(state.workspaces[notes].name, "Notes");
                let alias = other.join("../dot-workspace");
                restored.update(cx, |ws, cx| {
                    ws.set_workspace_root(notes, alias, cx);
                    let equivalent = ws.snapshot(cx).workspaces[notes].name.clone();
                    ws.set_workspace_root(notes, other.clone(), cx);
                    let away = ws.snapshot(cx).workspaces[notes].name.clone();
                    assert_eq!((equivalent.as_str(), away.as_str()), ("Notes", "Notes"));
                });
            });
        });
    }

    #[gpui::test]
    fn dot_runs_on_this_computer_whatever_the_saved_backend(cx: &mut TestAppContext) {
        if super::super::view::tests::isolated(
            "features::workspace::dot_assistant::tests::dot_runs_on_this_computer_whatever_the_saved_backend",
        ) {
            return;
        }
        let _ = cx;
        let data = crate::shared::data_dir::app().unwrap();
        let dot = data.join("dot-workspace");
        let namesake = data.join("project").join("dot-workspace");
        for folder in [&dot, &namesake] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let elsewhere = super::Backend::Wsl {
            distro: "fixture".into(),
        };
        crate::features::backend::save(&elsewhere).unwrap();
        let runs_on = crate::features::backend::for_tab;
        assert_eq!(runs_on(&dot), super::Backend::Local);
        assert_eq!(runs_on(&namesake), elsewhere);
    }

    #[gpui::test]
    fn dot_workspace_memory_follows_the_detached_source(cx: &mut TestAppContext) {
        if super::super::view::tests::isolated(
            "features::workspace::dot_assistant::tests::dot_workspace_memory_follows_the_detached_source",
        ) {
            return;
        }
        let project = data_dir();
        let space = Space::new("Project".into(), project.0.clone());
        let (workspace, mut main) = drawn_workspaces(cx, vec![space], 0, 1000., 1.);
        let (ordinary, assistant) = main.update(|window, cx| {
            let _setup = crate::features::onboarding::hold_setup(cx);
            workspace.update(cx, |ws, cx| {
                ws.open_tab(PaneKind::Agent, project.0.clone(), None, None, window, cx);
                let ordinary = ws.active_session().unwrap();
                let assistant = ws.open_dot_assistant(None, window, cx).unwrap();
                (ordinary, assistant)
            })
        });
        let mut observed = Vec::new();
        for (selected, source) in [(0, assistant), (1, ordinary)] {
            let chat: gpui_kit::AnyWindowHandle = cx.add_window(|_, _| gpui_kit::Empty).into();
            cx.update(|cx| {
                chat.update(cx, |_, window, cx| {
                    source.update(cx, |view, cx| view.detach_chat(window, cx));
                })
                .unwrap();
            });
            main.update(|window, cx| {
                let _setup = crate::features::onboarding::hold_setup(cx);
                workspace.update(cx, |ws, cx| {
                    ws.switch_workspace(selected, window, cx);
                    assert_eq!(ws.is_dot_assistant(&source, cx), selected == 0);
                    ws.open_memory(Some(&source), Default::default(), window, cx);
                    let Some((super::super::Overlay::Memory(view), _)) = &ws.overlay else {
                        panic!("missing memory screen");
                    };
                    view.update(cx, |view, _| view.without_engram());
                });
                let _ = window.draw(cx);
            });
            observed.push(main.debug_bounds("memory-gentle-dot").is_some());
            main.update(|window, cx| {
                workspace.update(cx, |ws, cx| ws.close_overlay(window, cx));
                chat.update(cx, |_, window, _| window.remove_window())
                    .unwrap();
            });
        }
        assert_eq!(observed, [true, false]);
    }

    #[cfg(windows)]
    #[gpui::test]
    fn dot_connector_refresh_on_served_restore(cx: &mut TestAppContext) {
        use crate::features::session::{InertTestBackend, SessionView};
        use crate::features::settings::{dot_agent_started, finish_mcp, mcp_generation};
        use pi_rpc::remote::{Connection, RemoteSession, Stream};
        use serde_json::json;
        use std::net::{TcpListener, TcpStream};
        use std::sync::Arc;

        if super::super::view::tests::isolated(
            "features::workspace::dot_assistant::tests::dot_connector_refresh_on_served_restore",
        ) {
            return;
        }
        let (workspace, mut cx) = drawn_workspaces(cx, vec![], 0, 1000., 1.);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let _host = listener.accept().unwrap();
        let connection =
            Arc::new(Connection::plain(Stream::Tcp(client), "fixture".into()).unwrap());
        let attach = |view: &mut SessionView, cx: &mut gpui_kit::Context<SessionView>| {
            let (served, events) = RemoteSession::new("dot-server");
            served.attach(connection.clone());
            view.dot_test_served(served.clone(), cx);
            let file = view.cwd().join("conversation.jsonl");
            served.deliver(&json!({"type":"snapshot", "messages":[],
                "state":{"sessionId":"chat", "sessionFile":file}}));
            view.dot_test_snapshot(events.try_recv().unwrap(), cx);
            view.dot_test_attached();
        };
        let starts = std::rc::Rc::new(std::cell::Cell::new(0));
        cx.update(|window, cx| {
            cx.set_global(InertTestBackend(starts.clone()));
            workspace.update(cx, |ws, cx| {
                let agent = ws.open_dot_assistant(None, window, cx).unwrap();
                let file = agent.read(cx).cwd().join("conversation.jsonl");
                std::fs::write(&file, b"").unwrap();
                agent.update(cx, attach);
                ws.save_dot_assistants(cx).unwrap();
                // The restored tab is already attached but not yet bound to Dot.
                ws.spaces[0].dot_assistant = None;
                finish_mcp(true, false, cx);
                let before = starts.get();
                assert_eq!(ws.open_dot_assistant(None, window, cx), Some(agent.clone()));
                assert!(ws.is_dot_assistant(&agent, cx));
                assert!(agent.read(cx).dot_local_ready());
                ws.check_dot_connectors(window, cx);
                assert_eq!(starts.get(), before + 1);
                assert_eq!(agent.read(cx).served(), Some("dot-server"));
                assert_eq!(agent.read(cx).session_file(), Some(file));

                agent.update(cx, attach);
                assert!(agent.read(cx).dot_local_ready());
                ws.check_dot_connectors(window, cx);
                assert_eq!(starts.get(), before + 1);

                // A new binding to the already refreshed server is current.
                dot_agent_started("dot-server", mcp_generation(cx), cx);
                ws.spaces[0].dot_assistant = None;
                assert_eq!(ws.open_dot_assistant(None, window, cx), Some(agent));
                ws.check_dot_connectors(window, cx);
                assert_eq!(starts.get(), before + 1);
            });
        });
    }

    #[gpui::test]
    fn dot_workspace_requires_the_bound_session(cx: &mut TestAppContext) {
        if super::super::view::tests::isolated(
            "features::workspace::dot_assistant::tests::dot_workspace_requires_the_bound_session",
        ) {
            return;
        }
        let (workspace, mut cx) = drawn_workspaces(cx, vec![], 0, 1000., 1.);
        cx.update(|window, cx| {
            let _setup = crate::features::onboarding::hold_setup(cx);
            workspace.update(cx, |ws, cx| {
                let agent = ws.open_dot_assistant(None, window, cx).unwrap();
                assert!(ws.is_dot_assistant(&agent, cx));
                let root = agent.read(cx).cwd().clone();
                ws.open_tab(PaneKind::Agent, root.clone(), None, None, window, cx);
                assert!(!ws.is_dot_assistant(&ws.active_session().unwrap(), cx));
                assert!(ws.is_dot_assistant(&agent, cx));
                agent.update(cx, |view, cx| {
                    view.resume_when_ready(root.join("dot.jsonl"), cx)
                });
                ws.save_dot_assistants(cx).unwrap();
                assert!(ws.is_dot_assistant(&agent, cx));
                std::fs::write(super::bookmark(&root), b"broken").unwrap();
                assert!(!ws.is_dot_assistant(&agent, cx));
            });
        });
    }

    #[gpui::test]
    fn global_dot_leaves_the_selected_project_and_pinned_agent_alone(cx: &mut TestAppContext) {
        let data = data_dir();
        let project = data.0.join("project");
        std::fs::create_dir(&project).unwrap();
        let space = Space::new("A".into(), project.clone());
        let (workspace, mut cx) = drawn_workspaces(cx, vec![space], 0, 1000., 1.);
        cx.update(|window, cx| {
            let _setup = crate::features::onboarding::hold_setup(cx);
            workspace.update(cx, |ws, cx| {
                ws.open_tab(PaneKind::Agent, project, None, None, window, cx);
                ws.spaces[0].tabs[0].pinned = true;
                let original = ws.active_session().unwrap();
                let before = ws.snapshot(cx);
                let assistant = ws.open_dot_in(&data.0, None, window, cx).unwrap();
                assert_ne!(assistant.entity_id(), original.entity_id());
                assert_eq!(
                    ws.open_dot_in(&data.0, None, window, cx)
                        .unwrap()
                        .entity_id(),
                    assistant.entity_id()
                );
                let after = ws.snapshot(cx);
                assert_eq!(after.current, before.current);
                assert_eq!(after.presentation, before.presentation);
                assert_eq!(after.workspaces[0], before.workspaces[0]);
                assert_eq!(after.workspaces.len(), 2);
                assert_eq!(after.workspaces[1].tabs.len(), 1);
                assert_eq!(after.workspaces[1].root, data.0.join("dot-workspace"));
                assert_eq!(assistant.read(cx).cwd(), &after.workspaces[1].root);
                assert_eq!(
                    ws.active_session().unwrap().entity_id(),
                    original.entity_id()
                );
                assert_eq!(ws.dot_sessions().len(), 2);

                let other = data.0.join("other");
                std::fs::create_dir(&other).unwrap();
                ws.create_workspace(None, other.clone(), window, cx);
                assert_eq!(
                    ws.open_dot_in(&data.0, None, window, cx)
                        .unwrap()
                        .entity_id(),
                    assistant.entity_id()
                );
                assert_eq!(ws.root(), other);
                assert!(ws.active_session().is_none());
                assert_eq!(ws.dot_sessions().len(), 2);
            });
        });
    }

    #[gpui::test]
    fn closed_dot_recovers_only_its_own_history_even_after_workspace_removal(
        cx: &mut TestAppContext,
    ) {
        check_history_recovery(cx, "dot.jsonl");
    }

    #[cfg(windows)]
    #[gpui::test]
    fn closed_dot_recovers_a_long_local_path(cx: &mut TestAppContext) {
        // Pi can report an ordinary drive path even when discovery needs verbatim syntax.
        check_history_recovery(cx, &format!("{}.jsonl", "d".repeat(180)));
    }

    fn check_history_recovery(cx: &mut TestAppContext, filename: &str) {
        let data = data_dir();
        let root = data.0.join("dot-workspace");
        let history = data
            .0
            .join("sessions")
            .join(gentle_core::sessions::session_dir_name(&root));
        std::fs::create_dir_all(&history).unwrap();
        let file = history.join(filename);
        let write = |path: &std::path::Path, cwd: &std::path::Path| {
            let header = serde_json::json!({
                "type": "session", "id": "dot", "version": 3,
                "timestamp": "2024-01-01T00:00:00Z", "cwd": cwd,
            });
            std::fs::write(path, format!("{header}\n")).unwrap();
        };
        write(&history.join("other.jsonl"), &root);
        let project = Space::new("Project".into(), data.0.clone());
        let (workspace, mut cx) = drawn_workspaces(cx, vec![project], 0, 1000., 1.);
        cx.update(|window, cx| {
            let _setup = crate::features::onboarding::hold_setup(cx);
            workspace.update(cx, |ws, cx| {
                let agent = ws.open_dot_in(&data.0, None, window, cx).unwrap();
                agent.update(cx, |view, cx| view.resume_when_ready(file.clone(), cx));
                ws.save_dot_assistants(cx).unwrap();
                cx.set_global(super::super::last_tab::Choice(
                    gentle_core::workspaces::LastTabClose::KeepOpen,
                ));
                ws.switch_workspace(1, window, cx);
                ws.close_tab_now(0, window, cx);
                let expected = super::read_bookmark(&root).unwrap().unwrap();
                let lookup = || super::Recovery::find(&data.0, &root, expected, &[]);
                assert!(lookup().is_none(), "a different session was substituted");
                write(&file, &data.0);
                assert!(lookup().is_none(), "wrong header cwd");
                write(&file, &root);
                let wrong_backend = super::Backend::Command {
                    prefix: vec!["other".into()],
                };
                let wrong = super::fingerprint(&wrong_backend, &file);
                assert!(super::Recovery::find(&data.0, &root, wrong, &[]).is_none());
                assert!(ws.open_dot_in(&data.0, None, window, cx).is_none());
                assert!(ws.dot_sessions().is_empty());
                for _ in 0..2 {
                    let concurrent = lookup().unwrap();
                    let recovered = ws.open_dot_in(&data.0, lookup(), window, cx).unwrap();
                    let again = ws
                        .open_dot_in(&data.0, Some(concurrent), window, cx)
                        .unwrap();
                    assert_eq!(again.entity_id(), recovered.entity_id());
                    assert_eq!(recovered.read(cx).session_file().as_ref(), Some(&file));
                    assert_eq!(ws.dot_sessions().len(), 1);
                    assert_eq!(ws.snapshot(cx).workspaces.len(), 2);
                    ws.delete_workspace(1, window, cx);
                }
            });
        });
    }

    #[gpui::test]
    fn bookmark_failure_does_not_fail_the_workspace_save(cx: &mut TestAppContext) {
        let data = data_dir();
        let (workspace, mut cx) = drawn_workspaces(cx, vec![], 0, 1000., 1.);
        cx.update(|window, cx| {
            let _setup = crate::features::onboarding::hold_setup(cx);
            workspace.update(cx, |ws, cx| {
                let agent = ws.open_dot_in(&data.0, None, window, cx).unwrap();
                agent.update(cx, |view, cx| {
                    view.resume_when_ready(data.0.join("dot.jsonl"), cx)
                });
                let path = super::bookmark(agent.read(cx).cwd());
                std::fs::write(&path, b"interrupted").unwrap();
                assert!(ws.persist_snapshot(cx).is_ok());
                assert_eq!(std::fs::read(path).unwrap(), b"interrupted");
                assert_eq!(ws.dot_sessions().len(), 1);
            });
        });
    }

    #[gpui::test]
    fn global_dot_recovers_its_saved_agent_but_not_a_substitute(cx: &mut TestAppContext) {
        let data = data_dir();
        let (workspace, mut cx) = drawn_workspaces(cx, vec![], 0, 1000., 1.);
        cx.update(|window, cx| {
            let _setup = crate::features::onboarding::hold_setup(cx);
            workspace.update(cx, |ws, cx| {
                let assistant = ws.open_dot_in(&data.0, None, window, cx).unwrap();
                let file = data.0.join("conversation.jsonl");
                std::fs::write(&file, b"").unwrap();
                assistant.update(cx, |view, cx| view.resume_when_ready(file.clone(), cx));
                ws.save_dot_assistants(cx).unwrap();
                let saved = ws.snapshot(cx).workspaces.remove(0);
                let tab = ws.restore_tab(saved.tabs.into_iter().next().unwrap());
                ws.panes.clear();
                let mut space = Space::new(saved.name, saved.root);
                space.tabs.push(tab);
                ws.spaces = vec![space];
                let recovered = ws.open_dot_in(&data.0, None, window, cx).unwrap();
                assert_eq!(recovered.read(cx).session_file(), Some(file));
                recovered.update(cx, |view, _| {
                    view.launching_for_test(data.0.join("other.jsonl"))
                });
                assert!(ws.open_dot_in(&data.0, None, window, cx).is_none());
                assert_eq!(ws.dot_sessions().len(), 1);
                assert_eq!(ws.snapshot(cx).workspaces.len(), 1);
            });
        });
    }
}
