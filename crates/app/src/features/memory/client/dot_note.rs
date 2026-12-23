//! Local-only Dot memory. No caller-supplied project, folder or route.
use super::{authorize, base_url, local_agent};
use serde_json::{Value, json};
use std::time::Duration;

const PROJECT: &str = "gentle-dot";
const SESSION: &str = "gpui-gentle-dot";
const TOPIC: &str = "gentle-dot/shared-note";
const NOTE: &str =
    "/search?q=Gentle%20Dot&project=gentle-dot&limit=40&scope=project&type=preference";
const TASK_PREFIX: &str = "gentle-dot/task/";
const TASK_TITLE: &str = "Gentle Dot task";

pub(crate) fn valid(note: &str) -> bool {
    note.len() <= 4096 && !note.trim().is_empty()
}

pub(crate) fn loopback(url: &str) -> bool {
    let Some(host) = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
    else {
        return false;
    };
    ["127.0.0.1", "localhost", "[::1]"].iter().any(|name| {
        host == *name
            || host
                .strip_prefix(name)
                .and_then(|s| s.strip_prefix(':'))
                .is_some_and(|port| {
                    port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok()
                })
    })
}

pub(crate) fn verified(rows: &Value, note: &str) -> bool {
    let Some(rows) = rows.as_array() else {
        return false;
    };
    let mut matches = rows.iter().filter(|row| {
        row["project"] == PROJECT && row["scope"] == "project" && row["topic_key"] == TOPIC
    });
    matches.next().is_some_and(|row| row["content"] == note) && matches.next().is_none()
}

// Never return server text or transport diagnostics to the UI or the model.
fn request(agent: &ureq::Agent, base: &str, path: &str, payload: Option<Value>) -> Option<Value> {
    let url = format!("{base}{path}");
    let mut response = match payload {
        Some(body) => authorize(agent.post(url))
            .header("Content-Type", "application/json")
            .send(body.to_string()),
        None => authorize(agent.get(url)).call(),
    }
    .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let body = response
        .body_mut()
        .with_config()
        .limit(512 * 1024)
        .read_to_string()
        .ok()?;
    serde_json::from_str(&body).ok()
}

/// Background executor only. Leave room in the 200 ms persona reply budget
/// for the UI thread to check that this turn and note are still authorized.
pub(crate) fn confirmed(note: &str) -> bool {
    let base = base_url();
    valid(note)
        && loopback(&base)
        && request(&local_agent(Duration::from_millis(100)), &base, NOTE, None)
            .is_some_and(|rows| verified(&rows, note))
}

pub(crate) struct Registration {
    agent: ureq::Agent,
    base: String,
}

/// Background executor only. Register before the last authorization check,
/// without sending the task summary to Engram.
pub(crate) fn register() -> Option<Registration> {
    let base = base_url();
    if !loopback(&base) {
        return None;
    }
    let agent = local_agent(Duration::from_secs(8));
    // Older servers can silently ignore isolated registration, binding a session
    // to the server's working directory. Do not send them even the registration.
    if !request(&agent, &base, "/health", None)
        .is_some_and(|v| v["capabilities"]["isolated_session_registration"] == true)
    {
        return None;
    }
    let session = json!({
        "id":SESSION, "project":PROJECT, "ownership_mode":"project_owned", "isolated":true
    });
    (request(&agent, &base, "/sessions", Some(session))?["id"] == SESSION)
        .then_some(Registration { agent, base })
}

impl Registration {
    fn save(&self, topic: &str, kind: &str, title: &str, content: &str) -> bool {
        let observation = json!({
            "session_id":SESSION, "project":PROJECT, "scope":"project", "topic_key":topic,
            "type":kind, "title":title, "content":content, "capture_prompt":false
        });
        request(&self.agent, &self.base, "/observations", Some(observation)).is_some()
    }

    pub(crate) fn remember(&self, summary: &str) -> bool {
        use sha2::{Digest, Sha256};
        let hash: String = Sha256::digest(summary.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let topic = format!("{TASK_PREFIX}{hash}");
        safe_summary(summary) && self.save(&topic, "discovery", TASK_TITLE, summary)
    }
}

/// Background executor only. Explicit approval requires a successful readback.
pub(crate) fn share(note: &str) -> bool {
    valid(note)
        && register().is_some_and(|session| {
            session.save(TOPIC, "preference", "Gentle Dot", note)
                && request(&session.agent, &session.base, NOTE, None)
                    .is_some_and(|rows| verified(&rows, note))
        })
}

fn safe_text(text: &str, limit: usize) -> bool {
    if text.len() > limit || text.trim().is_empty() {
        return false;
    }
    let lower = text.to_lowercase();
    ![
        "secret",
        "password",
        "passwd",
        "token",
        "credential",
        "api key",
        "apikey",
        "api-key",
        "bearer",
        "private",
        "confidential",
        "contraseña",
        "clave",
        "privad",
        "credencial",
        "confidencial",
        "sk-",
        "ghp",
        "akia",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
}

pub(crate) fn safe_query(text: &str) -> bool {
    safe_text(text, 240) && text.chars().all(|c| c.is_alphabetic() || c == ' ')
}

pub(crate) fn safe_summary(text: &str) -> bool {
    safe_text(text, 1024)
        && text
            .chars()
            .all(|c| c.is_alphabetic() || " :,.-".contains(c))
        && text.chars().any(char::is_alphabetic)
}

pub(crate) enum Recall {
    Ready(Vec<String>),
    Global(GlobalSearch),
}

/// Only constructed on an empty dedicated keyword search. The caller must
/// reauthorize on the UI thread before scheduling this second read.
pub(crate) struct GlobalSearch {
    base: String,
    path: String,
    keywords: String,
}

impl GlobalSearch {
    pub(crate) fn fetch(self, live: impl Fn() -> bool) -> Option<Vec<String>> {
        let rows = fetch(&self.base, &self.path, live)?;
        let terms = self.keywords.split_whitespace().collect::<Vec<_>>();
        summaries(&rows, &terms, false, true)
    }
}

fn fetch(base: &str, path: &str, live: impl Fn() -> bool) -> Option<Value> {
    let agent = local_agent(Duration::from_secs(2));
    if !live() {
        return None;
    }
    request(&agent, base, path, None)
}

pub(crate) fn recall(query: &str, live: impl Fn() -> bool) -> Option<Recall> {
    let base = base_url();
    if !safe_query(query) || !loopback(&base) {
        return None;
    }
    use super::EngramRead;

    let recent = query == "recent";
    let lower = query.to_lowercase();
    let mut terms: Vec<_> = lower.split_whitespace().collect();
    if terms.iter().any(|term| matches!(*term, "bot" | "bots")) {
        terms.retain(|term| !matches!(*term, "bot" | "bots"));
        terms.extend(["bot", "bots"]);
    }
    let keywords = terms.join(" ");
    let search = |project| {
        EngramRead::Search {
            query: if keywords.len() <= 240 {
                keywords.clone()
            } else {
                query.into()
            },
            project,
            limit: 12,
        }
        .path()
    };
    let project = Some(PROJECT.into());
    let path = if recent {
        EngramRead::Recent { project, limit: 12 }.path() + "&scope=project&type=discovery"
    } else {
        search(project) + "&scope=project&type=discovery&match_mode=any"
    };
    let rows = fetch(&base, &path, live)?;
    if !recent && rows.as_array()?.is_empty() {
        return Some(Recall::Global(GlobalSearch {
            base,
            path: search(None) + "&scope=global&match_mode=any",
            keywords,
        }));
    }
    summaries(&rows, &terms, recent, false).map(Recall::Ready)
}

/// Recheck provenance, size and relevance even if the server ignores filters.
fn summaries(rows: &Value, terms: &[&str], recent: bool, global: bool) -> Option<Vec<String>> {
    let mut memories = Vec::new();
    for row in rows.as_array()?.iter().take(12) {
        if global {
            if row["scope"] != "global" {
                continue;
            }
        } else if row["project"] != PROJECT
            || row["scope"] != "project"
            || row["session_id"] != SESSION
            || row["title"] != TASK_TITLE
            || row["type"] != "discovery"
            || !row["topic_key"]
                .as_str()
                .and_then(|key| key.strip_prefix(TASK_PREFIX))
                .is_some_and(|id| {
                    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                })
        {
            continue;
        }
        let Some(summary) = row["content"].as_str().filter(|s| safe_summary(s)) else {
            continue;
        };
        if !recent
            && !summary
                .to_lowercase()
                .split(|c: char| !c.is_alphabetic())
                .any(|word| terms.contains(&word))
        {
            continue;
        }
        if memories.iter().any(|(old, _)| *old == summary) {
            continue;
        }
        // Return only a validated date, never raw timestamp metadata.
        let date = ["updated_at", "created_at"]
            .into_iter()
            .filter_map(|key| row[key].as_str()?.get(..10))
            .find(|date| gentle_core::genui::form::is_date(date));
        memories.push((summary, date));
        if memories.len() == 3 {
            break;
        }
    }
    Some(
        memories
            .into_iter()
            .map(|(summary, date)| match date {
                Some(date) => format!("{date}: {summary}"),
                None => summary.to_owned(),
            })
            .collect(),
    )
}
