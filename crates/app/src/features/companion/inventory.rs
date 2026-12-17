//! A read-only projection of the existing catalog, including the local server.
//! No follow, snapshot, history, process, or network access during rendering.
use super::*;
use crate::features::remote::{self, SessionRef};
use crate::features::session::SessionView;
use pi_rpc::remote::relay::{Activity, SessionInfo};

fn status(fresh: bool, info: &SessionInfo) -> &'static str {
    if !fresh {
        return "dot.stale";
    }
    if info.hibernated {
        return "dot.asleep";
    }
    if info.restored {
        return "dot.interrupted";
    }
    match info.activity {
        Some(Activity::Working) => "dot.working",
        Some(Activity::Idle) => "dot.idle",
        Some(Activity::Waiting) => "dot.waiting",
        Some(Activity::Error) => "dot.failed",
        None => "dot.unknown",
    }
}

fn target(machine: &remote::Machine, info: &SessionInfo, private: bool) -> Option<SessionRef> {
    if private || !machine.has_current_inventory() || info.closed || info.hibernated {
        return None;
    }
    Some(SessionRef {
        machine: machine.saved.fingerprint.clone(),
        machine_name: machine.saved.name.clone(),
        session: info.id.clone(),
        title: info.title.clone(),
    })
}

fn live(at: &SessionRef, cx: &App) -> bool {
    if cx.global::<Surfaces>().private {
        return false;
    }
    remote::get(cx).is_some_and(|remote| {
        remote.machines().iter().any(|m| {
            m.saved.fingerprint == at.machine
                && m.sessions
                    .iter()
                    .any(|s| s.id == at.session && target(m, s, false).as_ref() == Some(at))
        })
    })
}

#[derive(Clone)]
enum Destination {
    Relay(SessionRef),
    Direct(EntityId, u64),
}

impl Destination {
    fn attached(&self, workspace: &Workspace, cx: &App) -> Option<Entity<SessionView>> {
        match self {
            Self::Relay(at) => workspace.dot_session(at, cx),
            Self::Direct(id, conversation) => workspace
                .direct_sessions(cx)
                .into_iter()
                .find(|s| s.entity_id() == *id && s.read(cx).conversation() == *conversation),
        }
    }

    fn current(&self, workspace: &Workspace, cx: &App) -> bool {
        !cx.global::<Surfaces>().private
            && match self {
                Self::Relay(at) => live(at, cx),
                Self::Direct(..) => self.attached(workspace, cx).is_some(),
            }
    }

    fn open(self, cx: &mut App) {
        cx.defer(move |cx| {
            let state = cx.global::<Surfaces>();
            let Some(workspace) = state.workspace.clone() else {
                return;
            };
            let _ = state.main.update(cx, |_, window, cx| {
                let _ = workspace.update(cx, |workspace, cx| {
                    if !self.current(workspace, cx) {
                        return;
                    }
                    match self {
                        // Even on this machine, never use a launcher as a fallback.
                        Self::Relay(at) => workspace.open_relay_session(at, true, window, cx),
                        Self::Direct(id, _) => workspace.reveal_direct(id, window, cx),
                    }
                    request(Mode::Both, cx);
                });
            });
        });
    }
}

fn controls(destination: Destination, index: usize, working: bool, cx: &App) -> Div {
    let session = cx
        .global::<Surfaces>()
        .workspace
        .as_ref()
        .and_then(WeakEntity::upgrade)
        .and_then(|w| destination.attached(w.read(cx), cx));
    let key = "dot.open";
    let open = destination.clone();
    let mut actions = h_flex().flex_wrap().gap_1().child(
        ActionButton::new(("dot-open", index))
            .small()
            .label(text(cx, key))
            .on_click(move |_, _, cx| open.clone().open(cx)),
    );
    let quick = destination.clone();
    if working
        && let Some(session) = &session
        && let Some((since, epoch)) = session.read(cx).dot_turn()
    {
        let token = (session.entity_id(), since, epoch);
        let confirm = cx.global::<Surfaces>().armed == Some(token);
        let key = if confirm { "dot.confirm" } else { "dot.stop" };
        actions = actions.child(
            ActionButton::new(("dot-stop", index))
                .small()
                .danger()
                .label(text(cx, key))
                .on_click(move |_, _, cx| {
                    let Some(workspace) = cx
                        .global::<Surfaces>()
                        .workspace
                        .as_ref()
                        .and_then(WeakEntity::upgrade)
                    else {
                        return;
                    };
                    let workspace = workspace.read(cx);
                    if !destination.current(workspace, cx) {
                        return;
                    }
                    let Some(session) = destination.attached(workspace, cx) else {
                        return;
                    };
                    if session.entity_id() != token.0
                        || session.read(cx).dot_turn() != Some((since, epoch))
                    {
                        return;
                    }
                    let state = cx.global_mut::<Surfaces>();
                    if confirm {
                        if state.armed.take() == Some(token) {
                            session.update(cx, |s, cx| s.stop_dot_turn((since, epoch), cx));
                        }
                    } else {
                        state.armed = Some(token);
                    }
                    cx.refresh_windows();
                }),
        );
    }
    match session {
        Some(session) => quick_controls(actions, quick, &session, index, cx),
        None => actions,
    }
}

pub(super) fn panel(cx: &App) -> impl IntoElement {
    let private = cx.global::<Surfaces>().private;
    let mut list = v_flex().gap_2().p_2();
    let mut count = 0usize;
    if let Some(workspace) = cx
        .global::<Surfaces>()
        .workspace
        .as_ref()
        .and_then(WeakEntity::upgrade)
    {
        let direct = workspace.read(cx).direct_sessions(cx);
        if !direct.is_empty() {
            list = list.child(ui::section_label(text(cx, "dot.direct")));
        }
        for session in direct {
            let view = session.read(cx);
            let name = if private {
                format!("{} {}", text(cx, "dot.session"), count + 1)
            } else {
                view.title()
            };
            let key = if view.needs_you() {
                "dot.waiting"
            } else if view.is_running() || view.is_running_shell() {
                "dot.working"
            } else {
                "dot.idle"
            };
            let mut row = v_flex()
                .gap_1()
                .p_2()
                .bg(ui::surface())
                .rounded_lg()
                .child(div().truncate().child(name))
                .child(div().text_color(ui::muted()).child(text(cx, key)));
            if !private {
                row = row.child(controls(
                    Destination::Direct(session.entity_id(), view.conversation()),
                    count,
                    view.is_running(),
                    cx,
                ));
            }
            list = list.child(row);
            count += 1;
        }
    }
    if let Some(remote) = remote::get(cx) {
        for (i, machine) in remote.machines().iter().enumerate() {
            let fresh = machine.has_current_inventory();
            let heading = if private {
                format!("{} {}", text(cx, "dot.machine"), i + 1)
            } else if machine.saved.is_this_machine() {
                text(cx, "dot.local")
            } else {
                format!("{} · {}", i + 1, machine.saved.name)
            };
            list = list.child(ui::section_label(heading));
            if machine.sessions.is_empty() {
                list = list.child(text(cx, if fresh { "dot.empty" } else { "dot.stale" }));
            }
            for (j, info) in machine.sessions.iter().enumerate() {
                let name = if private || info.title.is_empty() {
                    format!("{} {}", text(cx, "dot.session"), j + 1)
                } else {
                    info.title.clone()
                };
                let mut row = v_flex().gap_2().p_2().bg(ui::surface()).rounded_lg().child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().child(name))
                        .child(
                            div()
                                .text_color(ui::muted())
                                .child(text(cx, status(fresh, info))),
                        ),
                );
                if let Some(at) = target(machine, info, private) {
                    row = row.child(controls(
                        Destination::Relay(at),
                        count,
                        info.activity == Some(Activity::Working) && !info.restored,
                        cx,
                    ));
                }
                list = list.child(row);
                count += 1;
            }
        }
    }
    if !private && count > 0 {
        list = list.child(
            div()
                .text_color(ui::muted())
                .child(text(cx, "dot.guidance")),
        );
    }
    if count == 0 && remote::get(cx).is_none_or(|r| r.machines().is_empty()) {
        list = list.child(text(cx, "dot.unknown"));
    }
    list.id("dot-activity")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
}

use crate::features::session::DotTarget;
use gpui_kit::component::input::{Input, InputState};
use std::rc::Rc;

pub(super) struct Quick {
    id: EntityId,
    target: DotTarget,
    input: Option<Entity<InputState>>,
}

fn resolve(destination: &Destination, cx: &App) -> Option<Entity<SessionView>> {
    let workspace = cx.global::<Surfaces>().workspace.as_ref()?.upgrade()?;
    let workspace = workspace.read(cx);
    if !destination.current(workspace, cx) {
        return None;
    }
    destination.attached(workspace, cx)
}

impl Quick {
    fn valid(&self, session: &Entity<SessionView>, cx: &App) -> bool {
        self.id == session.entity_id() && session.read(cx).dot_matches(&self.target)
    }
    fn apply(self: &Rc<Self>, destination: &Destination, answer: Option<bool>, cx: &mut App) {
        let Some(session) = resolve(destination, cx) else {
            return;
        };
        let state = cx.global::<Surfaces>();
        if !state.quick.as_ref().is_some_and(|q| Rc::ptr_eq(q, self)) || !self.valid(&session, cx) {
            return;
        }
        if let Some(input) = &self.input {
            let value = input.read(cx).value().to_string();
            if !session.update(cx, |s, cx| s.dot_send(&self.target, &value, cx)) {
                return;
            }
        } else if let Some(answer) = answer {
            let _ = state.main.update(cx, |_, window, cx| {
                session.update(cx, |s, cx| s.dot_answer(&self.target, answer, window, cx));
            });
        }
        cx.global_mut::<Surfaces>().quick = None;
        cx.refresh_windows();
    }
}

fn quick_controls(
    actions: Div,
    destination: Destination,
    session: &Entity<SessionView>,
    index: usize,
    cx: &App,
) -> Div {
    let Some(target) = session.read(cx).dot_target() else {
        return actions;
    };
    let id = session.entity_id();
    let Some(active) = cx
        .global::<Surfaces>()
        .quick
        .as_ref()
        .filter(|q| q.valid(session, cx))
    else {
        let key = if target.question.is_some() {
            "dot.reply"
        } else {
            "dot.message"
        };
        let target = Rc::new(target);
        return actions.child(
            ActionButton::new(("dot-quick", index))
                .small()
                .label(text(cx, key))
                .on_click(move |_, window, cx| {
                    let Some(session) = resolve(&destination, cx) else {
                        return;
                    };
                    if session.entity_id() != id || !session.read(cx).dot_matches(&target) {
                        return;
                    }
                    let Some(target) = session.read(cx).dot_target() else {
                        return;
                    };
                    let input = target
                        .question
                        .is_none()
                        .then(|| cx.new(|cx| InputState::new(window, cx)));
                    if let Some(input) = &input {
                        window.focus(&input.read(cx).focus_handle(cx), cx);
                    }
                    let state = cx.global_mut::<Surfaces>();
                    state.armed = None;
                    state.quick = Some(Rc::new(Quick { id, target, input }));
                    cx.refresh_windows();
                }),
        );
    };
    let mut card = v_flex().gap_2().child(actions);
    if let Some(input) = &active.input {
        card = card.child(Input::new(input)).child(text(cx, "dot.plain"));
    }
    let mut buttons = h_flex().gap_1();
    let options: &[(&'static str, Option<bool>)] =
        if let Some((_, title, body)) = &active.target.question {
            card = card
                .child(div().whitespace_normal().child(title.clone()))
                .child(div().whitespace_normal().child(body.clone()));
            &[
                ("session.dialogs.hint_no", Some(false)),
                ("session.dialogs.hint_yes", Some(true)),
            ]
        } else {
            &[("dot.send", None)]
        };
    for &(key, answer) in options {
        let active = active.clone();
        let destination = destination.clone();
        buttons = buttons.child(
            ActionButton::new(key)
                .small()
                .label(text(cx, key))
                .on_click(move |_, _, cx| {
                    let active = active.clone();
                    let destination = destination.clone();
                    cx.defer(move |cx| active.apply(&destination, answer, cx));
                }),
        );
    }
    card.child(
        buttons.child(
            ActionButton::new("dot-dismiss")
                .small()
                .label(text(cx, "session.dialogs.hint_cancel"))
                .on_click(|_, _, cx| {
                    cx.global_mut::<Surfaces>().quick = None;
                    cx.refresh_windows();
                }),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::{Activity, SessionInfo, TestAppContext, remote, target};
    #[gpui::test]
    fn gentle_dot_inventory_is_passive_and_revocable(cx: &mut TestAppContext) {
        use gentle_core::remote_machines::Machine;
        use pi_rpc::remote::{Connection, Stream};
        use std::net::{Ipv4Addr, TcpListener, TcpStream};
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_kit::init(cx);
            remote::load(None, None, false, cx);
            let mut peers = vec![];
            for id in ["one", "two"] {
                let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
                let peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
                let app =
                    Connection::plain(Stream::Tcp(listener.accept().unwrap().0), "here".into())
                        .unwrap();
                peers.push(Connection::plain(Stream::Tcp(peer), "fixture".into()).unwrap());
                let mut machine = Machine::this_machine();
                machine.fingerprint = id.into();
                machine.name = "same".into();
                let mut info = SessionInfo::named("same-id", "private-title");
                info.activity = Some(Activity::Working);
                let mut asleep = SessionInfo::named("sleep", "private-path");
                asleep.hibernated = true;
                remote::serve_machine(machine, app, &serde_json::json!({}), vec![info, asleep], cx);
            }
            let machines = remote::get(cx).unwrap().machines();
            let targets: Vec<_> = machines
                .iter()
                .map(|m| {
                    assert!(target(m, &m.sessions[0], true).is_none());
                    assert!(target(m, &m.sessions[1], false).is_none());
                    target(m, &m.sessions[0], false).unwrap()
                })
                .collect();
            assert_ne!(targets[0].machine, targets[1].machine);
            remote::reconnect("one", None, &serde_json::json!({}), cx);
            let machines = remote::get(cx).unwrap().machines();
            assert!(target(&machines[0], &machines[0].sessions[0], false).is_none());
            assert!(target(&machines[1], &machines[1].sessions[0], false).is_some());
            assert!(peers.iter().all(|peer| peer.incoming().try_recv().is_err()));
        });
    }
}
