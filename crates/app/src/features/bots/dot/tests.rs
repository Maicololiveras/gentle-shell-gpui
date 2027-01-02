use super::{ActionKind, BotAction, BotDailyActivation, execute, schedule, schedule_reply};
use serde_json::json;

#[gpui_kit::test]
fn execution_checks_the_host_again_and_does_not_echo_input(cx: &mut gpui_kit::TestAppContext) {
    let action: BotAction = serde_json::from_value(json!({
        "op":"submit_assignment", "machine":"missing", "bot":"0000000000000001", "text":"private"
    }))
    .unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    cx.update(|cx| {
        assert_eq!(action.kind(), ActionKind::SubmitAssignment);
        assert_eq!(action.validate(cx), Err("bots_unavailable".into()));
        execute(action, tx, cx);
    });
    assert_eq!(
        rx.try_recv().unwrap(),
        json!({"ok":false,"error":"bots_unavailable"})
    );
    assert!(rx.try_recv().is_err());
}

#[test]
fn wire_rejects_unapproved_fields_and_operations() {
    for request in [
        json!({"op":"list_bots", "machine":"other"}),
        json!({"op":"submit_assignment", "machine":"m", "bot":"b", "text":"t", "start":true}),
        json!({"op":"set_schedule", "machine":"m", "bot":"b", "enabled":true, "text":null}),
        json!({"op":"set_schedule", "machine":"m", "bot":"b", "enabled":false, "days":null}),
        json!({"op":"delete_bot", "machine":"m", "bot":"b"}),
    ] {
        assert!(serde_json::from_value::<BotAction>(request).is_err());
    }
    let action: BotAction = serde_json::from_value(json!({"op":"list_bots"})).unwrap();
    assert!(matches!(action.kind(), ActionKind::ListBots));
}

#[test]
fn roster_grants_only_exact_owner_ids_and_reloads_revocations() {
    use super::super::dot_roster::Roster;
    use gentle_core::remote_machines::THIS_MACHINE;
    use std::time::{SystemTime, UNIX_EPOCH};

    let dir = std::env::temp_dir().join(format!(
        "dot-roster-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("roster.json");
    let id = "0000000000000001";
    let other = "0000000000000002";
    assert!(!Roster::load(&path).unwrap().contains(THIS_MACHINE, id));
    Roster::change(&path, THIS_MACHINE, id, true).unwrap();
    let roster = Roster::load(&path).unwrap();
    assert!(roster.contains(THIS_MACHINE, id));
    assert!(!roster.contains("ssh://studio", id));
    assert!(!roster.contains(THIS_MACHINE, other));
    let list = [id, other].map(|id| pi_rpc::remote::relay::BotDefinition {
        id: id.into(),
        spec: super::BotSpec {
            name: "Same name".into(),
            cwd: "/work".into(),
            instructions: "Private".into(),
        },
    });
    assert!(roster.select(THIS_MACHINE, &list, true).eq([&list[0]]));
    assert!(roster.select(THIS_MACHINE, &list, false).eq([&list[1]]));
    Roster::change(&path, THIS_MACHINE, other, true).unwrap();
    Roster::change(&path, THIS_MACHINE, id, false).unwrap();
    let roster = Roster::load(&path).unwrap();
    assert!(!roster.contains(THIS_MACHINE, id));
    assert!(roster.contains(THIS_MACHINE, other));

    for bad in [
        json!({"bots":[[THIS_MACHINE, id], [THIS_MACHINE,"invalid"]]}),
        json!({"bots":[[THIS_MACHINE, id], ["not a server",other]]}),
        json!({"bots":[[THIS_MACHINE, id], [THIS_MACHINE,id]]}),
        json!({"bots":null}),
        json!([[[THIS_MACHINE, id]]]),
    ] {
        std::fs::write(&path, bad.to_string()).unwrap();
        assert!(
            Roster::load(&path).is_err(),
            "accepted malformed roster: {bad}"
        );
        assert!(Roster::change(&path, THIS_MACHINE, other, true).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), bad.to_string());
    }
    std::fs::remove_dir_all(dir).unwrap();
}

fn rule() -> BotDailyActivation {
    BotDailyActivation {
        work_key: "notes".into(),
        text: "Owner's work".into(),
        time: Some("12:34".into()),
        days: Some(vec![1]),
    }
}

#[test]
fn new_schedule_uses_the_exact_work_from_the_approved_request() {
    let action: BotAction = serde_json::from_value(json!({
        "op":"set_schedule", "machine":"m", "bot":"b", "enabled":true,
        "text":"Track tasks\nand report progress", "time":"09:00"
    }))
    .unwrap();
    let BotAction::SetSchedule {
        enabled,
        text,
        time,
        days,
        ..
    } = action
    else {
        panic!("expected set_schedule");
    };
    let created = schedule(
        None,
        true,
        enabled,
        text.as_deref(),
        time.as_deref(),
        days.as_deref(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(created.text, "Track tasks\nand report progress");
    assert_eq!(created.work_key, "daily");
    assert_eq!(created.time.as_deref(), Some("09:00"));
    assert_eq!(created.days, None);

    // A different host rule arriving during approval cannot supply the work.
    let old = rule();
    let updated = schedule(Some(&old), true, true, text.as_deref(), Some("09:00"), None)
        .unwrap()
        .unwrap();
    assert_eq!(updated.text, created.text);
    assert_eq!(updated.days, old.days);
    assert_eq!(updated.work_key, old.work_key);
}

#[test]
fn schedule_preserves_owner_work_and_maps_sunday_both_ways() {
    let old = rule();
    let changed = schedule(
        Some(&old),
        true,
        true,
        Some(&old.text),
        Some("23:59"),
        Some(&[7, 1]),
    )
    .unwrap()
    .unwrap();
    assert_eq!(changed.text, old.text);
    assert_eq!(changed.work_key, old.work_key);
    assert_eq!(changed.days, Some(vec![0, 1]));
    assert_eq!(
        schedule_reply(Some(&changed)),
        json!({"ok":true,"enabled":true,"time":"23:59","days":[1,7]})
    );
    assert_eq!(
        schedule(Some(&old), false, false, None, None, None),
        Ok(None)
    );
}

#[test]
fn schedule_never_invents_work_or_silently_ignores_inputs() {
    let old = rule();
    let time = Some("09:00");
    let work = Some("Review tasks");
    for current in [None, Some(&old)] {
        assert!(schedule(current, true, true, None, time, None).is_err());
        assert!(schedule(current, true, false, work, None, None).is_err());
        for text in [" ", "bad\0work", &"a".repeat(8193)] {
            assert!(schedule(current, true, true, Some(text), time, None).is_err());
        }
    }
    assert!(schedule(Some(&old), false, true, work, time, None).is_err());
    assert!(schedule(Some(&old), true, false, None, time, None).is_err());
    for time in ["24:00", "1:00", "00:60"] {
        assert!(schedule(Some(&old), true, true, work, Some(time), None).is_err());
    }
    for days in [&[][..], &[0], &[8], &[1, 1]] {
        assert!(schedule(Some(&old), true, true, work, time, Some(days)).is_err());
    }
}
