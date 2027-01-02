//! A second home for the selected pane, not a second agent or composer.
use super::{Identity, Surfaces, inventory};
use crate::features::{
    remote::Remote,
    session::{DotChat, SessionView},
};
use crate::shared::{backdrop::Shell, language::text, panel_borders, themes, ui};
#[cfg(windows)]
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::cell::OnceCell;
use std::rc::Rc;

#[cfg(any(windows, test))]
mod speech;

pub(super) struct Target {
    identity: Identity,
    binding: OnceCell<DotChat>,
    privacy_epoch: u64,
}

impl Target {
    pub(super) fn capture(session: &Entity<SessionView>, cx: &App) -> Option<Rc<Self>> {
        let state = cx.try_global::<Surfaces>()?;
        let view = session.read(cx);
        if view
            .remote_session()
            .is_some_and(|at| !inventory::remote_live(at, cx))
        {
            return None;
        }
        let binding = match view.dot_chat() {
            Some(chat) => OnceCell::from(chat),
            None if !view.is_remote() && !view.backend_up() => OnceCell::new(),
            None => return None,
        };
        Some(Rc::new(Self {
            identity: Identity::of(session, cx),
            binding,
            privacy_epoch: state.privacy_epoch,
        }))
    }
}

fn selected(target: &Target, cx: &App) -> Option<Entity<SessionView>> {
    let state = cx.try_global::<Surfaces>()?;
    // Opening the full chat does not lift restrictions on Dot actions or memory.
    if state.privacy_epoch != target.privacy_epoch {
        return None;
    }
    let session = inventory::selected(cx)?;
    let view = session.read(cx);
    (Identity::of(&session, cx) == target.identity
        && view
            .remote_session()
            .is_none_or(|at| inventory::remote_live(at, cx)))
    .then_some(session)
}

fn current(target: &Target, cx: &App) -> Option<Entity<SessionView>> {
    let binding = target.binding.get()?;
    selected(target, cx).filter(|session| session.read(cx).matches_chat(binding))
}

// Local history can open before startup. It is not a live Dot surface until
// the first attachment binds, and a replacement can never inherit that grant.
fn openable(target: &Target, cx: &App) -> Option<Entity<SessionView>> {
    let session = selected(target, cx)?;
    let view = session.read(cx);
    if target.binding.get().is_none()
        && let Some(binding) = view.dot_chat()
    {
        let _ = target.binding.set(binding);
    }
    match target.binding.get() {
        Some(binding) if view.matches_chat(binding) => Some(session),
        // The link comes up before its first attachment: keep showing the tab
        // meanwhile. `current` still refuses it as a live surface until bound.
        None if !view.is_remote() => Some(session),
        _ => None,
    }
}

/// The conversation in the open chat window, while everything it was opened
/// for still holds, and that window.
pub(super) fn live(cx: &App) -> Option<(Entity<SessionView>, AnyWindowHandle)> {
    let session = current(cx.try_global::<Surfaces>()?.chat.as_ref()?, cx)?;
    let window = session.read(cx).detached_window()?;
    cx.windows()
        .iter()
        .any(|open| open.window_id() == window.window_id())
        .then_some((session, window))
}

/// What Dot's chat shows, as far as the app can tell for certain.
pub(super) enum Surface {
    Closed,
    Shows(Entity<SessionView>),
    /// Opening, being replaced, reattaching, or revoked and still closing.
    Unsure,
}

pub(super) fn surface(cx: &App) -> Surface {
    let Some(state) = cx.try_global::<Surfaces>() else {
        return Surface::Unsure;
    };
    if state.opening_chat {
        return Surface::Unsure;
    }
    let shown = cx.windows();
    let mut open = state
        .chat_windows
        .iter()
        .filter(|chat| shown.iter().any(|w| w.window_id() == chat.window_id()));
    match (open.next(), open.next()) {
        (None, _) => Surface::Closed,
        (Some(chat), None) => match live(cx) {
            Some((session, window)) if window.window_id() == chat.window_id() => {
                Surface::Shows(session)
            }
            _ => Surface::Unsure,
        },
        _ => Surface::Unsure,
    }
}

pub(crate) fn open(session: Entity<SessionView>, cx: &mut App) {
    if let Some(target) = Target::capture(&session, cx) {
        open_target(target, cx);
    }
}

pub(super) fn open_target(target: Rc<Target>, cx: &mut App) {
    let Some(session) = openable(&target, cx) else {
        return;
    };
    if let Some(chat) = session.read(cx).detached_window() {
        cx.defer(move |cx| {
            if openable(&target, cx).is_some() {
                let _ = chat.update(cx, |_, window, _| {
                    #[cfg(windows)]
                    super::native::docking::reveal_chat(window);
                    window.activate_window();
                });
            }
        });
        return;
    }
    if cx.global::<Surfaces>().opening_chat {
        return;
    }
    cx.global_mut::<Surfaces>().opening_chat = true;
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, size(px(400.), px(700.)), cx)),
        window_background: themes::window_background(),
        window_min_size: Some(super::expanded_size()),
        app_id: Some("dev.gentle-shell.gpui".into()),
        #[cfg(target_os = "linux")]
        icon: crate::platform::icons::window_icon(),
        ..Default::default()
    };
    let opening = gpui_kit::open_window(options, cx, move |window, cx| {
        window.set_window_title(&text(cx, "dot.title"));
        let open = cx.windows();
        let chats = &mut cx.global_mut::<Surfaces>().chat_windows;
        chats.retain(|chat| open.iter().any(|w| w.window_id() == chat.window_id()));
        chats.push(window.window_handle());
        // The selection or its transport may have changed while opening.
        if openable(&target, cx).is_some() && session.read(cx).detached_window().is_none() {
            session.update(cx, |view, cx| view.detach_chat(window, cx));
            cx.global_mut::<Surfaces>().chat = Some(target.clone());
        }
        let chat = cx.new(|cx: &mut Context<Chat>| {
            if let Some(workspace) = cx
                .global::<Surfaces>()
                .workspace
                .as_ref()
                .and_then(WeakEntity::upgrade)
            {
                cx.observe(&workspace, |chat, _, cx| chat.refresh(cx))
                    .detach();
            }
            cx.observe_global::<Surfaces>(Chat::refresh).detach();
            cx.observe_global::<Remote>(Chat::refresh).detach();
            cx.observe(&session, |chat, _, cx| chat.refresh(cx))
                .detach();
            Chat {
                #[cfg(windows)]
                playback: None,
                #[cfg(windows)]
                speech_failed: false,
                target,
                dialog: session.read(cx).needs_you(),
                session: session.clone(),
            }
        });
        let shown = session.clone();
        cx.new(|_| {
            Shell::new(
                chat,
                move |cx| shown.read(cx).scene_app(),
                move |cx| session.read(cx).scene_working(),
            )
        })
    });
    cx.spawn(async move |cx| {
        let failed = opening.await.is_err();
        cx.update(|cx| {
            let state = cx.global_mut::<Surfaces>();
            state.opening_chat = false;
            if failed {
                state.failed = true;
                cx.refresh_windows();
            }
        });
    })
    .detach();
}

struct Chat {
    target: Rc<Target>,
    session: Entity<SessionView>,
    dialog: bool,
    // Dropping this task on stop or window release kills its owned player.
    #[cfg(windows)]
    playback: Option<(crate::features::session::DotTarget, Task<()>)>,
    #[cfg(windows)]
    speech_failed: bool,
}

impl Chat {
    fn refresh(&mut self, cx: &mut Context<Self>) {
        #[cfg(windows)]
        if let Some((target, _)) = &self.playback
            && (current(&self.target, cx).is_none()
                || self.session.read(cx).detached_window().is_none()
                || !self.session.read(cx).dot_draft_matches(target))
        {
            self.playback = None;
        }
        cx.notify();
    }

    #[cfg(windows)]
    fn speech_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if key.key != "u"
            || !key.modifiers.control
            || !key.modifiers.shift
            || key.modifiers.alt
            || key.modifiers.platform
        {
            return;
        }
        cx.stop_propagation();
        if event.is_held {
            return;
        }
        if self.playback.take().is_some() {
            cx.notify();
            return;
        }
        let view = self.session.read(cx);
        if current(&self.target, cx).is_none()
            || view.detached_window().map(|w| w.window_id())
                != Some(window.window_handle().window_id())
        {
            return;
        }
        let Some(target) = view.dot_draft_target() else {
            return;
        };
        let Some(blocks) = speech::latest(view.dot_items()) else {
            return;
        };
        let speech = speech::speak(blocks);
        self.speech_failed = false;
        let task = cx.spawn(async move |this, cx| {
            let ok = matches!(speech.await, Ok(true));
            let _ = this.update(cx, |chat, cx| {
                chat.playback = None;
                chat.speech_failed = !ok;
                cx.notify();
            });
        });
        self.playback = Some((target, task));
        cx.notify();
    }
}

impl Render for Chat {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let handle = window.window_handle();
        let view = self.session.read(cx);
        if view.detached_window().map(|w| w.window_id()) != Some(handle.window_id()) {
            #[cfg(windows)]
            self.playback.take();
            cx.defer(move |cx| super::remove(handle, cx));
            return div();
        }
        if openable(&self.target, cx).is_none() {
            #[cfg(windows)]
            self.playback.take();
            // Closing on a transient loss would turn Unsure into Closed for
            // the next guard lookup. Never show the stale chat or its actions.
            if selected(&self.target, cx).is_some()
                && self
                    .target
                    .binding
                    .get()
                    .is_some_and(|binding| view.dot_chat_reattaching(binding))
            {
                return div()
                    .p_2()
                    .child(text(cx, "session.view.reconnecting_server"));
            }
            cx.defer(move |cx| super::remove(handle, cx));
            return div();
        }
        let layer = view.live_layer();
        // Incoming requests still arrive on the workspace RPC stream.
        if self.dialog != view.needs_you() {
            self.dialog = view.needs_you();
            window.focus(&view.keyboard_target(cx), cx);
        }
        let panel = div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .min_w_0()
            .min_h_0()
            .rounded_xl()
            .bg(ui::panel())
            .border_1()
            .border_color(panel_borders::edge(cx))
            .overflow_hidden();
        #[cfg(windows)]
        let panel = panel.capture_key_down(cx.listener(Self::speech_key)).when(
            self.speech_failed,
            |panel| {
                panel.child(
                    div()
                        .text_sm()
                        .text_color(ui::warning())
                        .child(text(cx, "dot.speech_unavailable")),
                )
            },
        );
        div().size_full().p_1p5().child(
            panel.child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .child(self.session.clone())
                    .child(layer),
            ),
        )
    }
}
