//! A local snapshot, not a history of changes since the previous launch.

use gentle_core::command_center::SessionState;
use gpui_kit::App;

use super::Workspace;
use crate::features::workspace::SessionKey;
use crate::shared::language::text;

impl Workspace {
    pub(in crate::features::workspace) fn dot_stage_brief(&self, cx: &App) -> String {
        let mut report = Brief::default();
        // Command Center already resolves duplicate server attachments. Reading
        // its snapshot neither opens saved tabs nor contacts a machine.
        for entry in self.all_sessions(cx).0 {
            if entry.machine.is_some() {
                continue;
            }
            let agent = match entry.key {
                SessionKey::Pane(id) => self.pane_agent(id, cx),
                _ => None,
            };
            if agent
                .as_ref()
                .is_some_and(|agent| self.is_dot_assistant(agent, cx))
            {
                continue;
            }
            report.session(entry.state);
            if matches!(entry.state, SessionState::Unopened | SessionState::Asleep) {
                continue;
            }
            let Some(agent) = agent else { continue };
            let view = agent.read(cx);
            if let Some(plan) = view.to_do() {
                for task in plan.tasks {
                    report.task(&task.status);
                }
            }
            // DotTask also projects subagents, which have no job start time.
            for job in view
                .dot_tasks()
                .into_iter()
                .filter(|row| row.started.is_some())
            {
                report.job(&job.status);
            }
        }
        report.render(text(cx, "dot.stage_brief"))
    }
}

#[derive(Default)]
struct Brief {
    needs_you: usize,
    working: usize,
    failed: usize,
    unseen: usize,
    idle: usize,
    unknown: usize,
    pending: usize,
    active: usize,
    done: usize,
    task_failed: usize,
    task_unknown: usize,
    running: usize,
    exited: usize,
    job_failed: usize,
    job_unknown: usize,
}

impl Brief {
    fn session(&mut self, state: SessionState) {
        match state {
            SessionState::NeedsYou => self.needs_you += 1,
            SessionState::Starting | SessionState::Working | SessionState::SubagentsWork => {
                self.working += 1
            }
            SessionState::Failed => self.failed += 1,
            SessionState::DoneUnseen => self.unseen += 1,
            SessionState::Idle => self.idle += 1,
            SessionState::Unopened | SessionState::Asleep => self.unknown += 1,
        }
    }

    fn task(&mut self, status: &str) {
        match status {
            "pending" => self.pending += 1,
            "in_progress" => self.active += 1,
            "done" => self.done += 1,
            "failed" => self.task_failed += 1,
            _ => self.task_unknown += 1,
        }
    }

    fn job(&mut self, status: &str) {
        // DotTask carries no exit code. An exit is not evidence of success.
        match status {
            "running" | "started" => self.running += 1,
            "exited" => self.exited += 1,
            "failed" => self.job_failed += 1,
            _ => self.job_unknown += 1,
        }
    }

    fn render(&self, template: String) -> String {
        template
            .replace("{needs_you}", &self.needs_you.to_string())
            .replace("{working}", &self.working.to_string())
            .replace("{failed}", &self.failed.to_string())
            .replace("{unseen}", &self.unseen.to_string())
            .replace("{idle}", &self.idle.to_string())
            .replace("{unknown}", &self.unknown.to_string())
            .replace("{pending}", &self.pending.to_string())
            .replace("{active}", &self.active.to_string())
            .replace("{done}", &self.done.to_string())
            .replace("{task_failed}", &self.task_failed.to_string())
            .replace("{task_unknown}", &self.task_unknown.to_string())
            .replace("{running}", &self.running.to_string())
            .replace("{exited}", &self.exited.to_string())
            .replace("{job_failed}", &self.job_failed.to_string())
            .replace("{job_unknown}", &self.job_unknown.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dot_stage_brief_does_not_infer_completed_tasks_from_session_state() {
        let mut report = Brief::default();
        for state in [
            SessionState::Idle,
            SessionState::DoneUnseen,
            SessionState::Unopened,
            SessionState::Asleep,
            SessionState::NeedsYou,
            SessionState::Working,
            SessionState::SubagentsWork,
            SessionState::Starting,
            SessionState::Failed,
        ] {
            report.session(state);
        }
        assert_eq!(
            report.render("{needs_you} {working} {failed} {unseen} {idle} {unknown} {done}".into()),
            "1 3 1 1 1 2 0"
        );
    }

    #[test]
    fn dot_stage_brief_separates_plan_outcomes_from_unverified_exits() {
        let mut report = Brief::default();
        for status in [
            "pending",
            "pending",
            "in_progress",
            "done",
            "failed",
            "unrecognized",
        ] {
            report.task(status);
        }
        for status in [
            "started", "running", "exited", "exited", "failed", "", "unknown",
        ] {
            report.job(status);
        }
        assert_eq!(report.render("{pending} {active} {done} {task_failed} {task_unknown} / {running} {exited} {job_failed} {job_unknown}".into()), "2 1 1 1 1 / 2 2 1 2");
    }
}
