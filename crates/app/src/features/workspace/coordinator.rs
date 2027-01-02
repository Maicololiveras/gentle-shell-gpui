//! The coordinator's chat: no tab of a workspace, one panel at the right of
//! whatever shows, the Command center included.

use gpui_kit::component::Selectable as _;
use pi_rpc::remote::relay::COORDINATOR;

use super::all_sessions::{self, follows_coordinator};
use super::*;
use crate::features::remote;
use crate::shared::button::ActionButton;
use crate::shared::mascot::mascot;

/// Widths at 100% interface scale; the widest is a part of the window's.
const WIDTH: f32 = 400.;
const MIN_WIDTH: f32 = 320.;
const WIDEST: f32 = 0.6;

#[derive(Default)]
pub(super) struct Chat {
    pub(super) open: bool,
    /// The one the user chose.
    width: Option<f32>,
    /// Why it isn't there, as its server said.
    refused: Option<String>,
    /// What was being written to the one of another machine, for the next.
    unsent: Option<String>,
}

/// Its edge, dragged.
struct ChatDrag;

impl Workspace {
    /// How wide it shows in a `window` this wide; none when closed.
    pub(super) fn chat_width(&self, window: f32) -> Option<f32> {
        let widest = (window * WIDEST).max(MIN_WIDTH);
        let width = self.coordinator.width.unwrap_or(WIDTH);
        self.coordinator
            .open
            .then_some(width.clamp(MIN_WIDTH, widest))
    }

    /// The pane that follows it, which no tab has.
    pub(super) fn coordinator_pane(&self, cx: &App) -> Option<PaneId> {
        self.panes.iter().find_map(|(id, pane)| {
            let agent = pane.session.as_ref()?.read(cx);
            follows_coordinator(agent, cx).then_some(*id)
        })
    }

    pub(super) fn toggle_coordinator(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.coordinator.open {
            self.hide_coordinator(window, cx);
        } else {
            self.show_coordinator(window, cx);
        }
    }

    /// Closed, it hears nothing more.
    pub(super) fn hide_coordinator(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.coordinator.open = false;
        let pane = self.coordinator_pane(cx);
        if let Some(agent) = pane.and_then(|pane| self.pane_agent(pane, cx)) {
            agent.update(cx, |agent, cx| agent.end_talk(cx));
        }
        self.focus_active(window, cx);
        cx.notify();
    }

    /// Open it with the keyboard in it, and have its server start it when it
    /// isn't there.
    pub(super) fn show_coordinator(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !remote::has_coordinator(cx) {
            return;
        }
        self.coordinator.open = true;
        self.reach_coordinator(window, cx);
        self.focus_coordinator(window, cx);
        cx.notify();
    }

    fn reach_coordinator(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.coordinator.refused = None;
        let stopped = self
            .coordinator_pane(cx)
            .and_then(|pane| self.pane_agent(pane, cx))
            .map(|agent| agent.read(cx).restart_label().is_some());
        let listed = all_sessions::session_ref(&remote::coordinator_machine(cx), COORDINATOR, cx);
        match (stopped, listed) {
            (Some(false), _) => {}
            (None, Some(at)) => {
                self.coordinator_follows(at, window, cx);
            }
            _ => self.start_coordinator(window, cx),
        }
    }

    /// Go on with the coordinator of the machine that has it now.
    pub(super) fn follow_coordinator(window: &mut Window, cx: &mut Context<Self>) -> Subscription {
        cx.observe_global_in::<remote::Remote>(window, Self::coordinator_moved)
    }

    /// Once the host's takes over from this computer's, or back, let go of the
    /// one followed before; an open chat goes on with the other, and with what
    /// was being written.
    fn coordinator_moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.panes.iter().find_map(|(id, pane)| {
            let agent = pane.session.as_ref()?;
            let at = agent.read(cx).remote_session()?;
            let other = at.session == COORDINATOR && !follows_coordinator(agent.read(cx), cx);
            // One the user opened as any session has its tab.
            (other && self.pane_location(*id).is_none()).then(|| (*id, agent.clone()))
        });
        let Some((pane, agent)) = before else {
            return;
        };
        let unsent = agent.read(cx).composer().read(cx).value().to_string();
        self.coordinator.unsent = Some(unsent).filter(|unsent| !unsent.is_empty());
        agent.update(cx, |agent, cx| agent.end_talk(cx));
        self.drop_pane(pane, cx);
        if self.coordinator.open {
            self.reach_coordinator(window, cx);
        }
        cx.notify();
    }

    fn focus_coordinator(&self, window: &mut Window, cx: &mut App) {
        let pane = self.coordinator_pane(cx);
        if let Some(agent) = pane.and_then(|pane| self.pane_agent(pane, cx)) {
            agent.read(cx).keyboard_target(cx).focus(window, cx);
        }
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
            if let Some(unsent) = self.coordinator.unsent.take() {
                let composer = agent.read(cx).composer();
                composer.update(cx, |state, cx| state.set_value(unsent, window, cx));
            }
        }
    }

    fn start_coordinator(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = remote::coordinator_machine(cx);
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
                    // Another machine's took over meanwhile.
                    _ if at != remote::coordinator_machine(cx) => {
                        if this.coordinator.open {
                            this.reach_coordinator(window, cx);
                        }
                    }
                    Ok(Ok(session)) => this.coordinator_started(&session, window, cx),
                    // With none the connection ended first.
                    not => {
                        let why = not.ok().and_then(Result::err).unwrap_or_default();
                        this.coordinator.refused = Some(why);
                    }
                }
                if this.coordinator.open {
                    this.focus_coordinator(window, cx);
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
                if let Some(at) =
                    all_sessions::session_ref(&remote::coordinator_machine(cx), session, cx)
                {
                    self.coordinator_follows(at, window, cx);
                }
            }
        }
    }

    /// The button that opens and closes it from anywhere; none where there
    /// can't be one.
    pub(super) fn coordinator_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !remote::has_coordinator(cx) {
            return None;
        }
        let name = language::text(cx, "command_center.coordinator");
        let tip = ui::with_action_keys(&name, &ShowCoordinator, None, cx);
        Some(
            div()
                // Clicks here are not title-bar drags.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    ActionButton::new("coordinator-button")
                        .debug_selector(|| "coordinator-button".into())
                        .ghost()
                        .xsmall()
                        .picture(mascot("coordinator-button-face", 18., false, cx))
                        .selected(self.coordinator.open)
                        .tooltip(tip)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.toggle_coordinator(window, cx)),
                        ),
                )
                .into_any_element(),
        )
    }

    /// The chat, `width` wide in a `window` that wide.
    pub(super) fn render_coordinator(
        &self,
        width: f32,
        window: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let widest = self.coordinator.width.is_some_and(|w| w >= window * WIDEST);
        let (icon, size) = match widest {
            true => (IconName::Minimize2, "workspace.coordinator.smaller"),
            false => (IconName::Maximize2, "workspace.coordinator.larger"),
        };
        let agent = self.coordinator_pane(cx);
        let agent = agent.and_then(|pane| self.panes.get(&pane)?.session.as_ref());
        let works = agent.is_some_and(|agent| agent.read(cx).is_running());
        let header = h_flex()
            .flex_none()
            .h(rems(36. / 16.))
            .px_3()
            .gap_2()
            .border_b_1()
            .border_color(crate::shared::panel_borders::edge(cx))
            .child(mascot("coordinator-face", 24., works, cx))
            .child(
                div()
                    .flex_1()
                    .text_sm()
                    .child(language::text(cx, "command_center.coordinator")),
            )
            .child(
                ActionButton::new("coordinator-size")
                    .debug_selector(|| "coordinator-size".into())
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(icon))
                    .tooltip(language::text(cx, size))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.coordinator.width = (!widest).then_some(f32::MAX);
                        cx.notify();
                    })),
            )
            .child(
                ActionButton::new("coordinator-close")
                    .debug_selector(|| "coordinator-close".into())
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::X))
                    .tooltip(language::text(cx, "workspace.coordinator.close"))
                    .on_click(cx.listener(|this, _, window, cx| this.hide_coordinator(window, cx))),
            );
        div()
            .id("coordinator-chat")
            .debug_selector(|| "coordinator-chat".into())
            .relative()
            .flex_none()
            .h_full()
            .w(rems(width / 16.))
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<ChatDrag>, window, cx| {
                    let scale = f32::from(window.rem_size()) / 16.;
                    let width = event.bounds.right() - event.event.position.x;
                    this.coordinator.width = Some(f32::from(width) / scale);
                    cx.notify();
                }),
            )
            .child(
                v_flex()
                    .size_full()
                    .rounded_xl()
                    .bg(ui::panel())
                    .border_1()
                    .border_color(crate::shared::panel_borders::edge(cx))
                    .overflow_hidden()
                    .child(header)
                    .child(div().flex_1().min_h_0().child(self.render_conversation(cx))),
            )
            .child(
                ui::resize_handle("coordinator-resize", false, true)
                    .debug_selector(|| "coordinator-resize".into())
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(rems(-6. / 16.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_drag(ChatDrag, |_, _, _, cx| cx.new(|_| Invisible)),
            )
            .into_any_element()
    }

    /// Its conversation, or why there is none.
    fn render_conversation(&self, cx: &mut Context<Self>) -> AnyElement {
        let pane = self.coordinator_pane(cx);
        if let Some(pane) = pane.and_then(|pane| self.panes.get(&pane)) {
            return pane.item.view.clone().into_any_element();
        }
        let says = match &self.coordinator.refused {
            None => language::text(cx, "workspace.coordinator.starting"),
            Some(why) => {
                let says = language::text(cx, "workspace.coordinator.not_there");
                says.replace("{}", why).trim_end().to_owned()
            }
        };
        v_flex()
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
                            cx.listener(|this, _, window, cx| this.show_coordinator(window, cx)),
                        ),
                )
            })
            .into_any_element()
    }
}
