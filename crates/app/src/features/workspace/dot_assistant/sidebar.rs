use gpui_kit::*;

use super::{Recovery, Workspace};
use crate::features::companion::Identity;

impl Workspace {
    pub(in crate::features::workspace) fn open_dot_from_sidebar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(lookup) = self.dot_recovery(cx) else {
            self.reveal_dot_assistant(None, window, cx);
            return;
        };

        // Don't take focus back after the user navigates during the history scan.
        let origin = self.space().map(|space| space.id);
        let pane = self.focused_pane();
        cx.spawn_in(window, async move |this, cx| {
            let Some(recovery) = lookup.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                if this.space().map(|space| space.id) == origin && this.focused_pane() == pane {
                    this.reveal_dot_assistant(Some(recovery), window, cx);
                }
            });
        })
        .detach();
    }

    fn reveal_dot_assistant(
        &mut self,
        recovery: Option<Recovery>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.open_dot_assistant(recovery, window, cx) else {
            return;
        };
        if !self.is_dot_assistant(&session, cx) {
            return;
        }
        self.dot_composer(session.entity_id(), window, cx);
        if let Some(chat) = session.read(cx).detached_window() {
            // Closing the floating window rebinds the same editor to its home.
            let target = Identity::of(&session, cx);
            cx.defer(move |cx| {
                if Identity::of(&session, cx) == target
                    && session.read(cx).detached_window().map(|w| w.window_id())
                        == Some(chat.window_id())
                {
                    let _ = chat.update(cx, |_, window, _| window.remove_window());
                }
            });
        }
    }
}
