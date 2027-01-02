//! Bind compact controls to an existing backend, conversation and request.
use super::{
    SessionView, attachments,
    state::{Link, WeakLink},
};
use gpui_kit::*;
use pi_rpc::{UiAnswer, UiMethod};

use std::{cell::RefCell, rc::Rc};

// gentle-screen.ts registers one tool for both observation and input.
fn screen_running(items: &[gentle_core::transcript::Item]) -> bool {
    use gentle_core::transcript::{Item, ToolStatus};

    items.iter().rev().any(|item| {
        matches!(item, Item::Tool { name, status: ToolStatus::Running, .. } if name == "screen")
    })
}

fn previous_jobs(items: &[gentle_core::transcript::Item]) -> Vec<gentle_core::gentle_state::Job> {
    use gentle_core::gentle_state::{job_from_details, upsert_job};
    use gentle_core::transcript::Item;

    let mut jobs = Vec::new();
    for item in items {
        if let Item::Tool { details, .. } | Item::Custom { details, .. } = item
            && let Some(job) = job_from_details(details)
        {
            upsert_job(&mut jobs, job, None);
        }
    }
    jobs
}

/// Only the compact editor that started capture can drain the result.
#[derive(Default)]
pub(crate) struct DotDictation(RefCell<Option<String>>, std::cell::Cell<bool>);
impl DotDictation {
    pub(crate) fn take(&self) -> Option<String> {
        self.0.borrow_mut().take().filter(|_| !self.1.get())
    }
}

pub(crate) struct DotAttachment {
    pub(crate) name: String,
    loaded: attachments::Loaded,
}

impl DotAttachment {
    pub(crate) fn check(&self) -> Option<impl FnOnce() -> bool + Send + 'static> {
        let attachments::Loaded::File(file) = &self.loaded else {
            return None;
        };
        let file = file.clone();
        Some(move || {
            attachments::missing_files(std::slice::from_ref(&file), |path| {
                path.symlink_metadata()
                    .is_ok_and(|m| m.is_file() && m.len() == file.bytes)
                    && path.canonicalize().is_ok_and(|p| p == file.canonical)
            })
            .is_none()
        })
    }
}

/// Moving the host editor does not require an idle turn or a compact action.
pub(crate) struct DotChat {
    link: WeakLink,
    epoch: u64,
}

pub(crate) struct DotTarget {
    cwd: std::path::PathBuf,
    backend: Option<gentle_core::backend::Backend>,
    link: WeakLink,
    conversation: u64,
    epoch: u64,
    profile: Option<String>,
    model: Option<(String, String)>,
    thinking: String,
    pub(crate) question: Option<(String, String, String)>,
}

impl SessionView {
    /// Wait for the actual registry and initial history, not a provisional
    /// model or the preload that a late history reply could replace.
    pub(crate) fn dot_registry(&self) -> Option<(u64, bool, bool)> {
        if !self.dot_local_ready()
            || !self.backend.is_ready()
            || !self.models.loaded
            || self.credentials_reload.is_some()
            || self.history.live().is_some()
            || self
                .backend
                .startup
                .sample(None)
                .is_some_and(|startup| startup.messages_ms.is_none())
        {
            return None;
        }
        Some((
            self.models.rev,
            !self.models.available.is_empty(),
            self.desktop.jobs_ready(),
        ))
    }

    /// Scope the note to this conversation. Other restored tabs may not even
    /// be built yet; neither their titles nor their drafts are task reports.
    pub(crate) fn dot_welcome(&mut self, cx: &mut Context<Self>) {
        use crate::shared::language::text;
        use gentle_core::gentle_state::{JobOutcome, upsert_job};

        let status = |outcome| match outcome {
            JobOutcome::Running => text(cx, "dot.working"),
            JobOutcome::Succeeded => text(cx, "dot.done"),
            JobOutcome::Failed => text(cx, "dot.failed"),
        };
        let mut lines = vec![text(cx, "dot.welcome")];
        if let Some(todo) = self.todo_brief(cx) {
            lines.push(todo.lines.to_string());
        } else {
            lines.push(text(cx, "dot.tasks_unknown"));
        }
        let mut previous = previous_jobs(self.dot_items());
        for job in self.activity.jobs.iter().rev() {
            upsert_job(&mut previous, job.clone(), None);
        }
        if self.desktop.jobs_ready() {
            let jobs = self.job_rows(cx);
            lines.push(format!("{} {}", text(cx, "dot.jobs_now"), jobs.len()));
            for job in jobs.iter().take(5) {
                lines.push(format!("• {} · {}", job.label(), status(job.outcome())));
            }
            previous.retain(|old| !jobs.iter().any(|row| row.id() == old.id));
        } else {
            lines.push(text(cx, "dot.jobs_unknown"));
        }
        if !previous.is_empty() {
            lines.push(text(cx, "dot.jobs_previous"));
            for job in previous.iter().take(5) {
                let label = if job.label.is_empty() {
                    format!("{} {}", text(cx, "dot.job"), job.id)
                } else {
                    job.label.clone()
                };
                lines.push(format!("• {label} · {}", status(job.outcome())));
            }
        }
        self.show_dot_briefing(lines.join("\n"), cx);
    }

    pub(crate) fn phone_events(
        &self,
        cx: &App,
    ) -> (bool, std::collections::HashSet<(String, &'static str)>) {
        use gentle_core::gentle_state::JobOutcome;
        let mut events = std::collections::HashSet::new();
        for job in self.job_rows(cx) {
            let event = match job.outcome() {
                JobOutcome::Succeeded => "job_done",
                JobOutcome::Failed => "job_failed",
                JobOutcome::Running => continue,
            };
            events.insert((job.id().to_owned(), event));
        }
        // The plan has no stable IDs. Compare the multiset of completed
        // titles, not positions, so dragging a row never emits an alert.
        let mut occurrences = std::collections::HashMap::new();
        for task in &self.todo.tasks {
            let event = match task.status.as_str() {
                "done" => "idle",
                "failed" => "error",
                _ => continue,
            };
            let n = occurrences.entry((&task.title, event)).or_insert(0usize);
            *n += 1;
            events.insert((format!("{n}:{}", task.title), event));
        }
        (self.desktop.jobs_ready(), events)
    }

    pub(crate) fn dot_local_ready(&self) -> bool {
        !self.is_remote()
            && !self.asleep
            && self.backend.pending_session.is_none()
            && self.dot_chat().is_some()
    }

    fn dot_epoch(&self) -> Option<u64> {
        match self.link()? {
            Link::Local(_) => Some(0),
            Link::Remote(s) => s.ready_attachment(),
        }
    }

    pub(crate) fn dot_chat(&self) -> Option<DotChat> {
        if self.reconnecting || self.awaiting_workspace_snapshot {
            return None;
        }
        let link = self.link()?;
        let epoch = match &link {
            Link::Local(_) => 0,
            Link::Remote(session) => {
                let epoch = session.ready_attachment()?;
                if let Some(at) = self.remote_session() {
                    if at.session != session.session() {
                        return None;
                    }
                } else if self.served() != Some(session.session())
                    || self.workspace_attachment != Some(epoch)
                {
                    return None;
                }
                epoch
            }
        };
        Some(DotChat {
            link: link.downgrade(),
            epoch,
        })
    }

    pub(crate) fn matches_chat(&self, target: &DotChat) -> bool {
        self.link().is_some_and(|link| target.link.is(&link))
            && self.dot_chat().is_some_and(|now| now.epoch == target.epoch)
    }

    /// The same local server session is still followed, but has no live snapshot.
    pub(crate) fn dot_chat_reattaching(&self, target: &DotChat) -> bool {
        self.link().is_some_and(|link| {
            target.link.is(&link)
                && matches!(link, Link::Remote(s) if self.served() == Some(s.session())
                    && s.following() && s.ready_attachment().is_none())
        })
    }

    /// The conversation file of a live agent on this computer's side: `None`
    /// while the tab still shows an attachment other than the current one, so
    /// a call is never matched against the previous conversation.
    pub(crate) fn dot_session_file(&self) -> Option<&std::path::Path> {
        self.dot_local_ready()
            .then_some(self.session_file.as_deref())
            .flatten()
    }

    pub(crate) fn dot_error(&self) -> bool {
        use gentle_core::transcript::{Item, NoticeLevel};
        // Keep the main pane's error guard when paging detaches the live tail.
        [self.transcript.items.last(), self.dot_items().last()]
            .into_iter()
            .flatten()
            .any(|item| {
                matches!(
                    item,
                    Item::Notice {
                        level: NoticeLevel::Error,
                        ..
                    } | Item::Assistant { error: Some(_), .. }
                )
            })
    }

    pub(crate) fn dot_screen_running(&self) -> bool {
        self.is_running() && self.dot_epoch().is_some() && screen_running(self.dot_items())
    }

    pub(crate) fn dot_queued(&self) -> bool {
        !self.activity.queue.is_empty() || self.edit_waiting()
    }

    fn dot_ready(&self) -> bool {
        !self.stoppable()
            && !self.dot_error()
            && !self.needs_you()
            && !self.fork_pending
            && !self.dot_queued()
            && !self.voice_send_pending
            && (self.dot_dictation.is_some() || self.desktop.voice().settled())
            && self.live.stopping.is_none()
    }

    pub(crate) fn dot_target(&self) -> Option<DotTarget> {
        let question = if let Some(d) = self.extension.dialogs.front() {
            let UiMethod::Confirm { title, message } = &d.method else {
                return None;
            };
            if title.trim().is_empty() && message.trim().is_empty() {
                return None;
            }
            Some((d.id.clone(), title.clone(), message.clone()))
        } else if self.dot_ready() {
            None
        } else {
            return None;
        };
        let mut target = self.dot_draft_target()?;
        target.question = question;
        Some(target)
    }

    // A draft belongs to the attached conversation, even between turns or
    // while a dialog is open. This snapshot alone never authorizes delivery.
    pub(crate) fn dot_draft_target(&self) -> Option<DotTarget> {
        let DotChat { link, epoch } = self.dot_chat()?;
        Some(DotTarget {
            cwd: self.cwd.clone(),
            backend: self.runs_on.clone(),
            link,
            conversation: self.conversation(),
            epoch,
            profile: self.session_profile().map(str::to_owned),
            model: self
                .models
                .current
                .as_ref()
                .map(|m| (m.provider.clone(), m.id.clone())),
            thinking: self.models.thinking.clone(),
            question: None,
        })
    }

    pub(crate) fn dot_draft_matches(&self, target: &DotTarget) -> bool {
        self.link().is_some_and(|link| target.link.is(&link))
            && self.dot_draft_target().is_some_and(|now| {
                now.cwd == target.cwd
                    && now.backend == target.backend
                    && now.epoch == target.epoch
                    && now.profile == target.profile
                    && now.model == target.model
                    && now.thinking == target.thinking
                    && now.conversation == target.conversation
            })
    }

    pub(crate) fn dot_matches(&self, target: &DotTarget) -> bool {
        self.dot_draft_matches(target)
            && self
                .dot_target()
                .is_some_and(|now| now.question == target.question)
    }

    pub(crate) fn dot_plain_text(value: &str) -> bool {
        let value = value.trim();
        value.len() <= 2048
            && value.lines().all(|line| {
                !line.trim_start().starts_with(['!', '/']) && !line.chars().any(char::is_control)
            })
    }

    pub(crate) fn dot_loader(
        &self,
    ) -> Option<impl FnOnce(std::path::PathBuf) -> Option<DotAttachment> + Send + 'static> {
        if self.remote_session().is_some() {
            return None;
        }
        let cwd = self.cwd.clone();
        let backend = self.runs_on.clone();
        let images = self.models.current.as_ref().is_some_and(|m| m.images);
        Some(move |path: std::path::PathBuf| {
            if !path.symlink_metadata().ok()?.is_file() {
                return None;
            }
            let loaded = attachments::load_path(&path, &cwd, backend.as_ref()).ok()?;
            if !images && matches!(loaded, attachments::Loaded::Image(_)) {
                return None;
            }
            Some(DotAttachment {
                name: attachments::file_name(&path),
                loaded,
            })
        })
    }

    pub(crate) fn dot_send(
        &mut self,
        target: &DotTarget,
        value: &str,
        attachment: Option<&DotAttachment>,
        cx: &mut Context<Self>,
    ) -> bool {
        let value = value.trim();
        if self.dot_dictation.is_some()
            || !self.dot_matches(target)
            || target.question.is_some()
            || (value.is_empty() && attachment.is_none())
            || (attachment.is_some() && self.remote_session().is_some())
            || !Self::dot_plain_text(value)
        {
            return false;
        }
        let (message, images) = match attachment.map(|a| &a.loaded) {
            None => (value.to_owned(), vec![]),
            Some(attachments::Loaded::Image(image)) => {
                if !self.models.current.as_ref().is_some_and(|m| m.images) {
                    return false;
                }
                (value.to_owned(), vec![image.clone()])
            }
            Some(attachments::Loaded::File(file)) => (
                self.prompt_message(value, std::slice::from_ref(file)),
                vec![],
            ),
        };
        if !value.is_empty() {
            self.prompt_history.record(value);
        }
        self.list.scroll_to_end();
        self.send_prompt_with(message, images, cx);
        cx.notify();
        true
    }

    pub(crate) fn dot_answer(
        &mut self,
        target: &DotTarget,
        answer: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if target.question.is_some() && self.dot_matches(target) {
            self.answer_dialog(UiAnswer::Confirmed(answer), window, cx);
        }
    }
}

impl SessionView {
    pub(crate) fn compact_mic(&self) -> bool {
        self.remote_session().is_none()
            && matches!(
                self.runs_on,
                None | Some(gentle_core::backend::Backend::Local)
            )
            && self.dot_dictation.is_none()
            && self.desktop.voice().can_dictate()
    }

    pub(crate) fn dictating(&self, owner: &Rc<DotDictation>) -> bool {
        self.dot_dictation
            .as_ref()
            .is_some_and(|o| Rc::ptr_eq(o, owner))
    }

    pub(crate) fn dot_recording(&self) -> bool {
        self.desktop.voice().recording()
    }

    pub(crate) fn start_dictation(&mut self, owner: Rc<DotDictation>, cx: &mut Context<Self>) {
        if self.compact_mic() && self.dot_ready() && self.desktop.voice_toggle() {
            owner.1.set(false);
            owner.0.borrow_mut().take();
            self.dot_dictation = Some(owner);
            self.sync_voice(cx);
            cx.notify();
        }
    }

    pub(crate) fn finish_dictation(
        &mut self,
        owner: &Rc<DotDictation>,
        discard: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.dictating(owner) {
            return;
        }
        if discard {
            owner.1.set(true);
            self.desktop.discard_dot_voice();
            if self.desktop.voice().settled() {
                self.dot_dictation = None;
            }
        } else if !self.desktop.voice_stop() {
            return;
        }
        self.sync_voice(cx);
        cx.notify();
    }

    pub(super) fn route_dictation(&mut self, text: Option<String>, cx: &mut Context<Self>) {
        if let Some(owner) = &self.dot_dictation
            && let Some(text) = text
        {
            *owner.0.borrow_mut() = Some(text);
        }
        if self.desktop.voice().settled() {
            self.dot_dictation = None;
        }
        cx.notify();
    }

    pub(crate) fn dot_voice(&self) -> bool {
        self.dot_dictation.is_none() && self.desktop.voice().available() && self.dot_ready()
    }

    pub(crate) fn dot_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dot_ready() && self.dot_epoch().is_some() && self.backend.is_ready() {
            self.pick_attachments(window, cx);
        }
    }

    /// Bounded preview of the newest visible messages. Never include thinking or tool output.
    pub(crate) fn dot_messages(&self) -> Vec<(bool, String)> {
        use gentle_core::transcript::{Block, Item};
        self.transcript
            .items
            .iter()
            .rev()
            .take(32)
            .filter_map(|item| {
                let (user, body) = match item {
                    Item::User { text, .. } => (true, text.chars().take(512).collect::<String>()),
                    Item::Assistant { blocks, .. } => (
                        false,
                        blocks
                            .iter()
                            .take(32)
                            .filter_map(|b| match b {
                                Block::Text(t) => Some(t.as_str()),
                                _ => None,
                            })
                            .flat_map(str::chars)
                            .take(1024)
                            .collect(),
                    ),
                    _ => return None,
                };
                (!body.is_empty()).then_some((user, body))
            })
            .take(6)
            .collect()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct DotTask {
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) status: String,
    pub(crate) started: Option<u64>,
    pub(crate) cancellable: bool,
    epoch: u64,
}
impl SessionView {
    pub(crate) fn dot_tasks(&self) -> Vec<DotTask> {
        let Some(epoch) = self.dot_epoch() else {
            return vec![];
        };
        let mut rows = vec![];
        if self.desktop.jobs_ready() {
            for j in self.desktop.jobs() {
                rows.push(DotTask {
                    id: j.id.clone(),
                    label: j.label.clone(),
                    status: j.status.clone(),
                    started: Some(j.started_at),
                    epoch,
                    cancellable: self.desktop.cancel_job_supported()
                        && super::state::desktop::output::is_running(j),
                });
            }
        }
        if self.desktop.subagents_ready() {
            for a in self.desktop.subagents() {
                rows.push(DotTask {
                    id: a.id.clone(),
                    label: a.agent.clone(),
                    status: a.status.clone(),
                    started: None,
                    epoch,
                    cancellable: self.desktop.cancel_subagent_supported() && a.status == "running",
                });
            }
        }
        rows
    }
    pub(crate) fn dot_cancel_task(&mut self, task: &DotTask, cx: &mut Context<Self>) {
        if !task.cancellable || !self.dot_tasks().contains(task) {
            return;
        }
        if task.started.is_some() {
            self.cancel_running_job(task.id.clone(), cx);
        } else {
            let applied = self.desktop.cancel_subagent(task.id.clone());
            self.apply_supervision(applied, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::screen_running;

    #[test]
    fn dot_recovers_the_last_report_for_each_job() {
        use gentle_core::transcript::Transcript;
        use serde_json::json;

        let mut history = Transcript::default();
        for (id, status, label) in [(1, "started", "Build"), (2, "failed", "")] {
            history.apply(&json!({
                "type":"tool_execution_start", "toolCallId":id.to_string(),
                "toolName":"monitor", "args":{}
            }));
            history.apply(&json!({
                "type":"tool_execution_end", "toolCallId":id.to_string(),
                "toolName":"monitor", "isError":false,
                "result":{"details":{"gentleJobs":{"jobId":7,"status":status,"label":label}}}
            }));
        }
        let jobs = super::previous_jobs(&history.items);
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].label, "Build");
        assert_eq!(jobs[0].status, "failed");
    }

    #[test]
    fn dot_screen_activity_tracks_execution_not_mentions_or_old_results() {
        use gentle_core::transcript::Transcript;
        use serde_json::json;

        let mut transcript = Transcript::default();
        transcript.apply(&json!({"type":"agent_start"}));
        for name in ["browser", "screen_capture", "Screen"] {
            transcript.apply(&json!({
                "type":"tool_execution_start", "toolCallId":name, "toolName":name,
                "args":{"text":"screen"}
            }));
        }
        assert!(!screen_running(&transcript.items));
        for id in ["denied", "active"] {
            transcript.apply(&json!({
                "type":"tool_execution_start", "toolCallId":id, "toolName":"screen",
                "args":{"op":"click"}
            }));
            assert!(screen_running(&transcript.items));
            if id == "denied" {
                transcript.apply(&json!({
                    "type":"tool_execution_end", "toolCallId":id, "toolName":"screen",
                    "isError":true, "result":{}
                }));
                assert!(!screen_running(&transcript.items));
            }
        }
        transcript.apply(&json!({"type":"agent_settled"}));
        assert!(!screen_running(&transcript.items));
    }
}
