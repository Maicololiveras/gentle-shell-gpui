//! An optional second GPUI surface. Never owns the workspace or its agents.
pub(crate) mod actions;
mod appearance;
pub(crate) mod permissions;
pub(crate) use appearance::welcome;
pub(crate) mod avatar;
pub(crate) mod chat_window;
mod inventory;
pub(crate) mod memory;
mod native;
pub(crate) mod persona;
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
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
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
    avatar: Option<avatar::Appearance>,
    close: Option<Subscription>,
    panel: bool,
    candidate: Option<avatar::Appearance>,
    avatar_error: bool,
    avatar_request: u64,
    private: bool,
    privacy_epoch: u64,
    quick: Option<std::rc::Rc<inventory::Quick>>,
    armed: Option<(EntityId, std::time::Instant, u64)>,
    main: AnyWindowHandle,
    dot: Option<AnyWindowHandle>,
    native: Option<(native::Surface, Task<()>)>,
    opening: bool,
    opening_chat: bool,
    /// What the open chat window shows, as it was when it opened.
    chat: Option<std::rc::Rc<chat_window::Target>>,
    /// Every chat window opened and not known to be closed: while one is
    /// replaced by another, both are there.
    chat_windows: Vec<AnyWindowHandle>,
    wanted: Mode,
    failed: bool,
    minimize: fn(&Window),
}
impl Global for Surfaces {}

pub fn install(main: AnyWindowHandle, workspace: Option<WeakEntity<Workspace>>, cx: &mut App) {
    memory::install(cx);
    cx.set_global(Surfaces {
        scope: Scope::Off,
        revision: 0,
        drafts: Default::default(),
        task: None,
        placement: None,
        main,
        workspace,
        private: true,
        privacy_epoch: 0,
        quick: None,
        armed: None,
        avatar: None,
        close: None,
        panel: false,
        candidate: None,
        avatar_error: false,
        avatar_request: 0,
        dot: None,
        native: None,
        opening: false,
        opening_chat: false,
        chat: None,
        chat_windows: Vec::new(),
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
            let state = cx.global_mut::<Surfaces>();
            state.wanted = Mode::Main;
            state.native = None;
            if let Some(dot) = dot {
                cx.defer(move |cx| remove(dot, cx));
            }
        } else if dot.is_some_and(|dot| dot.window_id() == id) {
            let state = cx.global_mut::<Surfaces>();
            state.dot = None;
            state.native = None;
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
        // Only opening the assistant or explicitly choosing a row binds controls.
        Scope::Assistant(None)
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
        state.native = None;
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
            // Windows adds cached frame offsets to the minimum even after unframing.
            #[cfg(not(windows))]
            window_min_size: Some(compact()),
            is_minimizable: false,
            app_id: Some("dev.gentle-shell.gpui".into()),
            ..Default::default()
        };
        let opening = gpui_kit::open_window(options, cx, |window, cx| {
            window.set_window_title(&text(cx, "dot.title"));
            cx.new(|cx| {
                cx.observe_window_bounds(window, |dot: &mut Dot, window, cx| {
                    if !dot.expanded {
                        dot.settle = Some(native::docking::settle(window, cx));
                    }
                })
                .detach();
                // apply_theme defers a Windows background update for every window.
                // Restore the frameless surface after that pass, not on each paint.
                #[cfg(windows)]
                {
                    let handle = window.window_handle();
                    cx.observe_global::<crate::shared::themes::Themes>(move |_: &mut Dot, cx| {
                        cx.defer(move |cx| {
                            let _ = handle.update(cx, |_, w, _| {
                                w.set_background_appearance(
                                    WindowBackgroundAppearance::Transparent,
                                );
                            });
                        });
                    })
                    .detach();
                }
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
                if !cfg!(test)
                    && let Some((handle, view)) = &opened
                    && cx.global::<Surfaces>().wanted != Mode::Main
                {
                    // Bind once per successful open, not on render or Both/Bubble changes.
                    let label = text(cx, "dot.title");
                    #[cfg(not(target_os = "linux"))]
                    let inputs = native::Surface::new(&label);
                    #[cfg(target_os = "linux")]
                    let inputs = native::Surface::new(&label, cx);
                    let inputs = inputs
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

#[cfg(target_os = "linux")]
#[derive(Clone, Copy)]
pub(crate) enum NativeToggle {
    Tray(usize),
    Portal(usize),
}

#[cfg(target_os = "linux")]
impl NativeToggle {
    fn may_expand(self) -> bool {
        // StatusNotifierItem does not authenticate hosts. The watcher is a
        // registry, not necessarily the caller of Activate.
        matches!(self, Self::Portal(_))
    }
}

#[cfg(not(target_os = "linux"))]
type NativeToggle = ();

fn listen(
    handle: AnyWindowHandle,
    view: WeakEntity<Dot>,
    rx: async_channel::Receiver<NativeToggle>,
    cx: &mut App,
) -> Task<()> {
    cx.spawn(async move |cx| {
        while let Ok(_event) = rx.recv().await {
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
                        #[cfg(target_os = "linux")]
                        {
                            let state = cx.global::<Surfaces>();
                            let Some((surface, _)) = state.native.as_ref() else {
                                return;
                            };
                            if rx.is_closed() || !surface.accepts(_event) {
                                return;
                            }
                            if !dot.expanded && !_event.may_expand() {
                                window.activate_window();
                                return;
                            }
                        }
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
        #[cfg(target_os = "linux")]
        {
            state.native = None;
        }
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
        // Revocation survives turning presentation off again before the next frame.
        state.privacy_epoch += 1;
        state.drafts.clear();
    }
    state.avatar = (!on).then(avatar::load);
    cx.refresh_windows();
}

const MODES: [(Mode, &str); 3] = [
    (Mode::Main, "dot.main"),
    (Mode::Both, "dot.both"),
    (Mode::Bubble, "dot.bubble"),
];
const STYLES: [(bool, &str); 2] = [(false, "dot.orb"), (true, "dot.panel")];

fn set_panel(panel: bool, cx: &mut App) {
    let state = cx.global_mut::<Surfaces>();
    state.panel = panel;
    state.armed = None;
    inventory::park(cx);
    cx.refresh_windows();
}

pub(crate) fn sidebar_options(mut menu: PopupMenu, cx: &App) -> PopupMenu {
    let Some(state) = cx.try_global::<Surfaces>() else {
        return menu;
    };
    menu = menu.separator();
    for (mode, key) in MODES {
        menu = menu.item(
            PopupMenuItem::new(text(cx, key))
                .checked(state.wanted == mode)
                .on_click(move |_, _, cx| request(mode, cx)),
        );
    }
    menu = menu.separator();
    for (panel, key) in STYLES {
        menu = menu.item(
            PopupMenuItem::new(text(cx, key))
                .checked(state.panel == panel)
                .on_click(move |_, _, cx| set_panel(panel, cx)),
        );
    }
    menu
}

pub(crate) fn preferences(cx: &App) -> Option<Preferences> {
    let state = cx.try_global::<Surfaces>()?;
    let mut row = h_flex().flex_wrap().gap_2();
    for (mode, key) in MODES {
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
    for (panel, key) in STYLES {
        let button = ActionButton::new(key)
            .label(text(cx, key))
            .on_click(move |_, _, cx| set_panel(panel, cx));
        styles = styles.child(if state.panel == panel {
            button.primary()
        } else {
            button.secondary()
        });
    }
    if state.dot.is_some() && state.wanted != Mode::Main {
        let surface = state.native.as_ref().map(|(surface, _)| surface);
        for (available, key) in [
            (
                surface.is_some_and(|s| s.hotkey_registered()),
                #[cfg(not(target_os = "linux"))]
                "dot.hotkeyUnavailable",
                #[cfg(target_os = "linux")]
                "dot.portalShortcutUnavailable",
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
    let applied = if state.private {
        avatar::Appearance::default()
    } else {
        state.avatar.clone().unwrap_or_else(avatar::load)
    };
    Some(Preferences {
        styles,
        modes: row,
        avatar: h_flex()
            .gap_3()
            .flex_wrap()
            .child(
                appearance::bubble(div(), applied.style)
                    .size(rems(36. / 16.))
                    .overflow_hidden()
                    .child(img(applied.image).size_full()),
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
    anchor: native::docking::Anchor,
    settle: Option<Task<()>>,
    #[cfg(windows)]
    dragging: bool,
    expanded: bool,
    press: Option<Point<Pixels>>,
    orb_focus: Option<FocusHandle>,
    shaped: Option<(bool, u32, Option<i32>)>,
    style: Option<bool>,
    observing: std::collections::HashMap<EntityId, Subscription>,
    revision: Option<u64>,
    pending: bool,
    signal: Option<&'static str>,
}
impl Dot {
    #[cfg(not(windows))]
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
        #[cfg(target_os = "linux")]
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
            #[cfg(target_os = "linux")]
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
            #[cfg(target_os = "linux")]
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
        let appearance = appearance::active(cx);
        let custom = appearance.and_then(|a| a.style);
        // rounded_lg is half a rem. Native regions use physical pixels.
        let radius = (!self.expanded && appearance::rounded(custom)).then(|| {
            (f32::from(rems(0.5).to_pixels(window.rem_size())) * window.scale_factor()).round()
                as i32
        });
        let shape = (self.expanded, window.scale_factor().to_bits(), radius);
        if self.shaped != Some(shape) {
            if self.expanded {
                self.settle = None;
            }
            let previous = self.shaped.map(|old| old.0);
            #[cfg(target_os = "linux")]
            {
                self.anchor.place(window, self.expanded, previous);
                native::shape(window, self.expanded, radius);
            }
            #[cfg(not(target_os = "linux"))]
            native::shape(
                window,
                self.expanded,
                radius,
                self.anchor.clone(),
                previous,
                cx,
            );
            self.shaped = Some(shape);
        }
        let due = memory::due_count(cx);
        let notice = if due > 0 {
            format!(" · {}: {due}", text(cx, "dot.goals_due"))
        } else {
            String::new()
        };
        if !self.expanded {
            let signal = inventory::signal(cx);
            self.signal = Some(signal);
            let rim = match signal {
                "dot.waiting" => ui::warning(),
                "dot.failed" => ui::danger(),
                _ if due > 0 => ui::warning(),
                "dot.working" => ui::accent().opacity(0.55),
                _ => custom.map_or_else(
                    || crate::shared::panel_borders::edge(cx),
                    |s| rgb(s.palette.accent.0).into(),
                ),
            };
            let face = appearance::bubble(div(), custom)
                .size_full()
                .overflow_hidden()
                .bg(custom.map_or_else(ui::screen_bg, |s| rgb(s.palette.background.0).into()))
                .border_1()
                .border_color(rim)
                .child(avatar::face(appearance, signal == "dot.working", cx));
            let focus = self.orb_focus.get_or_insert_with(|| {
                let focus = cx.focus_handle();
                window.focus(&focus, cx);
                focus
            });
            let tip = format!("{} · Shift+F10", text(cx, "dot.panel"));
            let label = format!(
                "{} · {} · {tip}{notice}",
                text(cx, "dot.title"),
                text(cx, signal)
            );
            #[cfg(windows)]
            let dot = cx.weak_entity();
            // Captured moves can land well outside the 66 px hitbox.
            #[cfg(windows)]
            let drag = canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                        if phase != DispatchPhase::Bubble
                            || event.pressed_button != Some(MouseButton::Left)
                        {
                            return;
                        }
                        let _ = dot.update(cx, |this, cx| {
                            let Some(start) = this.press else {
                                return;
                            };
                            let dx = f32::from(event.position.x - start.x);
                            let dy = f32::from(event.position.y - start.y);
                            if !this.dragging && dx.hypot(dy) <= 3. {
                                return;
                            }
                            this.dragging = true;
                            native::docking::drag(window, dx, dy, cx);
                        });
                    });
                },
            )
            .absolute()
            .size_full();
            let toggle = div()
                .id("dot-toggle")
                .track_focus(focus)
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, w, cx| {
                    if event.keystroke.key == "f10" && event.keystroke.modifiers.shift {
                        this.toggle(w, cx);
                        cx.stop_propagation();
                    }
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _, w, cx| this.toggle(w, cx)),
                )
                .role(Role::Button)
                .aria_label(label)
                .size_full()
                .cursor_pointer()
                .child(appearance::entrance(face, custom, cx))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, e: &MouseDownEvent, _, _| {
                        this.press = Some(e.position);
                        #[cfg(windows)]
                        {
                            this.dragging = false;
                        }
                    }),
                );
            #[cfg(windows)]
            let toggle = toggle
                .child(drag)
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|this, _, _, _| this.press = None),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, _, _| this.press = None),
                );
            #[cfg(not(windows))]
            let toggle = toggle.on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, w, _| {
                if e.pressed_button == Some(MouseButton::Left) && this.take_drag(e.position) {
                    w.start_window_move();
                }
            }));
            return toggle
                .on_click(cx.listener(|this, click: &ClickEvent, w, cx| {
                    #[cfg(windows)]
                    let clicked = !this.dragging;
                    #[cfg(not(windows))]
                    let clicked = this.press.take().is_some();
                    if clicked || matches!(click, ClickEvent::Keyboard(_)) {
                        if cx.global::<Surfaces>().private {
                            this.toggle(w, cx);
                        } else {
                            inventory::open_chat(cx);
                        }
                    }
                }))
                .into_any_element();
        }
        self.orb_focus = None;
        let bar = h_flex()
            .min_w_0()
            .gap_1()
            .flex_none()
            .child(
                appearance::heading(appearance, cx)
                    .flex_1()
                    .on_mouse_down(MouseButton::Left, |_, w, _| native::start_move(w)),
            )
            .child(
                ActionButton::new("dot-toggle")
                    .ghost()
                    .icon(gpui_kit::assets::IconName::ChevronDown)
                    .tooltip(text(cx, "dot.toggle"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle(window, cx);
                    })),
            )
            .child(
                ActionButton::new("restore-main")
                    .ghost()
                    .icon(gpui_kit::assets::IconName::PanelLeft)
                    .tooltip(text(cx, "dot.restore"))
                    .on_click(|_, _, cx| request(Mode::Main, cx)),
            );
        let mut panel = v_flex()
            .size_full()
            .min_w_0()
            .min_h_0()
            .rounded_xl()
            .overflow_hidden()
            .border_1()
            .border_color(crate::shared::panel_borders::edge(cx))
            .text_sm()
            .on_key_down(|event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    request(Mode::Main, cx);
                }
            })
            .child(appearance::entrance(bar, custom, cx));
        panel = match custom {
            Some(style) => appearance::chrome(panel, style),
            None => panel.p_2().gap_2().bg(ui::panel()).text_color(ui::fg()),
        };
        if cx.has_global::<Surfaces>() {
            let mut shortcuts = h_flex().flex_none().gap_2().flex_wrap();
            let state = cx.global::<Surfaces>();
            let target = inventory::selected(cx)
                .filter(|session| session.read(cx).backend_up())
                .and_then(|session| chat_window::Target::capture(&session, cx));
            if !state.private && (target.is_some() || matches!(state.scope, Scope::Assistant(None)))
            {
                let revision = state.revision;
                let privacy_epoch = state.privacy_epoch;
                shortcuts = shortcuts.child(
                    ActionButton::new("dot-quick-chat")
                        .debug_selector(|| "dot-quick-chat".into())
                        .primary()
                        .small()
                        .icon(gpui_kit::assets::IconName::MessageSquare)
                        .label(text(cx, "dot.quick_chat"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let state = cx.global::<Surfaces>();
                            if state.private
                                || state.revision != revision
                                || state.privacy_epoch != privacy_epoch
                            {
                                return;
                            }
                            this.toggle(window, cx);
                            if let Some(target) = &target {
                                chat_window::open_target(target.clone(), cx);
                            } else if matches!(
                                cx.global::<Surfaces>().scope,
                                Scope::Assistant(None)
                            ) {
                                inventory::open_chat(cx);
                            }
                        })),
                );
            }
            shortcuts = shortcuts.child(
                ActionButton::new("dot-quick-settings")
                    .small()
                    .icon(gpui_kit::assets::IconName::Settings)
                    .label(format!("{}{notice}", text(cx, "dot.quick_settings")))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle(window, cx);
                        let state = cx.global::<Surfaces>();
                        let Some(workspace) =
                            state.workspace.as_ref().and_then(WeakEntity::upgrade)
                        else {
                            return;
                        };
                        let _ = state.main.update(cx, |_, window, cx| {
                            window.activate_window();
                            workspace.update(cx, |ws, cx| ws.show_dot_settings(window, cx));
                        });
                    })),
            );
            panel = panel.child(shortcuts).child(inventory::panel(cx));
        }
        panel.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Dot, Mode, Surfaces, finish_open, install, remove, request};
    use gpui_kit::{AppContext as _, TestAppContext, WindowOptions};

    #[cfg(not(windows))]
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
    fn global_dot_does_not_inherit_the_focused_project(cx: &mut TestAppContext) {
        use super::{Identity, Scope, Workspace, change, inventory, pin};

        if crate::features::workspace::isolate_test_homes(
            "features::companion::tests::global_dot_does_not_inherit_the_focused_project",
        ) {
            return;
        }
        let (workspace, mut cx) = Workspace::drawn_dot_project(cx);
        let project = cx.update(|window, cx| {
            install(window.window_handle(), Some(workspace.downgrade()), cx);
            let sessions = inventory::sessions(cx);
            assert_eq!(sessions.len(), 1);
            request(Mode::Both, cx);
            sessions[0].clone()
        });
        cx.run_until_parked();
        cx.update(|_, cx| {
            assert!(cx.global::<Surfaces>().dot.is_some());
            assert_eq!(inventory::sessions(cx), vec![project.clone()]);
            assert!(
                !crate::shared::data_dir::app()
                    .unwrap()
                    .join("dot-workspace")
                    .exists()
            );
            assert!(inventory::selected(cx).is_none());

            let id = Identity::of(&project, cx);
            change(Mode::Both, Scope::Assistant(Some(id.clone())), cx);
            assert_eq!(inventory::selected(cx).as_ref(), Some(&project));
            request(Mode::Main, cx);
            pin(id, cx);
        });
        cx.run_until_parked();
        cx.update(|_, cx| {
            assert_eq!(inventory::selected(cx).as_ref(), Some(&project));
        });
    }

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
        #[cfg(target_os = "linux")]
        const EVENT: super::NativeToggle = super::NativeToggle::Portal(0);
        #[cfg(not(target_os = "linux"))]
        const EVENT: super::NativeToggle = ();
        tx.try_send(EVENT).unwrap();
        cx.run_until_parked();
        cx.update(|cx| {
            assert!(!view.read(cx).expanded);
            request(Mode::Both, cx);
        });
        cx.run_until_parked();
        tx.try_send(EVENT).unwrap();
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

    // Linux checks each event against its surface: see native/linux_surface/tests.rs.
    #[cfg(not(target_os = "linux"))]
    #[gpui::test]
    fn queued_native_toggles_expand_then_collapse_the_owned_dot(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let main = cx.add_window(|_, _| gpui_kit::Empty);
        cx.update(|cx| install(main.into(), None, cx));
        let dot = cx.add_window(|_, _| Dot::default());
        let view = dot.root(cx).unwrap();
        let (tx, rx) = async_channel::bounded(1);
        let _listener = cx.update(|cx| {
            let state = cx.global_mut::<Surfaces>();
            state.dot = Some(dot.into());
            state.wanted = Mode::Both;
            super::listen(dot.into(), view.downgrade(), rx, cx)
        });
        for expanded in [true, false] {
            main.update(cx, |_, window, _| window.activate_window())
                .unwrap();
            tx.try_send(()).unwrap();
            cx.run_until_parked();
            cx.update(|cx| {
                assert_eq!(view.read(cx).expanded, expanded);
                // Only expanding brings Dot forward.
                let active = cx.active_window().map(|window| window.window_id());
                assert_eq!(active == Some(dot.window_id()), expanded);
            });
        }
    }

    #[gpui::test]
    fn right_click_opens_activity_without_opening_chat(cx: &mut TestAppContext) {
        use gpui_kit::{Modifiers, MouseButton, point, px};

        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(|_, _| Dot::default());
        cx.update(|window, cx| {
            install(window.window_handle(), None, cx);
            cx.global_mut::<Surfaces>().private = false;
            window.refresh();
        });
        cx.run_until_parked();
        let center = point(px(33.), px(33.));
        cx.simulate_mouse_down(center, MouseButton::Right, Modifiers::none());
        cx.simulate_mouse_up(center, MouseButton::Right, Modifiers::none());
        cx.run_until_parked();
        cx.update(|_, cx| {
            assert!(view.read(cx).expanded);
            assert!(!cx.global::<Surfaces>().failed);
            assert_eq!(cx.windows().len(), 1);
        });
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
