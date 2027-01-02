//! A private session-bus connection owns both registrations. The browser's GTK
//! pump need not be running, and closing Dot must not close GTK's shared bus.
mod owner;
mod portal;
#[cfg(test)]
mod tests;
mod tray;

use super::super::NativeToggle;
use async_channel::{Receiver, Sender};
use gpui_kit::{App, Task};
use gtk::{gio, gio::prelude::CancellableExt, glib};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

// The bus error can name addresses and paths, so it stays out of the log.
const NO_BUS: &str = "gentle-shell-gpui: Dot's tray icon and global shortcut are off: \
                      the desktop session bus is not available";

pub(crate) struct Surface {
    events: Arc<Events>,
    cancel: gio::Cancellable,
    stop: Sender<()>,
    _refresh: Task<()>,
}

impl Surface {
    pub(crate) fn new(
        label: &str,
        cx: &mut App,
    ) -> std::io::Result<(Self, Receiver<NativeToggle>)> {
        let (toggle, rx) = async_channel::bounded(1);
        let (refresh, changes) = async_channel::bounded(1);
        let (stop, done) = async_channel::bounded(1);
        let events = Arc::new(Events::new(toggle, refresh));
        let cancel = gio::Cancellable::new();
        let worker = events.clone();
        let shutdown = cancel.clone();
        let label = label.to_owned();
        std::thread::Builder::new()
            .name("dot-desktop".into())
            .spawn(move || {
                let context = glib::MainContext::new();
                let result = context
                    .with_thread_default(|| run(&context, worker, shutdown.clone(), done, label));
                if !matches!(result, Ok(Ok(()))) && !shutdown.is_cancelled() {
                    eprintln!("{NO_BUS}");
                }
            })?;
        let refresh = cx.spawn(async move |cx| {
            while changes.recv().await.is_ok() {
                cx.update(|cx| cx.refresh_windows());
            }
        });
        Ok((
            Self {
                events,
                cancel,
                stop,
                _refresh: refresh,
            },
            rx,
        ))
    }

    pub(crate) fn accepts(&self, event: NativeToggle) -> bool {
        self.events.accepts(event)
    }

    pub(crate) fn tray_registered(&self) -> bool {
        self.events.tray.load(Ordering::Acquire)
    }

    pub(crate) fn hotkey_registered(&self) -> bool {
        self.events.hotkey.load(Ordering::Acquire)
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        self.events.shutdown();
        self.cancel.cancel();
        self.stop.close();
    }
}

struct Events {
    toggle: Sender<NativeToggle>,
    refresh: Sender<()>,
    tray: AtomicBool,
    hotkey: AtomicBool,
    watcher: AtomicUsize,
    approval: AtomicUsize,
}

impl Events {
    fn new(toggle: Sender<NativeToggle>, refresh: Sender<()>) -> Self {
        Self {
            toggle,
            refresh,
            tray: AtomicBool::new(false),
            hotkey: AtomicBool::new(false),
            watcher: AtomicUsize::new(0),
            approval: AtomicUsize::new(0),
        }
    }

    fn accepts(&self, event: NativeToggle) -> bool {
        let (active, generation, queued) = match event {
            NativeToggle::Tray(n) => (&self.tray, &self.watcher, n),
            NativeToggle::Portal(n) => (&self.hotkey, &self.approval, n),
        };
        active.load(Ordering::Acquire)
            && generation.load(Ordering::Acquire) == queued
            && !self.toggle.is_closed()
    }

    fn shutdown(&self) {
        self.toggle.close();
        // Also invalidates a registration reply still on its way.
        self.watcher_changed();
        self.shortcut(false);
    }

    fn shortcut(&self, available: bool) {
        if !available {
            self.approval.fetch_add(1, Ordering::AcqRel);
        }
        self.status(&self.hotkey, available);
    }

    fn status(&self, capability: &AtomicBool, available: bool) {
        if capability.swap(available, Ordering::AcqRel) != available {
            let _ = self.refresh.try_send(());
        }
    }
}

fn run(
    context: &glib::MainContext,
    events: Arc<Events>,
    cancel: gio::Cancellable,
    done: Receiver<()>,
    label: String,
) -> Result<(), glib::Error> {
    let address = gio::dbus_address_get_for_bus_sync(gio::BusType::Session, Some(&cancel))?;
    let flags = gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
        | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION;
    let bus = gio::DBusConnection::for_address_sync(&address, flags, None, Some(&cancel))?;
    bus.set_exit_on_close(false);
    let closed = done.clone();
    let disconnected = events.clone();
    let teardown = cancel.clone();
    bus.connect_closed(move |_, _, _| {
        if !teardown.is_cancelled() {
            eprintln!("{NO_BUS}");
        }
        disconnected.shutdown();
        teardown.cancel();
        closed.close();
    });
    let tray = tray::install(&bus, events.clone(), &cancel, label.clone());
    let portal = portal::install(&bus, events.clone(), &cancel, label);
    if !bus.is_closed() {
        let _ = context.block_on(done.recv());
    }
    cancel.cancel();
    if let Some(uninstall) = tray {
        uninstall();
    }
    portal();
    // Losing our unique bus name also closes pending portal requests and the
    // session, even if cancellation raced the CreateSession reply.
    let _ = bus.close_sync(None::<&gio::Cancellable>);
    while context.pending() {
        context.iteration(false);
    }
    events.shutdown();
    Ok(())
}
