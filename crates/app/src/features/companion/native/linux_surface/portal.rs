use super::{Arc, Events, NativeToggle, Ordering, gio, glib, owner};
use gio::prelude::CancellableExt;
use glib::{FromVariant, StaticVariantType, ToVariant, Variant, variant::ObjectPath};
use std::{
    collections::HashMap,
    io::{self, Write},
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

const DESKTOP: &str = "org.freedesktop.portal.Desktop";
pub(super) const ROOT: &str = "/org/freedesktop/portal/desktop";
pub(super) const SHORTCUTS: &str = "org.freedesktop.portal.GlobalShortcuts";
pub(super) const REQUEST: &str = "org.freedesktop.portal.Request";
pub(super) const SESSION: &str = "org.freedesktop.portal.Session";
const ID: &str = "toggle";
/// How long the portal may take to acknowledge a call or create a session. The
/// user's own decision is not timed. D-Bus's usual limit: portals start slowly at login.
const TIMEOUT: Duration = Duration::from_secs(25);
/// Sessions one surface may request, however often the portal restarts: each can
/// prompt the user, so approving one does not refill the budget.
pub(super) const ATTEMPTS: u32 = 4;
pub(super) type Dict = HashMap<String, Variant>;
type Shortcuts = Vec<(String, Dict)>;

#[derive(PartialEq)]
enum Stage {
    Create,
    Bind,
    Listening,
    Closed,
}

/// Why an attempt ended for good. Messages carry no identifiers or user content.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Failure {
    Unsupported,
    Timeout,
    Denied,
    Rejected,
    Ended,
    Exhausted,
}

impl Failure {
    fn message(self) -> &'static str {
        match self {
            Self::Unsupported => "this desktop's portal does not support global shortcuts",
            Self::Timeout => "the desktop portal did not answer in time",
            Self::Denied => "the shortcut was not approved",
            Self::Rejected => "the desktop portal could not set up the shortcut",
            Self::Ended => "the desktop portal ended the shortcut session",
            Self::Exhausted => "the desktop portal restarted too many times",
        }
    }
}

fn reply_failure(error: &glib::Error) -> Failure {
    if error.matches(gio::IOErrorEnum::TimedOut) {
        Failure::Timeout
    // UnknownMethod, UnknownInterface or UnknownObject; gio 0.18 has no enum for them.
    } else if error
        .message()
        .contains("org.freedesktop.DBus.Error.Unknown")
    {
        Failure::Unsupported
    } else {
        Failure::Rejected
    }
}

/// A portal method call whose outcome arrives later as a Response on `handle`.
pub(super) struct Request {
    pub(super) attempt: u32,
    pub(super) owner: String,
    pub(super) method: &'static str,
    pub(super) handle: String,
    args: Variant,
}

pub(super) struct Portal {
    attempt: u32,
    owner: String,
    session: String,
    create: String,
    bind: String,
    stage: Stage,
    recent_activations: [u64; 2],
    failure: Option<Failure>,
    /// The user said no, or withdrew the shortcut later.
    refused: bool,
    events: Arc<Events>,
}

// Check the entire wire type before decoding nested tuples and dictionaries.
pub(super) fn decode<T: StaticVariantType + FromVariant>(value: &Variant) -> Option<T> {
    value.is::<T>().then(|| value.get()).flatten()
}

fn includes_toggle(shortcuts: &Shortcuts) -> bool {
    shortcuts.iter().any(|(id, _)| id == ID)
}

impl Portal {
    pub(super) fn new(owner: &str, sender: &str, attempt: u32, events: Arc<Events>) -> Self {
        // One private connection per surface, one number per attempt: tokens are
        // unique within that sender.
        let sender = sender.trim_start_matches(':').replace('.', "_");
        Self {
            attempt,
            owner: owner.to_owned(),
            session: format!("{ROOT}/session/{sender}/dot{attempt}"),
            create: format!("{ROOT}/request/{sender}/create{attempt}"),
            bind: format!("{ROOT}/request/{sender}/bind{attempt}"),
            stage: Stage::Create,
            recent_activations: [0; 2],
            failure: None,
            refused: false,
            events,
        }
    }

    fn close(&mut self, failure: Failure) {
        if self.finished() {
            return;
        }
        self.stage = Stage::Closed;
        self.failure = Some(failure);
        self.refused |= failure == Failure::Denied;
        self.events.shortcut(false);
    }

    pub(super) fn finished(&self) -> bool {
        self.stage == Stage::Closed
    }

    /// The call the current stage needs. Approval arrives later via Response, with
    /// the subscription installed before either method call.
    fn request(&mut self, label: &str) -> Option<Request> {
        let attempt = self.attempt;
        let (method, handle, args) = match self.stage {
            Stage::Create => {
                let options = Dict::from([
                    (
                        "handle_token".into(),
                        format!("create{attempt}").to_variant(),
                    ),
                    (
                        "session_handle_token".into(),
                        format!("dot{attempt}").to_variant(),
                    ),
                ]);
                ("CreateSession", &self.create, (options,).to_variant())
            }
            Stage::Bind => {
                let Ok(session) = ObjectPath::try_from(self.session.as_str()) else {
                    self.close(Failure::Rejected);
                    return None;
                };
                let properties = Dict::from([
                    ("description".into(), label.to_variant()),
                    ("preferred_trigger".into(), "CTRL+ALT+space".to_variant()),
                ]);
                let token = format!("bind{attempt}").to_variant();
                let options = Dict::from([("handle_token".into(), token)]);
                let args = (session, vec![(ID, properties)], "", options).to_variant();
                ("BindShortcuts", &self.bind, args)
            }
            _ => return None,
        };
        Some(Request {
            attempt,
            owner: self.owner.clone(),
            method,
            handle: handle.clone(),
            args,
        })
    }

    /// Returns true only for the transition that needs a BindShortcuts request.
    pub(super) fn signal(
        &mut self,
        sender: &str,
        path: &str,
        interface: &str,
        member: &str,
        args: &Variant,
    ) -> bool {
        if sender != self.owner || self.finished() {
            return false;
        }
        match (interface, member) {
            (SESSION, "Closed") if path == self.session => {
                self.close(Failure::Ended);
            }
            (REQUEST, "Response") => {
                match self.stage {
                    Stage::Create if path == self.create => {}
                    Stage::Bind if path == self.bind => {}
                    _ => return false,
                }
                let result = match decode::<(u32, Dict)>(args) {
                    Some((0, result)) => result,
                    // 1 is the user cancelling; 2 is any other ending.
                    Some((1, _)) => {
                        self.close(Failure::Denied);
                        return false;
                    }
                    _ => {
                        self.close(Failure::Rejected);
                        return false;
                    }
                };
                if self.stage == Stage::Create {
                    // The portal historically returns session_handle as a string.
                    if result.get("session_handle").and_then(Variant::str)
                        == Some(self.session.as_str())
                    {
                        self.stage = Stage::Bind;
                        return true;
                    }
                    self.close(Failure::Rejected);
                } else {
                    match result.get("shortcuts").and_then(decode::<Shortcuts>) {
                        Some(list) if includes_toggle(&list) => {
                            self.stage = Stage::Listening;
                            self.events.shortcut(true);
                        }
                        // Confirmed, but with our shortcut left out.
                        Some(_) => self.close(Failure::Denied),
                        None => self.close(Failure::Rejected),
                    }
                }
            }
            (SHORTCUTS, "Activated") if path == ROOT && self.stage == Stage::Listening => {
                if let Some((session, id, timestamp, _)) =
                    decode::<(ObjectPath, String, u64, Dict)>(args)
                    && session.as_str() == self.session
                    && id == ID
                    && self.events.hotkey.load(Ordering::Acquire)
                    && (timestamp == 0 || !self.recent_activations.contains(&timestamp))
                {
                    // A zero timestamp is unspecified; it must not evict a known press.
                    if timestamp != 0 {
                        self.recent_activations = [timestamp, self.recent_activations[0]];
                    }
                    let generation = self.events.approval.load(Ordering::Acquire);
                    let _ = self
                        .events
                        .toggle
                        .try_send(NativeToggle::Portal(generation));
                }
            }
            (SHORTCUTS, "ShortcutsChanged") if path == ROOT && self.stage == Stage::Listening => {
                if let Some((session, list)) = decode::<(ObjectPath, Shortcuts)>(args)
                    && session.as_str() == self.session
                {
                    self.refused = !includes_toggle(&list);
                    self.events.shortcut(!self.refused);
                }
            }
            _ => {}
        }
        false
    }
}

/// The shortcut across portal restarts. Holds no D-Bus handles, so every
/// transition can be driven by simulated events.
pub(super) struct Shortcut {
    portal: Option<Portal>,
    attempts: u32,
    refused: bool,
    failure: Option<Failure>,
    label: String,
    events: Arc<Events>,
}

impl Shortcut {
    pub(super) fn new(events: Arc<Events>, label: String) -> Self {
        Self {
            portal: None,
            attempts: 0,
            refused: false,
            failure: None,
            label,
            events,
        }
    }

    /// Starts over with a new owner; it never inherits the previous one's consent.
    pub(super) fn appeared(&mut self, owner: &str, sender: &str) -> Option<Request> {
        self.release();
        if self.refused {
            return None;
        }
        if self.attempts >= ATTEMPTS {
            if self.attempts == ATTEMPTS {
                self.attempts += 1;
                self.failure = Some(Failure::Exhausted);
            }
            return None;
        }
        self.attempts += 1;
        self.portal
            .insert(Portal::new(
                owner,
                sender,
                self.attempts,
                self.events.clone(),
            ))
            .request(&self.label)
    }

    pub(super) fn vanished(&mut self) {
        if !self.release() && self.attempts == 0 {
            self.failure = Some(Failure::Unsupported);
        }
    }

    fn release(&mut self) -> bool {
        let Some(portal) = self.portal.take() else {
            return false;
        };
        self.refused |= portal.refused;
        self.events.shortcut(false);
        true
    }

    fn current(&mut self, attempt: u32) -> Option<&mut Portal> {
        self.portal.as_mut().filter(|p| p.attempt == attempt)
    }

    /// The immediate reply to a request only confirms the handle we predicted.
    pub(super) fn replied(
        &mut self,
        attempt: u32,
        handle: &str,
        reply: Result<Variant, glib::Error>,
    ) {
        let failure = match reply {
            Ok(value) => match decode::<(ObjectPath,)>(&value) {
                Some((path,)) if path.as_str() == handle => return,
                _ => Failure::Rejected,
            },
            Err(error) => reply_failure(&error),
        };
        if let Some(portal) = self.current(attempt) {
            portal.close(failure);
        }
    }

    /// The portal accepted CreateSession but never produced a session.
    pub(super) fn expired(&mut self, attempt: u32) {
        if let Some(portal) = self.current(attempt)
            && portal.stage == Stage::Create
        {
            portal.close(Failure::Timeout);
        }
    }

    /// Returns the BindShortcuts request once the session exists.
    pub(super) fn signal(
        &mut self,
        sender: &str,
        path: &str,
        interface: &str,
        member: &str,
        args: &Variant,
    ) -> Option<Request> {
        let portal = self.portal.as_mut()?;
        if !portal.signal(sender, path, interface, member, args) {
            return None;
        }
        portal.request(&self.label)
    }

    /// Yields each failure once.
    pub(super) fn take_failure(&mut self) -> Option<Failure> {
        self.failure
            .take()
            .or_else(|| self.portal.as_mut()?.failure.take())
    }

    /// The owner and session of an attempt we gave up on.
    fn abandoned(&self) -> Option<(String, String)> {
        let portal = self.portal.as_ref().filter(|p| p.finished())?;
        Some((portal.owner.clone(), portal.session.clone()))
    }
}

/// Carries `Shortcut` over D-Bus. Every call is asynchronous on the worker's
/// context, which also serves the tray.
struct Client {
    bus: gio::DBusConnection,
    cancel: gio::Cancellable,
    shortcut: Mutex<Shortcut>,
    subscription: Mutex<Option<gio::SignalSubscriptionId>>,
}

impl Client {
    // Callbacks share one thread; the lock only satisfies GLib's Send bounds.
    // Never hold it across a D-Bus call.
    fn shortcut(&self) -> MutexGuard<'_, Shortcut> {
        self.shortcut.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn subscribe(&self, next: Option<gio::SignalSubscriptionId>) {
        let previous = std::mem::replace(
            &mut *self
                .subscription
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
            next,
        );
        if let Some(previous) = previous {
            self.bus.signal_unsubscribe(previous);
        }
    }

    fn appeared(self: &Arc<Self>, owner: &str) {
        if self.cancel.is_cancelled() {
            return;
        }
        let Some(sender) = self.bus.unique_name() else {
            return;
        };
        let request = self.shortcut().appeared(owner, &sender);
        let Some(attempt) = request.as_ref().map(|request| request.attempt) else {
            self.subscribe(None);
            return self.settle(None);
        };
        let client = self.clone();
        self.subscribe(Some(self.bus.signal_subscribe(
            Some(owner),
            None,
            None,
            None,
            None,
            gio::DBusSignalFlags::NONE,
            move |_, sender, path, interface, member, args| {
                if client.cancel.is_cancelled() {
                    return;
                }
                let request = client
                    .shortcut()
                    .signal(sender, path, interface, member, args);
                client.settle(request);
            },
        )));
        self.settle(request);
        // Weak: an unfired timer must not keep the connection alive after teardown.
        let client = Arc::downgrade(self);
        let expire = move || {
            if let Some(client) = client.upgrade()
                && !client.cancel.is_cancelled()
            {
                client.shortcut().expired(attempt);
                client.settle(None);
            }
            glib::ControlFlow::Break
        };
        // glib::timeout_add would use the default context, which GTK may own.
        glib::timeout_source_new(TIMEOUT, None, glib::Priority::DEFAULT, expire)
            .attach(Some(&glib::MainContext::ref_thread_default()));
    }

    fn vanished(self: &Arc<Self>) {
        if self.cancel.is_cancelled() {
            return;
        }
        self.shortcut().vanished();
        self.subscribe(None);
        self.settle(None);
    }

    /// Reports a failure the last event caused and sends the request it needs.
    fn settle(self: &Arc<Self>, request: Option<Request>) {
        let (failure, abandoned) = {
            let mut shortcut = self.shortcut();
            (shortcut.take_failure(), shortcut.abandoned())
        };
        // Losing the bus fails every pending call; that is reported on its own.
        if let Some(failure) = failure
            && !self.bus.is_closed()
        {
            let _ = writeln!(
                io::stderr(),
                "gentle-shell-gpui: Dot's global shortcut is off: {}",
                failure.message()
            );
            if let Some((owner, session)) = abandoned {
                // A slow portal could still prompt for, or grab, a shortcut nobody uses.
                self.bus.call(
                    Some(&owner),
                    &session,
                    SESSION,
                    "Close",
                    None,
                    None,
                    gio::DBusCallFlags::NONE,
                    TIMEOUT.as_millis() as i32,
                    Some(&self.cancel),
                    |_| {},
                );
            }
        }
        let Some(request) = request else {
            return;
        };
        let client = self.clone();
        let (attempt, handle) = (request.attempt, request.handle);
        self.bus.call(
            Some(&request.owner),
            ROOT,
            SHORTCUTS,
            request.method,
            Some(&request.args),
            None,
            gio::DBusCallFlags::NONE,
            TIMEOUT.as_millis() as i32,
            Some(&self.cancel),
            move |reply| {
                if client.cancel.is_cancelled() {
                    return;
                }
                client.shortcut().replied(attempt, &handle, reply);
                client.settle(None);
            },
        );
    }
}

/// Returns at once: the portal is started, found and asked in the background.
pub(super) fn install(
    bus: &gio::DBusConnection,
    events: Arc<Events>,
    cancel: &gio::Cancellable,
    label: String,
) -> impl FnOnce() + use<> {
    let client = Arc::new(Client {
        bus: bus.clone(),
        cancel: cancel.clone(),
        shortcut: Mutex::new(Shortcut::new(events, label)),
        subscription: Mutex::new(None),
    });
    let watcher = client.clone();
    let watch = owner::watch(bus, DESKTOP, true, cancel, move |owner| match owner {
        Some(owner) => watcher.appeared(owner),
        None => watcher.vanished(),
    });
    move || {
        client.bus.signal_unsubscribe(watch);
        client.subscribe(None);
    }
}
