//! The session that manages the others: one, with tools over the rest that the
//! server answers, and only over those it opened when it isn't to write.

use super::*;

use std::cell::Cell;

use relay::COORDINATOR;

/// Writes each line its agent is given to `lines` too.
const LISTENS: &str = "exec 3<&0; rm -f in; mkfifo in; tee -a lines <&3 > in & exec < in\n";

struct Office {
    scratch: Scratch,
    client: Connection,
    calls: Cell<u32>,
}

impl Office {
    /// A server with the coordinator, attached.
    fn new(name: &str) -> Self {
        let scratch = Scratch::new(name);
        for folder in ["state/coordinator", "project"] {
            let folder = scratch.project().join(folder);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("startup"), LISTENS).unwrap();
        }
        let client = scratch.client();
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
