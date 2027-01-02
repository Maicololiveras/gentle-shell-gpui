//! Consent for agent-initiated actions belongs to the desktop, never the model.
use super::{
    inventory,
    permissions::{self, ActionKind, Policy},
    persona,
};
use crate::platform::instance::{DotReply, DotRequest};
use crate::{
    features::{
        bots::dot::{self, BotAction},
        session::{DotTarget, SessionView},
    },
    shared::language::text,
};
use gentle_core::dot_permissions::Features;
use gpui_kit::{App, Entity, PromptButton, PromptLevel};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{fmt::Write as _, time::Instant};

mod tasks;
use tasks::TaskMemory;

#[derive(Deserialize)]
#[serde(untagged)]
enum Action {
    Memory(TaskMemory),
    Session(SessionAction),
    Bot(BotAction),
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum SessionAction {
    ListSessions {},
    SendMessage {
        session: String,
        text: String,
    },
    RegisterMcp {
        name: String,
        url: String,
        dot: bool,
    },
    ConfirmMcp(Call),
    ConfirmDelegation(Call),
}

/// Tools that hand work to another Pi process (`DELEGATIONS` in the extension).
/// Only orchestrator_consult runs without tools.
pub(super) const DELEGATIONS: [&str; 6] = [
    "subagent_run",
    "subagent_continue",
    "subagent_send_message",
    "subagent_reply",
    "orchestrator_send_message",
    "orchestrator_consult",
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Call {
    tool: String,
    call_id: String,
    dot: bool,
    arguments: Option<Arguments>,
}

impl Call {
    fn delegation(&self) -> bool {
        DELEGATIONS.contains(&self.tool.as_str())
    }

    fn valid(&self, delegation: bool, arguments: Option<&Value>) -> bool {
        if [&self.tool, &self.call_id]
            .iter()
            .any(|s| s.is_empty() || s.len() > 256 || !s.bytes().all(|b| b.is_ascii_graphic()))
        {
            return false;
        }
        let known = if delegation {
            self.delegation() && (self.dot || self.tool != "orchestrator_consult")
        } else {
            matches!(
                self.tool.as_str(),
                "list_mcp_resources" | "list_mcp_resource_templates" | "read_mcp_resource"
            ) || self
                .tool
                .strip_prefix("mcp__")
                .and_then(|s| s.split_once("__"))
                .is_some_and(|(server, operation)| !server.is_empty() && !operation.is_empty())
        };
        // Require an object, not serde's positional struct form. Ordinary
        // calls carry no arguments at all, not even a null placeholder.
        known
            && if self.dot {
                arguments.is_some_and(Value::is_object)
                    && self.arguments.as_ref().is_some_and(Arguments::bounded)
            } else {
                arguments.is_none()
            }
    }

    fn allowed(&self) -> bool {
        if self.delegation() {
            self.tool == "orchestrator_consult" || permissions::delegation_allowed(self.dot)
        } else {
            permissions::mcp_allowed(&self.tool, self.dot)
        }
    }
}

/// Columns of a quoted line. Native dialogs wrap wider ones, and what wraps
/// would lose its mark.
const LINE: usize = 48;
/// Columns of all arguments together: a native dialog doesn't scroll.
const ARGUMENTS: usize = 960;
/// Columns every argument gets, however many there are.
const ARGUMENT: usize = 60;
const FIELDS: usize = 16;

/// A tool call's arguments as the extension cut them: each one's name, its
/// JSON, and whether either lost its end.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Arguments {
    fields: Vec<(String, String, bool)>,
    /// There were more than these.
    more: bool,
}

impl Arguments {
    fn bounded(&self) -> bool {
        self.fields.len() <= FIELDS
            && self.fields.iter().all(|(name, value, _)| {
                name.encode_utf16().count() <= 64 && value.encode_utf16().count() <= 1000
            })
    }
}

/// The text of the prompt for `tool`: what is allowed (`intro`, the app's own
/// words), then who asks what.
fn details(intro: &'static str, tool: &str, arguments: &Arguments, cx: &App) -> String {
    let mut out = text(cx, intro);
    let mut quote = |label: &'static str, lines: &[String]| {
        let _ = write!(out, "\n\n{}", text(cx, label));
        for line in lines {
            out.push_str("\n│ ");
            out.push_str(line);
        }
    };
    let connector = tool
        .strip_prefix("mcp__")
        .and_then(|name| name.split_once("__"));
    if let Some((server, _)) = connector {
        quote("dot.consent_server", &quoted(server, usize::MAX).0);
    }
    let tool = connector.map_or(tool, |(_, operation)| operation);
    quote("dot.consent_tool", &quoted(tool, usize::MAX).0);
    if arguments.fields.is_empty() && !arguments.more {
        let _ = write!(out, "\n\n{}", text(cx, "dot.consent_no_arguments"));
        return out;
    }
    let share = (ARGUMENTS / arguments.fields.len().max(1)).max(ARGUMENT);
    let mut truncated = arguments.more;
    let mut lines = Vec::new();
    for (name, value, cut) in &arguments.fields {
        let (shown, short) = quoted(&format!("{name}: {value}"), share);
        truncated |= *cut || short;
        lines.extend(shown);
    }
    quote("dot.consent_arguments", &lines);
    if truncated {
        let _ = write!(out, "\n\n{}", text(cx, "dot.consent_truncated"));
    }
    out
}

/// `text` in lines of at most [`LINE`] columns and `limit` in all, and
/// whether that left some of it out.
fn quoted(text: &str, limit: usize) -> (Vec<String>, bool) {
    let mut lines = vec![String::new()];
    let (mut width, mut total) = (0, 0);
    for c in text.chars() {
        let shown = if hidden(c) {
            format!("\\u{{{:x}}}", c as u32)
        } else {
            c.to_string()
        };
        // Anything outside ASCII may take two columns.
        let columns = if c.is_ascii() || hidden(c) {
            shown.len()
        } else {
            2
        };
        if total + columns > limit {
            return (lines, true);
        }
        if width + columns > LINE {
            lines.push(String::new());
            width = 0;
        }
        lines.last_mut().expect("a line").push_str(&shown);
        width += columns;
        total += columns;
    }
    (lines, false)
}

/// Characters that break a line, reorder text around them or show nothing.
fn hidden(c: char) -> bool {
    c.is_control()
        || (c.is_whitespace() && c != ' ')
        || matches!(c,
            '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
            | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}'
            | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{1d173}'..='\u{1d17a}'
            | '\u{e0000}'..='\u{e0fff}')
}

impl Action {
    fn parse(value: Value) -> Result<Self, &'static str> {
        let action = Self::deserialize(&value).map_err(|_| "invalid_action")?;
        if let Action::Session(SessionAction::SendMessage { text, .. }) = &action
            && (text.trim().is_empty() || !SessionView::dot_plain_text(text))
        {
            return Err("plain_text_required");
        }
        if let Action::Session(session) = &action {
            let arguments = value.get("arguments");
            match session {
                SessionAction::ConfirmMcp(call) if !call.valid(false, arguments) => {
                    return Err("invalid_connector_call");
                }
                SessionAction::ConfirmDelegation(call) if !call.valid(true, arguments) => {
                    return Err("invalid_connector_call");
                }
                _ => {}
            }
        }
        if let Action::Memory(task) = &action
            && !task.valid()
        {
            return Err("invalid_action");
        }
        Ok(action)
    }
}

impl Action {
    /// Whether the dedicated chat's switches leave this action on. Connectors,
    /// bots and registration have their own rules, checked afterwards.
    fn enabled(&self, access: Features) -> bool {
        match self {
            Self::Memory(_) => access.memory,
            Self::Session(
                SessionAction::ListSessions {}
                | SessionAction::SendMessage { .. }
                | SessionAction::ConfirmDelegation(_),
            ) => access.delegate,
            Self::Session(SessionAction::ConfirmMcp(_) | SessionAction::RegisterMcp { .. })
            | Self::Bot(_) => true,
        }
    }
}

fn authorized(original: Policy, current: Policy, confirmed: bool) -> bool {
    original == current && (current == Policy::Allow || (current == Policy::Ask && confirmed))
}

impl Action {
    fn kind(&self) -> Option<ActionKind> {
        Some(match self {
            Self::Session(
                SessionAction::ConfirmMcp(_)
                | SessionAction::ConfirmDelegation(_)
                | SessionAction::RegisterMcp { .. },
            ) => return None,
            Self::Session(SessionAction::ListSessions {}) => ActionKind::ListSessions,
            Self::Session(SessionAction::SendMessage { .. }) => ActionKind::SendMessage,
            Self::Memory(_) => return None,
            Self::Bot(bot) => bot.kind(),
        })
    }
}

fn session_key(session: &Entity<SessionView>, cx: &App) -> String {
    format!(
        "{}:{}",
        session.entity_id().as_u64(),
        session.read(cx).conversation()
    )
}

fn destinations<'a>(
    source: &Entity<SessionView>,
    cx: &'a App,
) -> impl Iterator<Item = Entity<SessionView>> + 'a {
    let source = source.entity_id();
    inventory::sessions(cx).into_iter().filter(move |session| {
        let view = session.read(cx);
        session.entity_id() != source
            && view.dot_local_ready()
            && view.credential_backend() == gentle_core::backend::Backend::Local
    })
}

// A proposal binds the same backend and conversation as a manually sent quick message.
enum Prepared {
    Consent(Call),
    List,
    Send(Entity<SessionView>, Box<DotTarget>, String),
    Bot(BotAction),
}

impl Prepared {
    fn prepare(action: Action, source: &Entity<SessionView>, cx: &App) -> Result<Self, String> {
        match action {
            Action::Session(SessionAction::ListSessions {}) => Ok(Self::List),
            Action::Session(
                SessionAction::ConfirmMcp(call) | SessionAction::ConfirmDelegation(call),
            ) => Ok(Self::Consent(call)),
            // Internal memory and registration each have their own route.
            Action::Memory(_) | Action::Session(SessionAction::RegisterMcp { .. }) => {
                Err("invalid_action".into())
            }
            Action::Session(SessionAction::SendMessage { session, text }) => {
                let dest = destinations(source, cx)
                    .find(|s| session_key(s, cx) == session)
                    .ok_or("session_unavailable")?;
                let target = dest
                    .read(cx)
                    .dot_target()
                    .filter(|t| t.question.is_none())
                    .ok_or("session_not_ready")?;
                Ok(Self::Send(dest, Box::new(target), text))
            }
            Action::Bot(bot) => {
                bot.validate(cx)?;
                Ok(Self::Bot(bot))
            }
        }
    }

    fn execute(self, source: &Entity<SessionView>, reply: DotReply, cx: &mut App) {
        let result = match self {
            // Consent only. Pi still owns execution and all subsequent permission checks.
            Self::Consent(_) => json!({"ok":true}),
            Self::List => {
                let sessions = destinations(source, cx)
                    .map(|session| {
                        let view = session.read(cx);
                        json!({
                            "session": session_key(&session, cx),
                            "title": view.title(),
                            "folder": view.cwd(),
                            "ready": view.dot_target().is_some_and(|t| t.question.is_none())
                        })
                    })
                    .collect::<Vec<_>>();
                json!({"ok":true,"sessions":sessions})
            }
            Self::Send(dest, target, message) => {
                if destinations(source, cx).any(|s| s == dest)
                    && dest.update(cx, |v, cx| v.dot_send(&target, &message, None, cx))
                {
                    // A dispatch is not a result. Only the verified assistant may
                    // start a watch; never repeat the send if tracking is unavailable.
                    if let Some(workspace) = cx.global::<super::Surfaces>().workspace.clone() {
                        let _ = workspace.update(cx, |ws, cx| {
                            if ws.is_dot_assistant(source, cx)
                                && let Some((file, false)) = ws.follow_target(&dest, cx)
                            {
                                ws.set_dot_follow(&dest, file, true, cx);
                            }
                        });
                    }
                    json!({"ok":true,"status":"dispatched"})
                } else {
                    json!({"ok":false,"error":"session_changed"})
                }
            }
            Self::Bot(bot) => return dot::execute(bot, reply, cx),
        };
        let _ = reply.send(result);
    }
}

pub(crate) fn dispatch(request: DotRequest, reply: DotReply, expires: Instant, cx: &mut App) {
    let refuse = |reason: &str| {
        let result = if request.action["op"] == "register_mcp" {
            json!({"ok":false})
        } else {
            json!({"ok":false,"error":reason})
        };
        let _ = reply.send(result);
    };
    if !request.is_live(expires) {
        return refuse("inactive");
    }
    let action = match Action::parse(request.action.clone()) {
        Ok(action) => action,
        Err(error) => return refuse(error),
    };
    let Some(caller) = persona::origin(&request.query, cx) else {
        return refuse("inactive");
    };
    if let Some(access) = caller.access
        && !action.enabled(access)
    {
        return refuse("denied");
    }
    let source = caller.source.clone();
    let host = caller.host;
    let privacy_epoch = cx.global::<super::Surfaces>().privacy_epoch;
    if let Action::Session(SessionAction::RegisterMcp { name, url, dot }) = action {
        const TOOL: &str = "gentle_register_mcp";
        if caller.dot != dot {
            return refuse("inactive");
        }
        let Some(binding) = source.read(cx).dot_draft_target() else {
            return refuse("inactive");
        };
        permissions::observe_mcp(TOOL, cx);
        if !permissions::mcp_allowed(TOOL, dot) {
            return refuse("denied");
        }
        let valid = permissions::watch(None, None, dot, cx);
        let still_allowed = move |cx: &App| {
            valid.get()
                && cx.global::<super::Surfaces>().privacy_epoch == privacy_epoch
                && caller.current(&request.query, cx)
                && source.read(cx).dot_draft_matches(&binding)
                && permissions::mcp_allowed(TOOL, dot)
                && request.is_live(expires)
        };
        let result = reply.clone();
        if host
            .update(cx, |_, window, cx| {
                crate::features::settings::request_mcp_registration(
                    name,
                    url,
                    window,
                    cx,
                    still_allowed,
                    move |ok| {
                        let _ = result.send(json!({"ok":ok}));
                    },
                );
            })
            .is_err()
        {
            let _ = reply.send(json!({"ok":false}));
        }
        return;
    }
    if let Action::Session(
        SessionAction::ConfirmMcp(call) | SessionAction::ConfirmDelegation(call),
    ) = &action
    {
        if caller.dot != call.dot {
            return refuse("inactive");
        }
        // Dedicated Dot may access Engram only through scoped memory actions.
        if caller.dedicated && call.tool.starts_with("mcp__engram__") {
            return refuse("denied");
        }
        if !call.delegation() {
            permissions::observe_mcp(&call.tool, cx);
        }
        if !call.allowed() {
            return refuse("denied");
        }
        if !call.dot {
            let _ = reply.send(json!({"ok":true}));
            return;
        }
    }
    if !caller.dot {
        return refuse("inactive");
    }
    let Some(binding) = source.read(cx).dot_draft_target() else {
        return refuse("inactive");
    };
    if let Action::Memory(task) = action {
        if !caller.dedicated {
            return refuse("inactive");
        }
        let revision = cx.global::<super::Surfaces>().revision;
        let request = std::sync::Arc::new(request);
        let check = request.clone();
        let dedicated_only = caller.access.is_some();
        let current = move |cx: &App| {
            caller.current(&check.query, cx)
                && cx.global::<super::Surfaces>().revision == revision
                && source.read(cx).dot_draft_matches(&binding)
                && check.is_live(expires)
        };
        task.dispatch(request, reply, expires, dedicated_only, current, cx);
        return;
    }
    let kind = action.kind();
    let current_policy =
        move |cx: &App| kind.map_or(Policy::Ask, |kind| permissions::policy(kind, cx));
    let policy = current_policy(cx);
    if policy == Policy::Deny {
        return refuse("denied");
    }
    // Turning a schedule off hands no work to anyone.
    let delegates = kind.is_some_and(ActionKind::delegates)
        && !matches!(
            &action,
            Action::Bot(BotAction::SetSchedule { enabled: false, .. })
        );
    if delegates && !permissions::delegation_allowed(caller.dot) {
        return refuse("denied");
    }
    let prepared = match Prepared::prepare(action, &source, cx) {
        Ok(prepared) => prepared,
        Err(error) => return refuse(&error),
    };
    let tool = match &prepared {
        Prepared::Consent(call) => Some(call.tool.as_str()),
        _ => None,
    };
    let valid = permissions::watch(kind, tool, caller.dot, cx);
    let confirmation = if policy == Policy::Ask {
        let mut title = text(cx, "dot.action_request");
        let details = if let Prepared::Consent(call) = &prepared {
            let Some(arguments) = &call.arguments else {
                return refuse("invalid_connector_call");
            };
            let intro = if call.delegation() {
                "dot.confirm_delegation"
            } else {
                "dot.confirm_mcp"
            };
            details(intro, &call.tool, arguments, cx)
        } else {
            if let Some(kind) = kind {
                let _ = write!(title, ": {}", permissions::label(kind, cx));
            }
            let mut details = request.action.clone();
            if let Prepared::Send(dest, _, _) = &prepared {
                details["title"] = json!(dest.read(cx).title());
                details["folder"] = json!(dest.read(cx).cwd());
            }
            serde_json::to_string_pretty(&details).unwrap_or_default()
        };
        let Ok(answer) = host.update(cx, |_, window, cx| {
            window.prompt(
                PromptLevel::Warning,
                &title,
                Some(&details),
                &[
                    PromptButton::cancel(text(cx, "dot.action_deny")),
                    PromptButton::ok(text(cx, "dot.action_accept")),
                ],
                cx,
            )
        }) else {
            return refuse("closed");
        };
        Some(answer)
    } else {
        None
    };
    cx.spawn(async move |cx| {
        let approved = match confirmation {
            Some(answer) => matches!(answer.await, Ok(1)),
            None => false,
        };
        cx.update(|cx| {
            let view = source.read(cx);
            if !authorized(policy, current_policy(cx), approved)
                || !valid.get()
                || (delegates && !permissions::delegation_allowed(caller.dot))
                || matches!(&prepared, Prepared::Consent(call) if !call.allowed())
                || cx.global::<super::Surfaces>().privacy_epoch != privacy_epoch
                || !caller.current(&request.query, cx)
                || !view.dot_draft_matches(&binding)
                || !request.is_live(expires)
            {
                let _ = reply.send(json!({"ok":false,"error":"denied_or_expired"}));
                return;
            }
            prepared.execute(&source, reply, cx);
        });
    })
    .detach();
}

#[cfg(test)]
mod tests;
