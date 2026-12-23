//! Follows who owns a bus name. gio 0.18's `bus_watch_name_on_connection` unwraps
//! the connection GIO passes as NULL when the bus is lost, aborting the process.
use super::{Arc, gio, glib, portal::decode};
use gio::prelude::CancellableExt;
use glib::ToVariant;
use std::sync::{Mutex, PoisonError};

const BUS: &str = "org.freedesktop.DBus";
const BUS_PATH: &str = "/org/freedesktop/DBus";

/// `None` until the bus first tells us; then the owner, if there is one.
#[derive(Default)]
pub(super) struct Owner(Option<Option<String>>);

impl Owner {
    /// NameOwnerChanged. Returns whether this is news.
    pub(super) fn changed(&mut self, owner: Option<&str>) -> bool {
        let next = Some(owner.map(str::to_owned));
        let news = self.0 != next;
        self.0 = next;
        news
    }

    /// The initial query. Any signal already seen is at least as recent.
    pub(super) fn found(&mut self, owner: Option<&str>) -> bool {
        self.0.is_none() && self.changed(owner)
    }
}

/// Calls `notify` with the first known owner of `name` and with every change;
/// a replacement arrives as the new owner alone. Losing the bus is not reported.
pub(super) fn watch(
    bus: &gio::DBusConnection,
    name: &'static str,
    start: bool,
    cancel: &gio::Cancellable,
    notify: impl Fn(Option<&str>) + Send + Sync + 'static,
) -> gio::SignalSubscriptionId {
    let owner = Arc::new(Mutex::new(Owner::default()));
    let notify = Arc::new(notify);
    let (known, report, stopped) = (owner.clone(), notify.clone(), cancel.clone());
    // Subscribed before asking, so no change can fall between the two.
    let subscription = bus.signal_subscribe(
        Some(BUS),
        Some(BUS),
        Some("NameOwnerChanged"),
        Some(BUS_PATH),
        Some(name),
        gio::DBusSignalFlags::NONE,
        move |_, _, _, _, _, args| {
            let Some((_, _, next)) = decode::<(String, String, String)>(args) else {
                return;
            };
            let next = Some(next.as_str()).filter(|next| !next.is_empty());
            let news = known
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .changed(next);
            if news && !stopped.is_cancelled() {
                report(next);
            }
        },
    );
    let stopped = cancel.clone();
    let find = move |bus: &gio::DBusConnection| {
        let cancel = stopped.clone();
        let args = (name,).to_variant();
        call(bus, "GetNameOwner", &args, &stopped, move |reply| {
            // An error means there is no owner.
            let found = reply.ok().and_then(|v| decode::<(String,)>(&v));
            let found = found.as_ref().map(|(owner,)| owner.as_str());
            let news = owner
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .found(found);
            if news && !cancel.is_cancelled() {
                notify(found);
            }
        });
    };
    if start {
        let next = bus.clone();
        let args = (name, 0u32).to_variant();
        // Failing to start it does not mean nobody owns the name.
        call(bus, "StartServiceByName", &args, cancel, move |_| {
            find(&next);
        });
    } else {
        find(bus);
    }
    subscription
}

fn call(
    bus: &gio::DBusConnection,
    method: &str,
    args: &glib::Variant,
    cancel: &gio::Cancellable,
    done: impl FnOnce(Result<glib::Variant, glib::Error>) + 'static,
) {
    bus.call(
        Some(BUS),
        BUS_PATH,
        BUS,
        method,
        Some(args),
        None,
        gio::DBusCallFlags::NONE,
        -1,
        Some(cancel),
        done,
    );
}
