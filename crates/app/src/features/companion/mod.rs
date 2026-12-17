//! An optional second GPUI surface. Never owns the workspace or its agents.
mod avatar;
mod inventory;
use crate::features::workspace::Workspace;
use crate::shared::{button::ActionButton, language::text, ui};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Main,
    Both,
    Bubble,
}

struct Surfaces {
    workspace: Option<WeakEntity<Workspace>>,
    avatar: Option<std::sync::Arc<Image>>,
    close: Option<Subscription>,
    panel: bool,
    avatar_error: bool,
    private: bool,
    quick: Option<std::rc::Rc<inventory::Quick>>,
    armed: Option<(EntityId, std::time::Instant, u64)>,
    main: AnyWindowHandle,
    dot: Option<AnyWindowHandle>,
    opening: bool,
    wanted: Mode,
    failed: bool,
    minimize: fn(&Window),
}
impl Global for Surfaces {}

pub fn install(main: AnyWindowHandle, workspace: Option<WeakEntity<Workspace>>, cx: &mut App) {
    cx.set_global(Surfaces {
        main,
        workspace,
        private: true,
        quick: None,
        armed: None,
        avatar: None,
        close: None,
        panel: false,
        avatar_error: false,
        dot: None,
        opening: false,
        wanted: Mode::Main,
        failed: false,
        minimize: Window::minimize_window,
    });
}

fn subscribe(main: AnyWindowHandle, cx: &App) -> Subscription {
    cx.on_window_closed(move |cx, id| {
        let dot = cx.global::<Surfaces>().dot;
        if id == main.window_id() {
            // Main close has already passed the existing quit checks.
            if let Some(dot) = dot {
                cx.defer(move |cx| remove(dot, cx));
            }
        } else if dot.is_some_and(|dot| dot.window_id() == id) {
            cx.global_mut::<Surfaces>().dot = None;
            request(Mode::Main, cx);
        }
    })
}

fn remove(dot: AnyWindowHandle, cx: &mut App) {
    let _ = dot.update(cx, |_, window, _| window.remove_window());
}

fn request(mode: Mode, cx: &mut App) {
    inventory::clear(cx);
    let state = cx.global_mut::<Surfaces>();
    state.armed = None;
    state.wanted = mode;
    state.failed = false;
    // Window events can arrive from either surface while it is borrowed.
    cx.defer(reconcile);
}

fn reconcile(cx: &mut App) {
    let Surfaces {
        main,
        dot,
        opening,
        wanted,
        minimize,
        ..
    } = *cx.global::<Surfaces>();
    if wanted == Mode::Main {
        let state = cx.global_mut::<Surfaces>();
        state.close = None;
        state.avatar = None;
        let _ = main.update(cx, |_, w, _| w.activate_window());
        if let Some(dot) = dot {
            cx.global_mut::<Surfaces>().dot = None;
            remove(dot, cx);
        }
    } else if let Some(dot) = dot {
        if dot.update(cx, |_, w, _| w.activate_window()).is_err() {
            finish_open(None, cx);
            return;
        }
        let _ = main.update(cx, |_, w, _| match wanted {
            Mode::Bubble => minimize(w),
            _ => w.activate_window(),
        });
    } else if !opening {
        let close = subscribe(main, cx);
        let state = cx.global_mut::<Surfaces>();
        state.close = Some(close);
        state.opening = true;
        if !state.private {
            state.avatar = Some(avatar::load())
        }
        let initial = if state.panel {
            expanded_size()
        } else {
            compact()
        };
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, initial, cx)),
            titlebar: None,
            is_minimizable: false,
            app_id: Some("dev.gentle-shell.gpui".into()),
            ..Default::default()
        };
        let opening = gpui_kit::open_window(options, cx, |window, cx| {
            window.set_window_title(&text(cx, "dot.title"));
            cx.new(|cx| {
                cx.observe_global::<crate::features::remote::Remote>(|this: &mut Dot, cx| {
                    this.invalidate(cx)
                })
                .detach();
                if let Some(workspace) = cx
                    .global::<Surfaces>()
                    .workspace
                    .as_ref()
                    .and_then(WeakEntity::upgrade)
                {
                    cx.observe(&workspace, |this: &mut Dot, _, cx| {
                        inventory::reconcile_draft(None, cx);
                        this.invalidate(cx)
                    })
                    .detach();
                }
                Dot {
                    expanded: cx.global::<Surfaces>().panel,
                    ..Default::default()
                }
            })
        });
        cx.spawn(async move |cx| {
            let opened = opening.await.ok().map(|(handle, _)| handle);
            cx.update(|cx| finish_open(opened, cx));
        })
        .detach();
    }
    cx.refresh_windows();
}

fn finish_open(dot: Option<AnyWindowHandle>, cx: &mut App) {
    let state = cx.global_mut::<Surfaces>();
    state.opening = false;
    state.dot = dot;
    if dot.is_none() {
        state.wanted = Mode::Main;
        state.failed = true;
    }
    cx.defer(reconcile);
}

fn compact() -> Size<Pixels> {
    size(px(156.), px(76.))
}

pub(crate) struct Preferences {
    pub modes: Div,
    pub styles: Div,
    pub avatar: Div,
    pub private: bool,
    pub failed: bool,
}

pub(crate) fn presentation(on: bool, cx: &mut App) {
    inventory::clear(cx);
    let state = cx.global_mut::<Surfaces>();
    state.armed = None;
    state.private = on;
    if !on && state.dot.is_some() {
        state.avatar = Some(avatar::load())
    }
    cx.refresh_windows();
}

pub(crate) fn preferences(cx: &App) -> Option<Preferences> {
    let state = cx.try_global::<Surfaces>()?;
    let mut row = h_flex().flex_wrap().gap_2();
    for (mode, key) in [
        (Mode::Main, "dot.main"),
        (Mode::Both, "dot.both"),
        (Mode::Bubble, "dot.bubble"),
    ] {
        let button = ActionButton::new(key)
            .label(text(cx, key))
            .on_click(move |_, _, cx| request(mode, cx));
        row = row.child(if state.wanted == mode {
            button.primary()
        } else {
            button.secondary()
        });
    }
    let mut styles = h_flex().gap_2().flex_wrap();
    for (panel, key) in [(false, "dot.orb"), (true, "dot.panel")] {
        let button = ActionButton::new(key)
            .label(text(cx, key))
            .on_click(move |_, _, cx| {
                let state = cx.global_mut::<Surfaces>();
                state.panel = panel;
                state.armed = None;
                inventory::clear(cx);
                cx.refresh_windows();
            });
        styles = styles.child(if state.panel == panel {
            button.primary()
        } else {
            button.secondary()
        });
    }
    Some(Preferences {
        styles,
        modes: row,
        avatar: h_flex()
            .gap_3()
            .flex_wrap()
            .child(
                div().size(px(36.)).rounded_full().overflow_hidden().child(
                    img(if state.private {
                        avatar::rose()
                    } else {
                        state.avatar.clone().unwrap_or_else(avatar::load)
                    })
                    .size_full(),
                ),
            )
            .child(avatar::controls(cx)),
        private: state.private,
        failed: state.failed,
    })
}

fn expanded_size() -> Size<Pixels> {
    size(px(360.), px(440.))
}

#[derive(Default)]
struct Dot {
    expanded: bool,
    style: Option<bool>,
    observing: Option<(EntityId, Subscription)>,
    pending: bool,
}
impl Dot {
    fn invalidate(&mut self, cx: &mut Context<Self>) {
        if !self.expanded || self.pending {
            return;
        }
        self.pending = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(50))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.pending = false;
                if this.expanded {
                    cx.notify()
                }
            });
        })
        .detach();
    }
}

impl Render for Dot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = cx.try_global::<Surfaces>().is_some_and(|s| s.panel);
        if let Some(previous) = self.style.replace(style)
            && style != previous
        {
            self.expanded = style;
            window.resize(if style { expanded_size() } else { compact() });
        }
        inventory::reconcile_draft(Some(window), cx);
        let selected = if self.expanded {
            inventory::selected(cx)
        } else {
            None
        };
        if selected.as_ref().map(Entity::entity_id) != self.observing.as_ref().map(|pair| pair.0) {
            self.observing = selected.map(|s| {
                (
                    s.entity_id(),
                    cx.observe(&s, |this, _, cx| this.invalidate(cx)),
                )
            });
        }
        let avatar = cx
            .try_global::<Surfaces>()
            .filter(|s| !s.private)
            .map_or_else(avatar::rose, |s| {
                s.avatar.clone().unwrap_or_else(avatar::rose)
            });
        let bar = h_flex()
            .justify_center()
            .gap_1()
            .flex_none()
            .child(
                div()
                    .size(px(44.))
                    .rounded_full()
                    .overflow_hidden()
                    .child(img(avatar).size_full())
                    .on_mouse_down(MouseButton::Left, |_, w, _| w.start_window_move()),
            )
            .child(
                ActionButton::new("dot-toggle")
                    .icon(gpui_kit::assets::IconName::Sparkles)
                    .tooltip(text(cx, "dot.toggle"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.expanded = !this.expanded;
                        cx.global_mut::<Surfaces>().armed = None;
                        inventory::clear(cx);
                        window.resize(if this.expanded {
                            expanded_size()
                        } else {
                            compact()
                        });
                        cx.notify();
                    })),
            )
            .child(
                ActionButton::new("dot-home")
                    .icon(gpui_kit::assets::IconName::PanelLeft)
                    .tooltip(text(cx, "dot.restore"))
                    .on_click(|_, _, cx| request(Mode::Main, cx)),
            );
        let mut panel = v_flex()
            .size_full()
            .text_sm()
            .p_2()
            .bg(ui::panel())
            .text_color(ui::fg())
            .justify_center()
            .gap_2()
            .on_key_down(|event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    request(Mode::Main, cx);
                }
            })
            .child(bar);
        if self.expanded {
            if cx.has_global::<Surfaces>() {
                panel = panel.child(inventory::panel(cx));
            }
            panel = panel.child(
                ActionButton::new("restore-main")
                    .label(text(cx, "dot.restore"))
                    .on_click(|_, _, cx| request(Mode::Main, cx)),
            );
        }
        panel
    }
}

#[cfg(test)]
mod tests {
    use super::{Dot, Mode, Surfaces, finish_open, install, remove, request};
    use gpui_kit::{AppContext as _, TestAppContext, WindowOptions};

    #[gpui::test]
    fn gentle_dot_keeps_main_entity_and_recovers(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let task = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|_| Dot {
                    expanded: true,
                    ..Default::default()
                })
            })
        });
        let (main, view) = cx.foreground_executor().block_test(task).unwrap();
        let original = view.downgrade();
        drop(view);
        cx.update(|cx| {
            install(main, None, cx);
            let state = cx.global::<Surfaces>();
            assert!(state.close.is_none() && state.avatar.is_none() && state.dot.is_none());
            assert_eq!(cx.windows().len(), 1);
            // GPUI's TestWindow::minimize is unimplemented. Exercise real window creation and removal with a no-op OS call.
            cx.global_mut::<Surfaces>().minimize = |_| {};
        });
        for mode in [Mode::Both, Mode::Bubble, Mode::Both, Mode::Bubble] {
            cx.update(|cx| request(mode, cx));
            cx.run_until_parked();
            cx.update(|cx| {
                assert_eq!(cx.windows().len(), 2);
                assert!(original.upgrade().unwrap().read(cx).expanded);
            });
        }
        cx.update(|cx| remove(cx.global::<Surfaces>().dot.unwrap(), cx));
        cx.run_until_parked();
        cx.update(|cx| {
            assert!(cx.global::<Surfaces>().wanted == Mode::Main);
            assert!(cx.global::<Surfaces>().close.is_none());
            assert_eq!(cx.windows().len(), 1);
            cx.global_mut::<Surfaces>().wanted = Mode::Bubble;
            finish_open(None, cx);
            assert!(cx.global::<Surfaces>().failed);
            assert!(original.upgrade().is_some());
        });
    }
}
