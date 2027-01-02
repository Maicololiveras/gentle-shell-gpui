//! Who gets what is written for nobody: Gentle, the session of this computer
//! that manages the others, unless the user chooses somebody else.

use gentle_core::remote_machines::THIS_MACHINE;
use pi_rpc::remote::relay::{self, Activity, COORDINATOR};
use pi_rpc::remote::{Connection, plain};

use super::super::super::all_sessions::tests::{Served, listed, serve};
use super::super::super::all_sessions::{SessionKey, session_ref};
use super::*;

impl Home {
    /// Two sessions here, on a server that can have a coordinator.
    fn with_coordinator(cx: &mut TestAppContext) -> (Self, Served, Connection) {
        let mut home = Self::pair(cx);
        let served = serve(Vec::new(), Vec::new(), &mut home.cx);
        let mut hello = plain::hello();
        hello["coordinator"] = json!(true);
        hello["closeUndo"] = json!(true);
        let end = home.answers_as(THIS_MACHINE, hello, &[]);
        home.cx
            .update(|_, cx| cx.remove_global::<InertTestBackend>());
        (home, served, end)
    }

    /// The server lists it, in its own folder, and says it is there.
    fn coordinator_answers(&mut self, end: &Connection, asked: &Value) {
        let mut it = listed(COORDINATOR, Activity::Idle, Some("/state/coordinator"));
        it.title = "Gentle".into();
        end.send(&relay::sessions(&[it])).unwrap();
        let id = asked["id"].as_str().unwrap();
        end.send(&relay::opened(id, COORDINATOR)).unwrap();
        self.comes_to_say("Sent to “Gentle”");
    }

    fn chat(&mut self) -> Option<gpui_kit::Bounds<gpui_kit::Pixels>> {
        self.cx.debug_bounds("coordinator-chat")
    }

    /// Waits until `end` is asked to give `text` to it.
    fn coordinator_gets(&mut self, end: &Connection, text: &str) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let asked = self.asked_all(end, "request", 1);
            let gets = |it: &Value| it["session"] == COORDINATOR && it.to_string().contains(text);
            if asked.iter().any(gets) {
                return;
            }
            assert!(Instant::now() < deadline, "{asked:?}");
        }
    }
}

/// The first message starts it, in no tab nor workspace; the next one goes to
/// the same.
#[gpui::test]
fn what_is_written_for_nobody_goes_to_gentle(cx: &mut TestAppContext) {
    let (mut home, _served, end) = Home::with_coordinator(cx);
    let tabs = home.tabs();
    assert_eq!(home.talks_to(), "Another session");
    home.says("Write to “Gentle”");
    home.types("close what is done");
    home.keys("enter");
    let asked = home.asked_all(&end, "coordinator", 1);
    assert_eq!(asked.len(), 1, "{asked:?}");
    home.coordinator_answers(&end, &asked[0]);
    assert_eq!((home.tabs(), home.message()), (tabs, String::new()));
    assert_eq!(home.asked_all(&end, "attach", 1)[0]["session"], COORDINATOR);
    let snapshot = relay::snapshot(
        COORDINATOR,
        json!([]),
        json!({"sessionId": "s9"}),
        Vec::new(),
    );
    end.send(&snapshot).unwrap();
    home.coordinator_gets(&end, "close what is done");

    assert_eq!(home.talks_to(), "Another session");
    home.says("Write to “Gentle”");
    home.types("and open another");
    home.keys("enter");
    let asked = home.asked_all(&end, "coordinator", 1);
    home.coordinator_answers(&end, &asked[0]);
    home.coordinator_gets(&end, "and open another");
    assert_eq!(home.tabs(), tabs);
}

/// One chat, at the right of whatever shows: a message of the Command center
/// opens it there, and the same one opens over a tab, where it can be made
/// bigger, and closes with the same key.
#[gpui::test]
fn its_chat_shows_at_the_right_of_anything(cx: &mut TestAppContext) {
    let (mut home, _served, end) = Home::with_coordinator(cx);
    let tabs = home.tabs();
    assert!(home.chat().is_none());
    home.types("close what is done");
    home.keys("enter");
    let asked = home.asked_all(&end, "coordinator", 1);
    home.coordinator_answers(&end, &asked[0]);
    home.redraw();
    let center = home.cx.debug_bounds("command-center-message").unwrap();
    let chat = home.chat().unwrap();
    assert!(chat.left() >= center.right(), "{chat:?} {center:?}");

    act(&home.workspace, &mut home.cx, |ws, window, cx| {
        ws.activate(0, window, cx)
    });
    home.redraw();
    assert!(home.chat().is_some());
    home.click("coordinator-size");
    home.redraw();
    assert!(home.chat().unwrap().size.width > chat.size.width);
    home.click("coordinator-size");
    home.redraw();
    assert_eq!(home.chat().unwrap().size.width, chat.size.width);
    let edge = home.cx.debug_bounds("coordinator-resize").unwrap().center();
    let to = gpui_kit::point(edge.x - gpui_kit::px(60.), edge.y);
    home.cx
        .simulate_mouse_down(edge, gpui_kit::MouseButton::Left, Default::default());
    for at in [
        edge - gpui_kit::point(gpui_kit::px(10.), gpui_kit::px(0.)),
        to,
    ] {
        home.cx
            .simulate_mouse_move(at, gpui_kit::MouseButton::Left, Default::default());
    }
    home.cx
        .simulate_mouse_up(to, gpui_kit::MouseButton::Left, Default::default());
    home.redraw();
    assert!(home.chat().unwrap().size.width > chat.size.width);

    home.keys("cmd-shift-j");
    home.redraw();
    assert!(home.chat().is_none());
    home.click("coordinator-button");
    home.redraw();
    assert!(home.chat().is_some());
    assert_eq!(home.tabs(), tabs);
    assert!(home.asked_all(&end, "coordinator", 0).is_empty());
}

/// Its server can't start it: its chat says why, and asks again.
#[gpui::test]
fn its_chat_says_why_it_is_not_there(cx: &mut TestAppContext) {
    let (mut home, _served, end) = Home::with_coordinator(cx);
    home.click("coordinator-button");
    let asked = home.asked_all(&end, "coordinator", 1);
    end.send(&relay::error(&asked[0], "no Pi here")).unwrap();
    home.until("refused", |home| {
        home.redraw();
        home.cx.debug_bounds("coordinator-again").is_some()
    });
    home.click("coordinator-again");
    assert_eq!(home.asked_all(&end, "coordinator", 1).len(), 1);
}

/// Once it stopped by itself, what is written next starts
/// it again, and gets there.
#[gpui::test]
fn one_that_stopped_gets_the_next_message(cx: &mut TestAppContext) {
    let (mut home, _served, end) = Home::with_coordinator(cx);
    home.types("close what is done");
    home.keys("enter");
    let asked = home.asked_all(&end, "coordinator", 1);
    home.coordinator_answers(&end, &asked[0]);
    home.asked_all(&end, "attach", 1);
    let snapshot = relay::snapshot(
        COORDINATOR,
        json!([]),
        json!({"sessionId": "s9"}),
        Vec::new(),
    );
    end.send(&snapshot).unwrap();
    home.coordinator_gets(&end, "close what is done");
    end.send(&relay::detached(COORDINATOR, "the agent stopped"))
        .unwrap();
    home.asked_all(&end, "attach", 1);
    let refused = relay::error(&relay::attach(COORDINATOR), "the agent stopped");
    end.send(&refused).unwrap();
    home.until("it stopped", |home| {
        home.workspace.read_with(&home.cx, |ws, cx| {
            let pane = ws.remote_session_pane(THIS_MACHINE, COORDINATOR, cx);
            let agent = ws.pane_agent(pane.unwrap(), cx).unwrap();
            agent.read(cx).restart_label().is_some()
        })
    });

    home.types("go on");
    home.keys("enter");
    let asked = home.asked_all(&end, "coordinator", 1);
    home.coordinator_answers(&end, &asked[0]);
    assert_eq!(home.asked_all(&end, "attach", 1)[0]["session"], COORDINATOR);
    end.send(&snapshot).unwrap();
    home.coordinator_gets(&end, "go on");
}

/// Closed from its card with no tab, it comes back followed: never as a
/// session of a folder, which would start another one in its place.
#[gpui::test]
fn closed_from_its_card_it_comes_back_as_it_was(cx: &mut TestAppContext) {
    let (mut home, _served, end) = Home::with_coordinator(cx);
    let mut it = listed(COORDINATOR, Activity::Idle, Some("/state/coordinator"));
    it.title = "Gentle".into();
    end.send(&relay::sessions(&[it])).unwrap();
    home.until("listed", |home| {
        home.cx
            .update(|_, cx| session_ref(THIS_MACHINE, COORDINATOR, cx).is_some())
    });
    act(&home.workspace, &mut home.cx, |ws, window, cx| {
        let key = SessionKey::Detached {
            machine: THIS_MACHINE.into(),
            session: COORDINATOR.into(),
        };
        ws.close_session(&key, window, cx);
    });
    assert_eq!(home.asked_all(&end, "close", 1)[0]["session"], COORDINATOR);
    act(&home.workspace, &mut home.cx, |ws, window, cx| {
        ws.reopen_closed(window, cx);
        assert!(
            ws.remote_session_pane(THIS_MACHINE, COORDINATOR, cx)
                .is_some()
        );
        let mut panes = ws.panes.values().filter_map(|pane| pane.session.as_ref());
        assert!(panes.all(|agent| agent.read(cx).served() != Some(COORDINATOR)));
    });
}

/// One for a new session that comes back is still for a new session there.
#[gpui::test]
fn what_comes_back_is_not_for_gentle(cx: &mut TestAppContext) {
    let (mut home, _served, _end) = Home::with_coordinator(cx);
    home.target("command-center-target-new");
    home.redraw();
    let to = home.talks_to();
    home.types("keep me");
    home.keys("enter");
    home.redraw();
    let tab = home.workspace.read_with(&home.cx, |ws, _| {
        let tabs = ws.spaces.iter().flat_map(|space| &space.tabs);
        tabs.map(|tab| tab.id).max().unwrap()
    });
    home.click("command-center-coordinator");
    home.redraw();
    act(&home.workspace, &mut home.cx, |ws, window, cx| {
        ws.close_tab_by_id(tab, window, cx)
    });
    home.redraw();
    if home.message().is_empty() {
        home.click("command-center-put-back");
        home.redraw();
    }
    assert_eq!((home.message(), home.talks_to()), ("keep me".into(), to));
}

/// A new session and an open one are still chosen, and Gentle gets nothing.
#[gpui::test]
fn the_user_writes_past_gentle(cx: &mut TestAppContext) {
    let (mut home, _served, end) = Home::with_coordinator(cx);
    home.target("command-center-target-new");
    home.redraw();
    assert!(home.talks_to().starts_with("New session in "));
    home.click("command-center-coordinator");
    home.redraw();
    assert_eq!(home.talks_to(), "Another session");
    home.says("Write to “Gentle”");
    home.target("command-center-target-0");
    home.redraw();
    home.types("straight to it");
    home.keys("enter");
    home.redraw();
    assert_eq!(home.message(), "");
    assert!(home.asked_all(&end, "coordinator", 0).is_empty());
}

/// Refused, the message stays and the screen says why.
#[gpui::test]
fn a_message_gentle_did_not_get_stays(cx: &mut TestAppContext) {
    let (mut home, _served, end) = Home::with_coordinator(cx);
    home.types("are you there");
    home.keys("enter");
    let asked = home.asked_all(&end, "coordinator", 1);
    end.send(&relay::error(&asked[0], "no Pi here")).unwrap();
    home.comes_to_say("Gentle didn't get your message, which is still here. no Pi here");
    assert_eq!(home.message(), "are you there");
}

/// The spoken conversation goes on from one screen to another, and ends when
/// the chat closes.
#[gpui::test]
fn its_chat_hears_until_it_closes(cx: &mut TestAppContext) {
    let (mut home, _served, end) = Home::with_coordinator(cx);
    act(&home.workspace, &mut home.cx, |ws, window, cx| {
        ws.activate(0, window, cx)
    });
    home.redraw();
    home.click("coordinator-button");
    let asked = home.asked_all(&end, "coordinator", 1);
    let mut it = listed(COORDINATOR, Activity::Idle, Some("/state/coordinator"));
    it.title = "Gentle".into();
    end.send(&relay::sessions(&[it])).unwrap();
    let id = asked[0]["id"].as_str().unwrap();
    end.send(&relay::opened(id, COORDINATOR)).unwrap();
    home.asked_all(&end, "attach", 1);
    let state = json!({"sessionId": "s9"});
    end.send(&relay::snapshot(COORDINATOR, json!([]), state, Vec::new()))
        .unwrap();
    home.until("its conversation", |home| {
        home.redraw();
        home.workspace
            .read_with(&home.cx, |ws, cx| ws.coordinator_pane(cx).is_some())
    });
    let agent = home.workspace.read_with(&home.cx, |ws, cx| {
        ws.pane_agent(ws.coordinator_pane(cx).unwrap(), cx).unwrap()
    });
    home.cx.update(|_, cx| {
        agent.update(cx, |agent, cx| {
            agent.offer_voice(true);
            agent.toggle_talk(cx);
        })
    });
    act(&home.workspace, &mut home.cx, |ws, window, cx| {
        ws.show_command_center(window, cx)
    });
    home.redraw();
    assert!(agent.read_with(&home.cx, |agent, _| agent.talking()));
    home.keys("cmd-shift-j");
    home.redraw();
    assert!(home.chat().is_none());
    assert!(!agent.read_with(&home.cx, |agent, _| agent.talking()));
}
