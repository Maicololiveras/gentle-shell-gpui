use super::{owner::Owner, portal::*, *};
use gtk::glib::{ToVariant, variant::ObjectPath};

#[test]
fn watcher_replacement_rejects_late_registration_and_coalesces_clicks() {
    let (events, rx) = events();
    let first = events.watcher_changed();
    events.registered(first, true);
    events.activate();
    events.activate();
    assert_eq!(rx.len(), 1);
    let queued = rx.try_recv().unwrap();
    assert!(events.accepts(queued));
    assert!(!queued.may_expand());
    let next = events.watcher_changed();
    events.registered(first, true);
    events.activate();
    assert!(rx.is_empty());
    events.registered(next, true);
    assert!(!events.accepts(queued));
    events.activate();
    let current = rx.try_recv().unwrap();
    assert!(events.accepts(current));
    events.shutdown();
    assert!(!events.accepts(current));
}

fn events() -> (Arc<Events>, Receiver<NativeToggle>) {
    let (refresh, _) = async_channel::bounded(1);
    let (toggle, rx) = async_channel::bounded(1);
    (Arc::new(Events::new(toggle, refresh)), rx)
}

#[test]
fn only_the_approved_portal_session_can_toggle_until_revoked() {
    let (events, rx) = events();
    let mut portal = Portal::new(":1.7", ":1.9", 1, events.clone());
    let session = ObjectPath::try_from("/org/freedesktop/portal/desktop/session/1_9/dot1").unwrap();
    let create = "/org/freedesktop/portal/desktop/request/1_9/create1";
    let bind = "/org/freedesktop/portal/desktop/request/1_9/bind1";
    let result = Dict::from([("session_handle".into(), session.as_str().to_variant())]);
    let created = (0u32, result).to_variant();
    let approved = vec![("toggle", Dict::new())];
    let shortcuts = Dict::from([("shortcuts".into(), approved.to_variant())]);
    let bound = (0u32, shortcuts).to_variant();
    let activate = |path, id: &str| (path, id, 1u64, Dict::new()).to_variant();
    let toggle = activate(session.clone(), "toggle");
    assert!(!portal.signal(":1.8", create, REQUEST, "Response", &created));
    assert!(!portal.signal(":1.7", bind, REQUEST, "Response", &created));
    assert!(portal.signal(":1.7", create, REQUEST, "Response", &created));
    portal.signal(":1.7", ROOT, SHORTCUTS, "Activated", &toggle);
    assert!(rx.is_empty());
    portal.signal(":1.7", bind, REQUEST, "Response", &bound);
    assert!(events.hotkey.load(Ordering::Acquire));
    portal.signal(":1.8", ROOT, SHORTCUTS, "Activated", &toggle);
    for bad in [
        activate(session.clone(), "other"),
        activate(ObjectPath::try_from("/other").unwrap(), "toggle"),
    ] {
        portal.signal(":1.7", ROOT, SHORTCUTS, "Activated", &bad);
    }
    assert!(rx.is_empty());
    portal.signal(":1.7", ROOT, SHORTCUTS, "Activated", &toggle);
    let queued = rx.try_recv().unwrap();
    assert!(queued.may_expand());
    events.watcher_changed();
    assert!(events.accepts(queued));
    let revoked = (session.clone(), Vec::<(String, Dict)>::new()).to_variant();
    portal.signal(":1.7", ROOT, SHORTCUTS, "ShortcutsChanged", &revoked);
    assert!(!events.accepts(queued));
    let press = |timestamp: u64| (session.clone(), "toggle", timestamp, Dict::new()).to_variant();
    portal.signal(":1.7", ROOT, SHORTCUTS, "Activated", &press(2));
    assert!(rx.is_empty());
    let restored = (session.clone(), approved).to_variant();
    portal.signal(":1.7", ROOT, SHORTCUTS, "ShortcutsChanged", &restored);
    assert!(!events.accepts(queued));
    portal.signal(":1.7", ROOT, SHORTCUTS, "Activated", &press(2));
    let current = rx.try_recv().unwrap();
    assert!(events.accepts(current));
    portal.signal(
        ":1.7",
        session.as_str(),
        SESSION,
        "Closed",
        &().to_variant(),
    );
    assert!(!events.accepts(current));
    portal.signal(":1.7", ROOT, SHORTCUTS, "ShortcutsChanged", &restored);
    assert!(!events.hotkey.load(Ordering::Acquire));
}

#[test]
fn portal_deduplicates_the_last_two_nonzero_timestamps_per_session() {
    for sender in [":1.9", ":1.10"] {
        let (events, rx) = events();
        let mut portal = Portal::new(":1.7", sender, 1, events);
        let client = sender[1..].replace('.', "_");
        let session = ObjectPath::try_from(format!("{ROOT}/session/{client}/dot1")).unwrap();
        let create = format!("{ROOT}/request/{client}/create1");
        let bind = format!("{ROOT}/request/{client}/bind1");
        let result = Dict::from([("session_handle".into(), session.as_str().to_variant())]);
        let created = (0u32, result).to_variant();
        assert!(portal.signal(":1.7", &create, REQUEST, "Response", &created));
        let list = vec![("toggle", Dict::new())];
        let result = Dict::from([("shortcuts".into(), list.to_variant())]);
        portal.signal(
            ":1.7",
            &bind,
            REQUEST,
            "Response",
            &(0u32, result).to_variant(),
        );
        for (time, accepted) in [
            (7u64, true),
            (7, false),
            (8, true),
            (0, true),
            (0, true),
            (7, false),
            (9, true),
            (8, false),
            (7, true),
        ] {
            let args = (session.clone(), "toggle", time, Dict::new()).to_variant();
            portal.signal(":1.7", ROOT, SHORTCUTS, "Activated", &args);
            assert_eq!(rx.try_recv().is_ok(), accepted);
        }
    }
}

#[test]
fn bind_requires_success_and_our_shortcut_even_after_a_valid_create() {
    for (code, id) in [(1u32, "toggle"), (0, "other")] {
        let (events, rx) = events();
        let mut portal = Portal::new(":1.7", ":1.9", 1, events.clone());
        let session = "/org/freedesktop/portal/desktop/session/1_9/dot1";
        let create = "/org/freedesktop/portal/desktop/request/1_9/create1";
        let bind = "/org/freedesktop/portal/desktop/request/1_9/bind1";
        let result = Dict::from([("session_handle".into(), session.to_variant())]);
        let created = (0u32, result).to_variant();
        assert!(portal.signal(":1.7", create, REQUEST, "Response", &created));
        for (code, id) in [(code, id), (0, "toggle")] {
            let list = vec![(id, Dict::new())];
            let result = Dict::from([("shortcuts".into(), list.to_variant())]);
            portal.signal(
                ":1.7",
                bind,
                REQUEST,
                "Response",
                &(code, result).to_variant(),
            );
            assert!(!events.hotkey.load(Ordering::Acquire));
            assert!(rx.is_empty());
        }
    }
}

#[test]
fn cancellation_or_foreign_session_cannot_be_replayed_as_consent() {
    for (code, path) in [
        (1u32, "/org/freedesktop/portal/desktop/session/1_9/dot1"),
        (0, "/other"),
    ] {
        let (events, _) = events();
        let mut portal = Portal::new(":1.7", ":1.9", 1, events.clone());
        let create = "/org/freedesktop/portal/desktop/request/1_9/create1";
        let result = Dict::from([("session_handle".into(), path.to_variant())]);
        let response = (code, result).to_variant();
        assert!(!portal.signal(":1.7", create, REQUEST, "Response", &response));
        assert!(!events.hotkey.load(Ordering::Acquire));
        assert!(portal.finished());
    }
}

#[gpui::test]
fn queued_portal_event_expands_dot_but_tray_only_activates_or_collapses(
    cx: &mut gpui_kit::TestAppContext,
) {
    use super::super::super::{Dot, Mode, Surfaces, install, listen};

    cx.update(gpui_kit::init);
    let main = cx.add_window(|_, _| gpui_kit::Empty);
    cx.update(|cx| install(main.into(), None, cx));
    let dot = cx.add_window(|_, _| Dot::default());
    let view = dot.root(cx).unwrap();
    let (events, rx) = events();
    let watcher = events.watcher_changed();
    events.registered(watcher, true);
    events.shortcut(true);
    let tray = NativeToggle::Tray(watcher);
    let portal = NativeToggle::Portal(events.approval.load(Ordering::Acquire));
    cx.update(|cx| {
        let listener = listen(dot.into(), view.downgrade(), rx, cx);
        // The real listener and acceptance checks, without a session bus.
        let surface = Surface {
            events: events.clone(),
            cancel: gio::Cancellable::new(),
            stop: async_channel::bounded(1).0,
            _refresh: Task::ready(()),
        };
        let state = cx.global_mut::<Surfaces>();
        state.dot = Some(dot.into());
        state.wanted = Mode::Both;
        state.native = Some((surface, listener));
    });
    let mut deliver = |event| {
        main.update(cx, |_, window, _| window.activate_window())
            .unwrap();
        events.toggle.try_send(event).unwrap();
        cx.run_until_parked();
        cx.update(|cx| {
            let active = cx.active_window().map(|window| window.window_id());
            (view.read(cx).expanded, active == Some(dot.window_id()))
        })
    };
    // (expanded, Dot brought forward)
    assert_eq!(deliver(tray), (false, true));
    assert_eq!(deliver(portal), (true, true));
    assert_eq!(deliver(tray), (false, false));
    assert_eq!(deliver(portal), (true, true));
    assert_eq!(deliver(portal), (false, false));
    // Revoked consent stays revoked for events already queued.
    events.shortcut(false);
    assert_eq!(deliver(portal), (false, false));
}

fn handle(path: &str) -> Result<glib::Variant, glib::Error> {
    Ok((ObjectPath::try_from(path).unwrap(),).to_variant())
}

/// Answers the pending CreateSession of `request`, returning the BindShortcuts it triggers.
fn create(shortcut: &mut Shortcut, request: &Request, code: u32) -> Option<Request> {
    let session = format!("{ROOT}/session/1_9/dot{}", request.attempt);
    let result = Dict::from([("session_handle".into(), session.to_variant())]);
    let args = (code, result).to_variant();
    shortcut.signal(&request.owner, &request.handle, REQUEST, "Response", &args)
}

fn bind(shortcut: &mut Shortcut, request: &Request, code: u32, id: &str) {
    let list = vec![(id, Dict::new())];
    let result = Dict::from([("shortcuts".into(), list.to_variant())]);
    let args = (code, result).to_variant();
    let next = shortcut.signal(&request.owner, &request.handle, REQUEST, "Response", &args);
    assert!(next.is_none());
}

fn press(shortcut: &mut Shortcut, request: &Request, timestamp: u64) {
    let session = format!("{ROOT}/session/1_9/dot{}", request.attempt);
    let session = ObjectPath::try_from(session).unwrap();
    let args = (session, "toggle", timestamp, Dict::new()).to_variant();
    shortcut.signal(&request.owner, ROOT, SHORTCUTS, "Activated", &args);
}

#[test]
fn a_silent_portal_leaves_the_tray_working_and_times_out_once() {
    let (events, rx) = events();
    let mut shortcut = Shortcut::new(events.clone(), "Dot".into());
    let request = shortcut.appeared(":1.7", ":1.9").unwrap();
    assert_eq!(request.method, "CreateSession");
    // Nothing has answered yet: the tray registers and activates regardless.
    let generation = events.watcher_changed();
    events.registered(generation, true);
    events.activate();
    let click = rx.try_recv().unwrap();
    assert!(events.accepts(click));
    assert!(!click.may_expand());

    shortcut.expired(request.attempt);
    assert_eq!(shortcut.take_failure(), Some(Failure::Timeout));
    // The call's own timeout and an answer after the deadline change nothing.
    let late = glib::Error::new(gio::IOErrorEnum::TimedOut, "Timeout was reached");
    shortcut.replied(request.attempt, &request.handle, Err(late));
    shortcut.expired(request.attempt);
    assert!(create(&mut shortcut, &request, 0).is_none());
    assert_eq!(shortcut.take_failure(), None);
    assert!(!events.hotkey.load(Ordering::Acquire));
    assert!(events.accepts(click));
}

#[test]
fn the_session_deadline_does_not_cut_short_the_users_decision() {
    let (events, _rx) = events();
    let mut shortcut = Shortcut::new(events.clone(), "Dot".into());
    let request = shortcut.appeared(":1.7", ":1.9").unwrap();
    shortcut.replied(request.attempt, &request.handle, handle(&request.handle));
    let approval = create(&mut shortcut, &request, 0).unwrap();
    assert_eq!(approval.method, "BindShortcuts");
    shortcut.expired(request.attempt);
    assert_eq!(shortcut.take_failure(), None);
    bind(&mut shortcut, &approval, 0, "toggle");
    assert!(events.hotkey.load(Ordering::Acquire));
}

#[test]
fn a_new_portal_owner_must_be_approved_again() {
    let (events, rx) = events();
    let mut shortcut = Shortcut::new(events.clone(), "Dot".into());
    let first = shortcut.appeared(":1.7", ":1.9").unwrap();
    let approval = create(&mut shortcut, &first, 0).unwrap();
    bind(&mut shortcut, &approval, 0, "toggle");
    press(&mut shortcut, &first, 1);
    let queued = rx.try_recv().unwrap();
    assert!(events.accepts(queued));

    shortcut.vanished();
    assert!(!events.accepts(queued));
    assert_eq!(shortcut.take_failure(), None);
    let second = shortcut.appeared(":1.8", ":1.9").unwrap();
    assert_eq!(second.method, "CreateSession");
    assert_ne!(second.handle, first.handle);
    // Neither the old owner's answers nor its late errors reach the new attempt.
    bind(&mut shortcut, &approval, 0, "toggle");
    let late = glib::Error::new(gio::IOErrorEnum::Failed, "gone");
    shortcut.replied(first.attempt, &first.handle, Err(late));
    shortcut.expired(first.attempt);
    press(&mut shortcut, &first, 2);
    press(&mut shortcut, &second, 2);
    assert_eq!(shortcut.take_failure(), None);
    assert!(!events.hotkey.load(Ordering::Acquire));
    assert!(rx.is_empty());

    let approval = create(&mut shortcut, &second, 0).unwrap();
    bind(&mut shortcut, &approval, 0, "toggle");
    assert!(!events.accepts(queued));
    press(&mut shortcut, &second, 1);
    assert!(events.accepts(rx.try_recv().unwrap()));
}

#[test]
fn a_refusal_is_final_for_the_surface() {
    // Dismissed at either step, or confirmed with our shortcut left out.
    for (created, bound, id) in [(1, None, ""), (0, Some(1), "toggle"), (0, Some(0), "other")] {
        let (events, _rx) = events();
        let mut shortcut = Shortcut::new(events.clone(), "Dot".into());
        let request = shortcut.appeared(":1.7", ":1.9").unwrap();
        let approval = create(&mut shortcut, &request, created);
        assert_eq!(approval.is_some(), bound.is_some());
        if let (Some(approval), Some(code)) = (approval, bound) {
            bind(&mut shortcut, &approval, code, id);
        }
        assert_eq!(shortcut.take_failure(), Some(Failure::Denied));
        for owner in [":1.8", ":1.10"] {
            shortcut.vanished();
            assert!(shortcut.appeared(owner, ":1.9").is_none());
            assert_eq!(shortcut.take_failure(), None);
        }
        assert!(!events.hotkey.load(Ordering::Acquire));
    }
}

#[test]
fn a_withdrawn_shortcut_is_not_requested_again_unless_it_was_restored() {
    for restored in [false, true] {
        let (events, _rx) = events();
        let mut shortcut = Shortcut::new(events.clone(), "Dot".into());
        let request = shortcut.appeared(":1.7", ":1.9").unwrap();
        let approval = create(&mut shortcut, &request, 0).unwrap();
        bind(&mut shortcut, &approval, 0, "toggle");
        let mut changed = |list: Vec<(&str, Dict)>| {
            let session = ObjectPath::try_from(format!("{ROOT}/session/1_9/dot1")).unwrap();
            let args = (session, list).to_variant();
            shortcut.signal(":1.7", ROOT, SHORTCUTS, "ShortcutsChanged", &args);
        };
        changed(Vec::new());
        if restored {
            changed(vec![("toggle", Dict::new())]);
        }
        shortcut.vanished();
        assert_eq!(shortcut.appeared(":1.8", ":1.9").is_some(), restored);
    }
}

#[test]
fn a_restart_loop_stops_asking_and_reports_it_once() {
    let (events, _rx) = events();
    let mut shortcut = Shortcut::new(events, "Dot".into());
    // Approving does not refill the budget.
    for n in 0..ATTEMPTS {
        let request = shortcut
            .appeared(&format!(":1.{}", 20 + n), ":1.9")
            .unwrap();
        let approval = create(&mut shortcut, &request, 0).unwrap();
        bind(&mut shortcut, &approval, 0, "toggle");
        shortcut.vanished();
        assert_eq!(shortcut.take_failure(), None);
    }
    assert!(shortcut.appeared(":1.40", ":1.9").is_none());
    assert_eq!(shortcut.take_failure(), Some(Failure::Exhausted));
    shortcut.vanished();
    assert!(shortcut.appeared(":1.41", ":1.9").is_none());
    assert_eq!(shortcut.take_failure(), None);
}

#[test]
fn a_missing_portal_is_reported_once_and_can_still_start_later() {
    let (events, _rx) = events();
    let mut shortcut = Shortcut::new(events, "Dot".into());
    shortcut.vanished();
    assert_eq!(shortcut.take_failure(), Some(Failure::Unsupported));
    assert_eq!(shortcut.take_failure(), None);
    assert!(shortcut.appeared(":1.7", ":1.9").is_some());
    shortcut.vanished();
    assert_eq!(shortcut.take_failure(), None);
}

#[test]
fn failed_or_foreign_replies_end_the_attempt_with_their_reason() {
    let error = |kind, text: &str| Err(glib::Error::new(kind, text));
    let unknown = "GDBus.Error:org.freedesktop.DBus.Error.UnknownMethod: No such interface";
    for (reply, expected) in [
        (
            error(gio::IOErrorEnum::TimedOut, "Timeout was reached"),
            Failure::Timeout,
        ),
        (
            error(gio::IOErrorEnum::DbusError, unknown),
            Failure::Unsupported,
        ),
        (error(gio::IOErrorEnum::Failed, "other"), Failure::Rejected),
        (handle("/other"), Failure::Rejected),
        (Ok(().to_variant()), Failure::Rejected),
    ] {
        let (events, _rx) = events();
        let mut shortcut = Shortcut::new(events, "Dot".into());
        let request = shortcut.appeared(":1.7", ":1.9").unwrap();
        shortcut.replied(request.attempt, &request.handle, reply);
        assert_eq!(shortcut.take_failure(), Some(expected));
        assert!(create(&mut shortcut, &request, 0).is_none());
        assert_eq!(shortcut.take_failure(), None);
        // A failure is not a refusal: a later owner may be asked.
        shortcut.vanished();
        assert!(shortcut.appeared(":1.8", ":1.9").is_some());
    }
}

#[test]
fn a_signal_outranks_the_initial_owner_query_and_repeats_are_not_news() {
    let mut owner = Owner::default();
    assert!(owner.found(Some(":1.7")));
    assert!(!owner.changed(Some(":1.7")));
    assert!(owner.changed(Some(":1.8")));
    assert!(owner.changed(None));
    assert!(owner.changed(Some(":1.8")));

    let mut owner = Owner::default();
    assert!(owner.changed(Some(":1.8")));
    assert!(!owner.found(Some(":1.7")));
    assert!(!owner.found(None));
    assert!(!owner.changed(Some(":1.8")));

    // Absence is news the first time, so a missing portal is still reported.
    let mut owner = Owner::default();
    assert!(owner.found(None));
    assert!(!owner.changed(None));
}

#[test]
fn losing_the_bus_revokes_both_inputs_and_late_registrations() {
    let (events, rx) = events();
    let first = events.watcher_changed();
    events.registered(first, true);
    let mut shortcut = Shortcut::new(events.clone(), "Dot".into());
    let request = shortcut.appeared(":1.7", ":1.9").unwrap();
    let approval = create(&mut shortcut, &request, 0).unwrap();
    bind(&mut shortcut, &approval, 0, "toggle");
    press(&mut shortcut, &request, 1);
    let queued = rx.try_recv().unwrap();
    assert!(events.accepts(queued));
    let pending = events.watcher_changed();

    events.shutdown();
    events.registered(pending, true);
    assert!(!events.accepts(queued));
    assert!(!events.tray.load(Ordering::Acquire));
    assert!(!events.hotkey.load(Ordering::Acquire));
    assert!(rx.is_closed());
}
