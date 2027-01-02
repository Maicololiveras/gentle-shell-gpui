use super::{Book, Goal};
use crate::features::memory::dot_note;
use serde_json::json;

#[test]
fn only_explicitly_shared_text_survives_reload_and_edits_revoke_it() {
    let dir = crate::TestDir::new();
    let path = dir.0.join("memory.json");
    let mut book = Book::load(&path).unwrap();
    book.edit("short answers".into());
    book.goals.push(Goal::new("local only", "").unwrap());
    book.save(&path).unwrap();
    assert_eq!(Book::load(&path).unwrap().approved(), None);
    book.shared = true;
    book.save(&path).unwrap();
    let mut book = Book::load(&path).unwrap();
    // A pre-Engram notebook has no proof of an explicit Engram share.
    assert_eq!(book.approved(), None);
    assert_eq!(book.note, "short answers");
    book.approve("é".repeat(2048));
    book.save(&path).unwrap();
    assert_eq!(Book::load(&path).unwrap().approved().unwrap().len(), 4096);
    book.note = "changed without approval".into();
    assert_eq!(book.approved(), None);
    book.approve("é".repeat(2049));
    assert_eq!(book.approved(), None);
    book.edit("new private note".into());
    book.save(&path).unwrap();
    let book = Book::load(&path).unwrap();
    assert_eq!(book.approved(), None);
    assert_eq!(book.goals[0].title, "local only");
    std::fs::write(&path, "broken").unwrap();
    assert!(Book::load(&path).is_err());
    assert!(book.save(&path).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "broken");
}

#[test]
fn stale_goal_edit_cannot_restore_revoked_memory() {
    let dir = crate::TestDir::new();
    let path = dir.0.join("memory.json");
    let mut book = Book::default();
    book.approve("private".into());
    book.save(&path).unwrap();
    let cached = Book::load(&path).unwrap();
    book.revoke();
    book.save(&path).unwrap();
    let result = cached.updated(&path, |editor| {
        editor.goals.push(Goal::new("Review", "").unwrap())
    });
    let saved = Book::load(&path).unwrap();
    assert_eq!(saved.approved(), None);
    assert!(result.is_err());
    assert!(saved.goals.is_empty());
}

#[test]
fn only_an_exact_scoped_readback_can_authorize_a_note() {
    let row = json!({"project":"gentle-dot", "scope":"project",
        "topic_key":"gentle-dot/shared-note", "content":"approved"});
    assert!(dot_note::verified(&json!([row]), "approved"));
    assert!(!dot_note::verified(&json!([row, row]), "approved"));
    for field in ["project", "scope", "topic_key", "content"] {
        let mut wrong = row.clone();
        wrong[field] = json!("other");
        assert!(!dot_note::verified(&json!([wrong]), "approved"));
        wrong[field] = json!(null);
        assert!(!dot_note::verified(&json!([wrong]), "approved"));
    }
    for url in [
        "https://example.org",
        "http://127.0.0.1@elsewhere",
        "http://localhost/path",
    ] {
        assert!(!dot_note::loopback(url));
    }
}

#[test]
fn share_uses_isolated_engram_and_reads_only_dot() {
    use std::io::{BufRead, BufReader, Read, Write};
    const CHILD: &str = "DOT_MOCK_ENGRAM";
    if let Ok(port) = std::env::var(CHILD) {
        assert_eq!(
            std::env::var("ENGRAM_URL").unwrap(),
            format!("http://127.0.0.1:{port}")
        );
        assert!(!dot_note::share("  "));
        assert!(!dot_note::share(&"é".repeat(2049)));
        assert!(!dot_note::share("unsupported"));
        assert!(dot_note::share("approved"));
        assert!(dot_note::confirmed("approved"));
        let registration = dot_note::register().unwrap();
        assert!(registration.remember("Updated: calendar"));
        let recall = |query: &str| match dot_note::recall(query, || true)? {
            dot_note::Recall::Ready(memories) => Some(memories),
            dot_note::Recall::Global(search) => search.fetch(|| true),
        };
        assert_eq!(recall("gmail calendar").unwrap(), ["Updated: calendar"]);
        let recent = recall("recent").unwrap();
        let singular = recall("bot").unwrap();
        let plural = recall("bots").unwrap();
        let matching = ["2026-09-14: Created: bots", "2026-09-13: Tested: bot"];
        assert_eq!(singular, matching);
        assert_eq!(plural, matching);
        assert_eq!(recent, [matching[0], matching[1], "Updated: calendar"]);
        assert!(recall("recent").unwrap().is_empty());
        assert_eq!(recall("weather"), None);
        assert_eq!(recall("agenda").unwrap(), ["Prefer a short agenda"]);
        assert!(!dot_note::confirmed("approved"));
        assert!(!dot_note::confirmed("approved"));
        return;
    }
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap());
    child
        .args(["--exact", "features::companion::memory::dot_memory::share_uses_isolated_engram_and_reads_only_dot"])
        .env(CHILD, port.to_string())
        .env("ENGRAM_URL", format!("http://127.0.0.1:{port}"))
        .env_remove("ENGRAM_HTTP_TOKEN");
    let requests = std::thread::spawn(move || {
        let mut requests = Vec::new();
        let row = json!({"project":"gentle-dot", "scope":"project",
            "topic_key":"gentle-dot/shared-note", "content":"approved"});
        // The approved preference predates 41 more recent task observations.
        let mut history: Vec<_> = (0..41)
            .map(|i| json!({"project":"gentle-dot","scope":"project","type":"discovery",
                "title":"Gentle Dot task","topic_key":format!("gentle-dot/task/{i}"),"content":"done"}))
            .collect();
        history.push(row.clone());
        let task = json!({"session_id":"gpui-gentle-dot","project":"gentle-dot","scope":"project",
            "type":"discovery","title":"Gentle Dot task","topic_key":"gentle-dot/task/demo",
            "content":"Updated: calendar"});
        let mut results = vec![row.clone()];
        for field in [
            "project",
            "scope",
            "topic_key",
            "session_id",
            "title",
            "type",
        ] {
            let mut wrong = task.clone();
            wrong[field] = json!("other");
            wrong["content"] = json!("Removed: calendar");
            results.push(wrong);
        }
        for content in ["calendar password", &"calendar ".repeat(120)] {
            let mut wrong = task.clone();
            wrong["content"] = json!(content);
            results.push(wrong);
        }
        let mut created = task.clone();
        created["content"] = json!("Created: bots");
        created["updated_at"] = json!("2026-09-14T11:20:00Z");
        created["created_at"] = json!("2026-09-10T10:00:00Z");
        let mut tested = task.clone();
        tested["content"] = json!("Tested: bot");
        tested["created_at"] = json!("2026-09-13 08:15:00");
        tested["updated_at"] = json!("2026-02-30 private text");
        results.extend([created, tested, task]);
        let global = json!([
            {"scope":"project", "project":"other", "type":"preference", "content":"Prefer a long agenda"},
            {"scope":"global", "type":"preference", "content":"Agenda password"},
            {"scope":"global", "type":"preference", "content":"Prefer afternoon meetings"},
            {"scope":"global", "project":"other", "type":"preference", "content":"Prefer a short agenda"}
        ]);
        for (i, response) in [
            json!({}),
            json!({"capabilities":{"isolated_session_registration":true}}),
            json!({"id":"gpui-gentle-dot"}),
            json!({"id":42}),
            json!([row]),
            json!([row]),
            json!({"capabilities":{"isolated_session_registration":true}}),
            json!({"id":"gpui-gentle-dot"}),
            json!({"id":43}),
            json!(results),
            json!(results),
            json!(results),
            json!(results),
            json!([]), // Empty recent history stays local.
            json!([]), // Failed keyword request (HTTP 503).
            json!([]), // Successful keyword miss.
            global,
            json!([]),
        ]
        .into_iter()
        .enumerate()
        {
            let (mut socket, _) = server.accept().unwrap();
            let mut reader = BufReader::new(&socket);
            let mut lines = reader.by_ref().lines();
            let first = lines.next().unwrap().unwrap();
            let mut size = 0;
            for line in lines
                .map_while(Result::ok)
                .take_while(|line| !line.is_empty())
            {
                if let Some((key, value)) = line.split_once(':')
                    && key.eq_ignore_ascii_case("content-length")
                {
                    size = value.trim().parse().unwrap();
                }
            }
            let mut bytes = vec![0; size];
            reader.read_exact(&mut bytes).unwrap();
            requests.push((first, serde_json::from_slice(&bytes).unwrap_or_default()));
            let body = if i == 5 {
                let filtered = requests[i].0.contains("&type=preference");
                json!(
                    history
                        .iter()
                        .filter(|r| !filtered || r["type"] != "discovery")
                        .take(40)
                        .collect::<Vec<_>>()
                )
                .to_string()
            } else {
                response.to_string()
            };
            let status = match i {
                3 => 201,
                14 => 503,
                _ => 200,
            };
            write!(
                socket,
                "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
        requests
    });
    let output = child.output().unwrap();
    assert!(
        output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let requests: Vec<(String, serde_json::Value)> = requests.join().unwrap();
    assert_eq!(requests[0].0, "GET /health HTTP/1.1");
    assert_eq!(requests[1].0, requests[0].0);
    assert_eq!(requests[2].0, "POST /sessions HTTP/1.1");
    assert_eq!(
        requests[2].1,
        json!({"id":"gpui-gentle-dot", "project":"gentle-dot",
        "ownership_mode":"project_owned", "isolated":true})
    );
    assert_eq!(requests[3].0, "POST /observations HTTP/1.1");
    assert_eq!(
        requests[3].1,
        json!({"session_id":"gpui-gentle-dot", "project":"gentle-dot",
        "scope":"project", "topic_key":"gentle-dot/shared-note", "capture_prompt":false,
        "type":"preference", "title":"Gentle Dot", "content":"approved"})
    );
    assert_eq!(&requests[6..8], &requests[1..3]);
    let (method, payload) = &requests[8];
    assert_eq!(method, "POST /observations HTTP/1.1");
    let topic = payload["topic_key"].as_str().unwrap();
    assert!(topic.starts_with("gentle-dot/task/"));
    assert_eq!(
        *payload,
        json!({"session_id":"gpui-gentle-dot","project":"gentle-dot",
        "scope":"project","topic_key":topic,"capture_prompt":false,
        "type":"discovery","title":"Gentle Dot task","content":"Updated: calendar"})
    );
    assert_eq!(
        requests[9].0,
        "GET /search?q=gmail%20calendar&project=gentle-dot&limit=12&scope=project&type=discovery&match_mode=any HTTP/1.1"
    );
    assert_eq!(
        requests[10].0,
        "GET /observations/recent?project=gentle-dot&limit=12&scope=project&type=discovery HTTP/1.1"
    );
    for (method, _) in &requests[11..13] {
        assert_eq!(
            method,
            "GET /search?q=bot%20bots&project=gentle-dot&limit=12&scope=project&type=discovery&match_mode=any HTTP/1.1"
        );
    }
    assert_eq!(requests[13].0, requests[10].0);
    for (request, query) in requests[14..16].iter().zip(["weather", "agenda"]) {
        assert_eq!(
            request.0,
            format!(
                "GET /search?q={query}&project=gentle-dot&limit=12&scope=project&type=discovery&match_mode=any HTTP/1.1"
            )
        );
    }
    let filters = requests[16]
        .0
        .strip_prefix("GET /search?")
        .unwrap()
        .strip_suffix(" HTTP/1.1")
        .unwrap()
        .split('&')
        .collect::<Vec<_>>();
    assert!(filters.contains(&"q=agenda"));
    assert!(filters.contains(&"scope=global"));
    assert!(filters.contains(&"all_projects=true"));
    assert!(!filters.iter().any(|key| key.starts_with("project=")));
    for (method, _) in requests[4..6].iter().chain(&requests[17..]) {
        assert_eq!(
            method,
            "GET /search?q=Gentle%20Dot&project=gentle-dot&limit=40&scope=project&type=preference HTTP/1.1"
        );
    }
}

#[gpui::test]
fn dot_memory_hides_due_count_in_private_mode(cx: &mut gpui_kit::TestAppContext) {
    use crate::features::companion::{Dot, Surfaces, install};
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|_, _| Dot::default());
    cx.update(|window, cx| {
        install(window.window_handle(), None, cx);
        let mut book = Book::default();
        book.goals
            .push(Goal::new("private", "1970-01-01 00:01").unwrap());
        super::publish(Some(book), cx);
        assert!(super::private(cx));
        assert_eq!(super::due_count(cx), 0);
        // A phone reminder carries no text, so it still goes out.
        assert_eq!(super::phone_deadlines(cx), [60_000]);
        cx.global_mut::<Surfaces>().private = false;
        assert!(!super::private(cx));
        assert_eq!(super::due_count(cx), 1);
    });
}

#[test]
fn due_only_from_deadline_until_completed() {
    assert!(Goal::new(" ", "").is_none());
    assert!(Goal::new("review", "2026-02-29 12:00").is_none());
    assert!(!Goal::new("later", "").unwrap().due(1));
    let mut goal = Goal::new("review", "1970-01-01 00:01").unwrap();
    assert!(!goal.due(59_999));
    assert!(goal.due(60_000));
    assert!(goal.due(60_001));
    goal.done = true;
    assert!(!goal.due(60_001));
}
