//! Gentle Shell updated outside the app (`gentle-shell upgrade` in a
//! terminal, gentle-ai's installer): the open tabs keep running the version
//! they started on while new tabs get the installed one. When the window is
//! focused, and every minute while it is, the workspace compares the two
//! and offers to restart the tabs left behind, keeping their conversations,
//! as Settings' own update does.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;

use gentle_core::backend::Backend;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::*;

use super::Workspace;
use crate::features::session::SessionView;
use crate::shared::language;

/// How often a focused window looks again.
const EVERY: Duration = Duration::from_secs(60);

/// A running tab and the version it started on.
type Running = (WeakEntity<SessionView>, Backend, String);

impl Workspace {
    /// The once-a-minute look, for as long as the workspace lives.
    pub(super) fn watch_shell(window: &mut Window, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(EVERY).await;
                if this
                    .update_in(cx, |this, window, cx| {
                        this.check_dot_connectors(window, cx);
                        this.check_shell(window, cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
    }

    /// Ask, off the UI thread, which Gentle Shell each backend the running
    /// tabs use now resolves to, then offer the restart.
    pub(super) fn check_shell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shell_check.checking
            || !window.is_window_active()
            || crate::features::backend::upgrading()
        {
            return;
        }
        let mut folders: HashMap<Backend, PathBuf> = HashMap::new();
        for session in self.sessions() {
            if let Some((runs_on, cwd, _)) = session.read(cx).running_shell() {
                folders.entry(runs_on).or_insert(cwd);
            }
        }
        if folders.is_empty() {
            return;
        }
        self.shell_check.checking = true;
        cx.spawn_in(window, async move |this, cx| {
            let installed: HashMap<Backend, Option<String>> = cx
                .background_executor()
                .spawn(async move {
                    folders
                        .into_iter()
                        .map(|(runs_on, cwd)| {
                            let version =
                                crate::features::backend::installed_shell_version(&runs_on, &cwd);
                            (runs_on, version)
                        })
                        .collect()
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.shell_check.checking = false;
                this.offer_shell_restart(&installed, window, cx);
            });
        })
        .detach();
    }

    /// The tabs still on another version than `installed` (read now: a tab
    /// may have restarted while the versions were asked), offered a restart
    /// once per installed version.
    fn offer_shell_restart(
        &mut self,
        installed: &HashMap<Backend, Option<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if crate::features::backend::upgrading() {
            return;
        }
        let mut behind: Vec<Running> = Vec::new();
        let mut versions: HashSet<String> = HashSet::new();
        let mut new_offer = false;
        for session in self.sessions() {
            let Some((runs_on, _, running)) = session.read(cx).running_shell() else {
                continue;
            };
            let Some(Some(now)) = installed.get(&runs_on) else {
                continue;
            };
            if *now == running {
                continue;
            }
            new_offer |= self
                .shell_check
                .offered
                .insert((runs_on.clone(), now.clone()));
            versions.insert(now.clone());
            behind.push((session.downgrade(), runs_on, running));
        }
        // Each installed version is offered once: dismissed is an answer.
        if !new_offer {
            return;
        }
        let title = match versions.iter().next() {
            Some(version) if versions.len() == 1 => format!(
                "Gentle Shell {version} {}",
                language::text(cx, "workspace.shell.installed")
            ),
            _ => language::text(cx, "workspace.shell.updated"),
        };
        let message = match behind.as_slice() {
            [(_, _, running)] => format!(
                "{} {running}. {}",
                language::text(cx, "workspace.shell.tab_runs"),
                language::text(cx, "workspace.shell.tab_runs_why")
            ),
            tabs => format!(
                "{} {}",
                tabs.len(),
                language::text(cx, "workspace.shell.tabs_behind")
            ),
        };
        let restart = if behind.len() == 1 {
            language::text(cx, "workspace.shell.restart_tab")
        } else {
            language::text(cx, "workspace.shell.restart_tabs")
        };
        window.push_notification(
            Notification::info(message)
                .title(title)
                .action(move |_, _, cx| {
                    let behind = behind.clone();
                    let restart = restart.clone();
                    Button::new("shell-restart-tabs")
                        .primary()
                        .label(restart)
                        .on_click(cx.listener(move |note, _, window, cx| {
                            for (session, _, running) in &behind {
                                let _ = session.update(cx, |session, cx| {
                                    session.restart_if_runs(running, window, cx)
                                });
                            }
                            note.dismiss(window, cx);
                        }))
                }),
            cx,
        );
    }
}

/// The workspace's side of the look: one at a time, and what was offered.
#[derive(Default)]
pub(super) struct ShellCheck {
    checking: bool,
    offered: HashSet<(Backend, String)>,
    /// The once-a-minute look ([`Workspace::watch_shell`]).
    pub(super) watch: Option<Task<()>>,
}
