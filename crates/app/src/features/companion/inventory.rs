//! Conversation projection. No list requests, remote subscriptions, follow or launch.
use super::*;
use crate::features::remote::{self, SessionRef};
use crate::features::session::SessionView;
use gpui_kit::component::Selectable as _;
use pi_rpc::remote::relay::SessionInfo;

pub(super) fn activity(key: &'static str, cx: &App) -> Div {
    let color = match key {
        "dot.working" => ui::info(),
        "dot.waiting" | "dot.interrupted" => ui::warning(),
        "dot.failed" => ui::danger(),
        "dot.idle" => ui::success(),
        _ => ui::muted(),
    };
    h_flex().flex_none().child(ui::chip(text(cx, key), color))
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

pub(super) fn remote_live(at: &SessionRef, cx: &App) -> bool {
    remote::get(cx).is_some_and(|remote| {
        remote.machines().iter().any(|m| {
            m.saved.fingerprint == at.machine
                && m.sessions
                    .iter()
                    .any(|s| s.id == at.session && target(m, s, false).is_some() && !s.restored)
        })
    })
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct Identity {
    entity: EntityId,
    conversation: u64,
    remote: Option<(String, String)>,
}
impl Identity {
    pub(crate) fn of(session: &Entity<SessionView>, cx: &App) -> Self {
        let v = session.read(cx);
        Self {
            entity: session.entity_id(),
            conversation: v.conversation(),
            remote: v
                .remote_session()
                .map(|r| (r.machine.clone(), r.session.clone())),
        }
    }
}
pub(super) fn sessions(cx: &App) -> Vec<Entity<SessionView>> {
    cx.try_global::<Surfaces>()
        .and_then(|s| s.workspace.as_ref())
        .and_then(WeakEntity::upgrade)
        .map(|ws| ws.read(cx).dot_sessions())
        .unwrap_or_default()
}
pub(super) fn selected(cx: &App) -> Option<Entity<SessionView>> {
    let id = match &cx.try_global::<Surfaces>()?.scope {
        Scope::Pinned(id) | Scope::Assistant(Some(id)) => id,
        _ => return None,
    };
    sessions(cx)
        .into_iter()
        .find(|s| &Identity::of(s, cx) == id)
}

// A second click shares the pending lookup. Clearing Dot (including a
// privacy transition) drops the task before it can open a conversation.
#[derive(Default)]
struct PendingRecovery(Option<Task<()>>);

impl Global for PendingRecovery {}

/// The orb opens the actual GPUI chat. Global entry must never inherit the
/// project selected behind Dot; pinned entry must never start a replacement.
pub(super) fn open_chat(cx: &mut App) {
    let state = cx.global::<Surfaces>();
    let revision = state.revision;
    let privacy_epoch = state.privacy_epoch;
    cx.defer(move |cx| {
        let Some(state) = cx.try_global::<Surfaces>() else {
            return;
        };
        if state.private
            || state.privacy_epoch != privacy_epoch
            || state.revision != revision
            || state.wanted == Mode::Main
        {
            return;
        }
        let session = match &state.scope {
            Scope::Pinned(_) => selected(cx),
            Scope::Assistant(target) => {
                if cx
                    .try_global::<PendingRecovery>()
                    .is_some_and(|p| p.0.is_some())
                {
                    return;
                }
                let workspace = state.workspace.as_ref().and_then(WeakEntity::upgrade);
                let main = state.main;
                if let Some(ws) = &workspace
                    && let Some(lookup) = ws.read(cx).dot_recovery(cx)
                {
                    let id = ws.entity_id();
                    let target = target.clone();
                    let task = cx.spawn(async move |cx| {
                        let recovery = lookup.await;
                        cx.update(|cx| {
                            if let Some(task) = cx.global_mut::<PendingRecovery>().0.take() {
                                task.detach();
                            }
                            let Some(state) = cx.try_global::<Surfaces>() else {
                                return;
                            };
                            if state.private
                                || state.privacy_epoch != privacy_epoch
                                || state.revision != revision
                                || state.wanted == Mode::Main
                                || !matches!(&state.scope, Scope::Assistant(now) if *now == target)
                            {
                                return;
                            }
                            let Some(ws) = state
                                .workspace
                                .as_ref()
                                .and_then(WeakEntity::upgrade)
                                .filter(|ws| ws.entity_id() == id)
                            else {
                                return;
                            };
                            let session = recovery.and_then(|recovery| {
                                main.update(cx, |_, window, cx| {
                                    ws.update(cx, |ws, cx| {
                                        ws.open_dot_assistant(Some(recovery), window, cx)
                                    })
                                })
                                .ok()
                                .flatten()
                            });
                            show_chat(session, cx);
                        });
                    });
                    cx.default_global::<PendingRecovery>().0 = Some(task);
                    return;
                }
                workspace.and_then(|ws| {
                    main.update(cx, |_, window, cx| {
                        ws.update(cx, |ws, cx| ws.open_dot_assistant(None, window, cx))
                    })
                    .ok()
                    .flatten()
                })
            }
            Scope::Off => return,
        };
        show_chat(session, cx);
    });
}

fn show_chat(session: Option<Entity<SessionView>>, cx: &mut App) {
    if let Some(session) = session {
        if matches!(cx.global::<Surfaces>().scope, Scope::Assistant(_)) {
            let id = Identity::of(&session, cx);
            if !selected(cx).is_some_and(|old| Identity::of(&old, cx) == id) {
                park(cx);
                let state = cx.global_mut::<Surfaces>();
                state.scope = Scope::Assistant(Some(id));
                state.armed = None;
                state.task = None;
            }
        }
        chat_window::open(session, cx);
    } else {
        cx.global_mut::<Surfaces>().failed = true;
        cx.refresh_windows();
    }
}

/// Coalesced state cue only. Never put titles, previews or tool data on the orb.
pub(super) fn signal(cx: &App) -> &'static str {
    let Some(s) = selected(cx) else {
        return "dot.unknown";
    };
    let view = s.read(cx);
    if !view.backend_up() || view.remote_session().is_some_and(|r| !remote_live(r, cx)) {
        "dot.stale"
    } else if view.needs_you() {
        "dot.waiting"
    } else if view.is_running() || view.is_running_shell() {
        "dot.working"
    } else if view.dot_error() {
        "dot.failed"
    } else if view.dot_queued() {
        "dot.queued"
    } else {
        "dot.idle"
    }
}

pub(super) struct Draft {
    value: String,
    file: Option<DotAttachment>,
    target: Rc<DotTarget>,
}
pub(super) fn park(cx: &mut App) {
    let state = cx.global_mut::<Surfaces>();
    state.armed = None;
    state.task = None;
    if let Some(q) = state.quick.clone()
        && let Some(session) = q.session.upgrade()
        && q.valid(&session, cx)
    {
        let id = Identity::of(&session, cx);
        let value = q.input.read(cx).value().to_string();
        let file = q.attachment.borrow_mut().take();
        if !value.is_empty() || file.is_some() {
            cx.global_mut::<Surfaces>().drafts.insert(
                id,
                Draft {
                    value,
                    file,
                    target: q.target.clone(),
                },
            );
        }
    }
    clear(cx);
}
pub(super) fn resume(window: &mut Window, cx: &mut App) {
    let state = cx.global::<Surfaces>();
    if state.private || state.quick.is_some() {
        return;
    }
    let Some(session) = selected(cx) else {
        return;
    };
    let id = Identity::of(&session, cx);
    if !session.read(cx).backend_up()
        || session
            .read(cx)
            .remote_session()
            .is_some_and(|at| !remote_live(at, cx))
    {
        return;
    }
    let at = Destination(id.entity, id.conversation);
    let Some(target) = session.read(cx).dot_draft_target() else {
        return;
    };
    let draft = cx.global_mut::<Surfaces>().drafts.remove(&id);
    let q = Quick::new(&session, target, at, window, cx);
    if let Some(draft) = draft.filter(|d| session.read(cx).dot_draft_matches(&d.target)) {
        q.input
            .update(cx, |i, cx| i.set_value(draft.value, window, cx));
        *q.attachment.borrow_mut() = draft.file;
    }
    cx.global_mut::<Surfaces>().quick = Some(q);
}

#[derive(Clone)]
struct Destination(EntityId, u64);
impl Destination {
    fn open(&self, files: bool, cx: &mut App) {
        let at = self.clone();
        cx.defer(move |cx| {
            let Some(session) = resolve(&at, cx) else {
                return;
            };
            let state = cx.global::<Surfaces>();
            let Some(workspace) = state.workspace.clone() else {
                return;
            };
            let _ = state.main.update(cx, |_, window, cx| {
                window.activate_window();
                let _ =
                    workspace.update(cx, |workspace, cx| workspace.dot_composer(at.0, window, cx));
                if files && resolve(&at, cx).is_some() {
                    session.update(cx, |s, cx| s.dot_files(window, cx));
                }
                request(Mode::Main, cx);
            });
        });
    }
}

fn controls(destination: Destination, session: &Entity<SessionView>, cx: &App) -> Div {
    let index = 0usize;
    let view = session.read(cx);
    let mut actions = h_flex().flex_wrap().gap_1();
    if view.dot_target().is_some_and(|t| t.question.is_none()) {
        let files = destination.clone();
        let local = view.remote_session().is_none();
        let expected = view.dot_target().unwrap();
        actions = actions.child(
            ActionButton::new("dot-files")
                .ghost()
                .small()
                .icon(gpui_kit::assets::IconName::Paperclip)
                .tooltip(text(cx, if local { "dot.attach" } else { "dot.files" }))
                .on_click(move |_, window, cx| {
                    if !local {
                        files.open(true, cx);
                        return;
                    }
                    if let Some(q) = Quick::begin(&files, &expected, window, cx) {
                        q.pick(files.clone(), cx);
                    }
                }),
        );
        if view.dot_voice() {
            let voice = destination.clone();
            let local_mic = view.compact_mic();
            let expected = view.dot_target().unwrap();
            actions = actions.child(
                ActionButton::new("dot-voice")
                    .ghost()
                    .small()
                    .icon(gpui_kit::assets::IconName::Mic)
                    .tooltip(text(
                        cx,
                        if local_mic {
                            "dot.dictate"
                        } else {
                            "dot.voice"
                        },
                    ))
                    .on_click(move |_, window, cx| {
                        if !local_mic {
                            voice.open(false, cx);
                            return;
                        }
                        if let Some(q) = Quick::begin(&voice, &expected, window, cx)
                            && !q.busy.get()
                            && let Some(session) = q.current(&voice, cx)
                        {
                            session.update(cx, |s, cx| s.start_dictation(q.mic.clone(), cx));
                            cx.refresh_windows();
                        }
                    }),
            );
        }
    }
    let quick = destination.clone();
    let turn = view.dot_turn();
    if let Some((since, epoch)) = turn {
        let token = (session.entity_id(), since, epoch);
        let confirm = cx.global::<Surfaces>().armed == Some(token);
        let key = if confirm { "dot.confirm" } else { "dot.stop" };
        actions = actions.child(
            ActionButton::new(("dot-stop", index))
                .small()
                .danger()
                .label(text(cx, key))
                .on_click(move |_, _, cx| {
                    let Some(session) = resolve(&destination, cx) else {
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
    let controls = quick_controls(actions, quick, session, cx);
    if !view.dot_screen_running() {
        return controls;
    }
    // Tool execution is not a grant. Only the ordinary turn control above
    // may request cancellation, including while a screen call is in flight.
    let message = if turn.is_some() {
        "dot.screenActive"
    } else {
        "dot.screenNoStop"
    };
    v_flex()
        .min_w_0()
        .gap_1()
        .child(div().text_color(ui::warning()).child(text(cx, message)))
        .child(controls)
}

#[derive(PartialEq, Eq)]
pub(super) struct Confirmation(Identity, crate::features::session::DotTask);

fn overview(cx: &App) -> (Div, Option<Div>) {
    let mut recipient = None;
    let state = cx.global::<Surfaces>();
    let mut rows = v_flex().gap_1();
    let Scope::Assistant(current) = &state.scope else {
        return (rows.child(ui::section_label(text(cx, "dot.fixed"))), None);
    };
    rows = rows.child(ui::section_label(text(cx, "dot.assistant")));
    let all = sessions(cx);
    for (i, s) in all.iter().enumerate() {
        let id = Identity::of(s, cx);
        let view = s.read(cx);
        let live = view.backend_up() && view.remote_session().is_none_or(|r| remote_live(r, cx));
        let status = if !live {
            "dot.stale"
        } else if view.needs_you() {
            "dot.waiting"
        } else if view.is_running() || view.is_running_shell() {
            "dot.working"
        } else if view.dot_error() {
            "dot.failed"
        } else if view.dot_queued() {
            "dot.queued"
        } else {
            "dot.idle"
        };
        let title = if state.private {
            format!("{} {}", text(cx, "dot.session"), i + 1)
        } else {
            let machine = view
                .remote_session()
                .map(|r| r.machine_name.clone())
                .unwrap_or_else(|| text(cx, "dot.local").to_string());
            format!("{} · {}", machine, view.title())
        };
        let selected = current.as_ref() == Some(&id);
        let button = if selected {
            ActionButton::new("dot-recipient")
        } else {
            ActionButton::new(("dot-select", i))
        }
        .ghost()
        .w_full()
        .text_color(ui::fg())
        .label(title)
        .selected(selected)
        .disabled(!live || state.private);
        let pick = id.clone();
        let button=button.on_click(move|_,_,cx|{
            let state=cx.global::<Surfaces>();
            if state.private || !matches!(&state.scope,Scope::Assistant(existing) if existing.as_ref()!=Some(&pick)){return;}
            if !sessions(cx).iter().any(|s|Identity::of(s,cx)==pick && s.read(cx).backend_up() && s.read(cx).remote_session().is_none_or(|r|remote_live(r,cx))){return;}
            park(cx);
            cx.global_mut::<Surfaces>().scope=Scope::Assistant(Some(pick.clone()));
            cx.refresh_windows();
        });
        let row = h_flex()
            .min_w_0()
            .gap_2()
            .child(div().flex_1().min_w_0().child(button))
            .child(activity(status, cx));
        if selected {
            recipient = Some(row);
        } else {
            rows = rows.child(row);
        }
    }
    if let Some(r) = remote::get(cx) {
        for m in r.machines() {
            let name = if state.private {
                text(cx, "dot.machine").to_string()
            } else {
                m.saved.name.clone()
            };
            if !m.has_current_inventory() {
                rows = rows.child(
                    h_flex()
                        .gap_1()
                        .child(name)
                        .child(activity("dot.stale", cx)),
                );
                continue;
            }
            for info in m.sessions.iter().filter(|i| !i.closed) {
                if all.iter().any(|s| {
                    s.read(cx)
                        .remote_session()
                        .is_some_and(|r| r.machine == m.saved.fingerprint && r.session == info.id)
                }) {
                    continue;
                }
                let label = if state.private {
                    text(cx, "dot.session").to_string()
                } else {
                    info.title.clone()
                };
                let key = if info.restored || info.hibernated {
                    "dot.interrupted"
                } else {
                    match info.activity.map(|a| a.as_str()) {
                        Some("working") => "dot.working",
                        Some("idle") => "dot.idle",
                        Some("waiting") => "dot.waiting",
                        Some("error") => "dot.failed",
                        _ => "dot.unknown",
                    }
                };
                rows = rows.child(
                    h_flex()
                        .gap_1()
                        .child(div().flex_1().truncate().child(format!("{name} · {label}")))
                        .child(activity(key, cx)),
                );
            }
        }
    }
    (rows, recipient)
}

fn work(session: &Entity<SessionView>, private: bool, cx: &App) -> Div {
    let mut rows = v_flex().gap_1();
    for (i, task) in session.read(cx).dot_tasks().into_iter().enumerate() {
        let kind = text(
            cx,
            if task.started.is_some() {
                "dot.job"
            } else {
                "dot.helper"
            },
        );
        let label = if private {
            format!("{kind} {}", i + 1)
        } else {
            format!("{kind} {} · {}", task.id, task.label)
        };
        let status = match task.status.as_str() {
            "running" => "dot.working",
            "completed" | "done" | "finished" => "dot.done",
            "failed" | "error" => "dot.failed",
            "cancelled" | "stopped" => "dot.interrupted",
            _ => "dot.unknown",
        };
        let mut row = h_flex()
            .gap_1()
            .child(div().flex_1().truncate().child(label))
            .child(activity(status, cx));
        if task.cancellable && !private {
            let id = Identity::of(session, cx);
            let confirm =
                cx.global::<Surfaces>().task == Some(Confirmation(id.clone(), task.clone()));
            row = row.child(
                ActionButton::new(("dot-task", i))
                    .small()
                    .danger()
                    .label(text(
                        cx,
                        if confirm {
                            "dot.confirm"
                        } else {
                            "dot.stopTask"
                        },
                    ))
                    .on_click(move |_, _, cx| {
                        let Some(s) = resolve(&Destination(id.entity, id.conversation), cx) else {
                            return;
                        };
                        if Identity::of(&s, cx) != id || !s.read(cx).dot_tasks().contains(&task) {
                            return;
                        }
                        let token = Confirmation(id.clone(), task.clone());
                        let state = cx.global_mut::<Surfaces>();
                        if confirm && state.task.take() == Some(token) {
                            s.update(cx, |v, cx| v.dot_cancel_task(&task, cx));
                        } else if !confirm {
                            state.task = Some(Confirmation(id.clone(), task.clone()));
                        }
                        cx.refresh_windows();
                    }),
            );
        }
        rows = rows.child(row);
    }
    rows
}
pub(super) fn panel(cx: &App) -> impl IntoElement {
    use ui::ScrollArea as _;
    let mut footer = None;
    let (rows, mut recipient) = overview(cx);
    let mut list = v_flex().gap_2();
    if !cx.global::<Surfaces>().private {
        let team = v_flex()
            .id("dot-roster-assistant")
            .role(Role::Group)
            .aria_label(text(cx, "dot.roster_title"))
            .gap_1()
            .child(ui::section_label(text(cx, "dot.roster_title")))
            .child(text(cx, "dot.title"))
            .children(
                crate::features::bots::dot_roster_names(cx)
                    .into_iter()
                    .map(|name| div().min_w_0().truncate().child(name)),
            );
        list = list.child(team.test_support());
    }
    list = list.child(rows);
    if let Some(session) = selected(cx) {
        let view = session.read(cx);
        let private = cx.global::<Surfaces>().private;
        let destination = Destination(session.entity_id(), view.conversation());
        let available =
            view.backend_up() && view.remote_session().is_none_or(|at| remote_live(at, cx));
        if matches!(cx.global::<Surfaces>().scope, Scope::Pinned(_)) {
            let title = if private {
                text(cx, "dot.session")
            } else {
                view.title()
            };
            recipient = Some(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().min_w_0().truncate().child(title))
                    .child(activity(signal(cx), cx)),
            );
        }
        if available {
            list = list.child(work(&session, private, cx));
        }
        if !private && available {
            if view.dot_error() {
                list = list.child(text(cx, "dot.guidance"));
            } else if view.dot_chat().is_some() {
                for (user, body) in view.dot_messages() {
                    list = list.child(
                        v_flex()
                            .gap_1()
                            .rounded_lg()
                            .p_2()
                            .bg(if user {
                                ui::accent().opacity(0.12)
                            } else {
                                ui::surface()
                            })
                            .child(ui::section_label(text(
                                cx,
                                if user { "dot.you" } else { "dot.agent" },
                            )))
                            .child(div().whitespace_normal().child(body)),
                    );
                }
            }
            footer = Some(controls(destination, &session, cx).flex_none());
        }
    } else {
        let state = cx.global::<Surfaces>();
        let hint = match (&state.scope, state.private) {
            (_, true) => "dot.presentation_hint",
            (Scope::Assistant(None), false) => "dot.choose_session",
            _ => "dot.unknown",
        };
        list = list.child(
            div()
                .text_sm()
                .text_color(ui::muted())
                .child(text(cx, hint)),
        );
    }
    v_flex()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .gap_2()
        .child(
            div()
                .id("dot-inventory")
                .flex_1()
                .min_h_0()
                .scroll_y()
                .child(list),
        )
        .children(recipient.map(|row| row.flex_none()))
        .children(footer)
}

use crate::features::session::{DotAttachment, DotDictation, DotTarget};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub(super) struct Quick {
    session: WeakEntity<SessionView>,
    mic: Rc<DotDictation>,
    id: EntityId,
    target: Rc<DotTarget>,
    input: Entity<TextareaState>,
    review: RefCell<Option<Rc<DotTarget>>>,
    attachment: RefCell<Option<DotAttachment>>,
    busy: Cell<bool>,
    failed: Cell<bool>,
}

fn resolve(destination: &Destination, cx: &App) -> Option<Entity<SessionView>> {
    if cx.global::<Surfaces>().private {
        return None;
    }
    let session = selected(cx)?;
    let view = session.read(cx);
    (session.entity_id() == destination.0
        && view.conversation() == destination.1
        && view.backend_up()
        && view.remote_session().is_none_or(|at| remote_live(at, cx)))
    .then_some(session)
}

pub(super) fn clear(cx: &mut App) {
    cx.default_global::<PendingRecovery>().0 = None;
    if let Some(q) = cx.global_mut::<Surfaces>().quick.take() {
        let _ = q
            .session
            .update(cx, |s, cx| s.finish_dictation(&q.mic, true, cx));
    }
}

pub(super) fn reconcile_draft(window: Option<&mut Window>, cx: &mut App) {
    let Some(q) = cx.try_global::<Surfaces>().and_then(|s| s.quick.clone()) else {
        return;
    };
    let Some(session) = selected(cx) else {
        clear(cx);
        return;
    };
    let at = Destination(session.entity_id(), session.read(cx).conversation());
    if q.current(&at, cx).is_none() {
        clear(cx);
        return;
    }
    if q.review
        .borrow()
        .as_ref()
        .is_some_and(|t| !session.read(cx).dot_matches(t))
    {
        q.review.borrow_mut().take();
    }
    if let Some(window) = window
        && let Some(words) = q.mic.take()
    {
        let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
        if !words.is_empty() {
            q.input.update(cx, |i, cx| {
                let value = i.value();
                let separator = if value.is_empty() || value.ends_with(char::is_whitespace) {
                    ""
                } else {
                    " "
                };
                i.set_value(format!("{value}{separator}{words}"), window, cx);
            });
        }
    }
}

impl Quick {
    fn new(
        session: &Entity<SessionView>,
        target: DotTarget,
        at: Destination,
        window: &mut Window,
        cx: &mut App,
    ) -> Rc<Self> {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 3)
                .placeholder(text(cx, "dot.message"))
                .submit_on_enter(true)
        });
        let q = Rc::new(Self {
            session: session.downgrade(),
            mic: Rc::default(),
            id: session.entity_id(),
            target: Rc::new(target),
            input,
            review: RefCell::default(),
            attachment: RefCell::default(),
            busy: Cell::default(),
            failed: Cell::default(),
        });
        let weak = Rc::downgrade(&q);
        cx.subscribe(&q.input, move |_, event: &InputEvent, cx| {
            let Some(q) = weak.upgrade() else {
                return;
            };
            match event {
                InputEvent::PressEnter { shift: false, .. } => q.apply(&at, cx),
                InputEvent::Change => {
                    q.failed.set(false);
                    cx.refresh_windows();
                }
                _ => {}
            }
        })
        .detach();
        q
    }

    fn begin(
        at: &Destination,
        expected: &DotTarget,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Rc<Self>> {
        let q = cx.global::<Surfaces>().quick.clone()?;
        let session = q.current(at, cx)?;
        if !session.read(cx).dot_matches(expected) {
            return None;
        }
        window.focus(&q.input.read(cx).focus_handle(cx), cx);
        Some(q)
    }

    fn current(self: &Rc<Self>, at: &Destination, cx: &App) -> Option<Entity<SessionView>> {
        let session = resolve(at, cx)?;
        (cx.global::<Surfaces>()
            .quick
            .as_ref()
            .is_some_and(|q| Rc::ptr_eq(q, self))
            && self.valid(&session, cx))
        .then_some(session)
    }

    fn pick(self: Rc<Self>, at: Destination, cx: &mut App) {
        let Some(load) = self.current(&at, cx).and_then(|s| s.read(cx).dot_loader()) else {
            return;
        };
        if self.busy.replace(true) {
            return;
        }
        self.failed.set(false);
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(text(cx, "dot.attach").into()),
        });
        cx.refresh_windows();
        cx.spawn(async move |cx| {
            let paths = paths.await;
            let selected = match paths {
                Ok(Ok(Some(mut paths)))
                    if paths.len() == 1 && cx.update(|cx| self.current(&at, cx).is_some()) =>
                {
                    Some(
                        cx.background_executor()
                            .spawn(async move { load(paths.remove(0)) })
                            .await,
                    )
                }
                Ok(Ok(None)) => None,
                _ => Some(None),
            };
            cx.update(|cx| {
                self.busy.set(false);
                if self.current(&at, cx).is_none() {
                    return;
                }
                match selected {
                    Some(Some(file)) => *self.attachment.borrow_mut() = Some(file),
                    Some(None) => self.failed.set(true),
                    None => {}
                }
                cx.refresh_windows();
            });
        })
        .detach();
    }

    fn send(self: &Rc<Self>, at: &Destination, value: &str, cx: &mut App) {
        let Some(session) = self.current(at, cx) else {
            return;
        };
        if self.input.read(cx).value().as_str() == value
            && session.update(cx, |s, cx| {
                s.dot_send(&self.target, value, self.attachment.borrow().as_ref(), cx)
            })
        {
            cx.global_mut::<Surfaces>().quick = None;
        } else {
            self.failed.set(true);
        }
        cx.refresh_windows();
    }

    fn valid(&self, session: &Entity<SessionView>, cx: &App) -> bool {
        self.id == session.entity_id() && session.read(cx).dot_draft_matches(&self.target)
    }
    fn apply(self: &Rc<Self>, destination: &Destination, cx: &mut App) {
        let Some(session) = self.current(destination, cx) else {
            return;
        };
        if self.busy.get()
            || !session.read(cx).dot_matches(&self.target)
            || session.read(cx).dictating(&self.mic)
        {
            return;
        }
        let value = self.input.read(cx).value().to_string();
        let check = self
            .attachment
            .borrow()
            .as_ref()
            .and_then(DotAttachment::check);
        if let Some(check) = check {
            self.busy.set(true);
            cx.refresh_windows();
            let q = self.clone();
            let at = destination.clone();
            cx.spawn(async move |cx| {
                let ok = cx.background_executor().spawn(async move { check() }).await;
                cx.update(|cx| {
                    q.busy.set(false);
                    if ok {
                        q.send(&at, &value, cx);
                    } else {
                        q.failed.set(true);
                        cx.refresh_windows();
                    }
                });
            })
            .detach();
        } else {
            self.send(destination, &value, cx);
        }
    }
}

fn quick_controls(
    actions: Div,
    destination: Destination,
    session: &Entity<SessionView>,
    cx: &App,
) -> Div {
    let Some(active) = cx
        .global::<Surfaces>()
        .quick
        .as_ref()
        .filter(|q| q.valid(session, cx))
    else {
        return actions;
    };
    let mut actions = actions;
    let view = session.read(cx);
    let ready = view.dot_matches(&active.target) && !view.dictating(&active.mic);
    let mut card = v_flex().gap_1().min_w_0();
    if let Some(target) = view.dot_target().filter(|t| t.question.is_some()) {
        card = card.child(active.review_controls(&destination, target, cx));
    }
    card = card.child(Textarea::new(&active.input));
    if active.busy.get() {
        card = card.child(text(cx, "dot.checking"));
    } else if let Some(file) = active.attachment.borrow().as_ref() {
        let q = active.clone();
        card = card.child(
            h_flex()
                .gap_1()
                .child(div().flex_1().truncate().child(file.name.clone()))
                .child(
                    ActionButton::new("dot-remove")
                        .small()
                        .label(text(cx, "dot.remove"))
                        .on_click(move |_, _, cx| {
                            if !q.busy.get() {
                                q.attachment.borrow_mut().take();
                                q.failed.set(false);
                                cx.refresh_windows();
                            }
                        }),
                ),
        );
    }

    if session.read(cx).dictating(&active.mic) {
        let mut row = h_flex().gap_1().flex_wrap();
        let recording = session.read(cx).dot_recording();
        row = row.child(ui::chip(
            text(
                cx,
                if recording {
                    "dot.recording"
                } else {
                    "dot.processing"
                },
            ),
            ui::warning(),
        ));
        for (discard, key) in [
            (false, "dot.transcribe"),
            (true, "session.dialogs.hint_cancel"),
        ] {
            if !discard && !recording {
                continue;
            }
            let q = active.clone();
            let at = destination.clone();
            row = row.child(
                ActionButton::new(key)
                    .small()
                    .label(text(cx, key))
                    .on_click(move |_, _, cx| {
                        if let Some(session) = q.current(&at, cx) {
                            session.update(cx, |s, cx| s.finish_dictation(&q.mic, discard, cx));
                        }
                    }),
            );
        }
        card = card.child(row);
    }
    let value = active.input.read(cx).value();
    let invalid = !SessionView::dot_plain_text(&value);
    if active.failed.get() || invalid {
        card = card.child(text(cx, "dot.invalidMessage"));
    } else if !ready {
        let status = signal(cx);
        let key = if status == "dot.idle" {
            "dot.waiting"
        } else {
            status
        };
        actions = actions.child(activity(key, cx));
    }
    let disabled = !ready
        || active.busy.get()
        || invalid
        || (value.trim().is_empty() && active.attachment.borrow().is_none());
    let q = active.clone();
    let send = ActionButton::new("dot.send")
        .small()
        .primary()
        .icon(gpui_kit::assets::IconName::Send)
        .disabled(disabled)
        .label(text(cx, "dot.send"))
        .on_click(move |_, _, cx| q.apply(&destination, cx));
    card.child(actions.child(div().flex_1()).child(send))
}

impl Quick {
    fn review_controls(self: &Rc<Self>, at: &Destination, target: DotTarget, cx: &App) -> Div {
        use ui::ScrollArea as _;
        let Some(current) = self.review.borrow().clone() else {
            let q = self.clone();
            let at = at.clone();
            let target = Rc::new(target);
            return h_flex().child(
                ActionButton::new("dot-review")
                    .small()
                    .label(text(cx, "dot.reply"))
                    .on_click(move |_, _, cx| {
                        if q.current(&at, cx)
                            .is_some_and(|s| s.read(cx).dot_matches(&target))
                        {
                            *q.review.borrow_mut() = Some(target.clone());
                            cx.refresh_windows();
                        }
                    }),
            );
        };
        let (_, title, body) = current.question.as_ref().unwrap();
        let mut buttons = h_flex().gap_1().flex_wrap();
        for (key, answer) in [
            ("session.dialogs.hint_no", Some(false)),
            ("session.dialogs.hint_yes", Some(true)),
            ("session.dialogs.hint_cancel", None),
        ] {
            let q = self.clone();
            let at = at.clone();
            let expected = current.clone();
            buttons = buttons.child(
                ActionButton::new(key)
                    .small()
                    .label(text(cx, key))
                    .on_click(move |_, _, cx| {
                        let q = q.clone();
                        let at = at.clone();
                        let expected = expected.clone();
                        cx.defer(move |cx| {
                            let Some(session) = q.current(&at, cx) else {
                                return;
                            };
                            if !q
                                .review
                                .borrow()
                                .as_ref()
                                .is_some_and(|t| Rc::ptr_eq(t, &expected))
                            {
                                return;
                            }
                            q.review.borrow_mut().take();
                            if let Some(answer) = answer {
                                let _ = cx.global::<Surfaces>().main.update(cx, |_, window, cx| {
                                    session.update(cx, |s, cx| {
                                        s.dot_answer(&expected, answer, window, cx)
                                    });
                                });
                            }
                            cx.refresh_windows();
                        });
                    }),
            );
        }
        v_flex()
            .gap_1()
            .child(
                div().id("dot-question").max_h(rems(4.)).scroll_y().child(
                    v_flex()
                        .child(div().whitespace_normal().child(title.clone()))
                        .child(div().whitespace_normal().child(body.clone())),
                ),
            )
            .child(buttons)
    }
}

#[cfg(test)]
mod tests {
    use super::{SessionInfo, TestAppContext, remote, target};
    use pi_rpc::remote::relay::Activity;
    #[gpui::test]
    fn privacy_revokes_pending_recovery_even_after_leaving_presentation(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let main = cx.add_window(|_, _| gpui_kit::Empty);
        let opened = std::rc::Rc::new(std::cell::Cell::new(false));
        cx.update(|cx| {
            super::super::install(main.into(), None, cx);
            super::super::presentation(false, cx);
            let result = opened.clone();
            let pending = cx.spawn(async move |_| result.set(true));
            cx.default_global::<super::PendingRecovery>().0 = Some(pending);
            super::super::presentation(true, cx);
            super::super::presentation(false, cx);
        });
        cx.run_until_parked();
        assert!(!opened.get());
    }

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
