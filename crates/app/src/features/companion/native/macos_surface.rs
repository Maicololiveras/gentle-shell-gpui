//! AppKit and Carbon both deliver on the application thread. Neither callback
//! touches GPUI, the workspace, or any session data.
use async_channel::Sender;
use std::cell::{Cell, RefCell};

#[cfg(target_os = "macos")]
pub(crate) use platform::Surface;

const NOT_HANDLED: i32 = -9874; // eventNotHandledErr

#[repr(C, packed(2))]
#[derive(Clone, Copy, PartialEq, Eq)]
struct HotKeyId {
    signature: u32,
    id: u32,
}

impl HotKeyId {
    fn next() -> Self {
        thread_local! { static NEXT: Cell<u32> = const { Cell::new(1) }; }
        let id = NEXT.get();
        NEXT.set(id.wrapping_add(1));
        Self {
            signature: u32::from_be_bytes(*b"GDot"),
            id,
        }
    }
}

// One enabled Dot per app. Carbon never holds a Rust pointer: even if removal
// fails, an old event cannot address freed state or a newly opened Dot.
thread_local! {
    static ACTIVE: RefCell<Option<(HotKeyId, Sender<()>)>> = const { RefCell::new(None) };
}

fn activate(id: HotKeyId, status: i32, tx: &Sender<()>) -> bool {
    if status != 0 {
        return false;
    }
    ACTIVE.replace(Some((id, tx.clone())));
    true
}

fn deactivate(id: HotKeyId) {
    let _ = ACTIVE.try_with(|slot| {
        let mut active = slot.borrow_mut();
        if matches!(&*active, Some((current, _)) if *current == id) {
            *active = None;
        }
    });
}

fn toggle(tx: &Sender<()>) {
    let _ = tx.try_send(());
}

fn dispatch(id: HotKeyId) -> i32 {
    let Ok(Some(tx)) = ACTIVE.try_with(|slot| {
        let active = slot.try_borrow().ok()?;
        let (current, tx) = active.as_ref()?;
        (*current == id).then(|| tx.clone())
    }) else {
        return NOT_HANDLED;
    };
    toggle(&tx);
    0
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
    use objc2_app_kit::{NSStatusBar, NSStatusBarButton, NSStatusItem, NSVariableStatusItemLength};
    use objc2_foundation::{MainThreadMarker, NSObject, NSString};
    use std::ffi::{c_ulong, c_void};
    use std::ptr::null_mut;

    define_class!(
        // SAFETY: NSObject has no subclassing requirements. AppKit invokes the
        // action on the main thread with the sending control as its argument.
        #[unsafe(super = NSObject)]
        #[thread_kind = MainThreadOnly]
        #[ivars = Sender<()>]
        struct GentleDotStatusTarget;

        impl GentleDotStatusTarget {
            #[unsafe(method(toggleDot:))]
            fn toggle_dot(&self, _sender: &AnyObject) {
                toggle(self.ivars());
            }
        }
    );

    struct Tray {
        item: Retained<NSStatusItem>,
        button: Retained<NSStatusBarButton>,
        // NSControl's target is weak.
        _target: Retained<GentleDotStatusTarget>,
    }

    impl Tray {
        fn new(mtm: MainThreadMarker, label: &str, tx: &Sender<()>) -> Option<Self> {
            let bar = NSStatusBar::systemStatusBar();
            let item = bar.statusItemWithLength(NSVariableStatusItemLength);
            let Some(button) = item.button(mtm) else {
                bar.removeStatusItem(&item);
                return None;
            };
            button.setTitle(&NSString::from_str(label));
            let target = GentleDotStatusTarget::alloc(mtm).set_ivars(tx.clone());
            // SAFETY: NSObject init on fresh allocation; the retained target
            // implements this exact selector and outlives the button binding.
            let target: Retained<GentleDotStatusTarget> = unsafe { msg_send![super(target), init] };
            unsafe {
                button.setTarget(Some(&target));
                button.setAction(Some(sel!(toggleDot:)));
            }
            Some(Self {
                item,
                button,
                _target: target,
            })
        }
    }

    impl Drop for Tray {
        fn drop(&mut self) {
            // SAFETY: disarm before releasing the target or removing the item.
            unsafe {
                self.button.setAction(None);
                self.button.setTarget(None);
            }
            NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
        }
    }

    pub(crate) struct Surface {
        tray: Option<Tray>,
        hotkey: Option<HotKey>,
    }

    impl Surface {
        pub(crate) fn new(label: &str) -> Result<(Self, async_channel::Receiver<()>), ()> {
            let mtm = MainThreadMarker::new().ok_or(())?;
            let (tx, rx) = async_channel::bounded(1);
            let tray = Tray::new(mtm, label, &tx);
            let hotkey = HotKey::register(&tx);
            Ok((Self { tray, hotkey }, rx))
        }

        pub(crate) fn hotkey_registered(&self) -> bool {
            self.hotkey.is_some()
        }

        pub(crate) fn tray_registered(&self) -> bool {
            self.tray.is_some()
        }
    }

    type Handle = *mut c_void;

    #[repr(C, packed(2))]
    struct EventTypeSpec {
        class: u32,
        kind: u32,
    }

    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        fn GetApplicationEventTarget() -> Handle;
        fn InstallEventHandler(
            target: Handle,
            callback: unsafe extern "C" fn(Handle, Handle, Handle) -> i32,
            count: c_ulong,
            events: *const EventTypeSpec,
            data: Handle,
            handler: *mut Handle,
        ) -> i32;
        fn RemoveEventHandler(handler: Handle) -> i32;
        fn RegisterEventHotKey(
            key: u32,
            modifiers: u32,
            id: HotKeyId,
            target: Handle,
            options: u32,
            hotkey: *mut Handle,
        ) -> i32;
        fn UnregisterEventHotKey(hotkey: Handle) -> i32;
        fn GetEventParameter(
            event: Handle,
            name: u32,
            desired: u32,
            actual: *mut u32,
            size: c_ulong,
            written: *mut c_ulong,
            data: Handle,
        ) -> i32;
    }

    unsafe extern "C" fn pressed(_: Handle, event: Handle, _: Handle) -> i32 {
        let mut id = HotKeyId {
            signature: 0,
            id: 0,
        };
        let size = size_of::<HotKeyId>() as c_ulong;
        let mut written = 0;
        // SAFETY: Carbon supplies a live event for this call. Request only its
        // direct object as typeEventHotKeyID, never keyboard input.
        let status = unsafe {
            GetEventParameter(
                event,
                u32::from_be_bytes(*b"----"),
                u32::from_be_bytes(*b"hkid"),
                null_mut(),
                size,
                &mut written,
                (&raw mut id).cast(),
            )
        };
        if status != 0 || written != size {
            return NOT_HANDLED;
        }
        dispatch(id)
    }

    struct HotKey {
        id: HotKeyId,
        handler: Handle,
        key: Handle,
    }

    impl HotKey {
        fn register(tx: &Sender<()>) -> Option<Self> {
            let event = EventTypeSpec {
                class: u32::from_be_bytes(*b"keyb"),
                kind: 5, // kEventHotKeyPressed
            };
            let id = HotKeyId::next();
            let mut handler = null_mut();
            let mut key = null_mut();
            // SAFETY: main application thread, one copied event specification,
            // static callback and no borrowed user data. Never take over a chord.
            unsafe {
                let target = GetApplicationEventTarget();
                if target.is_null()
                    || InstallEventHandler(target, pressed, 1, &event, null_mut(), &mut handler)
                        != 0
                {
                    return None;
                }
                // kVK_Space, controlKey | optionKey (Ctrl+Alt+Space).
                let status =
                    RegisterEventHotKey(49, (1 << 12) | (1 << 11), id, target, 0, &mut key);
                if !activate(id, status, tx) {
                    RemoveEventHandler(handler);
                    return None;
                }
            }
            Some(Self { id, handler, key })
        }
    }

    impl Drop for HotKey {
        fn drop(&mut self) {
            deactivate(self.id);
            // SAFETY: only successful registrations reach this guard. Revoke
            // dispatch first, then release both handles on their owning thread.
            unsafe {
                UnregisterEventHotKey(self.key);
                RemoveEventHandler(self.handler);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_current_dot_hotkey_can_enqueue_a_toggle() {
        let (tx, rx) = async_channel::bounded(1);
        let id = HotKeyId::next();
        let other = HotKeyId { signature: 0, ..id };
        assert!(activate(id, 0, &tx));
        assert_eq!(dispatch(other), NOT_HANDLED);
        assert_eq!(dispatch(HotKeyId::next()), NOT_HANDLED);
        assert!(rx.is_empty());
        assert_eq!(dispatch(id), 0);
        assert_eq!(dispatch(id), 0);
        assert_eq!(rx.try_recv(), Ok(()));
        assert!(rx.is_empty());
        deactivate(id);
        assert_eq!(dispatch(id), NOT_HANDLED);
        assert!(rx.is_empty());
    }

    #[test]
    fn collision_leaves_tray_usable_and_reopening_rejects_old_events() {
        let (tx, rx) = async_channel::bounded(1);
        let old = HotKeyId::next();
        assert!(!activate(old, -9878, &tx));
        assert_eq!(dispatch(old), NOT_HANDLED);
        assert!(rx.is_empty());
        toggle(&tx);
        assert_eq!(rx.try_recv(), Ok(()));

        let current = HotKeyId::next();
        assert!(activate(current, 0, &tx));
        deactivate(old);
        assert_eq!(dispatch(old), NOT_HANDLED);
        assert!(rx.is_empty());
        assert_eq!(dispatch(current), 0);
        assert_eq!(rx.try_recv(), Ok(()));
        deactivate(current);
    }
}
