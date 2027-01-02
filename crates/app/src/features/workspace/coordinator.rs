//! The coordinator's own place in the window: no tab of a workspace, it shows
//! in the place of the tabs, as the Command center does.

use gentle_core::remote_machines::THIS_MACHINE;
use pi_rpc::remote::relay::COORDINATOR;

use super::all_sessions::{self, follows_coordinator};
use super::*;
use crate::features::remote;
use crate::shared::button::ActionButton;

/// What its place shows.
#[derive(Default)]
pub(super) struct Screen {
    /// Whether it is what shows while the window is off its tabs, not the
    /// Command center.
    shown: bool,
    /// Why it isn't there, as its server said.
    refused: Option<String>,
}

impl Workspace {
    pub(super) fn coordinator_shown(&self) -> bool {
        self.home.is_some() && self.coordinator.shown
    }

    /// The Command center is what shows, and no longer the coordinator.
    pub(super) fn leave_coordinator(&mut self) {
        self.coordinator.shown = false;
    }

    /// The pane that follows it, which no tab has.
    pub(super) fn coordinator_pane(&self, cx: &App) -> Option<PaneId> {
        self.panes.iter().find_map(|(id, pane)| {
            let agent = pane.session.as_ref()?.read(cx);
            follows_coordinator(agent, cx).then_some(*id)
        })
    }

    /// Show it, or go back from it to the tab the user came from.
    pub(super) fn toggle_coordinator(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.coordinator_shown() && self.selected_machine.is_none() {
            self.leave_home(window, cx);
        } else {
            self.show_coordinator(window, cx);
        }
    }

    /// Show it in the place of the shown tab, which stays as it is behind it,
    /// and have its server start it when it isn't there.
    pub(super) fn show_coordinator(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !remote::has_coordinator(cx) {
            return;
        }
        self.show_command_center(window, cx);
        self.coordinator.shown = true;
        self.coordinator.refused = None;
        let stopped = self
            .coordinator_pane(cx)
            .and_then(|pane| self.pane_agent(pane, cx))
            .map(|agent| agent.read(cx).restart_label().is_some());
        let listed = all_sessions::session_ref(THIS_MACHINE, COORDINATOR, cx);
        match (stopped, listed) {
            (Some(false), _) => {}
            (None, Some(at)) => {
                self.coordinator_follows(at, window, cx);
            }
            _ => self.start_coordinator(window, cx),
        }
        self.focus_active(window, cx);
        cx.notify();
    }

    /// Follow it, in no tab.
    pub(super) fn coordinator_follows(
        &mut self,
        at: remote::SessionRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = self.relay_pane(at, None, None, false, window, cx);
        if let Some(agent) = self.pane_agent(pane, cx) {
            agent.update(cx, |agent, cx| agent.ensure_started(window, cx));
        }
    }

    fn start_coordinator(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = match remote::start_coordinator(cx) {
            Ok(answer) => answer,
            Err(why) => {
                self.coordinator.refused = Some(why);
                return;
            }
        };
        cx.spawn_in(window, async move |this, cx| {
            let started = answer.recv().await;
            let _ = this.update_in(cx, |this, window, cx| {
                match started {
                    Ok(Ok(session)) => this.coordinator_started(&session, window, cx),
                    // With none the connection ended first.
                    not => {
                        let why = not.ok().and_then(Result::err).unwrap_or_default();
                        this.coordinator.refused = Some(why);
                    }
                }
                if this.coordinator_shown() {
                    this.focus_active(window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn coordinator_started(&mut self, session: &str, window: &mut Window, cx: &mut Context<Self>) {
        let agent = self.coordinator_pane(cx);
        let agent = agent.and_then(|pane| self.pane_agent(pane, cx));
        match agent {
            Some(agent) => agent.update(cx, |agent, cx| {
                if agent.restart_label().is_some() {
                    agent.start_again(window, cx);
                }
            }),
            None => {
                if let Some(at) = all_sessions::session_ref(THIS_MACHINE, session, cx) {
                    self.coordinator_follows(at, window, cx);
                }
            }
        }
    }

    pub(super) fn render_coordinator(&self, cx: &mut Context<Self>) -> AnyElement {
        let pane = self.coordinator_pane(cx);
        let Some(pane) = pane.and_then(|pane| self.panes.get(&pane)) else {
            let says = match &self.coordinator.refused {
                None => language::text(cx, "workspace.coordinator.starting"),
                Some(why) => {
                    let says = language::text(cx, "workspace.coordinator.not_there");
                    says.replace("{}", why).trim_end().to_owned()
                }
            };
            return v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_3()
                .text_sm()
                .text_color(ui::muted())
                .child(says)
                .when(self.coordinator.refused.is_some(), |screen| {
                    screen.child(
                        ActionButton::new("coordinator-again")
                            .debug_selector(|| "coordinator-again".into())
                            .primary()
                            .small()
                            .label(language::text(cx, "workspace.coordinator.again"))
                            .on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.show_coordinator(window, cx)
                                }),
                            ),
                    )
                })
                .into_any_element();
        };
        div()
            .debug_selector(|| "coordinator-screen".into())
            .size_full()
            .min_w_0()
            .min_h_0()
            .rounded_xl()
            .bg(ui::panel())
            .border_1()
            .border_color(crate::shared::panel_borders::edge(cx))
            .overflow_hidden()
            .child(pane.item.view.clone())
            .into_any_element()
    }
}
