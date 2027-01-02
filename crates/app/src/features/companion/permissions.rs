//! Host-only consent for Dot actions. Never change the agent's permission mode.

use crate::shared::{button::ActionButton, language::text, themes, ui};
pub(crate) use gentle_core::dot_permissions::Policy;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;
use std::cell::Cell;
use std::rc::{Rc, Weak};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ActionKind {
    ListSessions,
    SendMessage,
    ListBots,
    CreateBot,
    ListAssignments,
    SubmitAssignment,
    StartAssignment,
    ReadSchedule,
    SetSchedule,
}

impl ActionKind {
    // Separate store keys let the settings writer merge just the action clicked.
    fn key(self) -> &'static str {
        match self {
            Self::ListSessions => "gentleDotListSessions",
            Self::SendMessage => "gentleDotSendMessage",
            Self::ListBots => "gentleDotListBots",
            Self::CreateBot => "gentleDotCreateBot",
            Self::ListAssignments => "gentleDotListAssignments",
            Self::SubmitAssignment => "gentleDotSubmitAssignment",
            Self::StartAssignment => "gentleDotStartAssignment",
            Self::ReadSchedule => "gentleDotReadSchedule",
            Self::SetSchedule => "gentleDotSetSchedule",
        }
    }

    /// Hands work to an agent, which can use any connector on its own.
    pub(super) fn delegates(self) -> bool {
        matches!(
            self,
            Self::SendMessage | Self::SubmitAssignment | Self::StartAssignment | Self::SetSchedule
        )
    }
}

pub(crate) fn label(kind: ActionKind, cx: &App) -> String {
    match kind {
        ActionKind::ListSessions => text(cx, "dot.list_sessions"),
        ActionKind::SendMessage => text(cx, "dot.send_message"),
        ActionKind::ListBots => text(cx, "dot.list_bots"),
        ActionKind::CreateBot => text(cx, "dot.create_bot"),
        ActionKind::ListAssignments => text(cx, "dot.list_assignments"),
        ActionKind::SubmitAssignment => text(cx, "dot.submit_assignment"),
        ActionKind::StartAssignment => text(cx, "dot.start_assignment"),
        ActionKind::ReadSchedule => text(cx, "dot.read_schedule"),
        ActionKind::SetSchedule => text(cx, "dot.set_schedule"),
    }
}

/// Read again at authorization time, even if the settings page is still open.
pub(crate) fn policy(kind: ActionKind, _cx: &App) -> Policy {
    themes::store_path()
        .and_then(|path| themes::read_key(&path, kind.key()))
        .as_ref()
        .map(Policy::from_json)
        .unwrap_or_default()
}

// These switches only restrict access. Enabling a tool never grants consent.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct McpAccess {
    pub gpui: bool,
    pub dot: bool,
}

impl Default for McpAccess {
    fn default() -> Self {
        Self {
            gpui: true,
            dot: true,
        }
    }
}

#[derive(Default)]
pub(crate) struct McpTools {
    pub names: std::collections::BTreeSet<String>,
    pub save_failed: bool,
    pending: Vec<Pending>,
}
impl Global for McpTools {}

pub(super) fn observe_mcp(tool: &str, cx: &mut App) {
    let tools = cx.default_global::<McpTools>();
    if tools.names.contains(tool) {
        return;
    }
    // Bound discovery without hiding new requests. Saved rules stay visible independently.
    if tools.names.len() >= 512 {
        tools.names.pop_first();
    }
    tools.names.insert(tool.to_owned());
    cx.refresh_windows();
}

struct Pending {
    kind: Option<ActionKind>,
    tool: Option<String>,
    dot: bool,
    valid: Weak<Cell<bool>>,
}

impl Pending {
    fn blocked_by(&self, disabled: &str, dot: bool) -> bool {
        if self.dot != dot {
            return false;
        }
        if let Some(kind) = self.kind {
            return kind.delegates();
        }
        let tool = self.tool.as_deref().unwrap_or("gentle_register_mcp");
        tool != "orchestrator_consult"
            && (disabled == "*" || disabled == tool || super::actions::DELEGATIONS.contains(&tool))
    }
}

// A later re-enable only applies to new requests, never an open prompt.
fn revoke(cx: &mut App, affected: impl Fn(&Pending) -> bool) {
    for call in &cx.default_global::<McpTools>().pending {
        if affected(call)
            && let Some(valid) = call.valid.upgrade()
        {
            valid.set(false);
        }
    }
}

// Keep only weak references: closing a prompt must release its authorization.
pub(super) fn watch(
    kind: Option<ActionKind>,
    tool: Option<&str>,
    dot: bool,
    cx: &mut App,
) -> Rc<Cell<bool>> {
    let valid = Rc::new(Cell::new(true));
    let pending = &mut cx.default_global::<McpTools>().pending;
    pending.retain(|call| call.valid.strong_count() != 0);
    pending.push(Pending {
        kind,
        tool: tool.map(str::to_owned),
        dot,
        valid: Rc::downgrade(&valid),
    });
    valid
}

// A helper can use any connector independently of the caller.
pub(super) fn delegation_allowed(dot: bool) -> bool {
    mcp_rules().is_some_and(|rules| {
        rules
            .values()
            .all(|rule| if dot { rule.dot } else { rule.gpui })
    })
}

type Rules = std::collections::BTreeMap<String, McpAccess>;
const MCP_KEY: &str = "mcpAccess";

pub(crate) fn mcp_rules() -> Option<Rules> {
    let mut settings = themes::settings_to_update(&themes::store_path()?).ok()?;
    match settings.remove(MCP_KEY) {
        None => Some(Rules::new()),
        Some(value) => {
            // Serde also accepts positional arrays; access switches must be named.
            if !value
                .as_object()?
                .values()
                .all(serde_json::Value::is_object)
            {
                return None;
            }
            serde_json::from_value(value).ok()
        }
    }
}

pub(super) fn mcp_allowed(tool: &str, dot: bool) -> bool {
    let Some(rules) = mcp_rules() else {
        return false;
    };
    ["*", tool].into_iter().all(|key| {
        let access = rules.get(key).copied().unwrap_or_default();
        if dot { access.dot } else { access.gpui }
    })
}

pub(crate) fn set_mcp_access(tool: &str, dot: bool, enabled: bool, cx: &mut App) {
    let saved = mcp_rules().and_then(|mut rules| {
        let access = rules.entry(tool.to_owned()).or_default();
        if dot {
            access.dot = enabled;
        } else {
            access.gpui = enabled;
        }
        themes::write_key(
            &themes::store_path()?,
            MCP_KEY,
            serde_json::to_value(rules).ok()?,
        )
        .ok()
    });
    cx.default_global::<McpTools>().save_failed = saved.is_none();
    if saved.is_some() && !enabled {
        revoke(cx, |call| call.blocked_by(tool, dot));
    }
    cx.refresh_windows();
}

struct SaveError(Option<ActionKind>);
impl Global for SaveError {}

pub(crate) fn save(kind: ActionKind, choice: Policy, cx: &mut App) {
    let saved = themes::store_path()
        .is_some_and(|path| themes::write_key(&path, kind.key(), choice.to_json()).is_ok());
    if saved && choice == Policy::Deny {
        revoke(cx, |call| call.kind == Some(kind));
    }
    cx.set_global(SaveError((!saved).then_some(kind)));
    cx.refresh_windows();
}

use gentle_core::dot_permissions::Features;
const FEATURES: &str = "gentleDotDedicatedFeatures";

pub(super) fn features(dedicated: bool) -> Features {
    themes::store_path()
        .and_then(|path| themes::read_key(&path, FEATURES))
        .map(|value| Features::read(&value, dedicated))
        .unwrap_or_default()
}

struct FeatureSaveFailed(bool);
impl Global for FeatureSaveFailed {}

fn choose_feature(memory: bool, enabled: bool, cx: &mut App) {
    let mut next = features(true);
    if memory {
        next.memory = enabled;
    } else {
        next.delegate = enabled;
    }
    let saved = themes::store_path()
        .is_some_and(|path| themes::write_key(&path, FEATURES, serde_json::json!(next)).is_ok());
    if saved && cx.has_global::<super::Surfaces>() {
        let state = cx.global_mut::<super::Surfaces>();
        state.privacy_epoch = state.privacy_epoch.wrapping_add(1);
        state.revision = state.revision.wrapping_add(1);
    }
    cx.set_global(FeatureSaveFailed(!saved));
    cx.refresh_windows();
}

pub(crate) fn settings(cx: &App) -> Div {
    use ActionKind::*;
    let failed = cx.try_global::<SaveError>().and_then(|error| error.0);
    let mut rows = v_flex().min_w_0().gap_3();
    let current = features(true);
    for (memory, key, enabled) in [
        (true, "dot.work_memory", current.memory),
        (false, "dot.delegate_sessions", current.delegate),
    ] {
        let mut buttons = h_flex().gap_1();
        for (value, label) in [(false, "dot.feature_off"), (true, "dot.feature_on")] {
            let button = ActionButton::new((key, usize::from(value)))
                .small()
                .label(text(cx, label))
                .on_click(move |_, _, cx| choose_feature(memory, value, cx));
            buttons = buttons.child(if enabled == value {
                button.primary()
            } else {
                button.secondary()
            });
        }
        rows = rows.child(
            h_flex()
                .min_w_0()
                .flex_wrap()
                .justify_between()
                .gap_2()
                .child(div().text_sm().text_color(ui::fg()).child(text(cx, key)))
                .child(buttons),
        );
    }
    if cx
        .try_global::<FeatureSaveFailed>()
        .is_some_and(|state| state.0)
    {
        rows = rows.child(
            div()
                .text_xs()
                .text_color(ui::danger())
                .child(text(cx, "dot.permission_save_error")),
        );
    }
    for (index, kind) in [
        ListSessions,
        SendMessage,
        ListBots,
        CreateBot,
        ListAssignments,
        SubmitAssignment,
        StartAssignment,
        ReadSchedule,
        SetSchedule,
    ]
    .into_iter()
    .enumerate()
    {
        let current = policy(kind, cx);
        let mut choices = h_flex().min_w_0().flex_wrap().gap_1();
        for (choice, key) in [
            (Policy::Allow, "dot.always_allow"),
            (Policy::Ask, "dot.always_ask"),
            (Policy::Deny, "dot.action_deny"),
        ] {
            let button = ActionButton::new((key, index))
                .small()
                .label(text(cx, key))
                .on_click(move |_, _, cx| save(kind, choice, cx));
            choices = choices.child(if current == choice {
                button.primary()
            } else {
                button.secondary()
            });
        }
        rows = rows.child(
            h_flex()
                .min_w_0()
                .flex_wrap()
                .justify_between()
                .gap_2()
                .child(div().text_sm().text_color(ui::fg()).child(label(kind, cx)))
                .child(choices),
        );
        if failed == Some(kind) {
            rows = rows.child(
                div()
                    .text_xs()
                    .text_color(ui::danger())
                    .child(text(cx, "dot.permission_save_error")),
            );
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::{
        ActionKind, MCP_KEY, Policy, mcp_allowed, policy, save, set_mcp_access, themes, watch,
    };
    use gpui_kit::TestAppContext;

    #[gpui::test]
    fn dedicated_permissions_reload_and_revoke_separately(cx: &mut TestAppContext) {
        if crate::features::workspace::isolate_test_homes(
            "features::companion::permissions::tests::dedicated_permissions_reload_and_revoke_separately",
        ) {
            return;
        }
        use super::{Features, choose_feature, features};
        assert_eq!(features(true), Features::default());
        for (memory, enabled, expected_memory, delegate) in [
            (true, true, true, false),
            (false, true, true, true),
            (true, false, false, true),
            (false, false, false, false),
        ] {
            cx.update(|cx| choose_feature(memory, enabled, cx));
            assert_eq!(
                features(true),
                Features {
                    memory: expected_memory,
                    delegate
                }
            );
            assert_eq!(features(false), Features::default());
            cx.update(|cx| assert_eq!(policy(ActionKind::SendMessage, cx), Policy::Ask));
        }
    }

    #[gpui::test]
    fn mcp_access_preserves_other_settings_on_reload(cx: &mut TestAppContext) {
        if crate::features::workspace::isolate_test_homes(
            "features::companion::permissions::tests::mcp_access_preserves_other_settings_on_reload",
        ) {
            return;
        }
        let path = themes::store_path().unwrap();
        let tool = "mcp__mail__read";
        themes::write_key(&path, "language", serde_json::json!("es")).unwrap();
        cx.update(|cx| set_mcp_access("mcp__mail__send", true, false, cx));
        for (dot, enabled, expected_gpui, expected_dot) in [
            (false, false, false, true),
            (true, false, false, false),
            (false, true, true, false),
            (true, true, true, true),
        ] {
            cx.update(|cx| set_mcp_access(tool, dot, enabled, cx));
            assert_eq!(mcp_allowed(tool, false), expected_gpui);
            assert_eq!(mcp_allowed(tool, true), expected_dot);
            assert!(!mcp_allowed("mcp__mail__send", true));
            assert!(mcp_allowed("mcp__mail__send", false));
            assert_eq!(themes::settings_to_update(&path).unwrap()["language"], "es");
        }
    }

    #[gpui::test]
    fn a_connector_turned_off_cancels_open_work_for_other_agents(cx: &mut TestAppContext) {
        if crate::features::workspace::isolate_test_homes(
            "features::companion::permissions::tests::a_connector_turned_off_cancels_open_work_for_other_agents",
        ) {
            return;
        }
        use ActionKind::*;
        cx.update(|cx| {
            for (kind, cancels) in [
                (ListSessions, false),
                (SendMessage, true),
                (ListBots, false),
                (CreateBot, false),
                (ListAssignments, false),
                (SubmitAssignment, true),
                (StartAssignment, true),
                (ReadSchedule, false),
                (SetSchedule, true),
            ] {
                let open = watch(Some(kind), None, true, cx);
                // Ordinary chats have their own switch.
                set_mcp_access("mcp__mail__send", false, false, cx);
                assert!(open.get(), "{kind:?}");
                set_mcp_access("mcp__mail__send", true, false, cx);
                set_mcp_access("mcp__mail__send", true, true, cx);
                assert_eq!(open.get(), !cancels, "{kind:?}");
            }
        });
    }

    #[gpui::test]
    fn pending_action_cannot_revive_after_deny_then_ask(cx: &mut TestAppContext) {
        if crate::features::workspace::isolate_test_homes(
            "features::companion::permissions::tests::pending_action_cannot_revive_after_deny_then_ask",
        ) {
            return;
        }
        cx.update(|cx| {
            let kind = ActionKind::SendMessage;
            let pending = watch(Some(kind), None, true, cx);
            let other = watch(Some(ActionKind::ListSessions), None, true, cx);
            save(kind, Policy::Deny, cx);
            save(kind, Policy::Ask, cx);
            assert_eq!(policy(kind, cx), Policy::Ask);
            assert!(!pending.get());
            assert!(other.get());
        });
    }

    #[gpui::test]
    fn malformed_mcp_access_is_not_overwritten(cx: &mut TestAppContext) {
        if crate::features::workspace::isolate_test_homes(
            "features::companion::permissions::tests::malformed_mcp_access_is_not_overwritten",
        ) {
            return;
        }
        let path = themes::store_path().unwrap();
        let tool = "mcp__mail__read";
        for invalid in [
            serde_json::json!({"*":{"gpui":"no","dot":true}}),
            serde_json::json!({"*":[true,true]}),
        ] {
            themes::write_key(&path, MCP_KEY, invalid).unwrap();
            let before = std::fs::read(&path).unwrap();
            assert!(!mcp_allowed(tool, false));
            assert!(!mcp_allowed(tool, true));
            cx.update(|cx| set_mcp_access(tool, false, true, cx));
            assert_eq!(std::fs::read(&path).unwrap(), before);
        }
    }
}
