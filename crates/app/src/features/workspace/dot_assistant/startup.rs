//! Launch selection and a local, once-per-app welcome for the bound assistant.
use std::path::PathBuf;

use gpui_kit::*;
use pi_rpc::desktop_rpc::DesktopMethod;

use super::{Recovery, Workspace};
use crate::features::session::{
    ReadFailure, ReadOutcome, ReadRequest, ReadSupport, ReadTicket, SessionView,
};

#[derive(Default)]
struct Welcome(bool);
impl Global for Welcome {}

impl Welcome {
    fn claim(&mut self, configured: bool) -> bool {
        configured && !std::mem::replace(&mut self.0, true)
    }
}

#[derive(Default)]
pub(super) struct ProviderCheck {
    disconnected: Option<u64>,
    pending: Option<(u64, ReadTicket)>,
    failures: Option<(u64, u8)>,
    waiting: u8,
}

impl ProviderCheck {
    // One initial read and at most two retries, each on a later title tick.
    const MAX_ATTEMPTS: u8 = 3;

    fn can_request(&self, revision: u64) -> bool {
        self.disconnected != Some(revision)
            && self
                .failures
                .is_none_or(|(rev, attempts)| rev != revision || attempts < Self::MAX_ATTEMPTS)
    }

    fn settle(&mut self, revision: u64, answer: ReadOutcome) -> bool {
        match answer {
            ReadOutcome::AuthStatus(auth) if auth.configured().next().is_some() => return true,
            ReadOutcome::AuthStatus(auth) if !auth.truncated => self.disconnected = Some(revision),
            ReadOutcome::Failed(ReadFailure::Timeout | ReadFailure::Dropped) => {
                let attempts = self
                    .failures
                    .filter(|(rev, _)| *rev == revision)
                    .map_or(1, |(_, count)| count + 1);
                self.failures = Some((revision, attempts));
            }
            // Refusals and incomplete answers aren't evidence of disconnection,
            // but repeating them without a registry change won't help either.
            _ => self.failures = Some((revision, Self::MAX_ATTEMPTS)),
        }
        false
    }

    // The models reply advances the revision on boot and after credential reload.
    // A provider edit alone (including sign-out) is never proof of a connection.
    fn confirmed(&mut self, view: &mut SessionView, cx: &mut Context<SessionView>) -> bool {
        let ready = view.dot_registry();
        if let Some((revision, ticket)) = self.pending {
            let Some(answer) = view.take_read(ticket) else {
                return false;
            };
            self.pending = None;
            if ready.is_some_and(|(rev, _, _)| rev == revision) {
                return self.settle(revision, answer);
            }
        }
        let Some((revision, available, jobs_ready)) = ready else {
            return false;
        };
        if !self.can_request(revision) {
            return false;
        }
        // Give the jobs seed two title ticks, but don't depend on a modern peer.
        if !jobs_ready && self.waiting < 2 {
            self.waiting += 1;
            return false;
        }
        match view.read_support(DesktopMethod::GetAuthStatus) {
            ReadSupport::NotReady => false,
            ReadSupport::Legacy => available,
            ReadSupport::Rpc => match view.read(ReadRequest::AuthStatus, cx) {
                Ok(ticket) => {
                    self.pending = Some((revision, ticket));
                    false
                }
                Err(error) => self.settle(revision, ReadOutcome::Failed(error)),
            },
        }
    }
}

impl Workspace {
    pub(in crate::features::workspace) fn show_initial(
        &mut self,
        folder: Option<PathBuf>,
        prompt: Option<String>,
        opening_page: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if folder.is_some() || prompt.is_some() || opening_page {
            self.show_launch(folder, prompt, window, cx);
            return;
        }
        let Some(lookup) = self.dot_recovery(cx) else {
            self.finish_dot_launch(None, window, cx);
            return;
        };
        // Keep the command center usable during a bookmark scan. A later
        // navigation or onboarding overlay always wins over the late result.
        self.show_command_center(window, cx);
        let origin = self.home;
        cx.spawn_in(window, async move |this, cx| {
            let recovery = lookup.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.home == origin && this.overlay.is_none() {
                    this.finish_dot_launch(recovery, window, cx);
                }
            });
        })
        .detach();
    }

    fn finish_dot_launch(
        &mut self,
        recovery: Option<Recovery>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self.open_dot_assistant(recovery, window, cx)
            && self.is_dot_assistant(&session, cx)
        {
            self.dot_composer(session.entity_id(), window, cx);
        } else {
            self.show_launch(None, None, window, cx);
        }
    }

    pub(in crate::features::workspace) fn check_dot_welcome(&mut self, cx: &mut Context<Self>) {
        if cx.default_global::<Welcome>().0 {
            return;
        }
        let Some(bound) = self
            .spaces
            .iter_mut()
            .find_map(|s| s.dot_assistant.as_mut())
        else {
            return;
        };
        let Some(session) = self.panes.get(&bound.pane).and_then(|p| p.session.clone()) else {
            return;
        };
        let configured = session.update(cx, |view, cx| bound.welcome.confirmed(view, cx));
        let valid = configured && self.is_dot_assistant(&session, cx);
        if cx.default_global::<Welcome>().claim(valid) {
            session.update(cx, |view, cx| view.dot_welcome(cx));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ProviderCheck, ReadFailure, ReadOutcome, Welcome};
    use pi_rpc::desktop_rpc::{AuthSource, AuthStatus, AuthType, ProviderAuth};

    fn auth(configured: bool) -> ReadOutcome {
        ReadOutcome::AuthStatus(AuthStatus {
            providers: vec![ProviderAuth {
                provider: "fixture".into(),
                display_name: "Fixture".into(),
                configured,
                kind: configured.then_some(AuthType::ApiKey),
                source: configured.then_some(AuthSource::Stored),
            }],
            truncated: false,
        })
    }

    #[test]
    fn transient_failures_allow_same_revision_recovery() {
        let mut check = ProviderCheck::default();
        for failure in [ReadFailure::Timeout, ReadFailure::Dropped] {
            assert!(check.can_request(1));
            assert!(!check.settle(1, ReadOutcome::Failed(failure)));
        }
        assert!(check.can_request(1));
        assert!(check.settle(1, auth(true)));
    }

    #[test]
    fn retries_are_bounded_and_a_new_registry_gets_a_new_budget() {
        let mut check = ProviderCheck::default();
        for _ in 0..3 {
            assert!(check.can_request(1));
            assert!(!check.settle(1, ReadOutcome::Failed(ReadFailure::Timeout)));
        }
        assert!(!check.can_request(1));
        assert!(check.can_request(2));
        assert!(!check.settle(2, auth(false)));
        assert!(!check.can_request(2));
        assert!(check.can_request(3));
        assert!(!check.settle(3, ReadOutcome::Failed(ReadFailure::Unsupported)));
        assert!(!check.can_request(3));
        assert!(check.can_request(4));
        assert!(check.settle(4, auth(true)));
    }

    #[test]
    fn only_a_confirmed_provider_unlocks_one_welcome() {
        let mut launch = Welcome::default();
        assert!(!launch.claim(false));
        assert!(!launch.claim(false));
        assert!(launch.claim(true));
        assert!(!launch.claim(false));
        assert!(!launch.claim(true));
    }
}
