//! Bind compact controls to an existing backend, conversation and request.
use super::{
    SessionView,
    state::{Link, WeakLink},
};
use gpui_kit::*;
use pi_rpc::{UiAnswer, UiMethod};

pub(crate) struct DotTarget {
    link: WeakLink,
    conversation: u64,
    epoch: u64,
    profile: Option<String>,
    model: Option<(String, String)>,
    thinking: String,
    pub(crate) question: Option<(String, String, String)>,
}

impl SessionView {
    fn dot_epoch(&self) -> Option<u64> {
        match self.link()? {
            Link::Local(_) => Some(0),
            Link::Remote(s) => s.ready_attachment(),
        }
    }

    pub(crate) fn dot_error(&self) -> bool {
        use gentle_core::transcript::{Item, NoticeLevel};
        matches!(
            self.transcript.items.last(),
            Some(
                Item::Notice {
                    level: NoticeLevel::Error,
                    ..
                } | Item::Assistant { error: Some(_), .. }
            )
        )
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
            && !self.desktop.voice().recording()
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
        Some(DotTarget {
            link: self.link()?.downgrade(),
            conversation: self.conversation(),
            epoch: self.dot_epoch()?,
            profile: self.session_profile().map(str::to_owned),
            model: self
                .models
                .current
                .as_ref()
                .map(|m| (m.provider.clone(), m.id.clone())),
            thinking: self.models.thinking.clone(),
            question,
        })
    }

    pub(crate) fn dot_matches(&self, target: &DotTarget) -> bool {
        self.link().is_some_and(|link| target.link.is(&link))
            && self.dot_target().is_some_and(|now| {
                now.epoch == target.epoch
                    && now.profile == target.profile
                    && now.model == target.model
                    && now.thinking == target.thinking
                    && now.conversation == target.conversation
                    && now.question == target.question
            })
    }

    pub(crate) fn dot_send(
        &mut self,
        target: &DotTarget,
        value: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let value = value.trim();
        if !self.dot_matches(target)
            || target.question.is_some()
            || value.is_empty()
            || value.starts_with(['!', '/'])
            || value.len() > 2048
            || value.chars().any(char::is_control)
        {
            return false;
        }
        // Plain text shares the prompt path. Leave the main draft and attachments untouched.
        self.prompt_history.record(value);
        self.list.scroll_to_end();
        self.send_prompt(value.to_owned(), cx);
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
    pub(crate) fn dot_voice(&self) -> bool {
        self.desktop.voice().available() && self.dot_ready()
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
