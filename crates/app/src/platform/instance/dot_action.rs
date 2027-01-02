//! One authenticated exchange per action. Never retry an ambiguous outcome.
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{AGENT_ENV, DotPersona, Incoming, Message, dot_connection};

const MAX_REQUEST: usize = 128 * 1024;
pub(super) const MAX_LINE: usize = MAX_REQUEST + 1024;
const MAX_REPLY: usize = 256 * 1024;
const REVIEW: Duration = Duration::from_secs(120);

pub type DotReply = std::sync::mpsc::Sender<Value>;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DotRequest {
    pub query: DotPersona,
    pub action: Value,
    #[serde(skip)]
    peer: Option<TcpStream>,
}

impl DotRequest {
    #[cfg(all(test, windows))]
    pub(crate) fn connected(query: DotPersona, action: Value) -> (Self, TcpStream) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        server.set_nonblocking(true).unwrap();
        (
            Self {
                query,
                action,
                peer: Some(server),
            },
            client,
        )
    }

    /// Check again immediately before acting, especially after an approval.
    /// The helper keeps its write half open while waiting. EOF, extra input
    /// or a socket error invalidates the request. Never block the UI thread.
    pub fn is_live(&self, expires: Instant) -> bool {
        Instant::now() < expires
            && self.peer.as_ref().is_some_and(
                |peer| matches!(peer.peek(&mut [0]), Err(e) if e.kind() == ErrorKind::WouldBlock),
            )
    }
}

fn read_request(input: impl Read) -> Option<DotRequest> {
    let mut bytes = Vec::new();
    input
        .take(MAX_REQUEST as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > MAX_REQUEST {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

pub fn dot_action(pid: u32) -> Value {
    let run = || {
        let path = PathBuf::from(std::env::var_os(AGENT_ENV)?);
        if !path.is_absolute() {
            return None;
        }
        action_at(&path, pid, read_request(std::io::stdin())?)
    };
    run().unwrap_or_else(|| json!({"ok":false,"error":"Outcome unknown; check before retrying"}))
}

fn action_at(path: &Path, pid: u32, request: DotRequest) -> Option<Value> {
    let (mut stream, token) = dot_connection(path, pid).ok()?;
    let message = Message {
        token,
        request: Default::default(),
        browser: None,
        workspace: None,
        dot_persona: None,
        dot_action: Some(request),
    };
    let mut line = serde_json::to_vec(&message).ok()?;
    line.push(b'\n');
    if line.len() > MAX_LINE {
        return None;
    }
    stream.write_all(&line).ok()?;
    stream
        .set_read_timeout(Some(REVIEW + Duration::from_secs(5)))
        .ok()?;
    let mut bytes = Vec::new();
    stream
        .take(MAX_REPLY as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > MAX_REPLY || !bytes.ends_with(b"\n") {
        return None;
    }
    let value: Value = serde_json::from_slice(&bytes).ok()?;
    value["ok"].as_bool()?;
    Some(value)
}

fn encode_reply(value: Value) -> Option<Vec<u8>> {
    value["ok"].as_bool()?;
    let mut bytes = vec![0; MAX_REPLY];
    let mut output = bytes.as_mut_slice();
    serde_json::to_writer(&mut output, &value).ok()?;
    output.write_all(b"\n").ok()?;
    let written = MAX_REPLY - output.len();
    bytes.truncate(written);
    Some(bytes)
}

pub(super) fn answer(
    mut stream: TcpStream,
    mut request: DotRequest,
    tx: &async_channel::Sender<Incoming>,
) {
    let expires = Instant::now() + REVIEW;
    if stream.set_nonblocking(true).is_err() {
        return;
    }
    request.peer = stream.try_clone().ok();
    if !request.is_live(expires) {
        return;
    }
    let (reply, answer) = std::sync::mpsc::channel();
    if tx
        .send_blocking(Incoming::DotAction {
            request,
            reply,
            expires,
        })
        .is_err()
    {
        return;
    }
    let remaining = expires.saturating_duration_since(Instant::now());
    if let Some(line) = answer.recv_timeout(remaining).ok().and_then(encode_reply)
        && stream.shutdown(Shutdown::Read).is_ok()
        && stream
            .set_write_timeout(Some(Duration::from_secs(2)))
            .is_ok()
        && stream.set_nonblocking(false).is_ok()
    {
        let _ = stream.write_all(&line);
    }
    // Close even if an expired prompt still owns the cloned socket.
    let _ = stream.shutdown(Shutdown::Both);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn request() -> DotRequest {
        serde_json::from_value(json!({
            "query": {"session_id":"one", "session_file":"today_one.jsonl"},
            "action": {"op":"send_message", "session":"two", "text":"hello"}
        }))
        .unwrap()
    }

    #[test]
    fn authenticated_action_waits_without_blocking_other_requests() {
        let dir = crate::TestDir::new();
        let path = dir.0.join("instance.json");
        let rx = super::super::listen(&path).unwrap();
        let client_path = path.clone();
        let client =
            std::thread::spawn(move || action_at(&client_path, std::process::id(), request()));
        let Incoming::DotAction {
            request: received,
            reply,
            expires,
        } = rx.recv_blocking().unwrap()
        else {
            panic!("expected Dot action");
        };
        assert_eq!(received.query.session_id, "one");
        assert_eq!(received.action, request().action);
        assert!(received.is_live(expires));
        assert!(!received.is_live(Instant::now()));
        assert!(super::super::forward(&path, &Default::default()));
        assert!(matches!(rx.recv_blocking(), Ok(Incoming::Open(_))));
        let denied = json!({"ok": false, "error": "denied"});
        reply.send(denied.clone()).unwrap();
        assert_eq!(client.join().unwrap(), Some(denied));
        assert!(rx.is_empty());
    }

    #[test]
    fn bad_token_never_dispatches_and_disconnection_invalidates_approval() {
        let dir = crate::TestDir::new();
        let path = dir.0.join("instance.json");
        let rx = super::super::listen(&path).unwrap();
        let record = super::super::record(&path).unwrap();
        let send = |token: &str| {
            let mut stream = TcpStream::connect(("127.0.0.1", record.port)).unwrap();
            let message = json!({"token":token, "dot_action":request()});
            writeln!(stream, "{message}").unwrap();
            stream
        };
        assert_eq!(send("wrong").read(&mut [0]).unwrap(), 0);
        assert!(rx.is_empty());
        let stream = send(&record.token);
        let Incoming::DotAction {
            request,
            reply: _reply,
            expires,
        } = rx.recv_blocking().unwrap()
        else {
            panic!("expected Dot action");
        };
        drop(stream);
        let deadline = Instant::now() + Duration::from_secs(2);
        while request.is_live(expires) && Instant::now() < deadline {
            std::thread::yield_now();
        }
        assert!(!request.is_live(expires));
    }

    #[test]
    fn oversized_input_or_output_is_not_forwarded() {
        let mut input = serde_json::to_vec(&request()).unwrap();
        input.resize(MAX_REQUEST + 1, b' ');
        assert!(read_request(input.as_slice()).is_none());
        assert!(encode_reply(json!({"ok":true,"data":"x".repeat(MAX_REPLY)})).is_none());
        assert!(encode_reply(json!({"ok":"true"})).is_none());
    }
}
