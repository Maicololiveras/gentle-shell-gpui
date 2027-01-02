//! Windows counterpart to the Unix shell fixture for the Dot prompt test.
//! Keep commands in memory and return them at a FIFO barrier, without log files.
use super::super::state::{BackendStatus, Link};
use super::{Entity, SessionView, Value, VisualTestContext, json};
use std::time::Duration;

#[gpui::test]
fn dot_connector_refresh_waits_for_idle_and_resumes_chat(cx: &mut gpui_kit::TestAppContext) {
    let (view, cx) = super::tab(cx);
    let _incoming = start(&view, cx);
    let file = std::env::temp_dir().join("dot-fixture.jsonl");
    let starts = std::rc::Rc::new(std::cell::Cell::new(0));
    view.update_in(cx, |view, window, cx| {
        cx.set_global(super::super::InertTestBackend(starts.clone()));
        view.runs_on = Some(gentle_core::backend::Backend::Local);
        view.session_file = Some(file.clone());
        view.models.loaded = true;

        view.transcript.running = true;
        assert!(!view.refresh_dot_connectors(window, cx));
        view.transcript.running = false;
        view.backend.pending_prompt = Some("waiting".into());
        assert!(!view.refresh_dot_connectors(window, cx));
        view.backend.pending_prompt = None;
        view.active_shell = Some(0);
        assert!(!view.refresh_dot_connectors(window, cx));
        view.active_shell = None;
        view.asleep = true;
        assert!(!view.refresh_dot_connectors(window, cx));
        view.asleep = false;
        view.reconnecting = true;
        assert!(!view.refresh_dot_connectors(window, cx));
        view.reconnecting = false;
        view.extension
            .dialogs
            .push_back(super::super::state::Dialog {
                id: "confirm".into(),
                asked_at: 0,
                known: false,
                method: pi_rpc::UiMethod::Confirm {
                    title: "Continue?".into(),
                    message: String::new(),
                },
            });
        assert!(!view.refresh_dot_connectors(window, cx));
        view.extension.dialogs.clear();
        view.activity.jobs.push(gentle_core::gentle_state::Job {
            id: "job".into(),
            kind: "bash".into(),
            label: "fixture".into(),
            status: "running".into(),
            exit_code: None,
            output_path: None,
        });
        assert!(!view.refresh_dot_connectors(window, cx));
        view.activity.jobs.clear();
        assert_eq!(starts.get(), 0);

        assert!(view.refresh_dot_connectors(window, cx));
        assert_eq!(view.backend.pending_session.as_ref(), Some(&file));
        assert!(!view.refresh_dot_connectors(window, cx));
        assert_eq!(starts.get(), 1);
    });
}

impl SessionView {
    pub(crate) fn dot_test_attached(&mut self) {
        // A completed server attachment consumes the follow request and
        // the pending resume before the initial model list arrives.
        self.attach_served = false;
        self.backend.pending_session = None;
        self.models.loaded = true;
    }
}

const BACKEND: &str = r#"
$ErrorActionPreference = 'Stop'
$commands = @()
while ($null -ne ($line = [Console]::ReadLine())) {
    $request = ConvertFrom-Json -InputObject $line
    $data = @{}
    if ($request.type -eq 'marker') {
        $data.commands = $commands
    } else {
        $commands += $request
    }
    $reply = @{type='response'; id=$request.id; success=$true; data=$data}
    [Console]::WriteLine((ConvertTo-Json -InputObject $reply -Depth 10 -Compress))
}
"#;

pub(super) fn start(
    view: &Entity<SessionView>,
    cx: &mut VisualTestContext,
) -> async_channel::Receiver<pi_rpc::Incoming> {
    cx.executor().allow_parking();
    let spec = pi_rpc::LaunchSpec {
        // Workspace isolation deliberately removes the system PATH.
        program: std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
            .join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
        args: vec![
            "-NoProfile".into(),
            "-NonInteractive".into(),
            "-Command".into(),
            BACKEND.into(),
        ],
        cwd: std::env::temp_dir(),
        env: Vec::new(),
        launcher: "powershell.exe".into(),
        bundled: None,
    };
    let (process, incoming) = pi_rpc::PiProcess::spawn(&spec).expect("spawn the Dot backend");
    view.update(cx, |view, _| {
        view.backend.status = BackendStatus::Ready(Link::Local(process));
    });
    incoming
}

pub(super) fn finish(
    incoming: async_channel::Receiver<pi_rpc::Incoming>,
    view: &Entity<SessionView>,
    cx: &mut VisualTestContext,
) -> Vec<Value> {
    let process = view.read_with(cx, |view, _| view.process().unwrap());
    // Link::request writes synchronously, so the marker follows every prompt.
    let reply = process.request_blocking(json!({"type": "marker"}), Duration::from_secs(10));
    cx.run_until_parked();
    view.update(cx, |view, _| {
        view.backend.status = BackendStatus::Exited(None);
    });
    process.shutdown(Duration::ZERO);
    while let Ok(record) = incoming.recv_blocking() {
        if matches!(record, pi_rpc::Incoming::Exited(_)) {
            break;
        }
    }
    serde_json::from_value(reply.expect("the marker's answer").data["commands"].take()).unwrap()
}
