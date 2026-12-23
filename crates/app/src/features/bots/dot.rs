//! Dot requests use the same owner connection and confirmed state as the sidebar.
//! Consent belongs to the caller. Never turn a successful send into a confirmed run.

use std::sync::mpsc::Sender;
use std::time::Duration;

use gpui_kit::*;
use pi_rpc::remote::relay::{BotDailyActivation, BotSpec, DeviceMessage, minute_of_day};
use serde_json::{Value, json};

use super::dot_roster::{self, Roster};
use crate::features::companion::permissions::ActionKind;
use crate::features::remote::{self, AssignmentHistory, AssignmentRun, BotCreateError};

#[derive(Debug, serde::Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum BotAction {
    ListBots {},
    CreateBot {
        machine: String,
        name: String,
        folder: String,
        instructions: String,
    },
    ListAssignments {
        machine: String,
        bot: String,
    },
    SubmitAssignment {
        machine: String,
        bot: String,
        text: String,
    },
    StartAssignment {
        machine: String,
        bot: String,
        assignment: String,
    },
    ReadSchedule {
        machine: String,
        bot: String,
    },
    SetSchedule {
        machine: String,
        bot: String,
        enabled: bool,
        #[serde(default, deserialize_with = "present")]
        text: Option<String>,
        #[serde(default, deserialize_with = "present")]
        time: Option<String>,
        #[serde(default, deserialize_with = "present")]
        days: Option<Vec<u8>>,
    },
}

// Optional means omitted, not an explicit null in an approved request.
fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

impl BotAction {
    pub(crate) fn kind(&self) -> ActionKind {
        match self {
            Self::ListBots {} => ActionKind::ListBots,
            Self::CreateBot { .. } => ActionKind::CreateBot,
            Self::ListAssignments { .. } => ActionKind::ListAssignments,
            Self::SubmitAssignment { .. } => ActionKind::SubmitAssignment,
            Self::StartAssignment { .. } => ActionKind::StartAssignment,
            Self::ReadSchedule { .. } => ActionKind::ReadSchedule,
            Self::SetSchedule { .. } => ActionKind::SetSchedule,
        }
    }

    pub(crate) fn validate(&self, cx: &App) -> Result<(), String> {
        let (target, bot) = match self {
            Self::ListBots {} => return remote::get(cx).map(|_| ()).ok_or("unavailable".into()),
            Self::CreateBot {
                machine,
                name,
                folder,
                instructions,
            } => {
                online(machine, cx)?;
                Roster::current().map_err(|_| "roster_unavailable")?;
                BotSpec::parse(&json!({"name":name,"cwd":folder,"instructions":instructions}))
                    .map_err(|_| "invalid_bot")?;
                return Ok(());
            }
            Self::ListAssignments { machine, bot }
            | Self::SubmitAssignment { machine, bot, .. }
            | Self::StartAssignment { machine, bot, .. }
            | Self::ReadSchedule { machine, bot }
            | Self::SetSchedule { machine, bot, .. } => (machine, bot),
        };
        let machine = online(target, cx)?;
        if !super::dot_manages(target, bot)
            || !machine.bots.listed.iter().flatten().any(|b| b.id == *bot)
        {
            return Err("unknown_bot".into());
        }
        let inbox = machine.assignments(bot);
        match self {
            Self::ReadSchedule { .. } | Self::SetSchedule { .. } if !machine.daily_online() => {
                return Err("schedule_unavailable".into());
            }
            Self::ReadSchedule { .. } => {}
            Self::SetSchedule { .. } => {
                self.daily_change(machine)?;
            }
            _ if !machine.assignments_online() => return Err("assignments_unavailable".into()),
            Self::SubmitAssignment { text, .. } => {
                if let Some(attempt) = inbox.and_then(|i| i.attempt.as_ref()) {
                    return Err(if attempt.is_pending() {
                        "pending".into()
                    } else {
                        "unconfirmed".into()
                    });
                }
                if inbox.is_some_and(|i| i.rejected.is_some()) {
                    return Err("rejected_assignment_unresolved".into());
                }
                DeviceMessage::parse(&json!({
                    "type":"bot_assignment_submit", "id":"validate", "botId":bot,
                    "submissionId":"validate", "text":text
                }))
                .map_err(|_| "invalid_assignment")?;
            }
            Self::StartAssignment { assignment, .. }
                if !inbox.is_some_and(|i| {
                    matches!(i.history, AssignmentHistory::Ready)
                        && i.records.iter().any(|r| r.id == *assignment)
                }) || !super::startable(machine, bot, assignment) =>
            {
                return Err("not_startable".into());
            }
            _ => {}
        }
        Ok(())
    }

    fn daily_change(
        &self,
        machine: &remote::Machine,
    ) -> Result<Option<BotDailyActivation>, String> {
        let Self::SetSchedule {
            bot,
            enabled,
            text,
            time,
            days,
            ..
        } = self
        else {
            unreachable!()
        };
        let state = machine.bot_daily(bot).ok_or("read_schedule_first")?;
        if state.is_pending() {
            return Err("pending".into());
        }
        if state.refused.is_some() {
            return Err("schedule_refused".into());
        }
        let rule = state.rule.as_ref().ok_or("read_schedule_first")?;
        schedule(
            rule.as_ref(),
            state.clock.is_some(),
            *enabled,
            text.as_deref(),
            time.as_deref(),
            days.as_deref(),
        )
    }
}

pub(super) fn online<'a>(target: &str, cx: &'a App) -> Result<&'a remote::Machine, String> {
    super::machine(target, cx)
        .filter(|m| m.bots_online() && m.bots.listed.is_some() && !m.bots.list_failed)
        .ok_or_else(|| "bots_unavailable".into())
}

// Only approved request text can become work, even if the host rule changed during consent.
fn schedule(
    current: Option<&BotDailyActivation>,
    has_clock: bool,
    enabled: bool,
    text: Option<&str>,
    time: Option<&str>,
    days: Option<&[u8]>,
) -> Result<Option<BotDailyActivation>, String> {
    if !enabled {
        return if text.is_none() && time.is_none() && days.is_none() {
            Ok(None)
        } else {
            Err("invalid_schedule".into())
        };
    }
    let text = text.ok_or("daily_work_required")?;
    if !has_clock || time.is_none_or(|t| minute_of_day(t).is_none()) {
        return Err("invalid_schedule_time".into());
    }
    let mut rule = json!({
        "workKey": current.map_or("daily", |r| r.work_key.as_str()),
        "text": text,
        "time": time
    });
    if let Some(days) = days {
        if !(1..=7).contains(&days.len()) || days.iter().any(|d| !(1..=7).contains(d)) {
            return Err("invalid_schedule_days".into());
        }
        let mut mapped: Vec<_> = days.iter().map(|d| d % 7).collect();
        mapped.sort_unstable();
        if mapped.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err("invalid_schedule_days".into());
        }
        rule["days"] = json!(mapped);
    } else if let Some(days) = current.and_then(|r| r.days.as_ref()) {
        rule["days"] = json!(days);
    }
    BotDailyActivation::parse(&rule)
        .map(Some)
        .map_err(|_| "invalid_schedule".into())
}

fn schedule_reply(rule: Option<&BotDailyActivation>) -> Value {
    let Some(rule) = rule else {
        return json!({"ok":true,"enabled":false});
    };
    let mut days = rule.days.clone().unwrap_or_else(|| (0..7).collect());
    if days.first() == Some(&0) {
        days.rotate_left(1);
        *days.last_mut().unwrap() = 7;
    }
    // A missing time denotes the host's legacy midnight UTC rule, not local midnight.
    json!({"ok":true,"enabled":true,"time":rule.time,"days":days})
}

fn failure(error: &str) -> Value {
    json!({"ok":false,"error":error})
}

pub(crate) fn execute(action: BotAction, reply: Sender<Value>, cx: &mut App) {
    if let Err(error) = action.validate(cx) {
        let _ = reply.send(failure(&error));
        return;
    }
    let response = match action {
        BotAction::ListBots {} => {
            // The relay bounds each list, but not the aggregate across owner connections.
            let mut remaining = 48 * 1024;
            let mut rows = Vec::new();
            let mut truncated = false;
            let roster = Roster::current().unwrap_or_default();
            let machines = remote::get(cx).unwrap().machines();
            for machine in machines.iter().filter(|m| m.bots_online()) {
                let bots = machine.bots.listed.as_ref().map(|list| {
                    if machine.bots.list_failed {
                        return Vec::new();
                    }
                    roster
                        .select(&machine.saved.fingerprint, list, true)
                        .map(|b| json!({"bot":b.id,"name":b.spec.name}))
                        .collect::<Vec<_>>()
                });
                let row = json!({
                    "machine":machine.saved.fingerprint, "bots":bots,
                    "failed":machine.bots.list_failed
                });
                let size = row.to_string().len() + 1;
                if size > remaining {
                    truncated = true;
                    break;
                }
                remaining -= size;
                rows.push(row);
            }
            json!({"ok":true,"machines":rows,"truncated":truncated})
        }
        BotAction::CreateBot {
            machine,
            name,
            folder,
            instructions,
        } => {
            let spec = BotSpec {
                name,
                cwd: folder,
                instructions,
            };
            let existing: Vec<_> = super::machine(&machine, cx)
                .unwrap()
                .bots
                .listed
                .iter()
                .flatten()
                .map(|b| b.id.clone())
                .collect();
            match remote::create_bot(&machine, &spec, cx) {
                Err(BotCreateError::Busy) => failure("busy"),
                Err(_) => failure("not_sent"),
                Ok(rx) => {
                    let timer = cx.background_executor().timer(Duration::from_secs(10));
                    cx.spawn(async move |cx| {
                        let result = smol::future::or(async { rx.recv().await.ok() }, async {
                            timer.await;
                            None
                        })
                        .await;
                        let value = match result {
                            Some(Ok(bot)) if !existing.contains(&bot) => {
                                // Only this request's correlated bot_created ID can grant access.
                                let managed =
                                    cx.update(|cx| dot_roster::change(&machine, &bot, true, cx));
                                if managed {
                                    json!({"ok":true,"bot":bot})
                                } else {
                                    json!({"ok":false,"error":"created_not_managed","bot":bot})
                                }
                            }
                            Some(Err(BotCreateError::Rejected(_))) => failure("rejected"),
                            _ => failure("unconfirmed"),
                        };
                        let _ = reply.send(value);
                    })
                    .detach();
                    return;
                }
            }
        }
        BotAction::ListAssignments { machine, bot } => {
            let host = super::machine(&machine, cx).unwrap();
            match host.assignments(&bot) {
                Some(i) if matches!(i.history, AssignmentHistory::Ready) => {
                    let assignments: Vec<_> = i
                        .records
                        .iter()
                        .map(|r| {
                            json!({
                                "assignment":r.id, "submission":r.submission_id,
                                "state":super::doing(host,&bot,r).tag(),
                                "startable":super::startable(host,&bot,&r.id)
                            })
                        })
                        .collect();
                    json!({"ok":true,"assignments":assignments})
                }
                Some(i) if matches!(i.history, AssignmentHistory::Failed) => failure("read_failed"),
                _ => {
                    remote::refresh_assignments(&machine, &bot, cx);
                    let inbox = super::machine(&machine, cx).and_then(|m| m.assignments(&bot));
                    if inbox.is_some_and(|i| matches!(i.history, AssignmentHistory::Loading(_))) {
                        failure("pending")
                    } else {
                        failure("read_failed")
                    }
                }
            }
        }
        BotAction::SubmitAssignment { machine, bot, text } => {
            match remote::submit_assignment(&machine, &bot, Some(&text), cx) {
                Ok(submission) => json!({"ok":false,"error":"pending","submission":submission}),
                Err(_) => failure("not_sent"),
            }
        }
        BotAction::StartAssignment {
            machine,
            bot,
            assignment,
        } => {
            remote::request_assignment_run(&machine, &bot, &assignment, true, cx);
            match super::machine(&machine, cx).and_then(|m| m.assignment_run(&bot, &assignment)) {
                Some(AssignmentRun::Pending(_)) => failure("pending"),
                _ => failure("unconfirmed"),
            }
        }
        BotAction::ReadSchedule { machine, bot } => {
            let state = super::machine(&machine, cx).unwrap().bot_daily(&bot);
            match state {
                Some(s) if s.is_pending() => failure("pending"),
                Some(s) if s.refused.is_some() => failure("schedule_refused"),
                Some(s) if s.rule.is_some() => schedule_reply(s.rule.as_ref().unwrap().as_ref()),
                _ => match remote::request_bot_daily(&machine, &bot, None, cx) {
                    Ok(()) => failure("pending"),
                    Err(_) => failure("not_sent"),
                },
            }
        }
        BotAction::SetSchedule {
            ref machine,
            ref bot,
            ..
        } => {
            let change = action
                .daily_change(super::machine(machine, cx).unwrap())
                .unwrap();
            match remote::request_bot_daily(machine, bot, Some(change), cx) {
                Ok(()) => failure("pending"),
                Err(_) => failure("not_sent"),
            }
        }
    };
    let _ = reply.send(response);
}

#[cfg(test)]
mod tests;
