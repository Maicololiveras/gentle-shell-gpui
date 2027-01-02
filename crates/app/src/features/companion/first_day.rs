//! Desktop-only first run. A project read is never permission to disclose it to a model.
use crate::features::memory::onboarding::{self, Card};
use crate::shared::{button::ActionButton, data_dir, language, themes, ui};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    revision: u64,
    name: String,
    note: String,
    cards: Vec<Card>,
    share: bool,
}

fn valid_name(s: &str) -> bool {
    !s.trim().is_empty() && s.chars().count() <= 60 && !s.chars().any(char::is_control)
}

impl Profile {
    fn read(path: &Path) -> Option<Self> {
        let value = themes::settings_to_update(path).ok()?.remove("profile");
        match value {
            None => Some(Self::default()),
            Some(value) => serde_json::from_value(value).ok(),
        }
    }

    fn save(&mut self, path: &Path) -> bool {
        if !valid_name(&self.name) || self.note.len() > 1024 || self.cards.len() > 2000
            || Self::read(path).is_none_or(|old| old.revision != self.revision) {
            return false;
        }
        let Some(revision) = self.revision.checked_add(1) else { return false };
        let mut next = serde_json::json!(self);
        next["revision"] = revision.into();
        if themes::write_key(path, "profile", next).is_err() { return false; }
        self.revision = revision;
        true
    }

    fn context(&self) -> Option<String> {
        if !self.share || !valid_name(&self.name) || self.revision == 0 { return None; }
        let mut result = serde_json::json!({"name":self.name,"note":self.note,"cards":[]});
        for card in &self.cards {
            result["cards"].as_array_mut()?.push(serde_json::to_value(card).ok()?);
            if result.to_string().len() > 4096 {
                result["cards"].as_array_mut()?.pop();
                break;
            }
        }
        let json = result.to_string();
        (json.len() <= 4096).then_some(json)
    }
}

fn path() -> Option<std::path::PathBuf> {
    data_dir::app().map(|p| p.join("dot-first-day.json"))
}

pub(crate) fn context() -> Option<String> {
    Profile::read(&path()?)?.context()
}

pub(crate) fn name() -> Option<String> {
    let p = Profile::read(&path()?)?;
    (p.revision > 0 && valid_name(&p.name)).then_some(p.name)
}

#[derive(IntoElement)]
pub(crate) struct Setup;
impl RenderOnce for Setup {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        window.use_keyed_state("dot-first-day", cx, |window, cx| {
            let p = path().and_then(|p| Profile::read(&p)).unwrap_or_default();
            let step = if p.revision == 0 { Step::Welcome } else { Step::Saved };
            Editor {
                name: cx.new(|cx| InputState::new(window, cx).default_value(p.name.clone())),
                note: cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 3).default_value(p.note.clone())),
                profile: p, step, cursor: 0, message: None, selected: Vec::new(),
            }
        })
    }
}

#[derive(PartialEq)]
enum Step { Welcome, Reading, Projects, Review, Saved }
struct Editor {
    name: Entity<InputState>,
    note: Entity<TextareaState>,
    profile: Profile,
    step: Step,
    cursor: usize,
    message: Option<&'static str>,
    selected: Vec<(String, bool)>,
}

impl Editor {
    fn capture(&mut self, cx: &App) -> bool {
        self.profile.name = self.name.read(cx).value().trim().to_owned();
        self.profile.note = self.note.read(cx).value().trim().to_owned();
        let valid = valid_name(&self.profile.name) && self.profile.note.len() <= 1024;
        self.message = (!valid).then_some("dot.first_invalid");
        valid
    }

    fn discover(&mut self, cx: &mut Context<Self>) {
        if !self.capture(cx) { return; }
        self.step = Step::Reading;
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async { onboarding::projects() }).await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(names) if !names.is_empty() => {
                        this.selected = names.into_iter().map(|s| (s, false)).collect();
                        this.cursor = 0;
                        this.step = Step::Projects;
                    }
                    Ok(_) => { this.step = Step::Review; this.message = Some("dot.first_empty"); }
                    Err(_) => { this.step = Step::Welcome; this.message = Some("dot.first_error"); }
                }
                cx.notify();
            });
        }).detach();
    }

    fn scan(&mut self, all: bool, cx: &mut Context<Self>) {
        let projects: Vec<_> = self.selected.iter().filter(|(_, on)| all || *on).map(|(p, _)|p.clone()).collect();
        if projects.is_empty() { self.message = Some("dot.first_choose"); return; }
        self.message = None;
        self.step = Step::Reading;
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { onboarding::scan(&projects) }).await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(cards) if cards.len() <= 2000 => {
                        this.profile.cards = cards;
                        this.profile.share = false;
                        this.cursor = 0;
                        this.step = Step::Review;
                        if this.profile.cards.is_empty() { this.message = Some("dot.first_empty"); }
                    }
                    _ => { this.step = Step::Projects; this.message = Some("dot.first_error"); }
                }
                cx.notify();
            });
        }).detach();
    }

    fn confirm(&mut self, share: bool, cx: &App) {
        if !self.capture(cx) { return; }
        self.profile.share = share;
        if path().is_some_and(|p| self.profile.save(&p)) {
            self.step = Step::Saved;
        } else { self.message = Some("dot.first_conflict"); }
    }
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = |key| language::text(cx, key);
        let button = |key: &'static str| ActionButton::new(key).small().label(t(key));
        let mut panel = v_flex().gap_2().min_w_0().w_full().text_sm().text_color(ui::fg());
        let mut actions = h_flex().gap_2().flex_wrap();
        macro_rules! action {
            ($label:literal, $callback:expr) => {{
                actions = actions.child(button($label).on_click(cx.listener(|this, _, _, cx| {
                    ($callback)(this, cx);
                    cx.notify();
                })));
            }};
        }
        if let Some(key) = self.message { panel = panel.child(div().text_color(ui::danger()).child(t(key))); }
        if matches!(self.step, Step::Welcome | Step::Review) {
            panel = panel.child(t("dot.first_name")).child(Input::new(&self.name))
                .child(t("dot.first_note")).child(Textarea::new(&self.note));
        }
        let count = match self.step {
            Step::Welcome => {
                panel = panel.child(t("dot.first_consent"));
                action!("dot.first_discover", Self::discover);
                action!("dot.first_manual", |this: &mut Self, cx: &mut Context<Self>| {
                    if this.capture(cx) { this.step = Step::Review; this.cursor = 0; }
                });
                action!("dot.first_later", |this: &mut Self, _: &mut Context<Self>| { this.step = Step::Saved; });
                0
            }
            Step::Reading => { panel = panel.child(t("dot.first_reading")); 0 }
            Step::Projects => {
                let (project, active) = &self.selected[self.cursor];
                panel = panel.child(t("dot.first_scope")).child(format!("{} / {} · {}", self.cursor+1, self.selected.len(), project));
                let label = if *active { "dot.first_exclude" } else { "dot.first_include" };
                actions = actions.child(button(label).on_click(cx.listener(|this, _, _, cx| {
                    let on = &mut this.selected[this.cursor].1;
                    *on = !*on;
                    cx.notify();
                })));
                action!("dot.first_selected", |this: &mut Self, cx: &mut Context<Self>| this.scan(false, cx));
                action!("dot.first_all", |this: &mut Self, cx: &mut Context<Self>| this.scan(true, cx));
                self.selected.len()
            }
            Step::Review => {
                panel = panel.child(t("dot.first_review"));
                if let Some(card) = self.profile.cards.get(self.cursor) {
                    panel = panel.child(format!("{} / {} · {} · {} #{}\n{}", self.cursor+1,self.profile.cards.len(),card.kind,card.project,card.source,card.text));
                    action!("dot.first_remove", |this: &mut Self, _: &mut Context<Self>| {
                        this.profile.cards.remove(this.cursor);
                        this.cursor = this.cursor.saturating_sub(1);
                    });
                }
                action!("dot.first_local", |this: &mut Self, cx: &mut Context<Self>| this.confirm(false,cx));
                action!("dot.first_share", |this: &mut Self, cx: &mut Context<Self>| this.confirm(true,cx));
                self.profile.cards.len()
            }
            Step::Saved => {
                if self.profile.revision > 0 {
                    panel = panel.child(format!("{} · {} {} · {}", self.profile.name, self.profile.cards.len(),t("dot.first_cards"),t(if self.profile.share {"dot.first_shared"} else {"dot.first_private"})));
                }
                action!("dot.first_edit", |this: &mut Self, _: &mut Context<Self>| { this.step = Step::Welcome; this.message = None; });
                0
            }
        };
        if count > 1 {
            if self.cursor > 0 { action!("dot.first_prev", |this: &mut Self, _: &mut Context<Self>| this.cursor -= 1); }
            if self.cursor+1 < count { action!("dot.first_next", |this: &mut Self, _: &mut Context<Self>| this.cursor += 1); }
        }
        if matches!(self.step, Step::Projects | Step::Review) {
            action!("dot.first_back", |this: &mut Self, _: &mut Context<Self>| { this.step=Step::Welcome; this.message=None; });
        }
        panel.child(actions)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn consent_is_separate_and_stale_updates_cannot_restore_access() {
        let root = crate::TestDir::new();
        let path = root.0.join("profile.json");
        let mut p = Profile::read(&path).unwrap();
        assert!(!p.save(&path));
        assert!(!path.exists());
        p.name = "Alex".into();
        assert!(p.save(&path));
        assert!(Profile::read(&path).unwrap().context().is_none());
        p.share = true;
        assert!(p.save(&path));
        let mut stale = Profile::read(&path).unwrap();
        assert!(stale.context().unwrap().contains("Alex"));
        p.share = false;
        assert!(p.save(&path));
        assert!(!stale.save(&path));
        assert!(Profile::read(&path).unwrap().context().is_none());
    }
}
