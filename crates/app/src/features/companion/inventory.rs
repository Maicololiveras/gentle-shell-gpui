//! A read-only projection of the existing catalog, including the local server.
//! No follow, snapshot, history, process, or network access during rendering.
use super::*;
use crate::features::remote::{self, SessionRef};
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

fn open(at: SessionRef, cx: &mut App) {
    cx.defer(move |cx| {
        let state = cx.global::<Surfaces>();
        let Some(workspace) = state.workspace.clone() else {
            return;
        };
        let _ = state.main.update(cx, |_, window, cx| {
            if !live(&at, cx) {
                return;
            }
            let _ = workspace.update(cx, |workspace, cx| {
                // The ordinary local launcher can start another agent on a
                // stale listing. Always use the existing attach-only route.
                workspace.open_relay_session(at, true, window, cx);
                request(Mode::Both, cx);
            });
        });
    });
}

pub(super) fn panel(cx: &App) -> impl IntoElement {
    let private = cx.global::<Surfaces>().private;
    let mut list = v_flex().gap_2().p_2();
    let mut count = 0usize;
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
                let mut row = h_flex().gap_2().p_2().bg(ui::surface()).rounded_lg().child(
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
                    row = row.child(
                        ActionButton::new(("dot-open", count))
                            .label(text(cx, "dot.open"))
                            .on_click(move |_, _, cx| open(at.clone(), cx)),
                    );
                }
                list = list.child(row);
                count += 1;
            }
        }
    }
    if remote::get(cx).is_none_or(|r| r.machines().is_empty()) {
        list = list.child(text(cx, "dot.unknown"));
    }
    list.id("dot-activity")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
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
