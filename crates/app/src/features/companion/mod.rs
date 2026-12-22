//! An optional second GPUI surface. Never owns the workspace or its agents.
pub(crate) mod avatar;
mod inventory;
mod native;
pub(crate) use inventory::Identity;
#[derive(Default)]
enum Scope {
    #[default]
    Off,
    Pinned(Identity),
    Assistant(Option<Identity>),
}

pub(crate) fn pin(target: Identity, cx: &mut App) {
    cx.defer(move |cx| {
        if inventory::sessions(cx)
            .iter()
            .any(|s| Identity::of(s, cx) == target)
        {
            change(Mode::Both, Scope::Pinned(target), cx);
        }
    });
}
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
    scope: Scope,
    revision: u64,
    drafts: std::collections::HashMap<Identity, inventory::Draft>,
    task: Option<inventory::Confirmation>,
    placement: Option<Bounds<Pixels>>,
    workspace: Option<WeakEntity<Workspace>>,
    avatar: Option<std::sync::Arc<Image>>,
    close: Option<Subscription>,
    panel: bool,
    candidate: Option<std::sync::Arc<Image>>,
    avatar_error: bool,
    private: bool,
    quick: Option<std::rc::Rc<inventory::Quick>>,
    armed: Option<(EntityId, std::time::Instant, u64)>,
    main: AnyWindowHandle,
    dot: Option<AnyWindowHandle>,
    #[cfg(target_os = "macos")]
    native: Option<(native::Surface, Task<()>)>,
    opening: bool,
    wanted: Mode,
    failed: bool,
    minimize: fn(&Window),
}
impl Global for Surfaces {}

pub fn install(main: AnyWindowHandle, workspace: Option<WeakEntity<Workspace>>, cx: &mut App) {
    cx.set_global(Surfaces {
        scope: Scope::Off,
        revision: 0,
        drafts: Default::default(),
        task: None,
        placement: None,
        main,
        workspace,
        private: true,
        quick: None,
        armed: None,
        avatar: None,
        close: None,
        panel: false,
        candidate: None,
        avatar_error: false,
        dot: None,
        #[cfg(target_os = "macos")]
        native: None,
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
            #[cfg(target_os = "macos")]
            {
                let state = cx.global_mut::<Surfaces>();
                state.wanted = Mode::Main;
                state.native = None;
            }
            if let Some(dot) = dot {
                cx.defer(move |cx| remove(dot, cx));
            }
        } else if dot.is_some_and(|dot| dot.window_id() == id) {
            cx.global_mut::<Surfaces>().dot = None;
            #[cfg(target_os = "macos")]
            {
                cx.global_mut::<Surfaces>().native = None;
            }
            request(Mode::Main, cx);
        }
    })
}

fn remove(dot: AnyWindowHandle, cx: &mut App) {
    let _ = dot.update(cx, |_, window, _| window.remove_window());
}

fn request(mode: Mode, cx: &mut App) {
    let scope = if mode == Mode::Main {
        Scope::Off
    } else {
        let seed = cx
            .global::<Surfaces>()
            .workspace
            .as_ref()
            .and_then(WeakEntity::upgrade)
            .and_then(|ws| ws.read(cx).dot_session())
            .map(|s| Identity::of(&s, cx));
        Scope::Assistant(seed)
    };
    change(mode, scope, cx);
}
fn change(mode: Mode, scope: Scope, cx: &mut App) {
    inventory::park(cx);
    let state = cx.global_mut::<Surfaces>();
    state.task = None;
    state.revision += 1;
    state.scope = scope;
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
        #[cfg(target_os = "macos")]
        {
            state.native = None;
        }
        let _ = main.update(cx, |_, w, _| w.activate_window());
        if let Some(dot) = dot {
            cx.global_mut::<Surfaces>().dot = None;
            let _ = dot.update(cx, |_, w, cx| {
                cx.global_mut::<Surfaces>().placement = Some(w.bounds())
            });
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
        let initial = if state.panel && !matches!(state.scope, Scope::Pinned(_)) {
            expanded_size()
        } else {
            compact()
        };
        let options = WindowOptions {
            window_bounds: Some(
                state
                    .placement
                    .map(|b| WindowBounds::Windowed(Bounds::new(b.origin, initial)))
                    .unwrap_or_else(|| WindowBounds::centered(None, initial, cx)),
            ),
            titlebar: None,
            window_decorations: Some(WindowDecorations::Client),
            window_background: WindowBackgroundAppearance::Transparent,
            #[cfg(target_os = "macos")]
            kind: WindowKind::Floating,
            is_resizable: false,
            window_min_size: Some(compact()),
            is_minimizable: false,
            app_id: Some("dev.gentle-shell.gpui".into()),
            ..Default::default()
        };
        let opening = gpui_kit::open_window(options, cx, |window, cx| {
            window.set_window_title(&text(cx, "dot.title"));
            cx.new(|cx| {
                #[cfg(target_os = "macos")]
                cx.observe_window_bounds(window, |dot: &mut Dot, window, cx| {
                    if !dot.expanded {
                        dot.settle = Some(native::docking::settle(window, cx));
                    }
                })
                .detach();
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
                    #[cfg(target_os = "macos")]
                    anchor: native::docking::Anchor::load(),
                    expanded: cx.global::<Surfaces>().panel
                        && !matches!(cx.global::<Surfaces>().scope, Scope::Pinned(_)),
                    ..Default::default()
                }
            })
        });
        cx.spawn(async move |cx| {
            let opened = opening.await.ok();
            cx.update(|cx| {
                #[cfg(target_os = "macos")]
                if !cfg!(test)
                    && let Some((handle, view)) = &opened
                    && cx.global::<Surfaces>().wanted != Mode::Main
                {
                    // Bind once per successful open, not on render or Both/Bubble changes.
                    let inputs = native::Surface::new(&text(cx, "dot.title"))
                        .ok()
                        .map(|(surface, rx)| (surface, listen(*handle, view.downgrade(), rx, cx)));
                    cx.global_mut::<Surfaces>().native = inputs;
                }
                finish_open(opened.map(|(handle, _)| handle), cx);
            });
        })
        .detach();
    }
    cx.refresh_windows();
}

#[cfg(any(target_os = "macos", test))]
fn listen(
    handle: AnyWindowHandle,
    view: WeakEntity<Dot>,
    rx: async_channel::Receiver<()>,
    cx: &mut App,
) -> Task<()> {
    cx.spawn(async move |cx| {
        while rx.recv().await.is_ok() {
            // The native procedure only enqueues. Check ownership again on the
            // foreground executor before touching a potentially recreated window.
            cx.update(|cx| {
                let state = cx.global::<Surfaces>();
                if state.wanted == Mode::Main
                    || state.dot.map(|w| w.window_id()) != Some(handle.window_id())
                {
                    return;
                }
                let _ = handle.update(cx, |_, window, cx| {
                    let _ = view.update(cx, |dot, cx| {
                        dot.toggle(window, cx);
                        if dot.expanded {
                            window.activate_window();
                        }
                    });
                });
            });
        }
    })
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
    size(px(66.), px(66.))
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
    state.task = None;
    if on {
        state.drafts.clear();
    }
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
                inventory::park(cx);
                cx.refresh_windows();
            });
        styles = styles.child(if state.panel == panel {
            button.primary()
        } else {
            button.secondary()
        });
    }
    #[cfg(target_os = "macos")]
    if state.dot.is_some() && state.wanted != Mode::Main {
        let surface = state.native.as_ref().map(|(surface, _)| surface);
        for (available, key) in [
            (
                surface.is_some_and(|s| s.hotkey_registered()),
                "dot.hotkeyUnavailable",
            ),
            (
                surface.is_some_and(|s| s.tray_registered()),
                "dot.trayUnavailable",
            ),
        ] {
            if !available {
                row = row.child(
                    div()
                        .w_full()
                        .text_color(ui::warning())
                        .child(text(cx, key)),
                );
            }
        }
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
    #[cfg(target_os = "macos")]
    anchor: native::docking::Anchor,
    #[cfg(target_os = "macos")]
    settle: Option<Task<()>>,
    expanded: bool,
    press: Option<Point<Pixels>>,
    shaped: Option<(bool, u32)>,
    style: Option<bool>,
    observing: std::collections::HashMap<EntityId, Subscription>,
    revision: Option<u64>,
    pending: bool,
    signal: Option<&'static str>,
}
impl Dot {
    fn take_drag(&mut self, position: Point<Pixels>) -> bool {
        // Consume the press before handing off: macOS can replay the same drag
        // event while held, and a later click must not expand the bubble.
        if self
            .press
            .is_some_and(|p| f32::from(p.x - position.x).hypot(f32::from(p.y - position.y)) > 3.)
        {
            self.press = None;
            return true;
        }
        false
    }

    fn toggle(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.press = None;
        self.expanded = !self.expanded;
        if !self.expanded {
            cx.global_mut::<Surfaces>().armed = None;
            inventory::park(cx);
        }
        #[cfg(not(target_os = "macos"))]
        _window.resize(if self.expanded {
            expanded_size()
        } else {
            compact()
        });
        cx.notify();
    }

    fn invalidate(&mut self, cx: &mut Context<Self>) {
        if !self.expanded && self.signal == Some(inventory::signal(cx)) {
            return;
        }
        if self.pending {
            return;
        }
        self.pending = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(50))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.pending = false;
                cx.notify()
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
            #[cfg(not(target_os = "macos"))]
            window.resize(if style { expanded_size() } else { compact() });
        }
        inventory::reconcile_draft(Some(window), cx);
        let revision = cx.try_global::<Surfaces>().map_or(0, |s| s.revision);
        if self
            .revision
            .replace(revision)
            .is_some_and(|old| old != revision)
            && cx.global::<Surfaces>().main.window_id() != window.window_handle().window_id()
        {
            self.expanded = style && !matches!(cx.global::<Surfaces>().scope, Scope::Pinned(_));
            #[cfg(not(target_os = "macos"))]
            window.resize(if self.expanded {
                expanded_size()
            } else {
                compact()
            });
        }
        let observed = if cx.has_global::<Surfaces>() {
            if matches!(cx.global::<Surfaces>().scope, Scope::Assistant(_)) {
                inventory::sessions(cx)
            } else {
                inventory::selected(cx).into_iter().collect()
            }
        } else {
            vec![]
        };
        self.observing
            .retain(|id, _| observed.iter().any(|s| s.entity_id() == *id));
        for s in observed {
            self.observing
                .entry(s.entity_id())
                .or_insert_with(|| cx.observe(&s, |this, _, cx| this.invalidate(cx)));
        }
        if self.expanded && cx.has_global::<Surfaces>() {
            inventory::resume(window, cx);
        }
        let avatar = cx
            .try_global::<Surfaces>()
            .filter(|s| !s.private)
            .map_or_else(avatar::rose, |s| {
                s.avatar.clone().unwrap_or_else(avatar::rose)
            });
        let shape = (self.expanded, window.scale_factor().to_bits());
        if self.shaped != Some(shape) {
            #[cfg(target_os = "macos")]
            {
                if self.expanded {
                    self.settle = None;
                }
                native::docking::shape(
                    window,
                    self.expanded,
                    None,
                    self.anchor.clone(),
                    self.shaped.map(|s| s.0),
                    cx,
                );
            }
            #[cfg(not(target_os = "macos"))]
            native::shape(window, self.expanded);
            self.shaped = Some(shape);
        }
        if !self.expanded {
            let signal = inventory::signal(cx);
            self.signal = Some(signal);
            let rim = match signal {
                "dot.waiting" => ui::warning(),
                "dot.failed" => ui::danger(),
                "dot.working" => ui::accent().opacity(0.55),
                _ => ui::border(),
            };
            return div()
                .id("dot-toggle")
                .role(Role::Button)
                .aria_label(format!("{} · {}", text(cx, "dot.toggle"), text(cx, signal)))
                .size_full()
                .rounded_full()
                .overflow_hidden()
                .bg(ui::screen_bg())
                .border_1()
                .border_color(rim)
                .cursor_pointer()
                .child(img(avatar).size_full())
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, e: &MouseDownEvent, _, _| this.press = Some(e.position)),
                )
                .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, w, _| {
                    if e.pressed_button == Some(MouseButton::Left) && this.take_drag(e.position) {
                        w.start_window_move();
                    }
                }))
                .on_click(cx.listener(|this, click: &ClickEvent, w, cx| {
                    if this.press.take().is_some() || matches!(click, ClickEvent::Keyboard(_)) {
                        this.toggle(w, cx);
                    }
                }))
                .into_any_element();
        }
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
                        this.toggle(window, cx);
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
        panel.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Dot, Mode, Surfaces, finish_open, install, remove, request};
    use gpui_kit::{AppContext as _, TestAppContext, WindowOptions};

    #[gpui::test]
    fn queued_native_toggle_cannot_expand_a_disabled_or_replaced_window(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let task = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|_| Dot::default())
            })
        });
        let (main, view) = cx.foreground_executor().block_test(task).unwrap();
        let (tx, rx) = async_channel::bounded(1);
        let listener = cx.update(|cx| {
            install(main, None, cx);
            super::listen(main, view.downgrade(), rx, cx)
        });
        tx.try_send(()).unwrap();
        cx.run_until_parked();
        cx.update(|cx| {
            assert!(!view.read(cx).expanded);
            request(Mode::Both, cx);
        });
        cx.run_until_parked();
        tx.try_send(()).unwrap();
        cx.run_until_parked();
        cx.update(|cx| {
            assert!(!view.read(cx).expanded);
            assert!(cx.global::<Surfaces>().dot.is_some());
            request(Mode::Main, cx);
        });
        drop(listener);
        cx.run_until_parked();
        assert!(tx.is_closed());
    }

    #[test]
    fn replayed_drag_starts_one_move_and_consumes_only_the_dragged_click() {
        use gpui_kit::{point, px};

        let down = point(px(10.), px(10.));
        let moved = point(px(14.), px(10.));
        let mut dot = Dot {
            press: Some(down),
            ..Default::default()
        };
        assert!(!dot.take_drag(point(px(13.), px(10.))));
        assert!(dot.take_drag(moved));
        assert!(!dot.take_drag(moved));
        assert!(!dot.take_drag(point(px(20.), px(10.))));
        assert!(dot.press.take().is_none());
        dot.press = Some(down);
        assert!(!dot.take_drag(down));
        assert!(dot.press.take().is_some());
    }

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
