//! Local grants are exact machine/bot pairs, not names or relay-side permissions.
use super::{BotKey, dot::online};
use crate::features::remote;
use crate::shared::{button::ActionButton, data_dir, language::text, themes, ui};
use gentle_core::remote_machines::{SshAddress, THIS_MACHINE, TailnetAddress};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;
use pi_rpc::remote::relay::{BotDefinition, saved_id};
use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Roster {
    bots: Vec<BotKey>,
}

fn path() -> io::Result<PathBuf> {
    data_dir::app()
        .map(|dir| dir.join("gentle-dot-bots.json"))
        .ok_or_else(|| io::Error::other("no app directory"))
}

fn valid(machine: &str, bot: &str) -> bool {
    saved_id(bot)
        && (machine == THIS_MACHINE
            || SshAddress::parse(machine).is_ok_and(|a| a.to_url() == machine)
            || TailnetAddress::parse(machine).is_ok_and(|a| a.to_url() == machine))
}

impl Roster {
    pub(super) fn current() -> io::Result<Self> {
        Self::load(&path()?)
    }

    pub(super) fn load(path: &Path) -> io::Result<Self> {
        let data = match std::fs::read(path) {
            Ok(data) => data,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e),
        };
        // Serde also accepts positional arrays for structs. Require the named object.
        if data.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let roster: Self = serde_json::from_slice(&data)?;
        let mut seen = HashSet::new();
        for key in &roster.bots {
            if !valid(&key.0, &key.1) || !seen.insert(key) {
                return Err(io::ErrorKind::InvalidData.into());
            }
        }
        Ok(roster)
    }

    pub(super) fn contains(&self, machine: &str, bot: &str) -> bool {
        self.bots.iter().any(|(m, b)| m == machine && b == bot)
    }

    pub(super) fn select<'a>(
        &self,
        machine: &str,
        list: &'a [BotDefinition],
        managed: bool,
    ) -> impl Iterator<Item = &'a BotDefinition> {
        list.iter()
            .filter(move |bot| self.contains(machine, &bot.id) == managed)
    }

    pub(super) fn change(path: &Path, machine: &str, bot: &str, grant: bool) -> io::Result<()> {
        if !valid(machine, bot) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut roster = Self::load(path)?;
        if grant == roster.contains(machine, bot) {
            return Ok(());
        }
        if grant {
            roster.bots.push((machine.into(), bot.into()));
        } else {
            roster.bots.retain(|(m, b)| m != machine || b != bot);
        }
        themes::write_key(path, "bots", serde_json::to_value(roster.bots)?)
    }
}

pub(crate) fn dot_manages(machine: &str, bot: &str) -> bool {
    Roster::current().is_ok_and(|r| r.contains(machine, bot))
}

struct SaveFailed(bool);
impl Global for SaveFailed {}

pub(super) fn change(machine: &str, bot: &str, grant: bool, cx: &mut App) -> bool {
    // A menu may outlive its owner connection. Revocation never needs a connection.
    let allowed = !grant
        || online(machine, cx).is_ok_and(|m| m.bots.listed.iter().flatten().any(|b| b.id == bot));
    let saved = allowed
        && path()
            .and_then(|p| Roster::change(&p, machine, bot, grant))
            .is_ok();
    cx.set_global(SaveFailed(!saved));
    cx.refresh_windows();
    saved
}

fn bot_label(bot: &BotDefinition, host: &str, list: &[BotDefinition]) -> String {
    if list
        .iter()
        .any(|other| other.id != bot.id && other.spec.name == bot.spec.name)
    {
        format!("{} · {} · {host}", bot.id, bot.spec.name)
    } else {
        format!("{} · {host}", bot.spec.name)
    }
}

fn rows(roster: &Roster, managed: bool, cx: &App) -> Vec<(BotKey, String)> {
    let mut rows = Vec::new();
    let Some(remote) = remote::get(cx) else {
        return rows;
    };
    for machine in remote.machines() {
        let key = &machine.saved.fingerprint;
        if !machine.bots_online() || machine.bots.list_failed {
            continue;
        }
        let Some(list) = &machine.bots.listed else {
            continue;
        };
        let host = if machine.saved.is_this_machine() {
            text(cx, "settings.remote.this_machine").to_string()
        } else {
            machine.saved.name.clone()
        };
        for bot in roster.select(key, list, managed) {
            let label = bot_label(bot, &host, list);
            rows.push(((key.clone(), bot.id.clone()), label));
        }
    }
    rows
}

pub(crate) fn dot_roster_names(cx: &App) -> Vec<String> {
    Roster::current()
        .map(|r| {
            rows(&r, true, cx)
                .into_iter()
                .map(|(_, name)| name)
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn dot_roster_settings(cx: &App) -> Div {
    let roster = Roster::current();
    let mut panel = v_flex()
        .w_full()
        .min_w_0()
        .gap_2()
        .child(text(cx, "dot.roster_title"))
        .child(
            div()
                .text_sm()
                .text_color(ui::muted())
                .child(text(cx, "dot.roster_hint")),
        )
        .child(text(cx, "dot.title"));
    if roster.is_err() || cx.try_global::<SaveFailed>().is_some_and(|e| e.0) {
        panel = panel.child(
            div()
                .text_color(ui::danger())
                .child(text(cx, "dot.roster_error")),
        );
    }
    let Ok(roster) = roster else {
        return panel;
    };
    for ((machine, bot), label) in rows(&roster, true, cx) {
        panel = panel.child(
            h_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .child(div().flex_1().min_w_0().child(label))
                .child(
                    ActionButton::new(format!("dot-remove-{machine}-{bot}"))
                        .secondary()
                        .small()
                        .label(text(cx, "dot.roster_remove"))
                        .on_click(move |_, _, cx| {
                            change(&machine, &bot, false, cx);
                        }),
                ),
        );
    }
    let available = rows(&roster, false, cx);
    if !available.is_empty() {
        panel = panel.child(
            h_flex().child(
                ActionButton::new("dot-assign-bot")
                    .secondary()
                    .small()
                    .dropdown_caret(true)
                    .label(text(cx, "dot.roster_add"))
                    .dropdown_menu(move |mut menu, _, _| {
                        for ((machine, bot), label) in &available {
                            let (machine, bot) = (machine.clone(), bot.clone());
                            menu = menu.item(PopupMenuItem::new(label.clone()).on_click(
                                move |_, _, cx| {
                                    change(&machine, &bot, true, cx);
                                },
                            ));
                        }
                        menu
                    }),
            ),
        );
    }
    panel
}

#[cfg(test)]
mod tests {
    use super::{BotDefinition, bot_label};
    use pi_rpc::remote::relay::BotSpec;

    #[test]
    fn equal_names_are_distinguishable_before_and_after_assignment() {
        let bots = ["0000000000000001", "0000000000000002"].map(|id| BotDefinition {
            id: id.into(),
            spec: BotSpec {
                name: "Review".into(),
                cwd: "/work".into(),
                instructions: "".into(),
            },
        });
        for bot in &bots {
            let label = bot_label(bot, "Studio", &bots);
            assert!(label.contains(&bot.id), "ambiguous label: {label}");
            assert!(label.contains("Review · Studio"));
        }
        assert_eq!(bot_label(&bots[0], "Studio", &bots[..1]), "Review · Studio");
    }
}
