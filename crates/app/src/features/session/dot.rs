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
    pub(crate) question: Option<(String, String, String)>,
}

impl SessionView {
    fn dot_epoch(&self) -> Option<u64> {
        match self.link()? {
            Link::Local(_) => Some(0),
            Link::Remote(s) => s.ready_attachment(),
        }
    }

    fn dot_ready(&self) -> bool {
        !self.stoppable()
            && !self.needs_you()
            && !self.fork_pending
            && !self.edit_waiting()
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
            question,
        })
    }

    pub(crate) fn dot_matches(&self, target: &DotTarget) -> bool {
        self.link().is_some_and(|link| target.link.is(&link))
            && self.dot_target().is_some_and(|now| {
                now.epoch == target.epoch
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
