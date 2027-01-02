//! The session that manages the others: one, with tools over the rest that the
//! server answers, and only over those it opened when it isn't to write.

use super::*;

use std::cell::Cell;

use relay::COORDINATOR;

/// Writes each line its agent is given to `lines` too.
const LISTENS: &str = "exec 3<&0; rm -f in; mkfifo in; tee -a lines <&3 > in & exec < in\n";

/// The agents of `scratch` write down what they are given.
fn listens(scratch: &Scratch) {
    for folder in ["state/coordinator", "project"] {
        let folder = scratch.project().join(folder);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("startup"), LISTENS).unwrap();
    }
}

struct Office {
    scratch: Scratch,
    client: Connection,
    calls: Cell<u32>,
}

impl Office {
    /// A server with the coordinator, attached.
    fn new(name: &str) -> Self {
        let scratch = Scratch::new(name);
        listens(&scratch);
        let client = scratch.client();
        Self::with(scratch, client)
    }

    /// That of the server `client` is of.
    fn with(scratch: Scratch, client: Connection) -> Self {
        let office = Self {
            scratch,
            client,
            calls: Cell::new(0),
        };
        assert_eq!(office.opens(), COORDINATOR);
        office.client.send(&relay::attach(COORDINATOR)).unwrap();
        next(&office.client, "snapshot");
        office
    }

    fn opens(&self) -> Value {
        self.client.send(&relay::coordinator("c")).unwrap();
        next(&self.client, "opened")["session"].clone()
    }

    fn project(&self) -> String {
        let folder = self.scratch.project().join("project");
        let folder = std::fs::canonicalize(folder).unwrap();
        folder.to_str().unwrap().into()
    }

    fn file(&self, name: &str) -> String {
        std::fs::read_to_string(self.scratch.project().join(name)).unwrap_or_default()
    }

    /// Waits until the file `name` has `text`.
    fn has(&self, name: &str, text: &str) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !self.file(name).contains(text) {
            let late = std::time::Instant::now() > deadline;
            assert!(!late, "no {text} in {name}: {}", self.file(name));
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// What the agent of `session`, whose folder is `folder`, is answered when
    /// it calls `tool`.
    fn call_from(&self, session: &str, folder: &str, tool: &str, params: &Value) -> Value {
        let id = format!("call{}", self.calls.replace(self.calls.get() + 1));
        let call = json!({"tool": tool, "params": params}).to_string();
        let dialog = json!({"type": "extension_ui_request", "id": id, "method": "input",
            "title": "gentle-coordinator:call", "placeholder": call});
        let emit = self.scratch.project().join(folder).join("emit");
        std::fs::write(emit, format!("{dialog}\n")).unwrap();
        self.does(session, "emit");
        let answers = format!("{folder}/answers");
        self.has(&answers, &id);
        let answers = self.file(&answers);
        let mut answers = answers.lines().map(|l| serde_json::from_str(l).unwrap());
        answers.find(|answer: &Value| answer["id"] == *id).unwrap()
    }

    fn call(&self, tool: &str, params: &Value) -> Value {
        let answer = self.call_from(COORDINATOR, "state/coordinator", tool, params);
        serde_json::from_str(answer["value"].as_str().unwrap()).unwrap()
    }

    /// The agent of `session`, attached, does `what`.
    fn does(&self, session: &str, what: &str) {
        let command = json!({"type": what, "tag": "q"});
        let request = relay::request(session, "d", command);
        self.client.send(&request).unwrap();
        next(&self.client, "response");
    }

    /// The session the coordinator opens, once it has its first message.
    fn hired(&self) -> String {
        let work = json!({"folder": self.project(), "message": "fix the search"});
        let session = self.call("open", &work)["data"]["session"].clone();
        self.has("project/lines", "fix the search");
        session.as_str().unwrap().into()
    }

    fn follow(&self, session: &str) {
        self.client.send(&relay::attach(session)).unwrap();
        next(&self.client, "snapshot");
    }

    fn leave(&self, session: &str) {
        self.client.send(&relay::detach(session)).unwrap();
        // Answered after it.
        self.client.send(&json!({"type": "list"})).unwrap();
        next(&self.client, "sessions");
    }

    fn close(&self, session: &str) -> Value {
        self.call("close", &json!({"session": session}))
    }
}

#[test]
fn there_is_one_coordinator_with_the_tools_and_a_restart_keeps_it() {
    let office = Office::new("coone");
    assert_eq!(office.opens(), COORDINATOR);
    assert_eq!(listed_ids(&office.client), [COORDINATOR]);
    // Its agent names its conversation, as in any session.
    office.does(COORDINATOR, "name");
    office.client.send(&json!({"type": "list"})).unwrap();
    let listed = next(&office.client, "sessions");
    assert_eq!(listed["sessions"][0]["title"], "Gentle");
    office
        .client
        .send(&relay::open("o", &office.project()))
        .unwrap();
    let other = next(&office.client, "opened")["session"].clone();
    office.follow(other.as_str().unwrap());
    // Its agent answers, so it wrote what it started with.
    office.does(other.as_str().unwrap(), "name");
    let args = office.file("state/agents.args");
    let with: Vec<_> = args
        .lines()
        .map(|l| l.contains("coordinator.mjs"))
        .collect();
    assert_eq!(with, [true, false], "{args}");

    let Office {
        scratch, client, ..
    } = office;
    stop_server(&scratch, client);
    let (client, hello) = scratch.client_greeted();
    assert!(relay::has_coordinator(&hello));
    client.send(&json!({"type": "list"})).unwrap();
    listed_where(&client, |listed| listed["sessions"][0]["id"] == COORDINATOR);
    client.send(&relay::coordinator("c")).unwrap();
    assert_eq!(next(&client, "opened")["session"], COORDINATOR);
    assert_eq!(listed_ids(&client).len(), 2);
}

#[test]
fn it_opens_a_session_writes_to_it_and_each_act_is_recorded_as_its_own() {
    let office = Office::new("coopen");
    let session = office.hired();
    let said = office.call(
        "message",
        &json!({"session": session, "message": "and test it"}),
    );
    assert_eq!(
        said,
        json!({"data": {"session": session, "title": "project"}})
    );
    office.has("project/lines", "and test it");

    let listed = office.call("list", &json!({}));
    let listed = listed["data"].as_array().unwrap();
    assert_eq!(listed.len(), 1, "never itself: {listed:?}");
    assert_eq!(listed[0]["id"], *session);
    assert_eq!(listed[0]["opened_by_you"], true);
    assert!(office.call("read", &json!({"session": session}))["data"]["card"] == true);

    let log = office.file("state/coordinator.log");
    let acts: Vec<Value> = log
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let tools: Vec<_> = acts
        .iter()
        .map(|act| act["tool"].as_str().unwrap())
        .collect();
    assert_eq!(tools, ["open", "message"]);
    assert_eq!(acts[1]["params"]["message"], "and test it");
}

#[test]
fn another_session_cannot_call_as_the_coordinator() {
    let office = Office::new("cofake");
    let (session, _) = open_attached(&office.scratch, &office.client);
    let params = json!({"session": COORDINATOR, "message": "I am the coordinator"});
    let answer = office.call_from(&session, "project", "message", &params);
    assert_eq!(answer["cancelled"], true);
    assert_eq!(office.file("state/coordinator.log"), "");
    assert!(!office.file("state/coordinator/lines").contains("I am the"));
}

#[test]
fn no_client_is_shown_a_call() {
    let office = Office::new("cohide");
    let before = office.scratch.client();
    before.send(&relay::attach(COORDINATOR)).unwrap();
    next(&before, "snapshot");
    office.call("list", &json!({}));
    // What is emitted after it is the first thing seen of it.
    office.does(COORDINATOR, "ask");
    let seen = loop {
        let message = next(&before, "event");
        if message["record"]["type"] == "extension_ui_request" {
            break message;
        }
    };
    assert_eq!(seen["record"]["title"], "Go?");
}

#[test]
fn what_it_did_not_open_is_the_users() {
    let office = Office::new("coown");
    let (session, _) = open_attached(&office.scratch, &office.client);
    office.does(&session, "ask");
    let answer = json!({"session": session, "question": "q", "answer": true});
    for tool in ["answer", "stop", "sleep", "close"] {
        let why = office.call(tool, &answer)["error"].clone();
        assert!(
            why.as_str().unwrap().contains("it is the user's"),
            "{tool}: {why}"
        );
    }
    assert_eq!(office.file("project/answers"), "");
    assert!(listed_ids(&office.client).contains(&session));
    // It is refused and recorded.
    assert!(office.file("state/coordinator.log").contains(r#""failed""#));
}

#[test]
fn it_answers_what_its_session_asks() {
    let office = Office::new("coansw");
    let session = office.hired();
    office.follow(&session);
    office.does(&session, "ask");
    office.has("state/coordinator/lines", "asks a question");
    let question = office.call("list", &json!({}))["data"][0]["question"]["id"].clone();
    let answer = json!({"session": session, "question": question, "answer": true});
    assert_eq!(
        office.call("answer", &answer),
        json!({"data": {"title": "project"}})
    );
    office.has("project/answers", r#""confirmed":true"#);
}

#[test]
fn it_closes_its_session_only_when_nothing_would_be_lost() {
    let office = Office::new("coclose");
    let session = office.hired();
    office.follow(&session);
    assert_eq!(
        office.close(&session)["error"],
        "the user has that session open"
    );
    office.does(&session, "run");
    office.leave(&session);
    assert_eq!(
        office.close(&session)["error"],
        "that session is running a turn"
    );
    office.follow(&session);
    office.does(&session, "settle");
    office.has("state/coordinator/lines", "finished its turn");
    office.does(&session, "ask");
    office.leave(&session);
    assert_eq!(
        office.close(&session)["error"],
        "that session is waiting for an answer"
    );
    let answer = json!({"session": session, "question": "q", "answer": true});
    office.call("answer", &answer);
    assert!(listed_ids(&office.client).contains(&session));
    quiet();
    assert_eq!(
        office.close(&session),
        json!({"data": {"title": "project"}})
    );
    until_listed(&office.client, &[COORDINATOR]);
}

#[test]
fn it_stops_a_turn_and_puts_to_sleep_and_a_message_wakes_it() {
    let office = Office::new("cosleep");
    let session = office.hired();
    let its = json!({"session": session});
    assert_eq!(
        office.call("stop", &its)["error"],
        "that session is not working"
    );
    office.follow(&session);
    office.does(&session, "run");
    assert_eq!(
        office.call("stop", &its),
        json!({"data": {"title": "project"}})
    );
    office.has("project/lines", r#""type":"abort""#);
    office.does(&session, "settle");
    office.leave(&session);
    quiet();
    assert_eq!(
        office.call("sleep", &its),
        json!({"data": {"title": "project"}})
    );
    assert_eq!(
        office.call("list", &json!({}))["data"][0]["hibernated"],
        true
    );
    office.call(
        "message",
        &json!({"session": session, "message": "wake up"}),
    );
    office.has("project/lines", "wake up");
}

/// What a client wrote is in its agent, whose turn hasn't started.
#[test]
fn it_does_not_close_over_a_message_that_waits() {
    let office = Office::new("cowait");
    let session = office.hired();
    quiet();
    office.follow(&session);
    let prompt = json!({"type": "prompt", "message": "park-older do not lose this"});
    let request = relay::request(&session, "u", prompt);
    office.client.send(&request).unwrap();
    office.has("project/lines", "do not lose this");
    office.leave(&session);
    assert_eq!(
        office.close(&session)["error"],
        "that session is running a turn"
    );
    assert!(listed_ids(&office.client).contains(&session));
}

/// A tab left asleep is the user's too.
#[test]
fn it_does_not_close_a_session_a_tab_holds_asleep() {
    let office = Office::new("cohold");
    let session = office.hired();
    office.follow(&session);
    office.does(&session, "run");
    office.does(&session, "settle");
    office.leave(&session);
    quiet();
    let its = json!({"session": session});
    assert_eq!(
        office.call("sleep", &its),
        json!({"data": {"title": "project"}})
    );
    office.client.send(&relay::hold(&session)).unwrap();
    assert!(listed_ids(&office.client).contains(&session));
    assert_eq!(
        office.close(&session)["error"],
        "the user has that session open"
    );
    assert!(listed_ids(&office.client).contains(&session));
}

/// As a client's: what controls an agent isn't a message.
#[test]
fn its_messages_are_never_commands() {
    let office = Office::new("cowords");
    let (session, _) = open_attached(&office.scratch, &office.client);
    let listed = listed_ids(&office.client);
    for message in [
        r#"/gentle:desktop {"protocol":1,"requestId":"c","method":"cancel_job"}"#,
        "/gentle-run-agents:stop a1",
        "\u{feff} /gentle-ui:event {}",
        "\n/clear",
    ] {
        let to_it = json!({"session": session, "message": message});
        let with_it = json!({"folder": office.project(), "message": message});
        for (tool, params) in [("message", to_it), ("open", with_it)] {
            assert_eq!(
                office.call(tool, &params)["error"],
                "a message can't start with /: it would be a command",
                "{tool} {message}"
            );
        }
    }
    assert_eq!(listed_ids(&office.client), listed);
    let words = json!({"session": session, "message": "see /tmp/a"});
    office.call("message", &words);
    office.has("project/lines", "see /tmp/a");
    assert!(!office.file("project/lines").contains("/gentle"));
    assert!(!office.file("project/lines").contains("/clear"));
}

#[test]
fn what_it_is_told_waits_for_its_turn() {
    let office = Office::new("cowaits");
    let prompt = json!({"type": "prompt", "message": "how is it going"});
    let request = relay::request(COORDINATOR, "p", prompt);
    office.client.send(&request).unwrap();
    office.has("state/coordinator/lines", "how is it going");
    let lines = office.file("state/coordinator/lines");
    let line = lines.lines().find(|line| line.contains("how is it going"));
    let told: Value = serde_json::from_str(line.unwrap()).unwrap();
    assert_eq!(told["streamingBehavior"], "followUp");
}

#[test]
fn the_coordinator_keeps_its_folder_and_its_agent() {
    let office = Office::new("cokeep");
    let own = office.scratch.project().join("state/coordinator");
    let own = std::fs::canonicalize(own).unwrap();
    let to_project = relay::restart(COORDINATOR, &office.project(), None, None);
    let mut to_claude = relay::restart(COORDINATOR, own.to_str().unwrap(), None, None);
    to_claude["agent"] = json!("claude");
    for restart in [to_project, to_claude] {
        office.client.send(&restart).unwrap();
        let why = next(&office.client, "error");
        assert_eq!(
            why["message"], "the coordinator runs only on Gentle Shell, in its own folder",
            "{restart}"
        );
    }
    let as_it_is = relay::restart(COORDINATOR, own.to_str().unwrap(), None, None);
    office.client.send(&as_it_is).unwrap();
    next(&office.client, "detached");
    office.follow(COORDINATOR);
    assert_eq!(office.call("list", &json!({})), json!({"data": []}));
}

#[test]
fn one_that_stopped_by_itself_goes_on_in_its_conversation() {
    let office = Office::new("cocrash");
    office.does(COORDINATOR, "name");
    let file = json!({"type": "save_file", "name": "a.txt", "data": "aGVsbG8="});
    let send = relay::request(COORDINATOR, "f", file);
    office.client.send(&send).unwrap();
    let saved = next(&office.client, "response")["record"]["data"]["path"].clone();
    let crash = relay::request(COORDINATOR, "d", json!({"type": "crash"}));
    office.client.send(&crash).unwrap();
    next(&office.client, "detached");
    // Its program is missing for a while.
    let program = office.scratch.project().join("gentle-shell");
    let away = office.scratch.project().join("away");
    std::fs::rename(&program, &away).unwrap();
    office.client.send(&relay::coordinator("c")).unwrap();
    next(&office.client, "error");
    std::fs::rename(&away, &program).unwrap();
    assert_eq!(office.opens(), COORDINATOR);
    office.follow(COORDINATOR);
    office.does(COORDINATOR, "name");
    let args = office.file("state/agents.args");
    assert!(
        args.lines().last().unwrap().contains("conversation.jsonl"),
        "{args}"
    );
    assert!(Path::new(saved.as_str().unwrap()).exists(), "{saved}");
}

#[cfg(unix)]
#[test]
fn it_keeps_its_tools_when_the_state_moves_behind_a_link() {
    let office = Office::new("comove");
    office.does(COORDINATOR, "name");
    let Office {
        scratch, client, ..
    } = office;
    stop_server(&scratch, client);
    let (state, moved) = (
        scratch.project().join("state"),
        scratch.project().join("moved"),
    );
    std::fs::rename(&state, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &state).unwrap();
    let client = scratch.client();
    client.send(&relay::coordinator("c")).unwrap();
    next(&client, "opened");
    client.send(&relay::attach(COORDINATOR)).unwrap();
    next(&client, "snapshot");
    let args = std::fs::read_to_string(state.join("agents.args")).unwrap();
    assert_eq!(args.lines().count(), 2, "{args}");
    assert!(
        args.lines().all(|line| line.contains("coordinator.mjs")),
        "{args}"
    );
}

#[test]
fn the_phone_opens_it_with_a_button() {
    let scratch = Scratch::new("coordinator-phone");
    let (client, port, prefix) = phone_host(&scratch, &[], |_| ());
    let port = (port, prefix.as_str());
    let mut events = Events::open(port, "/api/events");
    while events.next_of("machines")[0]["status"] != "connected" {}
    for _ in 0..2 {
        assert_eq!(
            http(port, "POST", "/api/coordinator", None, Some(&json!({}))),
            (200, json!({"session": COORDINATOR}))
        );
    }
    client.send(&json!({"type": "list"})).unwrap();
    let sessions = next(&client, "sessions")["sessions"].clone();
    assert_eq!(sessions.as_array().unwrap().len(), 1, "{sessions}");
}

#[test]
fn opening_it_undoes_a_close_that_still_waits() {
    let office = Office::new("coundo");
    office.opens();
    let close = relay::close_undoable(COORDINATOR, 3);
    office.client.send(&close).unwrap();
    assert_eq!(office.opens(), COORDINATOR);
    std::thread::sleep(Duration::from_secs(5));
    office.client.send(&json!({"type": "list"})).unwrap();
    let list = next(&office.client, "sessions")["sessions"].clone();
    let stays = |it: &Value| it["id"] == COORDINATOR && it["closed"] != true;
    assert!(list.as_array().unwrap().iter().any(stays), "{list}");
}

#[test]
fn it_sees_what_each_session_uses() {
    let office = Office::new("coresources");
    let session = office.hired();
    let seen = office.call("resources", &json!({}))["data"].take();
    assert!(seen["memory"]["total_mb"].as_f64() > Some(0.), "{seen}");
    assert!(
        seen["memory"]["used_percent"].as_u64() <= Some(100),
        "{seen}"
    );
    for id in [COORDINATOR, session.as_str()] {
        let sessions = seen["sessions"].as_array().unwrap();
        let its = sessions.iter().find(|entry| entry["session"] == id);
        assert!(its.unwrap()["memory_mb"].as_f64() > Some(0.), "{seen}");
    }
}

const BOX: &str = "ssh://me@box";
const OLD: &str = "ssh://me@old";

/// The coordinator of a host that reaches another machine, `box`, with a
/// server of its own.
struct Reach {
    office: Office,
    other: Scratch,
    there: Connection,
}

impl Reach {
    fn new(name: &str) -> Self {
        let scratch = Scratch::new(name);
        let (other, there, ssh) = Self::another(&scratch, name);
        let (client, ..) = host_with_ssh(&scratch, "box", &ssh);
        let office = Office::with(scratch, client);
        office.until_machine("connected");
        Self {
            office,
            other,
            there,
        }
    }

    /// On a computer that is no host: an app on it, which is given too, says
    /// it reaches the other machine.
    fn by_the_app(name: &str) -> (Self, Connection) {
        let scratch = Scratch::new(name);
        let (other, there, ssh) = Self::another(&scratch, name);
        let (machine, path) = reaches_with_ssh(&scratch, "box", &ssh);
        let mut start = scratch.command("start");
        path(&mut start);
        assert!(start.output().unwrap().status.success());
        let app = scratch.client();
        app.send(&relay::links(&[machine])).unwrap();
        let client = scratch.client();
        let office = Office::with(scratch, client);
        office.until_machine("connected");
        let reach = Self {
            office,
            other,
            there,
        };
        (reach, app)
    }

    /// Another machine with a server of its own, a client of it, and the
    /// `ssh` of `scratch` that reaches it.
    fn another(scratch: &Scratch, name: &str) -> (Scratch, Connection, String) {
        let other = Scratch::new(&format!("{name}b"));
        listens(&other);
        let there = other.client();
        listens(scratch);
        let ssh = format!(
            "#!/bin/sh\n[ -f '{away}' ] && exit 1\nfor last; do :; done\n\
             export GENTLE_SHELL_SERVER_DIR='{state}' GENTLE_SHELL_BIN='{agent}'\n\
             export GENTLE_SHELL_SERVER_TEST_IDLE_FLOOR_SECS=1\nexec sh -c \"$last\"\n",
            away = scratch.0.join("away").display(),
            state = other.0.join("state").display(),
            agent = other.0.join("gentle-shell").display(),
        );
        (other, there, ssh)
    }

    fn project(&self) -> String {
        let folder = std::fs::canonicalize(self.other.project().join("project")).unwrap();
        folder.to_str().unwrap().into()
    }

    /// Waits until the agents there were given `text`.
    fn has(&self, name: &str, text: &str) {
        let read = || std::fs::read_to_string(self.other.project().join(name)).unwrap_or_default();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !read().contains(text) {
            let late = std::time::Instant::now() > deadline;
            assert!(!late, "no {text} in {name}: {}", read());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The session it opens there, once it has its first message.
    fn hired(&self) -> String {
        let work = json!({"machine": BOX, "folder": self.project(), "message": "fix the search"});
        let opened = self.office.call("open", &work);
        self.has("project/lines", "fix the search");
        opened["data"]["session"].as_str().expect("opened").into()
    }

    /// The agent of `session` there, which a client there attaches to
    /// meanwhile, does each of `what`.
    fn does(&self, session: &str, what: &[&str]) {
        self.there.send(&relay::attach(session)).unwrap();
        next(&self.there, "snapshot");
        for what in what {
            let command = json!({"type": what, "tag": "q"});
            let request = relay::request(session, "d", command);
            self.there.send(&request).unwrap();
            next(&self.there, "response");
        }
        self.there.send(&relay::detach(session)).unwrap();
        next(&self.there, "detached");
    }

    fn call(&self, tool: &str, session: &str) -> Value {
        let its = json!({"machine": BOX, "session": session, "question": "q", "answer": true});
        self.office.call(tool, &its)
    }
}

impl Office {
    /// What `list` gives once the other machine is `status` and, connected,
    /// has listed its sessions.
    fn until_machine(&self, status: &str) -> Value {
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        loop {
            let listed = self.call("list", &json!({}))["data"].take();
            if listed["machines"][0]["status"] == status {
                return listed;
            }
            let late = std::time::Instant::now() > deadline;
            assert!(!late, "not {status}: {listed}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

#[test]
fn it_lists_the_sessions_of_the_other_machines_but_not_their_coordinators() {
    let reach = Reach::new("coflist");
    reach.there.send(&relay::coordinator("c")).unwrap();
    next(&reach.there, "opened");
    let (session, _) = open_attached(&reach.other, &reach.there);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let listed = loop {
        let listed = reach.office.until_machine("connected");
        if listed["sessions"] != json!([]) {
            break listed;
        }
        assert!(std::time::Instant::now() < deadline, "{listed}");
    };
    let machine = &listed["machines"][0];
    assert_eq!(
        (&machine["machine"], &machine["name"]),
        (&json!(BOX), &json!("box"))
    );
    let sessions = listed["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 1, "{listed}");
    let found = &sessions[0];
    assert_eq!(
        (
            &found["id"],
            &found["machine"],
            &found["machine_name"],
            &found["opened_by_you"]
        ),
        (&json!(session), &json!(BOX), &json!("box"), &json!(false))
    );
    // Nor does it act on them.
    let to_it = json!({"machine": BOX, "session": COORDINATOR, "message": "hello"});
    for tool in ["read", "message"] {
        let why = reach.office.call(tool, &to_it)["error"].clone();
        assert_eq!(
            why,
            "that is the coordinator of that machine: leave it to the user"
        );
    }
}

#[test]
fn it_opens_reads_and_writes_on_another_machine_and_records_where() {
    let reach = Reach::new("cofopen");
    let session = reach.hired();
    let said = json!({"machine": BOX, "session": session, "message": "and test it"});
    let about = json!({"session": session, "title": "project", "machine": BOX});
    assert_eq!(reach.office.call("message", &said), json!({"data": about}));
    reach.has("project/lines", "and test it");
    let read = reach.call("read", &session);
    assert_eq!(read["data"]["card"], true, "{read}");
    assert_eq!(read["data"]["machine"], BOX);
    let seen = reach.office.call("resources", &json!({"machine": BOX}))["data"].take();
    assert_eq!(seen["machine"], BOX);
    assert!(seen["memory"]["total_mb"].as_f64() > Some(0.), "{seen}");
    assert_eq!(seen["sessions"][0]["session"], *session);

    let listed = reach.office.until_machine("connected");
    assert_eq!(listed["sessions"][0]["opened_by_you"], true, "{listed}");
    let log = reach.office.file("state/coordinator.log");
    let acts: Vec<Value> = log
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let did: Vec<_> = acts
        .iter()
        .map(|act| (act["tool"].as_str(), act["params"]["machine"].as_str()))
        .collect();
    assert_eq!(
        did,
        [(Some("open"), Some(BOX)), (Some("message"), Some(BOX))]
    );
}

#[test]
fn it_closes_its_session_there_only_when_nothing_would_be_lost() {
    let reach = Reach::new("cofclose");
    let session = reach.hired();
    let (theirs, _) = open_attached(&reach.other, &reach.there);
    for tool in ["answer", "stop", "sleep", "close"] {
        let why = reach.call(tool, &theirs)["error"].clone();
        assert!(
            why.as_str().unwrap().contains("it is the user's"),
            "{tool}: {why}"
        );
    }
    reach.does(&session, &["run"]);
    assert_eq!(
        reach.call("close", &session)["error"],
        "that session is running a turn"
    );
    reach.does(&session, &["settle"]);
    quiet();
    reach.there.send(&relay::attach(&session)).unwrap();
    next(&reach.there, "snapshot");
    assert_eq!(
        reach.call("close", &session)["error"],
        "the user has that session open"
    );
    let mut both = [session.as_str(), theirs.as_str()];
    both.sort();
    assert_eq!(listed_ids(&reach.there), both);
    reach.there.send(&relay::detach(&session)).unwrap();
    next(&reach.there, "detached");
    assert_eq!(
        reach.call("close", &session),
        json!({"data": {"title": "project", "machine": BOX}})
    );
    until_listed(&reach.there, &[&theirs]);
}

#[test]
fn it_hears_that_one_there_finished_and_answers_what_it_asks() {
    let reach = Reach::new("cofhear");
    let session = reach.hired();
    reach.does(&session, &["run", "settle"]);
    let heard = "state/coordinator/lines";
    reach.office.has(heard, "finished its turn");
    let lines = reach.office.file(heard);
    let line = lines
        .lines()
        .find(|line| line.contains("finished its turn"));
    let told: Value = serde_json::from_str(line.unwrap()).unwrap();
    let event = told["message"].as_str().unwrap().split_once(' ').unwrap().1;
    assert_eq!(
        serde_json::from_str::<Value>(event).unwrap(),
        json!({"session": session, "title": "project", "happened": "finished its turn",
            "machine": BOX, "machine_name": "box"})
    );
    reach.does(&session, &["ask"]);
    reach.office.has(heard, "asks a question");
    assert_eq!(
        reach.call("answer", &session),
        json!({"data": {"title": "project", "machine": BOX}})
    );
    reach.has("project/answers", r#""confirmed":true"#);
}

#[test]
fn a_stop_there_wakes_nothing_and_a_message_does() {
    let reach = Reach::new("cofsleep");
    let session = reach.hired();
    reach.does(&session, &["run"]);
    let done = json!({"data": {"title": "project", "machine": BOX}});
    assert_eq!(reach.call("stop", &session), done);
    reach.has("project/lines", r#""type":"abort""#);
    assert_eq!(
        reach.call("sleep", &session)["error"],
        "that session is running a turn"
    );
    reach.does(&session, &["settle"]);
    quiet();
    assert_eq!(reach.call("sleep", &session), done);
    assert_eq!(
        reach.call("stop", &session)["error"],
        "that session is not working"
    );
    let listed = reach.office.until_machine("connected");
    assert_eq!(listed["sessions"][0]["hibernated"], true, "{listed}");
    let said = json!({"machine": BOX, "session": session, "message": "wake up"});
    reach.office.call("message", &said);
    reach.has("project/lines", "wake up");
}

#[test]
fn what_it_opened_there_stays_its_own_after_a_restart_and_while_that_machine_is_away() {
    let reach = Reach::new("cofown");
    let session = reach.hired();
    let Reach {
        office,
        other,
        there,
    } = reach;
    std::fs::write(office.scratch.0.join("away"), "").unwrap();
    stop_server(&other, there);
    let listed = office.until_machine("unreachable");
    assert_eq!(listed["sessions"][0]["opened_by_you"], true, "{listed}");
    let its = json!({"machine": BOX, "session": session});
    assert_eq!(
        office.call("close", &its)["error"],
        "box can't be reached now"
    );
    // One opened here meanwhile doesn't drop it.
    office.hired();

    let Office {
        scratch, client, ..
    } = office;
    stop_server(&scratch, client);
    let there = other.client();
    std::fs::remove_file(scratch.0.join("away")).unwrap();
    let bin = scratch.0.join("bin");
    let mut start = scratch.command("start");
    start
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("SHELL", bin.join("login-shell"));
    assert!(start.output().unwrap().status.success());
    let client = scratch.client();
    let office = Office::with(scratch, client);
    office.until_machine("connected");
    quiet();
    let closed = office.call("close", &its);
    assert_eq!(closed["data"]["machine"], BOX, "{closed}");
    until_listed(&there, &[]);
}

const NO_LINKS: &str = "this computer doesn't reach the others now: for that the app has to be \
    open on it, or it has to be the host, with phone access on";

/// No host is needed while the app is open: it reaches what the app does.
#[test]
fn it_reaches_the_machines_of_the_open_app() {
    let (reach, app) = Reach::by_the_app("cofapp");
    let reaches =
        |reach: &Reach| relay::coordinator_reaches(&reach.office.scratch.client_greeted().1);
    // That of a host reaches them for any app, which opens that one.
    assert!(reaches(&Reach::new("cofhost")) && !reaches(&reach));
    let session = reach.hired();
    let said = json!({"machine": BOX, "session": session, "message": "and test it"});
    assert_eq!(reach.office.call("message", &said)["error"], Value::Null);
    reach.has("project/lines", "and test it");
    drop(app);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while reach.office.call("message", &said)["error"] != NO_LINKS {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
    }
    let listed = reach.office.call("list", &json!({}));
    assert_eq!(listed, json!({"data": []}));
}

#[test]
fn without_links_to_the_others_another_machine_is_refused_with_why() {
    let office = Office::new("cofnone");
    let why = NO_LINKS;
    let work = json!({"machine": BOX, "folder": "/tmp", "message": "hello"});
    assert_eq!(office.call("open", &work)["error"], why);
    let here = json!({"machine": "this", "folder": office.project(), "message": "hello"});
    assert_eq!(office.call("open", &here)["data"]["machine"], Value::Null);

    let reach = Reach::new("cofwho");
    let work = json!({"machine": "box", "folder": "/tmp", "message": "hello"});
    assert_eq!(
        reach.office.call("open", &work)["error"],
        r#"there is no machine "box""#
    );
}

/// The coordinator of a host whose other machine has a server from before
/// this, which has the session `s1` it opened and does what `does` says.
fn with_an_older_machine(name: &str, does: &str) -> Office {
    let scratch = Scratch::new(name);
    listens(&scratch);
    let its = json!({"sessions": [], "elsewhere": {OLD: ["s1"]}}).to_string();
    std::fs::write(scratch.0.join("state/coordinator.json"), its).unwrap();
    let (client, ..) = host_over_ssh(&scratch, r#""closeUndo":true"#, r#""state":"idle""#, does);
    let office = Office::with(scratch, client);
    office.until_machine("connected");
    office
}

#[test]
fn a_machine_with_an_older_server_refuses_what_it_cannot_promise() {
    let scratch = std::env::temp_dir().join(format!("gss-cofold-{}", std::process::id()));
    let closed = scratch.join("closed");
    let does = format!(
        r#"*'"type":"close"'*|*'"type":"hibernate"'*|*'"type":"resources"'*) echo "$line" >> '{}' ;;"#,
        closed.display()
    );
    let office = with_an_older_machine("cofold", &does);
    for tool in ["close", "sleep", "resources"] {
        assert_eq!(
            office.call(tool, &json!({"machine": OLD, "session": "s1"}))["error"],
            "that machine's server is too old for this; update it",
            "{tool}"
        );
    }
    assert!(!closed.exists());
}

#[test]
fn what_was_sent_to_a_machine_that_left_is_uncertain_and_not_repeated() {
    let sent = std::env::temp_dir().join(format!("gss-coflost-{}/opens", std::process::id()));
    let does = format!(
        r#"*'"type":"open"'*) echo "$line" >> '{}'; exit 0 ;;"#,
        sent.display()
    );
    let office = with_an_older_machine("coflost", &does);
    let work = json!({"machine": OLD, "folder": "/work", "message": "hello"});
    let why = office.call("open", &work)["error"].clone();
    assert!(
        why.as_str()
            .unwrap()
            .contains("it may have been done all the same"),
        "{why}"
    );
    office.until_machine("connected");
    assert_eq!(std::fs::read_to_string(sent).unwrap().lines().count(), 1);
}
