//! The optional desktop bubble: a small rose above other windows that brings
//! the main window back with Dot in it, or minimizes it. It owns no session,
//! editor or draft, so hiding either window can't lose what was typed.
use super::Workspace;
use crate::features::palette::PaletteAction;
use crate::features::workspace::sidebars::dot::ROSE;
use crate::shared::{language, themes, ui};
use gpui_kit::*;
use serde_json::json;
use std::time::{Duration, Instant};

mod native;

const ENABLED: &str = "gentleDotBubble";
const SIDE: f32 = 66.;
/// A click on the bubble takes the focus from the main window before it is a
/// click: only how recently that window lost it tells it was in front.
const JUST_NOW: Duration = Duration::from_millis(250);

struct State {
    main: AnyWindowHandle,
    workspace: WeakEntity<Workspace>,
    wanted: bool,
    opening: bool,
    window: Option<AnyWindowHandle>,
    main_left: Option<Instant>,
    minimize: fn(&Window),
    _watch: [Option<Subscription>; 2],
}

impl Global for State {}

/// Watch the main window, and show the bubble if it was left on.
pub(crate) fn install(main: AnyWindowHandle, workspace: WeakEntity<Workspace>, cx: &mut App) {
    let left = main.update(cx, |_, window, cx| {
        workspace.update(cx, |_, cx| {
            cx.observe_window_activation(window, |_, window, cx| {
                if !window.is_window_active() && cx.has_global::<State>() {
                    cx.global_mut::<State>().main_left = Some(Instant::now());
                }
            })
        })
    });
    let closed = cx.on_window_closed(|cx, id| {
        let state = cx.global_mut::<State>();
        if id == state.main.window_id() {
            // The app quits with its last window: don't be the one that stays.
            state.wanted = false;
            cx.defer(reconcile);
        } else if state.window.is_some_and(|open| open.window_id() == id) {
            state.window = None;
            set_wanted(false, cx);
        }
    });
    let wanted = themes::store_path()
        .and_then(|path| themes::read_key(&path, ENABLED))
        .is_some_and(|on| on == true);
    cx.set_global(State {
        main,
        workspace,
        wanted,
        opening: false,
        window: None,
        main_left: None,
        minimize: Window::minimize_window,
        _watch: [left.ok().and_then(Result::ok), Some(closed)],
    });
    cx.defer(reconcile);
}

pub(crate) fn is_bubble(window: AnyWindowHandle, cx: &App) -> bool {
    cx.try_global::<State>()
        .and_then(|state| state.window)
        .is_some_and(|open| open.window_id() == window.window_id())
}

pub(in crate::features::workspace) fn toggle(cx: &mut App) {
    if let Some(wanted) = cx.try_global::<State>().map(|state| state.wanted) {
        set_wanted(!wanted, cx);
    }
}

fn set_wanted(wanted: bool, cx: &mut App) {
    cx.global_mut::<State>().wanted = wanted;
    save(ENABLED, json!(wanted));
    // The palette's window is being updated now.
    cx.defer(reconcile);
}

fn save(key: &str, value: serde_json::Value) {
    if let Some(path) = themes::store_path()
        && let Err(err) = themes::write_key(&path, key, value)
    {
        eprintln!("gentle-shell-gpui: could not save Gentle Dot's bubble: {err}");
    }
}

fn reconcile(cx: &mut App) {
    let state = cx.global_mut::<State>();
    if !state.wanted {
        if let Some(open) = state.window.take() {
            let _ = open.update(cx, |_, window, _| window.remove_window());
        }
        return;
    }
    if state.opening || state.window.is_some() {
        return;
    }
    state.opening = true;
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, size(px(SIDE), px(SIDE)), cx)),
        titlebar: None,
        window_background: themes::window_background(),
        // Above other windows, with no taskbar button.
        kind: WindowKind::PopUp,
        focus: false,
        is_resizable: false,
        is_minimizable: false,
        app_id: Some("dev.gentle-shell.gpui".into()),
        ..Default::default()
    };
    let opening = gpui_kit::open_window(options, cx, |window, cx| {
        window.set_window_title("Gentle Dot");
        cx.new(|cx| Bubble::new(window, cx))
    });
    cx.spawn(async move |cx| {
        let opened = opening.await;
        cx.update(|cx| {
            let state = cx.global_mut::<State>();
            state.opening = false;
            match opened {
                Ok((window, _)) => state.window = Some(window),
                Err(err) => {
                    state.wanted = false;
                    eprintln!("gentle-shell-gpui: could not open Gentle Dot's bubble: {err}");
                }
            }
            // It may have been turned off while opening.
            reconcile(cx);
        });
    })
    .detach();
}

/// Minimize the main window if Dot was in front in it; else bring Dot there,
/// with the same checks as the rose in the sidebar.
fn clicked(in_front: bool, cx: &mut App) {
    let state = cx.global::<State>();
    let (main, minimize) = (state.main, state.minimize);
    let workspace = state.workspace.clone();
    cx.defer(move |cx| {
        let _ = main.update(cx, |_, window, cx| {
            workspace.update(cx, |ws, cx| {
                if in_front && ws.dot_shown() {
                    minimize(window);
                } else {
                    window.activate_window();
                    ws.run_palette_action(PaletteAction::GentleDot, window, cx);
                }
            })
        });
    });
}

impl Workspace {
    fn dot_shown(&self) -> bool {
        self.home.is_none()
            && (self.dot.as_ref())
                .and_then(|bound| self.pane_location(bound.pane))
                .is_some_and(|(space, tab)| {
                    space == self.current && tab == self.spaces[space].active
                })
    }
}

struct Bubble {
    focus: FocusHandle,
    press: Option<Point<Pixels>>,
    dragging: bool,
    /// Whether the main window was in front when the bubble took the focus.
    main_in_front: bool,
    shaped: Option<u32>,
}

impl Bubble {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                let left = cx.global::<State>().main_left;
                this.main_in_front = left.is_some_and(|at| at.elapsed() < JUST_NOW);
            }
        })
        .detach();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            focus,
            press: None,
            dragging: false,
            main_in_front: false,
            shaped: None,
        }
    }

    fn drag(&mut self, event: &MouseMoveEvent, window: &Window, cx: &App) {
        let Some(start) = self.press else { return };
        if event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let dx = f32::from(event.position.x - start.x);
        let dy = f32::from(event.position.y - start.y);
        if self.dragging || dx.hypot(dy) > 3. {
            self.dragging = true;
            native::drag(window, dx, dy, cx);
        }
    }

    fn release(&mut self, window: &Window, cx: &App) {
        if self.press.take().is_some() && self.dragging {
            native::settle(window, cx);
        }
    }
}

impl Render for Bubble {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor().to_bits();
        if self.shaped != Some(scale) {
            native::shape(window, self.shaped.is_none(), cx);
            self.shaped = Some(scale);
        }
        let (moved, released) = (cx.weak_entity(), cx.weak_entity());
        // A captured drag reports points well outside the bubble.
        let pointer = canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble {
                        let _ = moved.update(cx, |this, cx| this.drag(event, window, cx));
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                        let _ = released.update(cx, |this, cx| this.release(window, cx));
                    }
                });
            },
        );
        div()
            .id("dot-bubble")
            .track_focus(&self.focus)
            .role(Role::Button)
            .aria_label(language::text(cx, "workspace.sidebar.dot"))
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_1()
            .border_color(ui::accent().opacity(0.45))
            .bg(ui::screen_bg())
            .hover(|d| d.bg(ui::surface_hover()))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, _| {
                    this.press = Some(event.position);
                    this.dragging = false;
                }),
            )
            .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                // Letting go of a drag is not a click.
                if !this.dragging || matches!(event, ClickEvent::Keyboard(_)) {
                    clicked(std::mem::take(&mut this.main_in_front), cx);
                }
            }))
            .child(img(ROSE.clone()).size(px(40.)))
            .child(pointer.absolute().size_full())
    }
}

#[cfg(test)]
mod tests;
