//! A read-only view of Dot's existing selection. No second activation state.
use std::path::{Path, PathBuf};

use crate::features::session::SessionView;
use gentle_core::backend::Backend;
use gpui_kit::{AnyWindowHandle, App, Entity};

use super::chat_window::{self, Surface};
use super::{Surfaces, inventory};
use crate::platform::instance::{DotPersona, PersonaQuery};

pub(crate) fn install_extension() -> Option<PathBuf> {
    let data = crate::shared::data_dir::app()?;
    std::fs::create_dir_all(&data).ok()?;
    let path = dunce::canonicalize(data)
        .ok()?
        .join("extensions")
        .join(pi_rpc::remote::relay::DOT_GUARD);
    let exe = std::env::current_exe().ok()?;
    let source = pi_rpc::remote::relay::DOT_EXTENSION
        .replace("__GENTLE_PID__", &std::process::id().to_string())
        .replace(
            "__GENTLE_DOT__",
            &serde_json::to_string(&pi_rpc::remote::relay::dot_folder(&path)?).ok()?,
        )
        .replace(
            "__GENTLE_APP__",
            &serde_json::to_string(exe.to_str()?).ok()?,
        );
    crate::features::genui::write_if_changed(&path, &source)?;
    Some(path)
}

#[cfg(all(test, windows))]
pub(crate) fn active(query: &DotPersona, cx: &App) -> bool {
    origin(query, cx).is_some_and(|caller| caller.dot)
}

#[cfg(all(test, windows))]
pub(crate) fn dedicated(query: &DotPersona, cx: &App) -> bool {
    origin(query, cx).is_some_and(|caller| caller.dedicated)
}

pub(crate) struct Origin {
    pub source: Entity<SessionView>,
    pub host: AnyWindowHandle,
    pub dot: bool,
    pub dedicated: bool,
    /// The person's switches for the dedicated chat. Other chats have none.
    pub access: Option<gentle_core::dot_permissions::Features>,
}

impl Origin {
    pub fn current(&self, query: &DotPersona, cx: &App) -> bool {
        origin(query, cx).is_some_and(|now| {
            now.source == self.source
                && now.host.window_id() == self.host.window_id()
                && now.dot == self.dot
                && now.dedicated == self.dedicated
                && now.access == self.access
        })
    }
}

/// Losing focus revokes capabilities, not the history limit.
pub(crate) fn inactive_answer(query: &PersonaQuery, cx: &App) -> serde_json::Value {
    if query.include_memory
        && let Some(source) = mcp_session(&query.session, cx)
        && let Some(workspace) = cx
            .try_global::<Surfaces>()
            .and_then(|state| state.workspace.as_ref())
            .and_then(|workspace| workspace.upgrade())
        && workspace.read(cx).is_dot_assistant(&source, cx)
    {
        return PersonaQuery::context_only();
    }
    false.into()
}

/// An uncertain origin must never grant ordinary access. A verified dedicated
/// session may still need the history limit without any Dot capabilities.
pub(crate) fn context_only(query: &PersonaQuery, cx: &App) -> Option<serde_json::Value> {
    let answer = inactive_answer(query, cx);
    answer.is_object().then_some(answer)
}

pub(crate) fn origin(query: &DotPersona, cx: &App) -> Option<Origin> {
    let mut caller = surface(query, cx)?;
    if caller.dedicated {
        caller.access = Some(super::permissions::features(true));
    } else if caller.dot && cx.global::<Surfaces>().private {
        // What the bubble hides must not reach a borrowed chat either. Dot's own
        // chat keeps its permissions: discretion is about display, not access.
        return None;
    }
    Some(caller)
}

fn surface(query: &DotPersona, cx: &App) -> Option<Origin> {
    let state = cx.try_global::<Surfaces>()?;
    let source = mcp_session(query, cx)?;
    let workspace = state.workspace.as_ref()?.upgrade()?;
    let workspace = workspace.read(cx);
    let shown = match chat_window::surface(cx) {
        Surface::Unsure => return None,
        Surface::Closed => false,
        Surface::Shows(session) => {
            let view = session.read(cx);
            !view.is_remote()
                && view.credential_backend() == Backend::Local
                && same(query, view.dot_session_file()?)?
        }
    };
    let (host, dot, dedicated) = if let Some(chat) = source.read(cx).detached_window() {
        if !shown {
            return None;
        }
        // Pinning changes the selection, not the conversation's memory boundary.
        (chat, true, workspace.is_dot_assistant(&source, cx))
    } else {
        if shown {
            return None;
        }
        let dot = workspace.attached_dot_origin(&source, cx)?;
        (state.main, dot, dot)
    };
    cx.windows()
        .iter()
        .any(|w| w.window_id() == host.window_id())
        .then_some(Origin {
            source,
            host,
            dot,
            dedicated,
            access: None,
        })
}

fn mcp_session(query: &DotPersona, cx: &App) -> Option<Entity<SessionView>> {
    if !query.session_file.is_absolute() {
        return None;
    }
    let mut matches = inventory::sessions(cx).into_iter().filter(|session| {
        let view = session.read(cx);
        matches_session(
            &view.credential_backend(),
            view.dot_session_file(),
            &query.session_id,
            &query.session_file,
        )
    });
    let session = matches.next()?;
    matches.next().is_none().then_some(session)
}

fn matches_session(backend: &Backend, live: Option<&Path>, id: &str, file: &Path) -> bool {
    *backend == Backend::Local
        && live == Some(file)
        && gentle_core::sessions::file_session_id(file) == Some(id)
}

/// Whether `query` names the conversation in `file`, by path and by Pi's ID.
/// Nothing when only one of them agrees, or the file has no ID.
fn same(query: &DotPersona, file: &Path) -> Option<bool> {
    let id = gentle_core::sessions::file_session_id(file)? == query.session_id;
    let path = file == query.session_file;
    (id == path).then_some(id)
}

#[cfg(all(test, windows))]
pub(crate) fn test_attribution(query: &DotPersona, cx: &App) -> (bool, bool, Option<bool>) {
    (
        active(query, cx),
        dedicated(query, cx),
        origin(query, cx).map(|caller| caller.dot),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversation_is_only_the_same_or_another_when_both_names_say_so() {
        let query = DotPersona {
            session_id: "one".into(),
            session_file: "a/today_one.jsonl".into(),
        };
        for (file, expected) in [
            ("a/today_one.jsonl", Some(true)),
            ("a/today_two.jsonl", Some(false)),
            ("b/today_one.jsonl", None),
            ("a/one.jsonl", None),
        ] {
            assert_eq!(same(&query, Path::new(file)), expected, "{file}");
        }
    }

    #[test]
    fn dot_only_the_live_local_file_and_its_pi_id_match() {
        let file = Path::new("sessions/today_first.jsonl");
        assert!(matches_session(&Backend::Local, Some(file), "first", file));
        assert!(!matches_session(&Backend::Local, None, "first", file));
        assert!(!matches_session(
            &Backend::Local,
            Some(file),
            "second",
            file
        ));
        assert!(!matches_session(
            &Backend::Local,
            Some(file),
            "first",
            Path::new("other/today_first.jsonl")
        ));
        assert!(!matches_session(
            &Backend::Command {
                prefix: vec!["fixture".into()]
            },
            Some(file),
            "first",
            file
        ));
        assert!(!matches_session(
            &Backend::Wsl {
                distro: "dev".into()
            },
            Some(file),
            "first",
            file
        ));
    }
}
