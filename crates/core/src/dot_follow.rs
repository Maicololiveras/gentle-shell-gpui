//! Follow explicit conversations without prompting their agents. Never store
//! names, text or paths. A finished turn is not proof that a job succeeded.
use crate::command_center::SessionState;
use serde::{Deserialize, Serialize};

type Key = [u8; 32];

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Phase {
    Busy,
    Waiting,
    Failed,
    Finished,
    Idle,
}

fn phase(state: SessionState) -> Option<Phase> {
    use SessionState::*;
    Some(match state {
        Working | Starting | SubagentsWork => Phase::Busy,
        NeedsYou => Phase::Waiting,
        Failed => Phase::Failed,
        DoneUnseen => Phase::Finished,
        Idle => Phase::Idle,
        Unopened | Asleep => return None,
    })
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Book {
    watches: Vec<(Key, Phase)>,
    totals: [u64; 3],
}

impl Book {
    pub fn contains(&self, key: Key) -> bool {
        self.watches.iter().any(|(k, _)| *k == key)
    }

    pub fn is_empty(&self) -> bool {
        self.watches.is_empty()
    }

    pub fn follow(&mut self, key: Key, state: SessionState) -> bool {
        let Some(initial) = phase(state) else {
            return false;
        };
        if self.contains(key) {
            return false;
        }
        self.watches.push((key, initial));
        true
    }

    pub fn unfollow(&mut self, key: Key) -> bool {
        let before = self.watches.len();
        self.watches.retain(|(k, _)| *k != key);
        self.watches.len() != before
    }

    /// Returns whether the durable state changed. An unavailable session
    /// suspends observation, without losing its last known phase.
    pub fn observe(&mut self, key: Key, state: SessionState) -> bool {
        let Some(next) = phase(state) else {
            return false;
        };
        let Some((_, current)) = self.watches.iter_mut().find(|(k, _)| *k == key) else {
            return false;
        };
        if *current == next {
            return false;
        }
        let previous = std::mem::replace(current, next);
        let index = match next {
            Phase::Finished if matches!(previous, Phase::Busy | Phase::Waiting) => 0,
            Phase::Failed => 1,
            Phase::Waiting => 2,
            _ => return true,
        };
        self.totals[index] = self.totals[index].saturating_add(1);
        true
    }

    /// Finished turns, failures and attention requests, respectively.
    pub fn totals(&self) -> [u64; 3] {
        self.totals
    }
}
