//! Talking with the coordinator: it listens, sends what was said after a pause,
//! reads the answer aloud with this Mac's own voice, and listens again, until
//! the user ends it. Hearing is the composer's dictation ([`super::voice`]).

use std::io::Write as _;
use std::process::{Child, Command, Stdio};
use std::sync::LazyLock;
use std::time::Duration;

use gpui_kit::{App, Context};
use regex::Regex;

use super::SessionView;
use crate::shared::language;

/// Silence after which what was said is over.
const PAUSE: Duration = Duration::from_millis(1500);
/// How often it looks whether it finished reading.
const LOOK: Duration = Duration::from_millis(100);
/// Voices of macOS that sound like a person, by the language they speak.
const VOICES: [(&str, &str); 3] = [("es", "Paulina"), ("es", "Mónica"), ("en", "Samantha")];

pub(super) enum Talk {
    /// With how many times what is heard changed.
    Listening(usize),
    /// The turn goes on, after this last answer.
    Waiting(Option<String>),
    /// It reads the answer; the process once it started.
    Speaking(Option<Speech>),
}

/// What reads aloud, which stops with it.
pub(super) struct Speech(Child);

impl Drop for Speech {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl SessionView {
    pub(super) fn talking(&self) -> bool {
        self.talk.is_some()
    }

    pub(super) fn toggle_talk(&mut self, cx: &mut Context<Self>) {
        if !self.end_talk(cx) {
            self.listen(cx);
        }
    }

    /// End it, with what it was at; whether there was one.
    pub(super) fn end_talk(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(talk) = self.talk.take() else {
            return false;
        };
        if matches!(talk, Talk::Listening(_)) {
            self.in_window(cx, |this, window, cx| {
                this.voice_remove_provisional(window, cx);
            });
            self.voice_send_pending = false;
            self.cancel_voice(cx);
        }
        cx.notify();
        true
    }

    fn listen(&mut self, cx: &mut Context<Self>) {
        if !self.dictating(cx) {
            self.toggle_voice(cx);
        }
        // Not when it asks to install its model first.
        self.talk = self.dictating(cx).then_some(Talk::Listening(0));
        cx.notify();
    }

    /// What came of the dictation, before the composer takes it.
    pub(super) fn talk_heard(&mut self, told: &super::voice::Dictated, cx: &mut Context<Self>) {
        let Some(Talk::Listening(changes)) = &mut self.talk else {
            return;
        };
        if told.transcript.is_some() {
            self.voice_send_pending = true;
            self.talk = Some(Talk::Waiting(self.last_said().map(str::to_owned)));
        } else if told.error.is_some() {
            self.talk = None;
        } else if told.partial.as_ref().is_some_and(|it| !it.is_empty()) {
            *changes += 1;
            let changes = *changes;
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(PAUSE).await;
                let _ = this.update(cx, |this, cx| {
                    let quiet = matches!(this.talk, Some(Talk::Listening(now)) if now == changes);
                    if quiet && this.dictating(cx) {
                        this.voice_send_cut(cx);
                    }
                });
            })
            .detach();
        }
    }

    /// The turn ended: its answer is read.
    pub(super) fn talk_settled(&mut self, aborted: bool, cx: &mut Context<Self>) {
        let Some(Talk::Waiting(before)) = &self.talk else {
            return;
        };
        if aborted {
            self.end_talk(cx);
            return;
        }
        let said = self.last_said().map(str::to_owned);
        let new = said.filter(|said| Some(said) != before.as_ref());
        let Some(text) = new.map(|said| spoken(&said)) else {
            self.listen(cx);
            return;
        };
        self.talk = Some(Talk::Speaking(None));
        let code = language::code(cx);
        cx.spawn(async move |this, cx| {
            let begun = cx
                .background_executor()
                .spawn(async move { say(&text, &code) })
                .await;
            let _ = this.update(cx, |this, cx| {
                // It may have ended meanwhile.
                if let Some(Talk::Speaking(speech)) = &mut this.talk {
                    *speech = begun.ok();
                }
                cx.notify();
            });
            loop {
                cx.background_executor().timer(LOOK).await;
                let goes = this.update(cx, |this, cx| {
                    let Some(Talk::Speaking(speech)) = &mut this.talk else {
                        return false;
                    };
                    let reads = speech.as_mut().map(|speech| speech.0.try_wait());
                    let reads = matches!(reads, Some(Ok(None)));
                    if !reads {
                        this.listen(cx);
                    }
                    reads
                });
                if !goes.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
        cx.notify();
    }

    /// Whether it is the coordinator, on a Mac, where the app can speak.
    pub(super) fn can_talk(&self, cx: &App) -> bool {
        cfg!(target_os = "macos")
            && crate::features::workspace::follows_coordinator(self, cx)
            && self.desktop.voice().available()
    }
}

/// `text` as it is read aloud: no code, addresses nor marks.
fn spoken(text: &str) -> String {
    static LEFT_OUT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?s)```.*?(```|$)|\]\([^)]*\)|https?://\S+|(?m)^\s*[-*+>#|]+\s|[`*#\[|]")
            .unwrap()
    });
    LEFT_OUT.replace_all(text, " ").trim().to_owned()
}

/// The voice for `code`, when `listing` (`say -v ?`) has it.
fn voice(listing: &str, code: &str) -> Option<&'static str> {
    let mut voices = VOICES.iter().filter(|(speaks, _)| *speaks == code);
    let has = |name: &str| listing.lines().any(|line| line.starts_with(name));
    voices.find(|(_, name)| has(name)).map(|(_, name)| *name)
}

/// Begins to read `text`, which it is given apart from its arguments.
fn say(text: &str, code: &str) -> std::io::Result<Speech> {
    // A test makes no sound.
    let mut command = Command::new(if cfg!(test) { "cat" } else { "/usr/bin/say" });
    if !cfg!(test) {
        let listing = Command::new("/usr/bin/say").args(["-v", "?"]).output()?;
        if let Some(voice) = voice(&String::from_utf8_lossy(&listing.stdout), code) {
            command.args(["-v", voice]);
        }
    }
    let quiet = command.stdout(Stdio::null()).stderr(Stdio::null());
    let mut speech = Speech(quiet.stdin(Stdio::piped()).spawn()?);
    if let Some(mut input) = speech.0.stdin.take() {
        input.write_all(text.as_bytes())?;
    }
    Ok(speech)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_reads_words_and_not_marks() {
        let text = "## Done\n- **Shop**: see [the PR](https://x.y/1)\n```sh\nrm x\n```\nAll `ok`.";
        let said = spoken(text);
        for left_out in ["#", "*", "https", "rm x", "`", "["] {
            assert!(!said.contains(left_out), "{said}");
        }
        for read in ["Done", "Shop", "the PR", "All", "ok"] {
            assert!(said.contains(read), "{said}");
        }
    }

    #[test]
    fn it_speaks_in_the_language_of_the_app_when_it_can() {
        let listing = "Mónica (Spanish (Spain)) es_ES    # ¡Hola!\nSamantha  en_US  # Hello!\n";
        assert_eq!(voice(listing, "es"), Some("Mónica"));
        assert_eq!(voice(listing, "en"), Some("Samantha"));
        assert_eq!(voice("", "es"), None);
    }
}
