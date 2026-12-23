use super::*;
use crate::features::companion::avatar;
use crate::features::memory::DOT_PROJECT;

impl Workspace {
    pub(super) fn dot_sidebar_entry(
        &self,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let size = if compact { 24. } else { 32. };
        v_flex()
            .id("dot-sidebar-entry")
            .debug_selector(|| "dot-sidebar-entry".into())
            .flex_none()
            .w_full()
            .items_center()
            .py_1()
            .gap_1()
            .rounded_md()
            .cursor_pointer()
            .hover(|d| d.bg(ui::surface_hover()))
            .when(compact && !self.popups_open(), |d| {
                d.tooltip(|window, cx| ui::tooltip(DOT_PROJECT).build(window, cx))
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    let workspace = cx.entity().downgrade();
                    this.open_owned_menu(
                        "dot-sidebar-menu",
                        event.position,
                        move |menu, _, cx| {
                            let menu = menu.item(
                                PopupMenuItem::new(language::text(cx, "dot.quick_chat")).on_click(
                                    move |_, window, cx| {
                                        let _ = workspace.update(cx, |this, cx| {
                                            this.open_dot_from_sidebar(window, cx);
                                        });
                                    },
                                ),
                            );
                            crate::features::companion::sidebar_options(menu, cx)
                        },
                        window,
                        cx,
                    );
                }),
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_dot_from_sidebar(window, cx);
            }))
            .child(img(avatar::workspace_image(cx)).size(rems(size / 16.)))
            .when(!compact, |d| {
                d.child(
                    div()
                        .relative()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ui::fg())
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .top(px(1.))
                                .text_color(ui::accent().opacity(0.45))
                                .child(DOT_PROJECT),
                        )
                        .child(div().relative().child(DOT_PROJECT)),
                )
            })
            .test_support()
    }
}
