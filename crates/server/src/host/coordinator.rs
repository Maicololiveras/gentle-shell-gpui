//! The session that manages the others ([`wire::COORDINATOR`]): one at most, on
//! Gentle Shell, in a folder of its own. Its tools (`coordinator.mjs` in
//! `pi-rpc`) call the server with a dialog that no client is shown, so who
//! calls is the process that wrote it, never what a text says: the same dialog
//! from any other session is cancelled.
//!
//! What it does counts as the user's, and `coordinator.log` in the state folder
//! says it was the coordinator's: a JSON line before each act, and one more when
//! it failed. It reads and writes to any session, but it answers, stops, puts to
//! sleep and closes only those it opened (`coordinator.json`), and is told when
//! one of them finishes, asks or fails, and when memory gets short.

use gentle_core::diagnostics::{self, mb};
use pi_rpc::extensions::COORDINATOR_EVENT;
use pi_rpc::remote::relay::COORDINATOR;

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

use super::*;

/// What writes for it in place of a client: no client has this number.
pub(super) const ITS_CLIENT: u64 = 0;

const NOT_ITS_OWN: &str =
    "you did not open that session: it is the user's. Only they answer, stop or close it";

/// Of this computer's memory, in percent: in use above the first it is told,
/// and not again until it was under the second.
const MEMORY_SHORT: u64 = 80;
const MEMORY_BACK: u64 = 70;

/// Whether to say now that memory is short, with `used` percent of it in use
/// and `told` whether it was said.
fn says_short(told: &mut bool, used: u64) -> bool {
    let before = *told;
    *told = used > if before { MEMORY_BACK } else { MEMORY_SHORT };
    *told && !before
}

/// This computer's memory: the percent in use, and as the coordinator reads it.
fn memory(system: &mut System) -> (u64, Value) {
    system.refresh_memory();
    let (total, free) = (system.total_memory(), system.available_memory());
    let used = total.saturating_sub(free) * 100 / total.max(1);
    let says = json!({"total_mb": mb(total), "available_mb": mb(free), "used_percent": used});
    (used, says)
}

/// `message`, unless the agent would take it as a command: those do what its
/// tools don't let it, as stopping the user's helpers.
fn words(message: &str) -> Result<&str, String> {
    let start = message.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    if start.starts_with('/') {
        return Err("a message can't start with /: it would be a command".into());
    }
    Ok(message)
}

impl Server {
    /// Start it unless it is there; its id.
    pub(super) fn open_coordinator(self: &Arc<Self>) -> Result<String, String> {
        static OPENING: Mutex<()> = Mutex::new(());
        let _opening = OPENING.lock().unwrap_or_else(|error| error.into_inner());
        let ended = |state: &mut State| {
            let there = state.session(COORDINATOR)?;
            Some((there.ended.clone(), there.session_file.clone()))
        };
        let mut state = self.state.lock().unwrap();
        let there = ended(&mut state);
        if let Some((None, _)) = there {
            // A close waiting to stop it is undone.
            let found = state.session(COORDINATOR);
            if found.is_some_and(|found| found.closed.take().is_some()) {
                state.persist(&self.saved_path());
                state.announce();
            }
            return Ok(COORDINATOR.into());
        }
        drop(state);
        std::fs::create_dir_all(self.paths.dir.join(COORDINATOR))
            .map_err(|error| error.to_string())?;
        let cwd = self.coordinator_folder()?;
        // One that stopped by itself goes on in its conversation.
        if let Some((_, file)) = there {
            self.restart(COORDINATOR, &cwd.to_string_lossy(), None, file, None, None)?;
            return match ended(&mut self.state.lock().unwrap()) {
                Some((Some(why), _)) => Err(why),
                _ => Ok(COORDINATOR.into()),
            };
        }
        self.start(Start {
            id: COORDINATOR.into(),
            title: "Gentle".into(),
            cwd,
            launch: None,
            agent: None,
            bot_id: None,
            resume: None,
            restored: false,
            permissions: Permissions::default(),
            profile: None,
            interrupted: false,
        })?;
        Ok(COORDINATOR.into())
    }

    /// Its folder, as the folder of a session is written: links followed.
    pub(super) fn coordinator_folder(&self) -> Result<PathBuf, String> {
        folder(&self.paths.dir.join(COORDINATOR).to_string_lossy())
    }

    /// Answer `call`, the dialog `dialog` of session `id`, apart: it may wait
    /// for an agent that starts.
    pub(super) fn coordinator_calls(
        self: &Arc<Self>,
        id: &str,
        process: Arc<PiProcess>,
        dialog: String,
        call: Value,
    ) {
        if id != COORDINATOR {
            let _ = process.respond_ui(&dialog, UiAnswer::Cancelled);
            return;
        }
        let server = self.clone();
        let answering = process.clone();
        let asked = dialog.clone();
        let started = std::thread::Builder::new()
            .name("coordinator".into())
            .spawn(move || {
                let answer = match server.coordinate(&call) {
                    Ok(data) => json!({"data": data}),
                    Err(why) => json!({"error": why}),
                };
                let _ = answering.respond_ui(&asked, UiAnswer::Value(answer.to_string()));
            });
        if started.is_err() {
            let _ = process.respond_ui(&dialog, UiAnswer::Cancelled);
        }
    }

    /// What `call` gives, with the title of the session it was about, which its
    /// conversation shows also once that session is closed.
    fn coordinate(self: &Arc<Self>, call: &Value) -> Result<Value, String> {
        let title = |id: &Value| {
            let mut state = self.state.lock().unwrap();
            Some(state.session(id.as_str()?)?.title.clone())
        };
        let before = title(&call["params"]["session"]);
        let mut done = self.does(call)?;
        if let Some(title) = before.or_else(|| title(&done["session"])) {
            done["title"] = json!(title);
        }
        Ok(done)
    }

    fn does(self: &Arc<Self>, call: &Value) -> Result<Value, String> {
        let (tool, params) = (call["tool"].as_str().unwrap_or_default(), &call["params"]);
        match tool {
            "list" => return Ok(self.listed_for_it()),
            "resources" => return Ok(self.resources()),
            "read" => {
                let session = text(params, "session")?.to_string();
                let command = json!({"type": "get_session_details"});
                let id = String::new();
                let request = DeviceMessage::Request {
                    session,
                    id,
                    command,
                };
                let answer = self.act(ITS_CLIENT, request).map_err(|no| no.reason)?;
                return Ok(answer.unwrap_or_default()["record"]["data"].take());
            }
            _ => {}
        }
        self.record(&json!({"at": now_ms(), "tool": tool, "params": params}))?;
        let done = self.does_for_it(tool, params);
        if let Err(why) = &done {
            self.record(&json!({"at": now_ms(), "tool": tool, "params": params, "failed": why}))?;
        }
        done
    }

    /// Do what it asked, which is recorded.
    fn does_for_it(self: &Arc<Self>, tool: &str, params: &Value) -> Result<Value, String> {
        let text = |name: &str| text(params, name);
        match tool {
            "open" => self.open_for_it(text("folder")?, text("message")?),
            "message" => {
                let (session, message) = (text("session")?, text("message")?);
                if session == COORDINATOR {
                    return Err("that is you".into());
                }
                let prompt = json!({"type": "prompt", "message": words(message)?,
                    "streamingBehavior": "followUp"});
                self.write_for_it(session, prompt)
                    .map(|()| json!({"session": session}))
            }
            "answer" => {
                let session = self.its_own(text("session")?)?;
                let answer = match &params["answer"] {
                    Value::Bool(yes) => UiAnswer::Confirmed(*yes),
                    Value::String(text) => UiAnswer::Value(text.clone()),
                    _ => return Err("answer is missing".into()),
                };
                let id = text("question")?.to_string();
                let message = DeviceMessage::Answer {
                    session,
                    id,
                    answer,
                };
                self.act(ITS_CLIENT, message)
                    .map(|_| json!({}))
                    .map_err(|refusal| refusal.reason)
            }
            "stop" => {
                let session = self.its_own(text("session")?)?;
                // Only a turn that runs is stopped: nothing wakes for it.
                let mut state = self.state.lock().unwrap();
                let running = state.session(&session).is_some_and(|found| found.running);
                if !running {
                    return Err("that session is not working".into());
                }
                let abort = asked_for_it(self.next(), json!({"type": "abort"}));
                self.write_asked(&mut state, &session, abort, true)
                    .map(|()| json!({}))
            }
            "sleep" => {
                let session = self.its_own(text("session")?)?;
                self.hibernate(&session, false).map(|()| json!({}))
            }
            "close" => {
                let session = self.its_own(text("session")?)?;
                self.close_for_it(&session).map(|()| json!({}))
            }
            _ => Err(format!("there is no tool {tool}")),
        }
    }

    /// The other sessions as the clients have them, with `opened_by_you`.
    fn listed_for_it(&self) -> Value {
        let state = self.state.lock().unwrap();
        let own = self.opened_by_it();
        let mut list = state.sessions()["sessions"].take();
        if let Some(list) = list.as_array_mut() {
            list.retain(|s| s["id"] != COORDINATOR && s["closed"] != true);
            for session in list {
                let its = own.iter().any(|id| session["id"] == **id);
                session["opened_by_you"] = json!(its);
            }
        }
        list
    }

    /// This computer's memory and processor, and what the agent of each session
    /// uses with every process it started; those asleep use none.
    fn resources(&self) -> Value {
        let mut system = System::new();
        let what = ProcessRefreshKind::new().with_cpu().with_memory();
        system.refresh_processes_specifics(ProcessesToUpdate::All, what);
        // The processor's use is measured between two looks.
        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
        system.refresh_processes_specifics(ProcessesToUpdate::All, what);
        let processes = system.processes().values();
        // Linux lists threads as tasks; they are counted in their process.
        let processes = processes.filter(|process| process.thread_kind().is_none());
        let processes: Vec<_> = processes
            .map(|process| diagnostics::Process {
                pid: process.pid().as_u32(),
                parent: process.parent().map(Pid::as_u32),
                name: process.name().to_string_lossy().into_owned(),
                cpu: process.cpu_usage(),
                rss: process.memory(),
            })
            .collect();
        let trees = diagnostics::trees(&processes, std::process::id());
        let state = self.state.lock().unwrap();
        let sessions = state.sessions.iter().filter_map(|session| {
            let tree = trees.get(&session.process.as_ref()?.pid())?;
            Some(json!({"session": session.id, "title": session.title,
                "memory_mb": tree.rss_mb, "cpu_percent": tree.cpu}))
        });
        let sessions: Vec<_> = sessions.collect();
        json!({"memory": memory(&mut system).1, "sessions": sessions})
    }

    /// Tell it, if it is there, when this computer's memory gets short.
    pub(super) fn watch_memory(self: &Arc<Self>, system: &mut System, told: &mut bool) {
        let there = |state: &mut State| {
            let session = state.session(COORDINATOR);
            session.is_some_and(|session| session.ended.is_none())
        };
        if !there(&mut self.state.lock().unwrap()) {
            return;
        }
        let used = memory(system).0;
        if says_short(told, used) {
            let note = format!("This computer's memory is short: {used}% of it is in use.");
            self.tell_it(&json!({"note": note}));
        }
    }

    fn open_for_it(self: &Arc<Self>, folder: &str, message: &str) -> Result<Value, String> {
        let prompt = json!({"type": "prompt", "message": words(message)?});
        let session = self.open(folder, None, None, None)?;
        {
            let state = self.state.lock().unwrap();
            let mut own = self.opened_by_it();
            own.retain(|id| state.sessions.iter().any(|session| session.id == *id));
            own.push(session.clone());
            let text = json!({"sessions": own}).to_string();
            saved::write_private(&self.paths.coordinator(), &text)
                .map_err(|error| format!("{session} opened, but as the user's: {error:#}"))?;
        }
        self.write_for_it(&session, prompt)
            .map_err(|why| format!("{session} opened, but it did not get the message: {why}"))?;
        Ok(json!({"session": session}))
    }

    /// Closes session `id` only when it could be put to sleep, so nothing is
    /// lost, and nobody has it open: what they wrote and didn't send is theirs.
    fn close_for_it(self: &Arc<Self>, id: &str) -> Result<(), String> {
        let gate = self.wake_gate(id)?;
        let _closing = gate.lock().unwrap();
        let launching = self.assignment_writes.lock().unwrap();
        let mut state = self.state.lock().unwrap();
        if state.followed(id) {
            return Err("the user has that session open".into());
        }
        if state.session(id).ok_or(NO_SESSION)?.ended.is_none() {
            state.may_hibernate(&launching, id, false)?;
        }
        drop(launching);
        self.close(state, ITS_CLIENT, id, None)
            .map(drop)
            .map_err(|refusal| refusal.reason)
    }

    /// Write `command` to session `id`, which wakes for it.
    fn write_for_it(self: &Arc<Self>, id: &str, command: Value) -> Result<(), String> {
        let gate = self.wake_gate(id)?;
        let _writing = gate.lock().unwrap();
        self.wake_locked(ITS_CLIENT, id, None)
            .map_err(|refusal| refusal.reason)?;
        let asked = asked_for_it(self.next(), command);
        let mut state = self.state.lock().unwrap();
        let change = state.session(id).and_then(|s| s.change.as_mut());
        if let Some(change) = change.filter(|change| change.holds()) {
            change.hold(asked);
            return Ok(());
        }
        self.write_asked(&mut state, id, asked, true)
    }

    /// Tell it that session `id`, when it opened it, `happened` something.
    pub(super) fn tell_coordinator(self: &Arc<Self>, id: &str, happened: &str) {
        if !self.opened_by_it().iter().any(|own| own == id) {
            return;
        }
        let title = match self.state.lock().unwrap().session(id) {
            Some(session) => session.title.clone(),
            None => return,
        };
        self.tell_it(&json!({"session": id, "title": title, "happened": happened}));
    }

    fn tell_it(self: &Arc<Self>, event: &Value) {
        let prompt = json!({"type": "prompt", "message": format!("{COORDINATOR_EVENT} {event}")});
        let server = self.clone();
        // It may wait for the coordinator's agent to start.
        let told = std::thread::Builder::new()
            .name("coordinator".into())
            .spawn(move || {
                if let Err(why) = server.write_for_it(COORDINATOR, prompt) {
                    eprintln!("the coordinator was not told: {why}");
                }
            });
        if let Err(error) = told {
            eprintln!("the coordinator was not told: {error}");
        }
    }

    fn its_own(&self, id: &str) -> Result<String, String> {
        let own = self.opened_by_it();
        (own.into_iter().find(|own| own == id)).ok_or_else(|| NOT_ITS_OWN.into())
    }

    /// The sessions it opened. One that can't be read is none: they are the
    /// user's then.
    fn opened_by_it(&self) -> Vec<String> {
        let text = std::fs::read_to_string(self.paths.coordinator()).unwrap_or_default();
        let saved: Value = serde_json::from_str(&text).unwrap_or_default();
        let ids = saved["sessions"].as_array().into_iter().flatten();
        ids.filter_map(|id| id.as_str().map(str::to_string))
            .collect()
    }

    /// Nothing is done that can't be written down first.
    fn record(&self, act: &Value) -> Result<(), String> {
        use std::io::Write as _;
        let mut options = std::fs::OpenOptions::new();
        options.append(true).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        options
            .open(self.paths.coordinator_log())
            .and_then(|mut log| log.write_all(format!("{act}\n").as_bytes()))
            .map_err(|error| format!("what you do could not be recorded: {error}"))
    }
}

fn asked_for_it(order: u64, command: Value) -> Asked {
    Asked {
        client: ITS_CLIENT,
        attachment: 0,
        id: String::new(),
        order,
        pure_read: false,
        command,
    }
}

fn text<'a>(params: &'a Value, name: &str) -> Result<&'a str, String> {
    let text = params[name].as_str().filter(|text| !text.is_empty());
    text.ok_or_else(|| format!("{name} is missing"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn short_memory_is_told_once_until_it_is_back() {
        let mut told = false;
        let says = [80, 81, 95, 75, 81, 70, 79, 82].map(|used| super::says_short(&mut told, used));
        assert_eq!(says, [false, true, false, false, false, false, false, true]);
    }
}
