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
//!
//! While this server keeps links to the user's other machines (`hub.rs`), as
//! the host or for an open app, its tools take a `machine` and do the same there, by
//! the same rules, but for their own coordinators, which it leaves alone.

use gentle_core::diagnostics::{self, mb};
use pi_rpc::extensions::COORDINATOR_EVENT;
use pi_rpc::remote::relay::COORDINATOR;

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

use super::*;
use crate::hub::{self, Failure, News};

/// What writes for it in place of a client: no client has this number.
pub(super) const ITS_CLIENT: u64 = 0;

const NOT_ITS_OWN: &str =
    "you did not open that session: it is the user's. Only they answer, stop or close it";

const NOT_WORKING: &str = "that session is not working";

const NO_LINKS: &str = "this computer doesn't reach the others now: for that the app has to be \
     open on it, or it has to be the host, with phone access on";

/// Another machine, as the links of this one reach it.
struct Machine {
    hub: Arc<Hub>,
    id: String,
}

/// Why what it asked of another machine, which changes nothing, failed.
fn why(failure: Failure) -> String {
    match failure {
        Failure::Unknown(why)
        | Failure::Unreachable(why)
        | Failure::Refused(why)
        | Failure::Unsupported(why) => why,
    }
}

/// [`why`] for what does something there: without an answer, nobody knows
/// whether it was done, and it is not asked again.
fn undone(failure: Failure) -> String {
    let unanswered = matches!(failure, Failure::Unreachable(_));
    let why = why(failure);
    if unanswered {
        return format!(
            "{why}: it may have been done all the same. Look at how it is there before you try again"
        );
    }
    why
}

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
    /// conversation shows also once that session is closed, and its machine
    /// when it is another one.
    fn coordinate(self: &Arc<Self>, call: &Value) -> Result<Value, String> {
        let (tool, params) = (call["tool"].as_str().unwrap_or_default(), &call["params"]);
        let machine = self.machine(params);
        let there = machine.as_ref().ok().and_then(Option::as_ref);
        let title = |id: &Value| {
            let id = id.as_str()?;
            if let Some(there) = there {
                return Some(there.hub.listed(&there.id, id)?.title);
            }
            Some(self.state.lock().unwrap().session(id)?.title.clone())
        };
        let before = title(&params["session"]);
        let mut done = self.does(tool, params, &machine)?;
        if let Some(title) = before.or_else(|| title(&done["session"])) {
            done["title"] = json!(title);
        }
        if let Some(there) = there {
            done["machine"] = json!(there.id);
        }
        Ok(done)
    }

    /// The machine `params` name, none when it is this one; why it can't act
    /// there.
    fn machine(&self, params: &Value) -> Result<Option<Machine>, String> {
        let id = match &params["machine"] {
            Value::Null => return Ok(None),
            Value::String(id) if id.is_empty() || id == hub::THIS => return Ok(None),
            Value::String(id) => id.clone(),
            _ => return Err("machine must be its id, from session_list".into()),
        };
        let hub = self.hub.lock().unwrap().clone().ok_or(NO_LINKS)?;
        hub.reached(&id).map_err(why)?;
        if params["session"] == COORDINATOR {
            return Err("that is the coordinator of that machine: leave it to the user".into());
        }
        Ok(Some(Machine { hub, id }))
    }

    fn does(
        self: &Arc<Self>,
        tool: &str,
        params: &Value,
        machine: &Result<Option<Machine>, String>,
    ) -> Result<Value, String> {
        let there = || machine.as_ref().map(Option::as_ref).map_err(String::clone);
        match tool {
            "list" => return Ok(self.listed_for_it()),
            "resources" => {
                let Some(there) = there()? else {
                    return Ok(self.resources());
                };
                let mut used = there.hub.resources(&there.id).map_err(why)?;
                if let Some(sessions) = used["sessions"].as_array_mut() {
                    sessions.retain(|entry| entry["session"] != COORDINATOR);
                }
                return Ok(used);
            }
            "read" => {
                let session = text(params, "session")?.to_string();
                if let Some(there) = there()? {
                    let details = there.hub.session_details(&there.id, &session, None);
                    return details.map_err(why);
                }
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
        let done = there().and_then(|there| self.does_for_it(tool, params, there));
        if let Err(why) = &done {
            self.record(&json!({"at": now_ms(), "tool": tool, "params": params, "failed": why}))?;
        }
        done
    }

    /// Do what it asked, which is recorded, on the machine `there` or here.
    fn does_for_it(
        self: &Arc<Self>,
        tool: &str,
        params: &Value,
        there: Option<&Machine>,
    ) -> Result<Value, String> {
        let text = |name: &str| text(params, name);
        match tool {
            "open" => self.open_for_it(there, text("folder")?, text("message")?),
            "message" => {
                let (session, message) = (text("session")?, text("message")?);
                if session == COORDINATOR {
                    return Err("that is you".into());
                }
                let prompt = json!({"type": "prompt", "message": words(message)?,
                    "streamingBehavior": "followUp"});
                self.prompt_for_it(there, session, prompt)
                    .map(|()| json!({"session": session}))
            }
            "answer" => {
                let session = self.its_own(there, text("session")?)?;
                let answer = match &params["answer"] {
                    Value::Bool(yes) => UiAnswer::Confirmed(*yes),
                    Value::String(text) => UiAnswer::Value(text.clone()),
                    _ => return Err("answer is missing".into()),
                };
                let id = text("question")?.to_string();
                if let Some(there) = there {
                    let answer = match answer {
                        UiAnswer::Confirmed(yes) => json!({"confirmed": yes}),
                        _ => json!({"value": params["answer"]}),
                    };
                    let answered = there.hub.answer(&there.id, &session, &id, &answer);
                    return answered.map(|()| json!({})).map_err(undone);
                }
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
                let session = self.its_own(there, text("session")?)?;
                // Only a turn that runs is stopped: nothing wakes for it.
                if let Some(there) = there {
                    let listed = there.hub.listed(&there.id, &session);
                    let activity = listed.and_then(|listed| listed.activity);
                    if !matches!(activity, Some(Activity::Working | Activity::Waiting)) {
                        return Err(NOT_WORKING.into());
                    }
                    return there
                        .command(&session, json!({"type": "abort"}))
                        .map(|()| json!({}));
                }
                let mut state = self.state.lock().unwrap();
                let running = state.session(&session).is_some_and(|found| found.running);
                if !running {
                    return Err(NOT_WORKING.into());
                }
                let abort = asked_for_it(self.next(), json!({"type": "abort"}));
                self.write_asked(&mut state, &session, abort, true)
                    .map(|()| json!({}))
            }
            "sleep" => {
                let session = self.its_own(there, text("session")?)?;
                match there {
                    Some(there) => there.hub.hibernate(&there.id, &session).map_err(undone),
                    None => self.hibernate(&session, false),
                }
                .map(|()| json!({}))
            }
            "close" => {
                let session = self.its_own(there, text("session")?)?;
                match there {
                    Some(there) => there.hub.close_if_idle(&there.id, &session).map_err(undone),
                    None => self.close_if_idle(ITS_CLIENT, &session),
                }
                .map(|()| json!({}))
            }
            _ => Err(format!("there is no tool {tool}")),
        }
    }

    /// The other sessions as the clients have them, with `opened_by_you`. With
    /// links to other machines, those of every machine and the machines.
    fn listed_for_it(&self) -> Value {
        let others = |sessions: Value, machine: Option<&str>| {
            let Value::Array(mut sessions) = sessions else {
                return Vec::new();
            };
            let own = self.opened_by_it(machine);
            sessions.retain(|s| s["id"] != COORDINATOR && s["closed"] != true);
            for session in &mut sessions {
                let its = own.iter().any(|id| session["id"] == **id);
                session["opened_by_you"] = json!(its);
            }
            sessions
        };
        let mut here = self.state.lock().unwrap().sessions();
        let mut sessions = others(here["sessions"].take(), None);
        let hub = self.hub.lock().unwrap().clone();
        let mut listed = hub.map(|hub| hub.machines()).unwrap_or_default();
        let listed = listed.as_array_mut().into_iter().flatten();
        let mut machines = Vec::new();
        for machine in listed.filter(|machine| machine["id"] != hub::THIS) {
            let there = machine["sessions"].take();
            let mut there = others(there, machine["id"].as_str());
            for session in &mut there {
                session["machine"] = machine["id"].clone();
                session["machine_name"] = machine["name"].clone();
            }
            sessions.append(&mut there);
            machines.push(json!({"machine": machine["id"], "name": machine["name"],
                "status": machine["status"], "last_seen": machine["lastSeen"]}));
        }
        if machines.is_empty() {
            return sessions.into();
        }
        json!({"sessions": sessions, "machines": machines})
    }

    /// This computer's memory and processor, and what the agent of each session
    /// uses with every process it started; those asleep use none.
    pub(super) fn resources(&self) -> Value {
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

    fn open_for_it(
        self: &Arc<Self>,
        there: Option<&Machine>,
        folder: &str,
        message: &str,
    ) -> Result<Value, String> {
        let prompt = json!({"type": "prompt", "message": words(message)?});
        let session = match there {
            Some(there) => (there.hub.open(&there.id, folder, None)).map_err(undone)?,
            None => self.open(folder, None, None, None)?,
        };
        {
            let state = self.state.lock().unwrap();
            let mut saved = self.saved_for_it();
            let mut own = self.opened_by_it(None);
            own.retain(|id| state.sessions.iter().any(|session| session.id == *id));
            match there {
                // Whether those are still there only their machine knows.
                Some(there) => {
                    let mut others = self.opened_by_it(Some(&there.id));
                    others.push(session.clone());
                    saved["elsewhere"][&there.id] = json!(others);
                }
                None => own.push(session.clone()),
            }
            saved["sessions"] = json!(own);
            saved::write_private(&self.paths.coordinator(), &saved.to_string())
                .map_err(|error| format!("{session} opened, but as the user's: {error:#}"))?;
        }
        self.prompt_for_it(there, &session, prompt)
            .map_err(|why| format!("{session} opened, but it did not get the message: {why}"))?;
        Ok(json!({"session": session}))
    }

    /// Closes session `id` for client `number` only when it could be put to
    /// sleep, so nothing is lost, and nobody has it open: what they wrote and
    /// didn't send is theirs.
    pub(super) fn close_if_idle(self: &Arc<Self>, number: u64, id: &str) -> Result<(), String> {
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
        self.close(state, number, id, None)
            .map(drop)
            .map_err(|refusal| refusal.reason)
    }

    /// Write `prompt` to session `id` on the machine `there` or here.
    fn prompt_for_it(
        self: &Arc<Self>,
        there: Option<&Machine>,
        id: &str,
        prompt: Value,
    ) -> Result<(), String> {
        match there {
            Some(there) => there.command(id, prompt),
            None => self.write_for_it(id, prompt),
        }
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
        if !self.opened_by_it(None).iter().any(|own| own == id) {
            return;
        }
        let title = match self.state.lock().unwrap().session(id) {
            Some(session) => session.title.clone(),
            None => return,
        };
        self.tell_it(&json!({"session": id, "title": title, "happened": happened}));
    }

    /// [`Self::tell_coordinator`] of a session of another machine.
    pub(super) fn tell_of_another(self: &Arc<Self>, news: &News) {
        let own = self.opened_by_it(Some(news.machine));
        if own.contains(&news.session.id) {
            self.tell_it(
                &json!({"session": news.session.id, "title": news.session.title,
                "happened": news.happened, "machine": news.machine, "machine_name": news.name}),
            );
        }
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

    fn its_own(&self, there: Option<&Machine>, id: &str) -> Result<String, String> {
        let own = self.opened_by_it(there.map(|there| there.id.as_str()));
        (own.into_iter().find(|own| own == id)).ok_or_else(|| NOT_ITS_OWN.into())
    }

    /// The sessions it opened: `sessions`, those of this server, and
    /// `elsewhere`, by machine. One that can't be read is none: they are the
    /// user's then.
    fn saved_for_it(&self) -> Value {
        let text = std::fs::read_to_string(self.paths.coordinator()).unwrap_or_default();
        let saved = serde_json::from_str(&text).unwrap_or_default();
        if matches!(saved, Value::Object(_)) {
            saved
        } else {
            json!({})
        }
    }

    /// Those it opened on `machine`, or here.
    fn opened_by_it(&self, machine: Option<&str>) -> Vec<String> {
        let saved = self.saved_for_it();
        let ids = match machine {
            Some(machine) => &saved["elsewhere"][machine],
            None => &saved["sessions"],
        };
        let ids = ids.as_array().into_iter().flatten();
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

impl Machine {
    /// Send `command` to the agent of `session` there, which wakes for it.
    fn command(&self, session: &str, command: Value) -> Result<(), String> {
        let answer = (self.hub.command(&self.id, session, command)).map_err(undone)?;
        if answer["success"] == false {
            return Err(answer["error"].as_str().unwrap_or("refused").into());
        }
        Ok(())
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
