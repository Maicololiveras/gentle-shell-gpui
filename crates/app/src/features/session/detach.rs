//! Move window-local listeners with the editor. The workspace still owns the
//! agent and its RPC stream; neither is recreated when its presentation moves.
use super::*;

impl SessionView {
    pub(crate) fn detached_window(&self) -> Option<AnyWindowHandle> {
        self.detached.as_ref().map(|_| self.window_handle)
    }

    pub(crate) fn detach_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let home = self.window_handle;
        let chat = window.window_handle();
        let session = cx.weak_entity();
        self.detached = Some(cx.on_window_closed(move |cx, id| {
            if id == home.window_id() {
                cx.defer(move |cx| {
                    let _ = chat.update(cx, |_, window, _| window.remove_window());
                });
            } else if id == chat.window_id() {
                let session = session.clone();
                cx.defer(move |cx| {
                    let _ = home.update(cx, |_, window, cx| {
                        let _ = session.update(cx, |this, cx| {
                            this.detached = None;
                            this.bind_editor(window, cx);
                        });
                    });
                });
            }
        }));
        self.bind_editor(window, cx);
        window.focus(&self.keyboard_target(cx), cx);
    }

    pub(super) fn bind_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.window_handle.window_id() != window.window_handle().window_id() {
            self.window_handle = window.window_handle();
            cx.notify();
            cx.refresh_windows();
        }
        self.editor_subscriptions = vec![
            cx.subscribe_in(
                &self.composer,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { shift: false, .. } => this.submit(window, cx),
                    InputEvent::Change => {
                        // Measured before `sync_tokens`: its renumbering is
                        // the app's rewrite, not typing.
                        let edited_len = this.composer.read(cx).value().len();
                        this.sync_tokens(window, cx);
                        this.voice_provisional_check(cx);
                        this.blow_kiss(edited_len, cx);
                        cx.notify();
                    }
                    InputEvent::Focus | InputEvent::Blur => {
                        this.composer_focused = matches!(event, InputEvent::Focus);
                        if this.composer_focused {
                            this.start_composer_pulse(cx);
                        }
                        cx.notify();
                    }
                    _ => {}
                },
            ),
            cx.subscribe_in(
                &self.dialog_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter {
                        secondary,
                        shift: false,
                    } = event
                    {
                        let submits = match this.extension.dialogs.front().map(|d| &d.method) {
                            Some(UiMethod::Input { .. }) => true,
                            Some(UiMethod::Editor { .. }) => *secondary,
                            _ => false,
                        };
                        if submits {
                            let value = this.dialog_input.read(cx).value().to_string();
                            this.answer_dialog(UiAnswer::Value(value), window, cx);
                        }
                    }
                },
            ),
            // A language chosen later: the composer and the two pickers keep
            // the prompt they were made with until they are given the new one.
            cx.observe_global_in::<language::InterfaceLanguage>(window, |this, window, cx| {
                this.refresh_placeholders(window, cx);
                this.sync_relay(cx);
            }),
        ];
    }
}

#[cfg(test)]
mod tests {
    use super::SessionView;
    use gpui_kit::{AnyWindowHandle, App, AppContext as _, Empty, TestAppContext};

    #[gpui::test]
    fn generated_surface_asks_follow_the_editor_across_windows(cx: &mut TestAppContext) {
        use crate::features::genui::DiagramEvent;

        if crate::features::workspace::isolate_test_homes(
            "features::session::detach::tests::generated_surface_asks_follow_the_editor_across_windows",
        ) {
            return;
        }
        cx.update(gpui_kit::init);
        let home: AnyWindowHandle = cx.add_window(|_, _| Empty).into();
        for created_detached in [false, true] {
            let chat: AnyWindowHandle = cx.add_window(|_, _| Empty).into();
            let (session, surface) = cx.update(|cx| {
                let session = home
                    .update(cx, |_, window, cx| {
                        cx.new(|cx| SessionView::new(std::env::temp_dir(), None, window, cx, false))
                    })
                    .unwrap();
                let create = |handle: AnyWindowHandle, cx: &mut App| {
                    handle
                        .update(cx, |_, window, cx| {
                            session.update(cx, |view, cx| {
                                view.genui.show_todo(cx);
                                view.watch_surfaces(window, cx);
                                view.genui.expanded().unwrap()
                            })
                        })
                        .unwrap()
                };
                let surface = (!created_detached).then(|| create(home, cx));
                chat.update(cx, |_, window, cx| {
                    session.update(cx, |view, cx| {
                        view.detach_chat(window, cx);
                        window.focus(&view.focus_handle, cx);
                    });
                })
                .unwrap();
                let surface = surface.unwrap_or_else(|| create(chat, cx));
                (session, surface)
            });
            cx.update(|cx| surface.emit(DiagramEvent::Ask("first".into()), cx));
            cx.update(|cx| {
                chat.update(cx, |_, window, cx| {
                    let view = session.read(cx);
                    assert!(view.keyboard_target(cx).is_focused(window));
                    assert_eq!(view.composer().read(cx).value().to_string(), "first");
                    window.remove_window();
                })
                .unwrap();
            });
            cx.run_until_parked();
            cx.update(|cx| surface.emit(DiagramEvent::Ask(" second".into()), cx));
            cx.update(|cx| {
                home.update(cx, |_, window, cx| {
                    let view = session.read(cx);
                    assert!(view.keyboard_target(cx).is_focused(window));
                    assert_eq!(view.composer().read(cx).value().to_string(), "first second");
                })
                .unwrap();
            });
        }
    }
}
