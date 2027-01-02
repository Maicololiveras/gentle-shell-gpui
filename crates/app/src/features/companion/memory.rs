//! Dot's private notebook. Only the explicitly approved note can enter a Dot turn.
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::features::memory::dot_note;
use crate::shared::{button::ActionButton, data_dir, language::text, themes, ui};
use gentle_core::usage::time::{format_iso_ms, parse_iso_ms};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[cfg(test)]
mod dot_memory;

#[derive(Clone, Default, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Book {
    note: String,
    shared: bool,
    // Legacy `shared` alone never authorizes an upload or model context.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    engram_digest: Option<[u8; 32]>,
    goals: Vec<Goal>,
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Goal {
    title: String,
    deadline: Option<i64>,
    done: bool,
}

fn path() -> Option<PathBuf> {
    data_dir::app().map(|dir| dir.join("gentle-dot-memory.json"))
}

/// Call only after persona::active has authorized this specific Dot turn.
pub(crate) fn approved_context() -> Option<String> {
    Book::load(&path()?).ok()?.approved().map(str::to_owned)
}

impl Book {
    fn load(path: &Path) -> std::io::Result<Self> {
        match themes::settings_to_update(path)?.remove("notebook") {
            Some(value) => Ok(serde_json::from_value(value)?),
            None => Ok(Self::default()),
        }
    }

    fn save(&self, path: &Path) -> std::io::Result<()> {
        themes::write_key(path, "notebook", serde_json::to_value(self)?)
    }

    fn updated(&self, path: &Path, change: impl FnOnce(&mut Book)) -> std::io::Result<Book> {
        // A stale editor must not overwrite a revocation or a newer goal list.
        let mut book = Book::load(path)?;
        if &book != self {
            return Err(std::io::Error::other(
                "Dot notebook changed since it was opened",
            ));
        }
        change(&mut book);
        book.save(path)?;
        Ok(book)
    }

    fn revoke(&mut self) {
        self.shared = false;
        self.engram_digest = None;
    }

    fn edit(&mut self, note: String) {
        self.revoke();
        self.note = note;
    }

    fn approve(&mut self, note: String) {
        self.shared = true;
        self.engram_digest = Some(Sha256::digest(note.as_bytes()).into());
        self.note = note;
    }

    fn approved(&self) -> Option<&str> {
        (self.shared
            && dot_note::valid(&self.note)
            && self.engram_digest == Some(Sha256::digest(self.note.as_bytes()).into()))
        .then_some(self.note.as_str())
    }
}

impl Goal {
    fn new(title: &str, date: &str) -> Option<Self> {
        let title = title.trim();
        if title.is_empty() {
            return None;
        }
        let date = date.trim();
        let deadline = if date.is_empty() {
            None
        } else {
            let ms = parse_iso_ms(date)?;
            if display_date(ms) != date {
                return None;
            }
            Some(ms)
        };
        Some(Self {
            title: title.into(),
            deadline,
            done: false,
        })
    }

    fn due(&self, now: i64) -> bool {
        !self.done && self.deadline.is_some_and(|ms| ms <= now)
    }
}

fn display_date(ms: i64) -> String {
    format_iso_ms(ms)[..16].replace('T', " ")
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

struct Notebook {
    book: Option<Book>,
    _alarm: Option<Task<()>>,
    sharing: bool,
}
impl Global for Notebook {}

pub(super) fn install(cx: &mut App) {
    let book = path().and_then(|path| Book::load(&path).ok());
    publish(book, cx);
}

// Keep the orb and Settings up to date without doing I/O on animation frames.
fn publish(book: Option<Book>, cx: &mut App) {
    let now = now_ms();
    let mut pending: Vec<_> = book
        .iter()
        .flat_map(|b| &b.goals)
        .filter(|g| !g.done)
        .filter_map(|g| g.deadline)
        .filter(|ms| *ms > now)
        .collect();
    pending.sort_unstable();
    let alarm = (!pending.is_empty()).then(|| {
        cx.spawn(async move |cx| {
            for deadline in pending {
                while deadline > now_ms() {
                    let wait = (deadline - now_ms()).clamp(1, 60_000);
                    cx.background_executor()
                        .timer(Duration::from_millis(wait as u64))
                        .await;
                }
                cx.update(|cx| cx.refresh_windows());
            }
        })
    });
    cx.set_global(Notebook {
        book,
        _alarm: alarm,
        sharing: false,
    });
}

fn private(cx: &App) -> bool {
    cx.try_global::<super::Surfaces>().is_none_or(|s| s.private)
}

pub(crate) fn phone_deadlines(cx: &App) -> Vec<i64> {
    if private(cx) {
        return vec![];
    }
    let now = now_ms();
    cx.try_global::<Notebook>()
        .and_then(|n| n.book.as_ref())
        .map(|b| {
            b.goals
                .iter()
                .filter(|g| g.due(now))
                .filter_map(|g| g.deadline)
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn due_count(cx: &App) -> usize {
    if private(cx) {
        return 0;
    }
    let now = now_ms();
    cx.try_global::<Notebook>()
        .and_then(|n| n.book.as_ref())
        .map_or(0, |b| b.goals.iter().filter(|g| g.due(now)).count())
}

#[derive(IntoElement)]
pub(crate) struct Settings;

impl RenderOnce for Settings {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        window.use_keyed_state("dot-notebook", cx, |window, cx| {
            let saved = cx
                .try_global::<Notebook>()
                .and_then(|n| n.book.clone())
                .unwrap_or_default();
            Editor {
                original: saved.clone(),
                note: cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .auto_grow(2, 6)
                        .default_value(saved.note)
                }),
                title: cx.new(|cx| InputState::new(window, cx)),
                date: cx.new(|cx| InputState::new(window, cx)),
                message: None,
            }
        })
    }
}

struct Editor {
    original: Book,
    note: Entity<TextareaState>,
    title: Entity<InputState>,
    date: Entity<InputState>,
    message: Option<&'static str>,
}

impl Editor {
    fn save(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Book)) -> bool {
        cx.notify();
        let Some(book) = path()
            .filter(|_| !cx.global::<Notebook>().sharing)
            .and_then(|path| self.original.updated(&path, change).ok())
        else {
            self.message = Some("dot.memory_error");
            return false;
        };
        self.message = Some("dot.memory_saved");
        self.original = book.clone();
        publish(Some(book), cx);
        cx.refresh_windows();
        true
    }

    fn share(&mut self, cx: &mut Context<Self>) {
        let note = self.note.read(cx).value().to_string();
        if !dot_note::valid(&note) {
            self.message = Some("dot.memory_limit");
            cx.notify();
            return;
        }
        if private(cx)
            || cx.global::<Notebook>().sharing
            || path().and_then(|p| Book::load(&p).ok()).as_ref() != Some(&self.original)
        {
            self.message = Some("dot.memory_error");
            cx.notify();
            return;
        }
        cx.global_mut::<Notebook>().sharing = true;
        self.message = None;
        cx.refresh_windows();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { dot_note::share(&note).then_some(note) })
                .await;
            cx.update(|cx| {
                cx.global_mut::<Notebook>().sharing = false;
                cx.refresh_windows();
            });
            let _ = this.update(cx, |this, cx| {
                // Never approve a different draft or overwrite a changed notebook.
                if !private(cx)
                    && let Some(note) = result
                    && this.note.read(cx).value().as_ref() == note
                {
                    this.save(cx, |book| book.approve(note));
                } else {
                    this.message = Some("dot.memory_engram_error");
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(book) = cx.try_global::<Notebook>().and_then(|n| n.book.as_ref()) else {
            return v_flex()
                .text_color(ui::danger())
                .child(text(cx, "dot.memory_error"));
        };
        let sharing = cx.global::<Notebook>().sharing;
        let shared = book.approved().is_some();
        let share_label = if shared {
            text(cx, "dot.memory_revoke")
        } else {
            text(cx, "dot.memory_share")
        };
        let mut page = v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .text_sm()
            .child(Textarea::new(&self.note))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        ActionButton::new("dot-memory-save")
                            .small()
                            .disabled(sharing)
                            .label(text(cx, "dot.memory_save"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let note = this.note.read(cx).value().to_string();
                                this.save(cx, |book| book.edit(note));
                            })),
                    )
                    .child(
                        ActionButton::new("dot-memory-share")
                            .small()
                            .loading(sharing)
                            .disabled(!shared && private(cx))
                            .label(share_label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if shared {
                                    this.save(cx, Book::revoke);
                                } else {
                                    this.share(cx);
                                }
                            })),
                    ),
            );
        if let Some(key) = self.message {
            page = page.child(
                div()
                    .text_color(if key == "dot.memory_saved" {
                        ui::muted()
                    } else {
                        ui::danger()
                    })
                    .child(text(cx, key)),
            );
        }
        page = page
            .child(text(cx, "dot.goal_title"))
            .child(Input::new(&self.title))
            .child(text(cx, "dot.goal_deadline"))
            .child(Input::new(&self.date))
            .child(
                h_flex().child(
                    ActionButton::new("dot-goal-add")
                        .disabled(sharing)
                        .small()
                        .label(text(cx, "dot.goal_add"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            let Some(goal) = Goal::new(
                                &this.title.read(cx).value(),
                                &this.date.read(cx).value(),
                            ) else {
                                this.message = Some("dot.goal_invalid");
                                cx.notify();
                                return;
                            };
                            if this.save(cx, |book| book.goals.push(goal)) {
                                for input in [&this.title, &this.date] {
                                    input.update(cx, |state, cx| state.set_value("", window, cx));
                                }
                            }
                        })),
                ),
            );
        let now = now_ms();
        for (index, goal) in book.goals.iter().enumerate() {
            let due = goal.due(now);
            let status = if goal.done {
                text(cx, "dot.goal_done")
            } else if due {
                text(cx, "dot.goal_due")
            } else {
                text(cx, "dot.goal_open")
            };
            let toggle = if goal.done {
                text(cx, "dot.goal_reopen")
            } else {
                text(cx, "dot.goal_complete")
            };
            let date = goal.deadline.map(display_date).unwrap_or_default();
            page = page.child(
                v_flex()
                    .min_w_0()
                    .gap_1()
                    .child(
                        div()
                            .text_color(if due { ui::warning() } else { ui::muted() })
                            .child(format!("{status} {date}")),
                    )
                    .child(goal.title.clone())
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .child(
                                ActionButton::new(("dot-goal-toggle", index))
                                    .disabled(sharing)
                                    .small()
                                    .label(toggle)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.save(cx, |book| {
                                            let goal = &mut book.goals[index];
                                            goal.done = !goal.done;
                                        });
                                    })),
                            )
                            .child(
                                ActionButton::new(("dot-goal-delete", index))
                                    .disabled(sharing)
                                    .small()
                                    .label(text(cx, "dot.goal_delete"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.save(cx, |book| {
                                            book.goals.remove(index);
                                        });
                                    })),
                            ),
                    ),
            );
        }
        page
    }
}
