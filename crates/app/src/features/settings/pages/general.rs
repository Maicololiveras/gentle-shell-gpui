//! General's Gentle Shell page: the homes and launcher, Gentle Shell's own
//! status and the setup checklist. Its other pages are single sections.

use crate::shared::button::ActionButton;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::*;

use pi_rpc::desktop_rpc::ShellStatus;

use super::super::{
    SettingsView,
    layout::{actions, pending_row, row, section},
    shell_status::{status_rows, warns},
    snapshot::Snapshot,
};
use crate::shared::{language, ui};

pub(super) fn shell(
    view: &SettingsView,
    snapshot: &Snapshot,
    cx: &mut Context<SettingsView>,
) -> Div {
    v_flex()
        .gap_3()
        .child(gentle_shell_section(
            snapshot,
            view.load.probed(),
            view.shell_status.status.as_ref(),
            cx,
        ))
        .child(
            section(
                IconName::CircleCheck,
                language::text(cx, "settings.general.setup.section"),
            )
            .child(view.setup.clone()),
        )
}

/// The homes and launcher, then, when the active agent tab's Shell offers
/// `get_status`, what `/gentle:status` reports and whether it warns.
/// Until the launcher's probe answers, its rows say they are checking.
fn gentle_shell_section(
    snapshot: &Snapshot,
    probed: bool,
    status: Option<&ShellStatus>,
    cx: &App,
) -> Div {
    let probing = |label| {
        pending_row(label, language::text(cx, "settings.general.shell.checking")).into_any_element()
    };
    section(IconName::SquareTerminal, "Gentle Shell")
        .child(if probed {
            row(
                language::text(cx, "settings.general.shell.home"),
                if snapshot.home_mode.is_empty() {
                    snapshot.agent.display().to_string()
                } else {
                    snapshot.home_mode.clone()
                },
            )
            .into_any_element()
        } else {
            probing(language::text(cx, "settings.general.shell.home"))
        })
        .child(row(
            language::text(cx, "settings.general.shell.agent_dir"),
            snapshot.agent.display().to_string(),
        ))
        .child(row(
            language::text(cx, "settings.general.shell.config_dir"),
            snapshot.config.display().to_string(),
        ))
        .child(if probed {
            row(
                language::text(cx, "settings.general.shell.launcher"),
                snapshot
                    .launcher
                    .as_ref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_else(|| language::text(cx, "settings.general.shell.not_found")),
            )
            .into_any_element()
        } else {
            probing(language::text(cx, "settings.general.shell.launcher"))
        })
        .children(status.map(|status| status_block(status, cx)))
        .child(
            actions()
                .mt_2()
                .child({
                    let dir = snapshot.agent.clone();
                    ActionButton::new("open-agent-dir")
                        .secondary()
                        .small()
                        .icon(Icon::new(IconName::FolderOpen))
                        .label(language::text(cx, "settings.general.shell.open_agent_dir"))
                        .on_click(move |_, _, cx| cx.open_url(&format!("file://{}", dir.display())))
                })
                .child({
                    let dir = snapshot.config.clone();
                    ActionButton::new("open-config-dir")
                        .secondary()
                        .small()
                        .icon(Icon::new(IconName::FolderOpen))
                        .label(language::text(cx, "settings.general.shell.open_config_dir"))
                        .on_click(move |_, _, cx| cx.open_url(&format!("file://{}", dir.display())))
                }),
        )
}

/// `/gentle:status`'s facts: a chip with its severity, then one row each.
/// A warning points at `/gentle:doctor`, which repairs from a session.
fn status_block(status: &ShellStatus, cx: &App) -> Div {
    let warning = warns(status);
    v_flex()
        .child(
            h_flex()
                .pt_3()
                .pb_1()
                .gap_2()
                .child(ui::section_label(language::text(
                    cx,
                    "settings.general.status.section",
                )))
                .child(if warning {
                    ui::chip(
                        language::text(cx, "settings.general.status.needs_attention"),
                        ui::warning(),
                    )
                } else {
                    ui::chip(
                        language::text(cx, "settings.general.status.ok"),
                        ui::success(),
                    )
                })
                .children(warning.then(|| {
                    div()
                        .text_xs()
                        .text_color(ui::muted())
                        .child(language::text(cx, "settings.general.status.doctor_hint"))
                })),
        )
        .children(
            status_rows(status, &|key| language::text(cx, key))
                .into_iter()
                .map(|(label, value)| row(label, value)),
        )
}

pub(super) fn gentle_dot(cx: &mut Context<SettingsView>) -> Div {
    use super::super::layout::{Tone, note, section_described, setting, switch};
    use super::super::{McpBlock, navigation::SettingsPage};
    use crate::features::companion;
    use language::text;
    let Some(dot) = companion::preferences(cx) else {
        return v_flex();
    };
    let mut page = section(IconName::Sparkles, text(cx, "dot.window"))
        .child(div().pb_3().child(dot.modes))
        .child(setting(text(cx, "dot.style"), None, dot.styles))
        .child(setting(
            text(cx, "dot.privacy"),
            Some(text(cx, "dot.privacyHelp").into()),
            switch("dot-privacy", dot.private, |on, _, cx| {
                companion::presentation(*on, cx)
            }),
        ))
        .child(setting(
            text(cx, "dot.avatar"),
            Some(text(cx, "dot.limits").into()),
            dot.avatar,
        ));
    if dot.private {
        page = page.child(note(Tone::Info, text(cx, "dot.hidden")));
    }
    if dot.failed {
        page = page.child(note(Tone::Danger, text(cx, "dot.error")));
    }
    let mut links = h_flex().gap_2().flex_wrap();
    for (id, label, block) in [
        ("dot-link-servers", "dot.link_servers", McpBlock::Servers),
        (
            "dot-link-connectors",
            "dot.link_connectors",
            McpBlock::Connectors,
        ),
        (
            "dot-link-permissions",
            "dot.link_permissions",
            McpBlock::Permissions,
        ),
    ] {
        links = links.child(
            ActionButton::new(id)
                .debug_selector(move || id.to_owned())
                .small()
                .secondary()
                .label(text(cx, label))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.navigate_to(SettingsPage::IntegrationsMcp, cx);
                    this.mcp_jump =
                        Some((block, ScrollAnchor::for_handle(this.body_scroll.clone())));
                })),
        );
    }
    v_flex()
        .gap_3()
        .child(links)
        .child(page)
        .child(
            section_described(
                IconName::Sparkles,
                text(cx, "dot.memory"),
                text(cx, "dot.memory_help"),
            )
            .child(companion::memory::Settings)
            .child(crate::features::bots::dot_roster_settings(cx)),
        )
        .child(
            section_described(
                IconName::Shield,
                text(cx, "dot.permissions"),
                text(cx, "dot.permissions_help"),
            )
            .child(companion::permissions::settings(cx)),
        )
}
