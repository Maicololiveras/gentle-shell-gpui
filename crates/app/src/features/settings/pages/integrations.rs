//! Integrations' MCP servers and Maestro pages (Maestro with a way to the
//! devices it tests on). Music and Tower are single sections.

use crate::shared::button::ActionButton;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::*;

use super::super::{
    SettingsView,
    layout::{Tone, note, section, setting, switch},
    navigation::SettingsPage,
    snapshot::Snapshot,
};
use crate::shared::language;

fn mcp_access(cx: &App) -> Div {
    use crate::features::companion::permissions::{McpTools, mcp_rules, set_mcp_access};
    let mut panel = section(
        IconName::Settings,
        language::text(cx, "settings.mcp.access"),
    );
    let Some(rules) = mcp_rules() else {
        return panel.child(language::text(cx, "settings.mcp.unavailable"));
    };
    let observed = cx.try_global::<McpTools>();
    let mut tools = observed.map(|seen| seen.names.clone()).unwrap_or_default();
    tools.extend(rules.keys().filter(|k| k.as_str() != "*").cloned());
    for (index, tool) in std::iter::once("*".to_owned()).chain(tools).enumerate() {
        let access = rules.get(&tool).copied().unwrap_or_default();
        let mut controls = h_flex().gap_3().flex_wrap();
        for (label, dot, on) in [("GPUI", false, access.gpui), ("Dot", true, access.dot)] {
            let name = tool.clone();
            controls = controls.child(h_flex().gap_1().child(label).child(switch(
                (label, index),
                on,
                move |value, _, cx| set_mcp_access(&name, dot, *value, cx),
            )));
        }
        let title = if tool == "*" {
            language::text(cx, "settings.mcp.all")
        } else {
            tool
        };
        panel = panel.child(setting(title, None, controls));
    }
    if observed.is_some_and(|seen| seen.save_failed) {
        panel = panel.child(language::text(cx, "dot.permission_save_error"));
    }
    panel.child(note(Tone::Info, language::text(cx, "settings.mcp.help")))
}

pub(super) fn mcp(
    snapshot: &Snapshot,
    jump: Option<&(super::super::McpBlock, ScrollAnchor)>,
    cx: &mut Context<SettingsView>,
) -> Div {
    use super::super::McpBlock;
    let anchor = |block| {
        jump.filter(|(target, _)| *target == block)
            .map(|(_, anchor)| anchor.clone())
    };
    v_flex()
        .gap_3()
        .child(
            v_flex()
                .id("mcp-servers")
                .anchor_scroll(anchor(McpBlock::Servers))
                .gap_2()
                .child(
                    h_flex().child(
                        ActionButton::new("mcp-add")
                            .debug_selector(|| "mcp-add".to_owned())
                            .label(language::text(cx, "settings.mcp.add"))
                            .disabled(snapshot.mcp_unreadable)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.mcp_jump = Some((
                                    McpBlock::Register,
                                    ScrollAnchor::for_handle(this.body_scroll.clone()),
                                ));
                                cx.notify();
                            })),
                    ),
                )
                .child(connectors::inventory(snapshot, cx)),
        )
        .child(
            div()
                .id("mcp-registration")
                .anchor_scroll(anchor(McpBlock::Register))
                .child(connectors::Registration(None)),
        )
        .child(
            connectors::setup(snapshot, cx)
                .id("mcp-connectors")
                .anchor_scroll(anchor(McpBlock::Connectors)),
        )
        .child(
            mcp_access(cx)
                .id("mcp-permissions")
                .anchor_scroll(anchor(McpBlock::Permissions)),
        )
}

use super::super::connection;
mod connectors;
pub(crate) use connectors::request_mcp_registration;

#[cfg(test)]
mod connector_tests;

pub(super) fn maestro(view: &SettingsView, cx: &mut Context<SettingsView>) -> Div {
    v_flex().gap_3().child(view.maestro_section(cx)).child(
        h_flex().child(
            ActionButton::new("integrations-device-settings")
                .secondary()
                .small()
                .icon(Icon::new(IconName::Smartphone))
                .label(language::text(cx, "settings.integrations.devices"))
                .on_click(
                    cx.listener(|this, _, _, cx| {
                        this.navigate_to(SettingsPage::DevicesDevices, cx)
                    }),
                ),
        ),
    )
}
