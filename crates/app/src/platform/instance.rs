//! One app per user. Every build shares the same saved workspaces, so a
//! second launch hands its folder/prompt to the running app and exits.
//!
//! The running app listens on a loopback TCP port recorded, with a random
//! token, in `<data dir>/gentle-shell-gpui/instance.json` (mode 0600). A
//! launch that cannot reach a live listener becomes the primary.
//!
//! The commands agents run (`gentle-browser`, `gentle-device`, `gentle-open`,
//! `workspace`) reach the app that started the agent through the record it
//! names in [`AGENT_ENV`], not through the data folder the agent's own
//! environment implies: an agent home may have its own (Windows'
//! `%APPDATA%`).

use std::ffi::OsString;
use std::io::{BufRead, BufReader, ErrorKind, Read as _, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use gentle_core::workspace_commands::{Command as WorkspaceCommand, Reply as WorkspaceReply};
use pi_rpc::workspace_ipc::{
    Create, CreateOutcome, INSTANCE_FILE, InstanceRecord, Operation, Rename, RenameOutcome,
};
use serde::{Deserialize, Serialize};

mod dot_action;
pub use dot_action::{DotReply, DotRequest, dot_action};

/// What a second launch asks the running app to do.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OpenRequest {
    pub folder: Option<PathBuf>,
    pub prompt: Option<String>,
    /// A page to show in the in-app browser (`gentle-open`).
    #[serde(default)]
    pub url: Option<String>,
    /// `gentle-device`'s arguments, for the device panel.
    #[serde(default)]
    pub device: Option<Vec<String>>,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum WorkspaceRequest {
    Cli(WorkspaceCommand),
    Guarded(Operation),
}

#[derive(Serialize, Deserialize)]
struct Message {
    token: String,
    #[serde(default)]
    request: OpenRequest,
    /// A `gentle-browser` operation; answered with one JSON line instead
    /// of "ok".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    browser: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    workspace: Option<WorkspaceRequest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dot_persona: Option<PersonaQuery>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dot_action: Option<DotRequest>,
}

/// The conversation an agent's extension says it runs, matched against the
/// app's own live sessions.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DotPersona {
    pub session_id: String,
    pub session_file: PathBuf,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PersonaQuery {
    #[serde(flatten)]
    pub session: DotPersona,
    /// A message the person typed starts a run, with nothing else queued.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub typed: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) include_memory: bool,
}

impl PersonaQuery {
    pub(crate) fn context_only() -> serde_json::Value {
        serde_json::json!({"active":false,"dedicated":true})
    }

    pub fn answer(
        &self,
        active: bool,
        dedicated: bool,
        read: impl FnOnce() -> Option<String>,
        verified: Option<&str>,
    ) -> serde_json::Value {
        if !active || !self.include_memory {
            return active.into();
        }
        let mut answer = serde_json::json!({"active":true});
        if dedicated {
            answer["dedicated"] = true.into();
        }
        if let Some(verified) = verified
            && let Some(memory) =
                read().filter(|s| !s.is_empty() && s.len() <= 4096 && s == verified)
        {
            answer["memory"] = memory.into();
        } else if !dedicated {
            return true.into();
        }
        answer
    }
}

/// Why an agent's extension got no answer about its conversation.
#[derive(Debug, PartialEq, Eq)]
pub enum DotUnavailable {
    /// The app that started the agent ended or another one took its place:
    /// only a restart gives the agent an app to ask again.
    OwnerGone,
    /// No usable answer in time. The next lookup may get one.
    Unanswered,
}

impl DotUnavailable {
    /// What `--dot-persona` exits with (`gentle-dot-persona.ts` reads it).
    pub fn exit_code(self) -> i32 {
        match self {
            Self::OwnerGone => 3,
            Self::Unanswered => 1,
        }
    }
}

/// How long the app may take to say whether a conversation is Dot's. A busy
/// window costs the agent its connectors for a whole run, so this outlasts a
/// slow frame; the extension's attempts (`ATTEMPT_MS`) outlast it in turn.
const PERSONA_ANSWER: Duration = Duration::from_millis(1200);

/// Longest line a peer may send, checked before its token. Browser operations
/// may carry images, so this only stops a peer from filling memory.
const MAX_LINE: u64 = 32 << 20;

/// What reaches the running app from a later launch or a command.
pub enum Incoming {
    Open(OpenRequest),
    DotAction {
        request: DotRequest,
        reply: DotReply,
        expires: std::time::Instant,
    },
    DotPersona {
        query: PersonaQuery,
        reply: std::sync::mpsc::Sender<serde_json::Value>,
    },
    Workspace {
        command: WorkspaceCommand,
        reply: std::sync::mpsc::Sender<WorkspaceReply>,
    },
    GuardedRename {
        request: Rename,
        reply: std::sync::mpsc::Sender<RenameOutcome>,
    },
    GuardedCreate {
        request: Create,
        reply: std::sync::mpsc::Sender<CreateOutcome>,
    },
    /// A `gentle-browser` operation and where its answer goes.
    Browser {
        op: serde_json::Value,
        reply: std::sync::mpsc::Sender<serde_json::Value>,
    },
}

pub enum Role {
    /// This process owns the app; requests from later launches arrive here.
    Primary(async_channel::Receiver<Incoming>),
    /// Another instance took the request; exit.
    Forwarded,
}

/// Set in the environment of every agent this app starts, to this app's
/// record (`instance.json`).
pub const AGENT_ENV: &str = "GENTLE_SHELL_GPUI_INSTANCE";

/// This app's record: what its own launch claims, and what its agents get
/// in [`AGENT_ENV`].
pub fn record_path() -> Option<PathBuf> {
    crate::shared::data_dir::app().map(|dir| dir.join(INSTANCE_FILE))
}

/// The record of the app a command talks to: the data folder the user chose
/// (`GENTLE_SHELL_GPUI_DATA_DIR`), else the app that started the agent
/// running it, else this system's.
fn running_record() -> Option<PathBuf> {
    reached_record(
        crate::shared::data_dir::overridden(),
        std::env::var_os(AGENT_ENV),
        record_path(),
    )
}

fn reached_record(
    overridden: bool,
    inherited: Option<OsString>,
    own: Option<PathBuf>,
) -> Option<PathBuf> {
    match inherited {
        Some(path) if !overridden && !path.is_empty() => Some(PathBuf::from(path)),
        _ => own,
    }
}

/// Hand `request` to a running instance, or become the primary.
pub fn claim(request: &OpenRequest) -> Role {
    let Some(path) = record_path() else {
        return Role::Primary(async_channel::unbounded().1);
    };
    if forward(&path, request) {
        return Role::Forwarded;
    }
    match listen(&path) {
        Ok(rx) => Role::Primary(rx),
        // Never block the user from opening the app over the guard itself.
        Err(_) => Role::Primary(async_channel::unbounded().1),
    }
}

/// Hand `request` to the running app; false when none answers. Commands
/// (`gentle-device`, `gentle-open`) use it: they never become the app
/// themselves.
pub fn send(request: &OpenRequest) -> bool {
    running_record().is_some_and(|path| forward(&path, request))
}

/// The running app's address and token, or why they can't be read: a
/// missing record is told apart from one nothing answers at, since it
/// usually means the command looks in another data folder than the app.
fn read_record(path: &Path) -> Result<InstanceRecord, String> {
    let unreadable = |error: &dyn std::fmt::Display| {
        format!(
            "can't read the Gentle Shell app's record {}: {error}",
            path.display()
        )
    };
    let raw = std::fs::read_to_string(path).map_err(|error| match error.kind() {
        ErrorKind::NotFound => format!(
            "no Gentle Shell app is recorded at {}: it isn't running, or it keeps its data \
             in another folder (set GENTLE_SHELL_GPUI_DATA_DIR to that folder)",
            path.display()
        ),
        _ => unreadable(&error),
    })?;
    serde_json::from_str(&raw).map_err(|error| unreadable(&error))
}

/// The running app's address and token, if one is recorded.
fn record(path: &Path) -> Option<InstanceRecord> {
    read_record(path).ok()
}

fn forward(path: &Path, request: &OpenRequest) -> bool {
    let Some(record) = record(path) else {
        return false;
    };
    let addr = SocketAddr::from(([127, 0, 0, 1], record.port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(400)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let message = Message {
        token: record.token,
        request: request.clone(),
        dot_action: None,
        dot_persona: None,
        browser: None,
        workspace: None,
    };
    let Ok(mut line) = serde_json::to_vec(&message) else {
        return false;
    };
    line.push(b'\n');
    if stream.write_all(&line).is_err() {
        return false;
    }
    // The primary acknowledges with "ok" once it accepted the token.
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply).is_ok() && reply.trim() == "ok"
}

/// Hand a `gentle-browser` operation to the running app and wait up to
/// `timeout` for its answer.
pub fn browser(op: &serde_json::Value, timeout: Duration) -> Result<serde_json::Value, String> {
    let path = running_record().ok_or_else(|| {
        "this system has no data folder to find the Gentle Shell app in; \
         set GENTLE_SHELL_GPUI_DATA_DIR to the app's data folder"
            .to_string()
    })?;
    browser_at(&path, op, timeout)
}

fn browser_at(
    path: &Path,
    op: &serde_json::Value,
    timeout: Duration,
) -> Result<serde_json::Value, String> {
    let record = read_record(path)?;
    let addr = SocketAddr::from(([127, 0, 0, 1], record.port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(400))
        .map_err(|_| "the Gentle Shell app isn't running".to_string())?;
    let _ = stream.set_read_timeout(Some(timeout));
    let message = Message {
        token: record.token,
        request: OpenRequest::default(),
        browser: Some(op.clone()),
        dot_action: None,
        dot_persona: None,
        workspace: None,
    };
    let mut line = serde_json::to_vec(&message).map_err(|e| e.to_string())?;
    line.push(b'\n');
    stream.write_all(&line).map_err(|e| e.to_string())?;
    let mut reply = String::new();
    BufReader::new(stream)
        .read_line(&mut reply)
        .map_err(|_| "the app didn't answer in time".to_string())?;
    serde_json::from_str(reply.trim()).map_err(|_| "the app didn't answer".to_string())
}

/// Ask the app that started this agent, process `pid`, whether `query` is the
/// conversation open in Gentle Dot's chat. The extension supplies only that
/// process and its session: the instance token and its transport stay inside
/// the app's executable.
pub fn dot_persona(pid: u32, query: PersonaQuery) -> Result<serde_json::Value, DotUnavailable> {
    let path = std::env::var_os(AGENT_ENV)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or(DotUnavailable::Unanswered)?;
    dot_persona_at(&path, pid, query)
}

/// A connection to the app `pid`, and its token. Another instance recorded in
/// its place is never used, so an agent can't move to an app that didn't
/// start it.
fn dot_connection(path: &Path, pid: u32) -> Result<(TcpStream, String), DotUnavailable> {
    let lost = || match owner_is_running(pid) {
        true => DotUnavailable::Unanswered,
        false => DotUnavailable::OwnerGone,
    };
    let record = record(path).ok_or_else(lost)?;
    if pid == 0 || record.pid != pid {
        return Err(DotUnavailable::OwnerGone);
    }
    let addr = SocketAddr::from(([127, 0, 0, 1], record.port));
    let timeout = Duration::from_millis(300);
    let stream = TcpStream::connect_timeout(&addr, timeout).map_err(|_| lost())?;
    // Check after connect: a new listener may have claimed a closed app's
    // port. Don't disclose the token or session to it, even on loopback.
    if !owner_is_running(pid) {
        return Err(DotUnavailable::OwnerGone);
    }
    stream
        .set_read_timeout(Some(timeout))
        .and_then(|()| stream.set_write_timeout(Some(timeout)))
        .map_err(|_| DotUnavailable::Unanswered)?;
    Ok((stream, record.token))
}

fn dot_persona_at(
    path: &Path,
    pid: u32,
    query: PersonaQuery,
) -> Result<serde_json::Value, DotUnavailable> {
    let include_memory = query.include_memory;
    let (mut stream, token) = dot_connection(path, pid)?;
    let message = Message {
        token,
        dot_action: None,
        request: OpenRequest::default(),
        browser: None,
        workspace: None,
        dot_persona: Some(query),
    };
    let mut line = serde_json::to_vec(&message).map_err(|_| DotUnavailable::Unanswered)?;
    line.push(b'\n');
    let mut reply = Vec::new();
    let limit = if include_memory { 32768 } else { 6 };
    stream
        .set_read_timeout(Some(PERSONA_ANSWER + Duration::from_millis(200)))
        .and_then(|()| stream.write_all(&line))
        .and_then(|()| stream.take(limit + 1).read_to_end(&mut reply))
        .map_err(|_| DotUnavailable::Unanswered)?;
    parse_persona_reply(&reply, include_memory, limit).ok_or(DotUnavailable::Unanswered)
}

fn parse_persona_reply(
    reply: &[u8],
    include_memory: bool,
    limit: u64,
) -> Option<serde_json::Value> {
    match reply {
        b"true\n" => Some(true.into()),
        b"false\n" => Some(false.into()),
        bytes if include_memory && bytes.len() <= limit as usize && bytes.ends_with(b"\n") => {
            let data: serde_json::Value = serde_json::from_slice(bytes).ok()?;
            if data == PersonaQuery::context_only() {
                return Some(data);
            }
            if data.get("active")? != true {
                return None;
            }
            let mut answer = serde_json::json!({"active":true});
            if data["dedicated"] == true {
                answer["dedicated"] = true.into();
            }
            if let Some(memory) = data.get("memory") {
                answer["memory"] = memory.as_str().filter(|s| s.len() <= 4096)?.into();
            } else if data["dedicated"] != true {
                return None;
            }
            Some(answer)
        }
        _ => None,
    }
}

/// None means no connection was made; an error after connecting must not be retried.
pub fn workspace(command: &WorkspaceCommand) -> Result<Option<WorkspaceReply>, String> {
    let Some(path) = running_record() else {
        return Ok(None);
    };
    workspace_at(&path, command)
}

fn workspace_at(path: &Path, command: &WorkspaceCommand) -> Result<Option<WorkspaceReply>, String> {
    let Some(record) = record(path) else {
        return Ok(None);
    };
    let addr = SocketAddr::from(([127, 0, 0, 1], record.port));
    let mut stream = match TcpStream::connect_timeout(&addr, Duration::from_millis(400)) {
        Ok(stream) => stream,
        Err(error) => {
            // A closed app leaves its instance record behind. On Windows
            // connecting to that port may time out instead of being refused.
            // Never start a second app if the recorded owner is still alive.
            if unavailable_endpoint(error.kind()) && !owner_is_running(record.pid) {
                return Ok(None);
            }
            return Err(format!("Could not reach Desktop: {error}"));
        }
    };
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .map_err(|e| e.to_string())?;
    let message = Message {
        token: record.token,
        request: OpenRequest::default(),
        browser: None,
        workspace: Some(WorkspaceRequest::Cli(command.clone())),
        dot_action: None,
        dot_persona: None,
    };
    let mut line = serde_json::to_vec(&message).map_err(|e| e.to_string())?;
    line.push(b'\n');
    stream
        .write_all(&line)
        .map_err(|e| format!("Request outcome unknown: {e}"))?;
    let mut reply = String::new();
    BufReader::new(stream)
        .read_line(&mut reply)
        .map_err(|e| format!("Request outcome unknown: {e}"))?;
    serde_json::from_str(&reply).map(Some).map_err(|_| {
        "Desktop did not return a workspace reply; check its state and version before retrying."
            .into()
    })
}

fn unavailable_endpoint(kind: std::io::ErrorKind) -> bool {
    matches!(
        kind,
        std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::TimedOut
    )
}

fn owner_is_running(pid: u32) -> bool {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

    let pid = Pid::from_u32(pid);
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), ProcessRefreshKind::new());
    system.process(pid).is_some()
}

fn listen(path: &Path) -> std::io::Result<async_channel::Receiver<Incoming>> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    let token = new_token();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let body = serde_json::to_string(&InstanceRecord {
        port,
        token: token.clone(),
        pid: std::process::id(),
    })?;
    let temp = path.with_extension(format!("json.{}.tmp", std::process::id()));
    std::fs::write(&temp, body)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&temp, path)?;

    let (tx, rx) = async_channel::unbounded();
    std::thread::Builder::new()
        .name("single-instance".into())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let mut line = String::new();
                if BufReader::new((&stream).take(MAX_LINE + 1))
                    .read_line(&mut line)
                    .is_err()
                    || line.len() as u64 > MAX_LINE
                {
                    continue;
                }
                let Ok(message) = serde_json::from_str::<Message>(&line) else {
                    continue;
                };
                if message.token != token {
                    continue;
                }
                if let Some(request) = message.dot_action {
                    if line.len() <= dot_action::MAX_LINE && line.ends_with('\n') {
                        let tx = tx.clone();
                        let _ = std::thread::Builder::new()
                            .name("dot-action".into())
                            .spawn(move || dot_action::answer(stream, request, &tx));
                    }
                    continue;
                }
                if let Some(query) = message.dot_persona {
                    let tx = tx.clone();
                    let _ = std::thread::Builder::new()
                        .name("dot-persona".into())
                        .spawn(move || answer_dot_persona(stream, query, &tx));
                    continue;
                }
                if let Some(request) = message.workspace {
                    let tx = tx.clone();
                    let _ = std::thread::Builder::new()
                        .name("workspace-op".into())
                        .spawn(move || match request {
                            WorkspaceRequest::Cli(command) => {
                                answer_workspace(stream, command, &tx);
                            }
                            WorkspaceRequest::Guarded(Operation::RenameGuarded(request)) => {
                                answer_guarded(
                                    stream,
                                    &tx,
                                    |reply| Incoming::GuardedRename { request, reply },
                                    RenameOutcome::Unavailable,
                                    RenameOutcome::Unknown,
                                );
                            }
                            WorkspaceRequest::Guarded(Operation::CreateGuarded(request)) => {
                                answer_guarded(
                                    stream,
                                    &tx,
                                    |reply| Incoming::GuardedCreate { request, reply },
                                    CreateOutcome::Unavailable,
                                    CreateOutcome::Unknown,
                                );
                            }
                        });
                    continue;
                }
                if let Some(op) = message.browser {
                    // An operation may wait (for the page, or for the user to
                    // pick an element): answered on a thread of its own.
                    let tx = tx.clone();
                    let _ = std::thread::Builder::new()
                        .name("browser-op".into())
                        .spawn(move || answer_browser(stream, op, &tx));
                    continue;
                }
                let _ = stream.write_all(b"ok\n");
                if tx.send_blocking(Incoming::Open(message.request)).is_err() {
                    return;
                }
            }
        })?;
    Ok(rx)
}

/// A late or missing answer closes the connection: it must never read as
/// "not in Dot", which would skip the person's consent.
fn answer_dot_persona(
    mut stream: TcpStream,
    query: PersonaQuery,
    tx: &async_channel::Sender<Incoming>,
) {
    let (reply, answer) = std::sync::mpsc::channel();
    if tx
        .send_blocking(Incoming::DotPersona { query, reply })
        .is_ok()
        && let Ok(active) = answer.recv_timeout(PERSONA_ANSWER)
    {
        let _ = writeln!(stream, "{active}");
    }
}

fn answer_workspace(
    mut stream: TcpStream,
    command: WorkspaceCommand,
    tx: &async_channel::Sender<Incoming>,
) {
    let (reply, answer) = std::sync::mpsc::channel();
    let result = if tx
        .send_blocking(Incoming::Workspace { command, reply })
        .is_err()
    {
        Err("The app is closing".into())
    } else {
        answer
            .recv_timeout(Duration::from_secs(25))
            .unwrap_or_else(|_| {
                Err("Request outcome unknown; check the workspace before retrying".into())
            })
    };
    if let Ok(mut line) = serde_json::to_vec(&result) {
        line.push(b'\n');
        let _ = stream.write_all(&line);
    }
}

fn answer_guarded<T: Serialize>(
    mut stream: TcpStream,
    tx: &async_channel::Sender<Incoming>,
    incoming: impl FnOnce(std::sync::mpsc::Sender<T>) -> Incoming,
    unavailable: T,
    unknown: T,
) {
    let (reply, answer) = std::sync::mpsc::channel();
    let result = if tx.send_blocking(incoming(reply)).is_err() {
        unavailable
    } else {
        answer
            .recv_timeout(Duration::from_secs(25))
            .unwrap_or(unknown)
    };
    if let Ok(mut line) = serde_json::to_vec(&result) {
        line.push(b'\n');
        let _ = stream.write_all(&line);
    }
}

/// Hand `op` to the app and write its answer back as one JSON line.
fn answer_browser(
    mut stream: TcpStream,
    op: serde_json::Value,
    tx: &async_channel::Sender<Incoming>,
) {
    let (reply, answer) = std::sync::mpsc::channel();
    let wait = gentle_core::browser::answer_within(&op);
    let answer = if tx.send_blocking(Incoming::Browser { op, reply }).is_err() {
        gentle_core::browser::error("closed", "the app is closing")
    } else {
        answer.recv_timeout(wait).unwrap_or_else(|_| {
            gentle_core::browser::error("timeout", "the app didn't answer in time")
        })
    };
    let mut line = answer.to_string();
    line.push('\n');
    let _ = stream.write_all(line.as_bytes());
}

/// 128 random bits from the OS clock, pid and address-space layout; enough
/// to keep other local programs from steering the app by guessing.
fn new_token() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher as _, Hasher as _};
    let mut out = String::new();
    for salt in 0..2u64 {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u64(salt);
        hasher.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos(),
        );
        hasher.write_u32(std::process::id());
        out.push_str(&format!("{:016x}", hasher.finish()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{Incoming, OpenRequest, forward, listen};

    #[test]
    fn stale_workspace_endpoint_can_be_refused_or_time_out() {
        use std::io::ErrorKind;

        assert!(super::unavailable_endpoint(ErrorKind::ConnectionRefused));
        assert!(super::unavailable_endpoint(ErrorKind::TimedOut));
        assert!(!super::unavailable_endpoint(ErrorKind::PermissionDenied));
        assert!(super::owner_is_running(std::process::id()));
    }

    #[test]
    fn guarded_workspace_rename_requires_the_instance_token() {
        use std::io::{Read as _, Write as _};

        use pi_rpc::workspace_ipc::{self, Rename, RenameOutcome};
        use serde_json::json;

        let scratch = crate::TestDir::new();
        let path = scratch.0.join(workspace_ipc::INSTANCE_FILE);
        let rx = listen(&path).unwrap();
        let port = super::record(&path).unwrap().port;
        let mut socket = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        socket
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        writeln!(
            socket,
            "{}",
            json!({
                "token":"invalid-fixture-token",
                "workspace":{
                    "command":"rename_guarded", "name":"Before",
                    "root":"/synthetic/private", "newName":"After"
                }
            })
        )
        .unwrap();
        let mut reply = String::new();
        socket.read_to_string(&mut reply).unwrap();
        assert!(reply.is_empty());
        assert!(rx.is_empty());

        // With the correct token the listener accepts the operation, even
        // when the closed UI cannot act on it. No launch request is sent.
        drop(rx);
        assert_eq!(
            workspace_ipc::rename(
                &scratch.0,
                Rename {
                    name: "Before".into(),
                    root: "/synthetic/private".into(),
                    new_name: "After".into(),
                },
            ),
            RenameOutcome::Unavailable
        );
    }

    #[test]
    fn guarded_workspace_create_requires_the_token_and_waits_for_the_typed_selection() {
        use std::io::{Read as _, Write as _};

        use pi_rpc::workspace_ipc::{self, Create, CreateOutcome, SelectedWorkspace};
        use serde_json::json;

        let scratch = crate::TestDir::new();
        let path = scratch.0.join(workspace_ipc::INSTANCE_FILE);
        let rx = listen(&path).unwrap();
        let record = super::record(&path).unwrap();
        for (token, workspace) in [
            (
                "wrong-token",
                json!({"command":"create_guarded", "name":"New"}),
            ),
            (
                record.token.as_str(),
                json!({"command":"create_guarded", "name":"New", "root":"/wrong"}),
            ),
        ] {
            let mut socket = std::net::TcpStream::connect(("127.0.0.1", record.port)).unwrap();
            socket
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            writeln!(socket, "{}", json!({"token":token,"workspace":workspace})).unwrap();
            let mut reply = String::new();
            socket.read_to_string(&mut reply).unwrap();
            assert!(reply.is_empty());
            assert!(rx.is_empty());
        }

        let root = "/synthetic/requested";
        let client = std::thread::spawn(move || {
            workspace_ipc::create(&scratch.0, Create::Folder { root: root.into() })
        });
        let selected = || {
            CreateOutcome::Selected(SelectedWorkspace {
                name: "Existing alias".into(),
                root: "/synthetic/actual".into(),
            })
        };
        match rx.recv_blocking().unwrap() {
            Incoming::GuardedCreate { request, reply } => {
                assert_eq!(request, Create::Folder { root: root.into() });
                reply.send(selected()).unwrap();
            }
            _ => panic!("expected guarded create, not CLI workspace or open"),
        }
        assert_eq!(client.join().unwrap(), selected());
        assert!(rx.is_empty());
    }

    #[test]
    fn workspace_request_waits_for_real_reply() {
        use gentle_core::workspace_commands::{Command, Output};
        let path = std::env::temp_dir()
            .join(format!("gs-workspace-ipc-test-{}", std::process::id()))
            .join("instance.json");
        let rx = listen(&path).unwrap();
        let client_path = path.clone();
        let client = std::thread::spawn(move || super::workspace_at(&client_path, &Command::List));
        match rx.recv_blocking().unwrap() {
            Incoming::Workspace { command, reply } => {
                assert_eq!(command, Command::List);
                reply.send(Ok(Output::Workspaces(Vec::new()))).unwrap();
            }
            _ => panic!("expected workspace request"),
        }
        assert_eq!(
            client.join().unwrap().unwrap(),
            Some(Ok(Output::Workspaces(Vec::new())))
        );
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn an_oversized_request_is_dropped_and_the_next_one_still_arrives() {
        let path = std::env::temp_dir()
            .join(format!("gs-instance-limit-test-{}", std::process::id()))
            .join("instance.json");
        let rx = listen(&path).unwrap();
        let mut request = OpenRequest {
            folder: None,
            prompt: Some("x".repeat(super::MAX_LINE as usize)),
            url: None,
            device: None,
        };
        assert!(!forward(&path, &request), "the oversized line is refused");
        assert!(rx.try_recv().is_err());

        request.prompt = Some("hola".into());
        assert!(forward(&path, &request));
        assert!(matches!(rx.recv_blocking().unwrap(), Incoming::Open(r) if r == request));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    fn persona() -> super::PersonaQuery {
        super::PersonaQuery {
            session: super::DotPersona {
                session_id: "one".into(),
                session_file: "today_one.jsonl".into(),
            },
            typed: true,
            include_memory: false,
        }
    }

    #[test]
    fn dot_persona_requires_auth_and_only_replies_with_a_boolean() {
        use std::io::{BufRead, BufReader, Write};
        use std::time::Duration;

        let dir = crate::TestDir::new();
        let path = dir.0.join("instance.json");
        let rx = listen(&path).unwrap();
        let record = super::record(&path).unwrap();
        let query = |token: &str, extra: bool| {
            let mut stream = std::net::TcpStream::connect(("127.0.0.1", record.port)).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut message = serde_json::json!({
                "token": token,
                "dot_persona": {"session_id": "one", "session_file": "today_one.jsonl"}
            });
            if extra {
                message["dot_persona"]["active"] = true.into();
            }
            writeln!(stream, "{message}").unwrap();
            BufReader::new(stream)
        };
        let mut line = String::new();
        assert_eq!(query("wrong", false).read_line(&mut line).unwrap(), 0);
        assert_eq!(query(&record.token, true).read_line(&mut line).unwrap(), 0);
        assert!(rx.is_empty());
        for active in [true, false] {
            let mut stream = query(&record.token, false);
            let Incoming::DotPersona { query, reply } = rx.recv_blocking().unwrap() else {
                panic!("a persona query must not open or activate a window");
            };
            assert_eq!(query.session.session_id, "one");
            assert_eq!(
                query.session.session_file,
                std::path::Path::new("today_one.jsonl")
            );
            reply.send(active.into()).unwrap();
            line.clear();
            stream.read_line(&mut line).unwrap();
            assert_eq!(line, format!("{active}\n"));
            assert!(rx.is_empty());
        }

        // A busy window answers late, but in time.
        let client_path = path.clone();
        let slow = std::thread::spawn(move || {
            super::dot_persona_at(&client_path, std::process::id(), persona())
        });
        let Incoming::DotPersona { query, reply } = rx.recv_blocking().unwrap() else {
            panic!("expected persona query from helper");
        };
        assert!(query.typed);
        std::thread::sleep(Duration::from_millis(600));
        reply.send(false.into()).unwrap();
        assert_eq!(slow.join().unwrap(), Ok(false.into()));

        // A dropped or late answer must not read as an ordinary conversation.
        for answer in [Some(true), Some(false), None] {
            let client_path = path.clone();
            let client = std::thread::spawn(move || {
                super::dot_persona_at(&client_path, std::process::id(), persona())
            });
            let Incoming::DotPersona { reply, .. } = rx.recv_blocking().unwrap() else {
                panic!("expected persona query from helper");
            };
            if let Some(active) = answer {
                reply.send(active.into()).unwrap();
            } else {
                drop(reply);
            }
            assert_eq!(
                client.join().unwrap(),
                answer
                    .map(serde_json::Value::Bool)
                    .ok_or(super::DotUnavailable::Unanswered)
            );
        }
        let late =
            std::thread::spawn(move || super::dot_persona_at(&path, std::process::id(), persona()));
        let Incoming::DotPersona { reply: _held, .. } = rx.recv_blocking().unwrap() else {
            panic!("expected persona query from helper");
        };
        assert_eq!(late.join().unwrap(), Err(super::DotUnavailable::Unanswered));
    }

    #[test]
    fn dot_persona_memory_is_only_returned_for_an_explicit_active_prompt() {
        let dir = crate::TestDir::new();
        let path = dir.0.join("instance.json");
        let rx = listen(&path).unwrap();
        for (include_memory, active, expected) in [
            (false, true, serde_json::json!(true)),
            (true, false, serde_json::json!(false)),
            (
                true,
                true,
                serde_json::json!({"active":true, "memory":"only on weekdays"}),
            ),
        ] {
            let client_path = path.clone();
            let client = std::thread::spawn(move || {
                let request = serde_json::from_value(serde_json::json!({
                    "session_id":"one", "session_file":"today_one.jsonl", "include_memory":include_memory
                })).unwrap();
                super::dot_persona_at(&client_path, std::process::id(), request)
            });
            let Incoming::DotPersona { query, reply } = rx.recv_blocking().unwrap() else {
                panic!("not a persona request")
            };
            reply
                .send(query.answer(
                    active,
                    false,
                    || {
                        assert!(include_memory && active);
                        Some("only on weekdays".into())
                    },
                    Some("only on weekdays"),
                ))
                .unwrap();
            assert_eq!(client.join().unwrap(), Ok(expected));
        }
    }

    #[test]
    fn dot_persona_preserves_dedicated_status_even_without_a_note() {
        let dir = crate::TestDir::new();
        let path = dir.0.join("instance.json");
        let rx = listen(&path).unwrap();
        for (active, note) in [(true, None), (true, Some("approved")), (false, None)] {
            let client_path = path.clone();
            let client = std::thread::spawn(move || {
                let query = serde_json::from_value(serde_json::json!({
                    "session_id":"one", "session_file":"today_one.jsonl", "include_memory":true
                }))
                .unwrap();
                super::dot_persona_at(&client_path, std::process::id(), query)
            });
            let Incoming::DotPersona { query, reply } = rx.recv_blocking().unwrap() else {
                panic!("not a persona request")
            };
            let mut expected = serde_json::json!({"active":active,"dedicated":true});
            if let Some(note) = note {
                expected["memory"] = note.into();
            }
            let answer = if active {
                query.answer(true, true, || Some("approved".into()), note)
            } else {
                super::PersonaQuery::context_only()
            };
            reply.send(answer).unwrap();
            assert_eq!(client.join().unwrap(), Ok(expected));
        }
    }

    #[test]
    fn dot_persona_drops_unverified_or_replaced_memory_after_engram_read() {
        let query: super::PersonaQuery = serde_json::from_value(serde_json::json!({
            "session_id":"one", "session_file":"today_one.jsonl", "include_memory":true
        }))
        .unwrap();
        for (active, checked, current) in [
            (true, None, Some("old")),
            (true, Some("old"), Some("new")),
            (true, Some("old"), None),
            (false, Some("old"), Some("old")),
        ] {
            assert_eq!(
                query.answer(active, false, || current.map(String::from), checked),
                serde_json::json!(active)
            );
        }
    }

    #[test]
    fn persona_helper_rejects_replaced_instances_and_stale_ports_before_sending_data() {
        use super::DotUnavailable::OwnerGone;
        use std::io::Read;
        use std::time::Duration;

        let dir = crate::TestDir::new();
        let path = dir.0.join("instance.json");
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let stale = super::InstanceRecord {
            port: listener.local_addr().unwrap().port(),
            token: super::new_token(),
            pid: u32::MAX,
        };
        // Neither a closed app without a record nor one replaced by another.
        assert_eq!(
            super::dot_persona_at(&path, stale.pid, persona()),
            Err(OwnerGone)
        );
        std::fs::write(&path, serde_json::to_vec(&stale).unwrap()).unwrap();
        assert_eq!(
            super::dot_persona_at(&path, std::process::id(), persona()),
            Err(OwnerGone)
        );
        listener.set_nonblocking(true).unwrap();
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        assert_eq!(
            super::dot_persona_at(&path, stale.pid, persona()),
            Err(OwnerGone)
        );
        let (mut stream, _) = listener.accept().unwrap();
        // Some systems hand the listener's mode on to what it accepts.
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        assert_eq!(stream.read(&mut [0; 1]).unwrap(), 0);
        // The extension tells the two failures apart by this code alone.
        let gone = format!("const OWNER_GONE = {};", OwnerGone.exit_code());
        assert!(pi_rpc::remote::relay::DOT_EXTENSION.contains(&gone));
    }

    #[test]
    fn second_launch_is_forwarded_to_the_primary() {
        let path = std::env::temp_dir()
            .join(format!("gs-instance-test-{}", std::process::id()))
            .join("instance.json");
        let rx = listen(&path).expect("primary listens");
        let request = OpenRequest {
            folder: Some("/tmp".into()),
            prompt: Some("hola".into()),
            url: None,
            device: None,
        };
        assert!(forward(&path, &request), "a live primary accepts");
        match rx.recv_blocking().unwrap() {
            Incoming::Open(received) => assert_eq!(received, request),
            _ => panic!("an open request arrives as Open"),
        }

        // A record pointing at a dead listener means "become primary".
        std::fs::write(&path, r#"{"port":1,"token":"x","pid":1}"#).unwrap();
        assert!(!forward(&path, &request));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn browser_tells_a_missing_record_from_an_app_that_does_not_answer() {
        let dir =
            std::env::temp_dir().join(format!("gs-browser-record-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("instance.json");
        let op = serde_json::json!({ "op": "tabs" });
        let wait = std::time::Duration::from_secs(1);

        let missing = super::browser_at(&path, &op, wait).unwrap_err();
        assert!(
            missing.contains("no Gentle Shell app is recorded at"),
            "{missing}"
        );
        assert!(missing.contains("GENTLE_SHELL_GPUI_DATA_DIR"), "{missing}");

        std::fs::write(&path, "not json").unwrap();
        let unreadable = super::browser_at(&path, &op, wait).unwrap_err();
        assert!(
            unreadable.starts_with("can't read the Gentle Shell app's record"),
            "{unreadable}"
        );

        std::fs::write(&path, r#"{"port":1,"token":"x","pid":1}"#).unwrap();
        let silent = super::browser_at(&path, &op, wait).unwrap_err();
        assert_eq!(silent, "the Gentle Shell app isn't running");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn commands_reach_the_app_that_started_their_agent_unless_told_otherwise() {
        use super::reached_record;
        let own = Some(std::path::PathBuf::from("own/instance.json"));
        let app = Some("app/instance.json".into());
        assert_eq!(
            reached_record(false, app.clone(), own.clone()),
            Some("app/instance.json".into())
        );
        // A data folder the user set for the command wins.
        assert_eq!(reached_record(true, app, own.clone()), own);
        assert_eq!(reached_record(false, Some("".into()), own.clone()), own);
        assert_eq!(reached_record(false, None, own.clone()), own);
    }
}
