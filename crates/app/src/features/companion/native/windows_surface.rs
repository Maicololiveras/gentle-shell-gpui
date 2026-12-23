//! One hidden window per enabled Dot. GPUI's existing Windows loop dispatches
//! its messages; never subclass an app window or re-enter GPUI from a callback.
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::OnceLock;

use async_channel::{Receiver, Sender};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_SPACE,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFY_ICON_MESSAGE,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, IDI_APPLICATION, LoadIconW, RegisterClassW,
    RegisterWindowMessageW, WM_APP, WM_CLOSE, WM_HOTKEY, WM_LBUTTONUP, WM_NCDESTROY, WNDCLASSW,
    WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{PCWSTR, Result, w};

const CLASS: PCWSTR = w!("GentleShellDotSurface");
const TRAY_MESSAGE: u32 = WM_APP + 1;
const ICON_ID: u32 = 1;
const HOTKEY_ID: i32 = 1;
// WM_HOTKEY reports the virtual key and modifier keys, not MOD_NOREPEAT.
// Check the payload for unrelated messages; it is not authentication.
const CHORD: isize = ((VK_SPACE.0 as isize) << 16) | (MOD_CONTROL.0 | MOD_ALT.0) as isize;

thread_local! {
    static WINDOWS: RefCell<HashMap<*mut std::ffi::c_void, Weak<Binding>>> = RefCell::default();
}

struct Binding {
    toggle: Sender<()>,
    alive: Cell<bool>,
    hotkey: bool,
    tray: Cell<bool>,
    icon: NOTIFYICONDATAW,
    taskbar_created: u32,
}

impl Binding {
    fn add_icon(&self) {
        // SAFETY: the shell copies this initialized structure synchronously.
        self.restore_icon(|action| unsafe { Shell_NotifyIconW(action, &self.icon).as_bool() });
    }

    fn restore_icon(&self, mut notify: impl FnMut(NOTIFY_ICON_MESSAGE) -> bool) {
        // A repeated TaskbarCreated can arrive with the original icon still present.
        self.tray
            .set(notify(NIM_ADD) || (self.alive.get() && notify(NIM_MODIFY)));
    }

    fn dispatch(&self, message: u32, id: usize, event: isize) {
        if !self.alive.get() || (self.toggle.is_closed() && message != WM_NCDESTROY) {
            return;
        }
        if message == WM_NCDESTROY {
            self.alive.set(false);
            self.toggle.close();
        } else if self.taskbar_created != 0 && message == self.taskbar_created {
            // Explorer discarded its icons. Retry only on the shell's broadcast.
            self.add_icon();
        } else if (self.hotkey
            && message == WM_HOTKEY
            && id == HOTKEY_ID as usize
            && event == CHORD)
            || (self.tray.get()
                && message == TRAY_MESSAGE
                && id == ICON_ID as usize
                && event == WM_LBUTTONUP as isize)
        {
            // Coalesce repeats while GPUI is busy; never block the message loop.
            let _ = self.toggle.try_send(());
        }
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // Only the guard destroys the window. In particular, a broadcast WM_CLOSE
    // must not leave a stale HWND which could later identify another window.
    if message == WM_CLOSE {
        return LRESULT(0);
    }
    // Release the map borrow before any Win32 call that could re-enter us.
    if let Ok(Some(binding)) = WINDOWS.try_with(|map| {
        if message == WM_NCDESTROY {
            map.borrow_mut().remove(&hwnd.0)?.upgrade()
        } else {
            map.borrow().get(&hwnd.0)?.upgrade()
        }
    }) {
        binding.dispatch(message, wparam.0, lparam.0);
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

fn tooltip(text: &str) -> [u16; 128] {
    let mut tip = [0; 128];
    let mut used = 0;
    for ch in text.chars() {
        if ch == '\0' || used + ch.len_utf16() >= tip.len() {
            break;
        }
        used += ch.encode_utf16(&mut tip[used..]).len();
    }
    tip
}

/// Keep on the UI thread only while Dot is enabled. Drop to disable both inputs.
pub(crate) struct Surface(Rc<Binding>);

impl Surface {
    /// Ctrl+Alt+Space and a tray click both request a toggle. A shortcut
    /// collision leaves the tray usable, including in a second app instance.
    pub(crate) fn new(label: &str) -> Result<(Self, Receiver<()>)> {
        static REGISTERED: OnceLock<Result<()>> = OnceLock::new();
        // SAFETY: process-local class with static name and procedure. The HWND
        // belongs to this thread, and LoadIconW returns shared (borrowed) icons.
        unsafe {
            let module = GetModuleHandleW(None)?;
            REGISTERED
                .get_or_init(|| {
                    let atom = RegisterClassW(&WNDCLASSW {
                        lpfnWndProc: Some(window_proc),
                        hInstance: module.into(),
                        lpszClassName: CLASS,
                        ..Default::default()
                    });
                    if atom == 0 {
                        Err(windows::core::Error::from_thread())
                    } else {
                        Ok(())
                    }
                })
                .clone()?;
            // build.rs embeds the application's icon as resource 1.
            let icon = LoadIconW(Some(module.into()), PCWSTR(std::ptr::without_provenance(1)))
                .or_else(|_| LoadIconW(None, IDI_APPLICATION))?;
            // Hidden top-level windows, unlike HWND_MESSAGE, receive TaskbarCreated.
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                CLASS,
                w!(""),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(module.into()),
                None,
            )?;
            let (toggle, receiver) = async_channel::bounded(1);
            let binding = Rc::new(Binding {
                toggle,
                alive: Cell::new(true),
                hotkey: RegisterHotKey(
                    Some(hwnd),
                    HOTKEY_ID,
                    MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                    VK_SPACE.0.into(),
                )
                .is_ok(),
                tray: Cell::new(false),
                icon: NOTIFYICONDATAW {
                    cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: hwnd,
                    uID: ICON_ID,
                    uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
                    uCallbackMessage: TRAY_MESSAGE,
                    hIcon: icon,
                    szTip: tooltip(label),
                    ..Default::default()
                },
                taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
            });
            WINDOWS.with(|map| map.borrow_mut().insert(hwnd.0, Rc::downgrade(&binding)));
            binding.add_icon();
            Ok((Self(binding), receiver))
        }
    }

    pub(crate) fn hotkey_registered(&self) -> bool {
        self.0.alive.get() && self.0.hotkey
    }

    pub(crate) fn tray_registered(&self) -> bool {
        self.0.alive.get() && self.0.tray.get()
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // WM_NCDESTROY may have run during shutdown. Never touch a reused HWND.
        if !self.0.alive.get() {
            return;
        }
        let hwnd = self.0.icon.hWnd;
        self.0.toggle.close();
        // SAFETY: Rc keeps cleanup on the creating thread. Only unregister
        // resources this instance acquired, before destroying its private HWND.
        unsafe {
            if self.hotkey_registered() {
                let _ = UnregisterHotKey(Some(hwnd), HOTKEY_ID);
            }
            if self.tray_registered() {
                let _ = Shell_NotifyIconW(NIM_DELETE, &self.0.icon);
            }
            // Leave the map entry until WM_NCDESTROY so a nested shutdown
            // during NIM_DELETE can invalidate the HWND before we use it.
            if self.0.alive.get() {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs(hotkey: bool) -> (Binding, Receiver<()>) {
        let (toggle, receiver) = async_channel::bounded(1);
        let binding = Binding {
            toggle,
            alive: Cell::new(true),
            hotkey,
            tray: Cell::new(true),
            icon: Default::default(),
            taskbar_created: 0,
        };
        (binding, receiver)
    }

    #[test]
    fn collision_does_not_disable_tray_or_route_to_another_instance() {
        let (first, a) = inputs(true);
        let (second, b) = inputs(false);
        second.dispatch(WM_HOTKEY, HOTKEY_ID as usize, 0x0020_0003);
        first.dispatch(WM_HOTKEY, HOTKEY_ID as usize, 0x0020_0003);
        assert_eq!(a.try_recv(), Ok(()));
        assert!(b.is_empty());
        second.dispatch(TRAY_MESSAGE, ICON_ID as usize, WM_LBUTTONUP as isize);
        assert_eq!(b.try_recv(), Ok(()));
        assert!(a.is_empty());
    }

    #[test]
    fn unrelated_messages_are_ignored_and_busy_ui_gets_one_pending_toggle() {
        let (binding, rx) = inputs(true);
        binding.dispatch(WM_HOTKEY, 99, CHORD);
        binding.dispatch(WM_HOTKEY, HOTKEY_ID as usize, 0x0020_0002);
        binding.dispatch(WM_HOTKEY, HOTKEY_ID as usize, 0x0044_0003);
        binding.dispatch(TRAY_MESSAGE, 99, WM_LBUTTONUP as isize);
        binding.dispatch(TRAY_MESSAGE, ICON_ID as usize, 0);
        binding.dispatch(0, 0, 0);
        assert!(rx.is_empty());
        for _ in 0..10 {
            binding.dispatch(WM_HOTKEY, HOTKEY_ID as usize, CHORD);
        }
        assert_eq!(rx.try_recv(), Ok(()));
        assert!(rx.is_empty());
    }

    #[test]
    fn repeated_taskbar_broadcast_keeps_existing_icon_clickable() {
        let (binding, rx) = inputs(false);
        let mut calls = vec![];
        binding.restore_icon(|action| {
            calls.push(action);
            action == NIM_MODIFY
        });
        assert_eq!(calls, [NIM_ADD, NIM_MODIFY]);
        binding.dispatch(TRAY_MESSAGE, ICON_ID as usize, WM_LBUTTONUP as isize);
        assert_eq!(rx.try_recv(), Ok(()));
        binding.restore_icon(|_| false);
        binding.dispatch(TRAY_MESSAGE, ICON_ID as usize, WM_LBUTTONUP as isize);
        assert!(rx.is_empty());
    }

    #[test]
    fn destroyed_window_closes_listener_and_rejects_late_events() {
        let (binding, rx) = inputs(true);
        binding.dispatch(WM_NCDESTROY, 0, 0);
        binding.dispatch(WM_HOTKEY, HOTKEY_ID as usize, CHORD);
        binding.dispatch(TRAY_MESSAGE, ICON_ID as usize, WM_LBUTTONUP as isize);
        assert!(rx.is_closed() && rx.is_empty());
    }

    #[test]
    fn localized_tooltip_keeps_terminator_and_whole_surrogate_pairs() {
        let exact = format!("{}🌹", "a".repeat(125));
        let tip = tooltip(&exact);
        assert_eq!(String::from_utf16(&tip[..127]).unwrap(), exact);
        assert_eq!(tip[127], 0);
        assert_eq!(&tooltip(&format!("{}🌹", "a".repeat(126)))[126..], &[0, 0]);
    }
}
