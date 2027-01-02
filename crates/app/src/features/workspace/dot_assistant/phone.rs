//! Observe individual completions, never a difference between list lengths.
//! Identifiers stay in memory; only monotonically increasing event counters
//! are written for the phone server.

use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(super) struct Activity {
    source: Option<bool>,
    seen: HashSet<(String, &'static str)>,
    pub(super) counts: HashMap<&'static str, u64>,
}

impl Activity {
    pub(super) fn observe(&mut self, desktop: bool, items: HashSet<(String, &'static str)>) {
        let baseline = self.source.replace(desktop);
        // An open task can complete again. Job history, in contrast, can
        // disappear while the agent reconnects; keep those IDs remembered.
        self.seen
            .retain(|item| !matches!(item.1, "idle" | "error") || items.contains(item));
        for (id, event) in items {
            let reset = event.starts_with("job_") && baseline != Some(desktop);
            if self.seen.insert((id, event)) && !reset && baseline.is_some() {
                *self.counts.entry(event).or_default() += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tasks_can_reopen_and_reordering_does_not_replay_them() {
        let mut seen = Activity::default();
        let mut feed = |titles: &[&str]| {
            seen.observe(
                true,
                titles
                    .iter()
                    .map(|title| (title.to_string(), "idle"))
                    .collect(),
            );
            seen.counts.get("idle").copied().unwrap_or_default()
        };
        assert_eq!(feed(&["a", "b"]), 0);
        assert_eq!(feed(&["b", "a"]), 0);
        assert_eq!(feed(&["b"]), 0);
        assert_eq!(feed(&["a", "b"]), 1);
    }

    #[test]
    fn replacement_is_new_but_reseeding_and_source_changes_are_not() {
        let mut seen = Activity::default();
        let mut feed = |desktop, id: &str| {
            seen.observe(desktop, [(id.to_owned(), "job_done")].into_iter().collect());
            seen.counts.get("job_done").copied().unwrap_or_default()
        };
        assert_eq!(feed(false, "old"), 0);
        assert_eq!(feed(false, "new"), 1);
        assert_eq!(feed(false, "old"), 1);
        assert_eq!(feed(true, "restored"), 1);
        assert_eq!(feed(true, "latest"), 2);
    }
}
