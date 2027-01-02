//! The phone recognizes the same local conversation as the desktop. Nothing
//! from a remote server, session name or user-supplied message grants identity.
use serde_json::Value;
use std::path::{Path, PathBuf};

pub(super) struct Bookmark {
    root: PathBuf,
    fingerprint: [u8; 32],
}

// Mirrors workspace/dot_assistant.rs for Backend::Local (JSON null).
pub(super) fn digest(file: &str) -> [u8; 32] {
    let mut hash = ring::digest::Context::new(&ring::digest::SHA256);
    hash.update(b"null\0");
    hash.update(Path::new(file).as_os_str().as_encoded_bytes());
    hash.finish().as_ref().try_into().expect("SHA-256 length")
}

fn read(path: &Path) -> Option<Value> {
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > 4096 {
        return None;
    }
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

impl Bookmark {
    pub(super) fn new(root: PathBuf, fingerprint: [u8; 32]) -> Self {
        Self { root, fingerprint }
    }

    pub(super) fn load() -> Option<Self> {
        if cfg!(test) {
            return None;
        }
        let data = dunce::canonicalize(crate::theme::app_data_dir()?).ok()?;
        let root = data.join("dot-workspace");
        if dunce::canonicalize(&root).ok()? != root {
            return None;
        }
        let record = read(&data.join("dot-assistant.sha256"))?;
        Some(Self::new(
            root,
            serde_json::from_value(record["fingerprint"].clone()).ok()?,
        ))
    }

    pub(super) fn matches(&self, host: bool, cwd: &Path, file: Option<&str>) -> bool {
        host && cwd == self.root && file.is_some_and(|f| digest(f) == self.fingerprint)
    }

    pub(super) fn watches(&self) -> Option<gentle_core::dot_follow::Book> {
        let path = self.root.with_file_name("dot-follow.json");
        let metadata = path.symlink_metadata().ok()?;
        if !metadata.is_file() || metadata.len() > 128 * 1024 {
            return None;
        }
        let mut record: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        let (owner, book): ([u8; 32], gentle_core::dot_follow::Book) =
            serde_json::from_value(record.get_mut("v1")?.take()).ok()?;
        (owner == self.fingerprint).then_some(book)
    }

    pub(crate) fn counts(&self, session: &str) -> Option<Value> {
        let data = read(&self.root.with_file_name("dot-phone.json"))?;
        let status = &data["activity"];
        (status["session"] == session
            && status["fingerprint"] == serde_json::json!(self.fingerprint))
        .then(|| status["counts"].clone())
    }
}

pub(crate) fn counts(session: &str) -> Option<Value> {
    Bookmark::load()?.counts(session)
}
