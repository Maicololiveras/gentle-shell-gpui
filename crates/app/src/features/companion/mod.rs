//! An optional second GPUI surface. Never owns the workspace or its agents.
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
    main: AnyWindowHandle,
    dot: Option<AnyWindowHandle>,
    opening: bool,
    wanted: Mode,
    failed: bool,
    minimize: fn(&Window),
}
impl Global for Surfaces {}

pub fn install(main: AnyWindowHandle, cx: &mut App) {
    cx.set_global(Surfaces {
        main,
        dot: None,
        opening: false,
        wanted: Mode::Main,
        failed: false,
        minimize: Window::minimize_window,
    });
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
    .detach();
}

fn remove(dot: AnyWindowHandle, cx: &mut App) {
    let _ = dot.update(cx, |_, window, _| window.remove_window());
}

fn request(mode: Mode, cx: &mut App) {
    let state = cx.global_mut::<Surfaces>();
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
        cx.global_mut::<Surfaces>().opening = true;
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, compact(), cx)),
            titlebar: None,
            is_minimizable: false,
            app_id: Some("dev.gentle-shell.gpui".into()),
            ..Default::default()
        };
        let opening =
            gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| Dot { expanded: false }));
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
    size(px(112.), px(72.))
}

pub fn settings(cx: &App) -> Div {
    let mut page = v_flex()
        .gap_3()
        .child(ui::section_label(text(cx, "dot.title")))
        .child(text(cx, "dot.description"));
    let Some(state) = cx.try_global::<Surfaces>() else {
        return page;
    };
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
    page = page.child(row);
    if state.failed {
        page = page.child(text(cx, "dot.error"));
    }
    page
}

struct Dot {
    expanded: bool,
}

impl Render for Dot {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bar = h_flex()
            .justify_center()
            .gap_1()
            .flex_none()
            .child(
                div()
                    .size(px(16.))
                    .rounded_full()
                    .bg(ui::petal())
                    .on_mouse_down(MouseButton::Left, |_, w, _| w.start_window_move()),
            )
            .child(
                ActionButton::new("dot-toggle")
                    .icon(gpui_kit::assets::IconName::Sparkles)
                    .tooltip(text(cx, "dot.toggle"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.expanded = !this.expanded;
                        window.resize(if this.expanded {
                            size(px(360.), px(440.))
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
            .bg(ui::panel())
            .text_color(ui::fg())
            .justify_center()
            .gap_2()
            .child(bar);
        if self.expanded {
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
                cx.new(|_| Dot { expanded: true })
            })
        });
        let (main, view) = cx.foreground_executor().block_test(task).unwrap();
        let original = view.downgrade();
        drop(view);
        cx.update(|cx| {
            install(main, cx);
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
            assert_eq!(cx.windows().len(), 1);
            cx.global_mut::<Surfaces>().wanted = Mode::Bubble;
            finish_open(None, cx);
            assert!(cx.global::<Surfaces>().failed);
            assert!(original.upgrade().is_some());
        });
    }
}
