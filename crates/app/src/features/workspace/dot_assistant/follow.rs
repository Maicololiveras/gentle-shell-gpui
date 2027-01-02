//! Dot observes Command Center state; it never polls another model or moves an editor.
use super::*;
use crate::features::workspace::SessionKey;
use gentle_core::{command_center::SessionState, dot_follow::Book};

type Key = [u8; 32];

#[derive(Default)]
pub(super) struct Watches {
    book: Book,
    owner: Option<Key>,
    pub(super) question: Option<PaneId>,
}

fn path(root: &Path) -> PathBuf {
    root.with_file_name("dot-follow.json")
}

impl Watches {
    fn load(&mut self, root: &Path, owner: Key) -> bool {
        if self.owner == Some(owner) {
            return true;
        }
        let file = path(root);
        let book = match file.symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Book::default(),
            Ok(meta) if meta.is_file() && meta.len() <= 128 * 1024 => {
                let Some((saved, book)) = themes::read_key(&file, "v1")
                    .and_then(|v| serde_json::from_value::<(Key, Book)>(v).ok())
                else {
                    return false;
                };
                if saved != owner {
                    return false;
                }
                book
            }
            _ => return false,
        };
        *self = Self {
            book,
            owner: Some(owner),
            question: None,
        };
        true
    }

    fn commit(&mut self, root: &Path, book: Book) -> bool {
        let Some(owner) = self.owner else {
            return false;
        };
        if read_bookmark(root).ok().flatten() != Some(owner) {
            return false;
        }
        let value = serde_json::json!([owner, book]);
        if value.to_string().len() > 120_000 || themes::write_key(&path(root), "v1", value).is_err()
        {
            return false;
        }
        self.book = book;
        true
    }
}

fn key(session: &Entity<SessionView>, cx: &App) -> Option<Key> {
    let view = session.read(cx);
    if view.credential_backend() != Backend::Local || !view.backend_up() || view.out_of_reach(cx) {
        return None;
    }
    Some(fingerprint(&Backend::Local, view.dot_session_file()?))
}

impl Workspace {
    fn watch_owner(&self, cx: &App) -> Option<(usize, Key)> {
        // A user-selected watch only enables a generic indicator in the main
        // workspace. It grants no permission to read memory, send or approve.
        let mut owners = self.spaces.iter().enumerate().filter_map(|(index, space)| {
            let bound = space.dot_assistant.as_ref()?;
            let session = self.panes.get(&bound.pane)?.session.as_ref()?;
            (bound.saved && self.is_dot_assistant(session, cx))
                .then_some((index, key(session, cx)?))
        });
        let first = owners.next()?;
        owners.next().is_none().then_some(first)
    }

    pub(crate) fn follow_target(
        &self,
        session: &Entity<SessionView>,
        cx: &App,
    ) -> Option<(Key, bool)> {
        let (index, owner) = self.watch_owner(cx)?;
        let target = key(session, cx)?;
        let watches = &self.spaces[index].dot_assistant.as_ref()?.watches;
        (target != owner && watches.owner == Some(owner))
            .then(|| (target, watches.book.contains(target)))
    }

    pub(crate) fn set_dot_follow(
        &mut self,
        session: &Entity<SessionView>,
        expected: Key,
        follow: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((index, _)) = self.watch_owner(cx) else {
            return false;
        };
        if self.follow_target(session, cx) != Some((expected, !follow)) {
            return false;
        }
        let Some(state) = self.all_sessions(cx).0.into_iter().find_map(|row| {
            let SessionKey::Pane(id) = row.key else {
                return None;
            };
            (self.panes.get(&id)?.session.as_ref()? == session).then_some(row.state)
        }) else {
            return false;
        };
        let Some(bound) = self.spaces[index].dot_assistant.as_mut() else {
            return false;
        };
        let mut next = bound.watches.book.clone();
        let changed = if follow {
            next.follow(expected, state)
        } else {
            next.unfollow(expected)
        };
        if !changed || !bound.watches.commit(&bound.root, next) {
            return false;
        }
        self.refresh_watches(cx);
        cx.notify();
        true
    }

    pub(in crate::features::workspace) fn refresh_watches(&mut self, cx: &mut Context<Self>) {
        let Some((index, owner)) = self.watch_owner(cx) else {
            return;
        };
        let Some(bound) = self.spaces[index].dot_assistant.as_mut() else {
            return;
        };
        if !bound.watches.load(&bound.root, owner) {
            return;
        }
        let mut book = bound.watches.book.clone();
        let mut question = None;
        let mut changed = false;
        if !book.is_empty() {
            for row in self.all_sessions(cx).0 {
                let SessionKey::Pane(id) = row.key else {
                    continue;
                };
                let Some(target) = self
                    .panes
                    .get(&id)
                    .and_then(|p| p.session.as_ref())
                    .and_then(|s| key(s, cx))
                else {
                    continue;
                };
                if target == owner || !book.contains(target) {
                    continue;
                }
                changed |= book.observe(target, row.state);
                if question.is_none() && row.state == SessionState::NeedsYou {
                    question = Some(id);
                }
            }
        }
        let Some(bound) = self.spaces[index].dot_assistant.as_mut() else {
            return;
        };
        if changed {
            bound.watches.commit(&bound.root, book);
        }
        if bound.watches.question != question {
            bound.watches.question = question;
            cx.notify();
        }
    }

    pub(in crate::features::workspace) fn dot_question(&self, cx: &App) -> Option<PaneId> {
        let (index, _) = self.watch_owner(cx)?;
        let pane = self.spaces[index]
            .dot_assistant
            .as_ref()?
            .watches
            .question?;
        let session = self.panes.get(&pane)?.session.as_ref()?;
        (self.follow_target(session, cx)?.1 && session.read(cx).question().is_some())
            .then_some(pane)
    }
}
