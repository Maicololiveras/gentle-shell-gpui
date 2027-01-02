use super::{Arc, Events, NativeToggle, Ordering, gio, glib, owner};
use glib::ToVariant;

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const ITEM: &str = "/StatusNotifierItem";
const XML: &str = r#"<node><interface name="org.kde.StatusNotifierItem">
    <property name="Category" type="s" access="read"/>
    <property name="Id" type="s" access="read"/>
    <property name="Title" type="s" access="read"/>
    <property name="Status" type="s" access="read"/>
    <property name="WindowId" type="u" access="read"/>
    <property name="IconName" type="s" access="read"/>
    <property name="ItemIsMenu" type="b" access="read"/>
    <method name="Activate"><arg type="i"/><arg type="i"/></method>
</interface></node>"#;

impl Events {
    // Owner notifications and registration replies run on the same context.
    pub(super) fn watcher_changed(&self) -> usize {
        self.status(&self.tray, false);
        self.watcher.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub(super) fn registered(&self, generation: usize, success: bool) {
        if self.watcher.load(Ordering::Relaxed) == generation {
            self.status(&self.tray, success);
        }
    }

    pub(super) fn activate(&self) {
        if self.tray.load(Ordering::Acquire) {
            let generation = self.watcher.load(Ordering::Acquire);
            let _ = self.toggle.try_send(NativeToggle::Tray(generation));
        }
    }
}

pub(super) fn install(
    bus: &gio::DBusConnection,
    events: Arc<Events>,
    cancel: &gio::Cancellable,
    label: String,
) -> Option<impl FnOnce()> {
    let interface = gio::DBusNodeInfo::for_xml(XML)
        .ok()?
        .lookup_interface("org.kde.StatusNotifierItem")?;
    let clicks = events.clone();
    let item = bus
        .register_object(
            ITEM,
            &interface,
            move |_, _, _, _, method, _, invocation| {
                if method == "Activate" {
                    clicks.activate();
                }
                invocation.return_value(None);
            },
            move |_, _, _, _, property| match property {
                "Category" => "ApplicationStatus".to_variant(),
                "Id" => "gentle-dot".to_variant(),
                "Title" => label.to_variant(),
                "Status" => "Active".to_variant(),
                "WindowId" => 0u32.to_variant(),
                "IconName" => "utilities-terminal".to_variant(),
                "ItemIsMenu" => false.to_variant(),
                _ => unreachable!(),
            },
            |_, _, _, _, _, _| false,
        )
        .ok()?;
    let (watcher, shutdown) = (bus.clone(), cancel.clone());
    let watch = owner::watch(bus, WATCHER, false, cancel, move |owner| {
        let generation = events.watcher_changed();
        let Some(owner) = owner else {
            return;
        };
        let events = events.clone();
        // The watcher may fetch properties before replying. Keep serving them.
        watcher.call(
            Some(owner),
            "/StatusNotifierWatcher",
            WATCHER,
            "RegisterStatusNotifierItem",
            Some(&(ITEM,).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            -1,
            Some(&shutdown),
            move |reply| events.registered(generation, reply.is_ok_and(|v| v.is::<()>())),
        );
    });
    let bus = bus.clone();
    Some(move || {
        bus.signal_unsubscribe(watch);
        let _ = bus.unregister_object(item);
    })
}
