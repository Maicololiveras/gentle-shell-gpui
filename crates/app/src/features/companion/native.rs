//! Native frame and hit-test policy, applied only when the surface, scale or corner radius changes.
#[cfg(windows)]
pub(super) mod docking;
#[cfg(target_os = "linux")]
#[path = "native/linux_docking.rs"]
pub(super) mod docking;
#[cfg(target_os = "macos")]
#[path = "native/macos_docking.rs"]
pub(super) mod docking;
#[cfg(target_os = "linux")]
mod linux_surface;
#[cfg(any(target_os = "macos", test))]
mod macos_surface;
mod position;
#[cfg(windows)]
mod windows_surface;

#[cfg(target_os = "macos")]
pub(super) use docking::shape;
#[cfg(target_os = "linux")]
pub(super) use linux_surface::Surface;
#[cfg(target_os = "macos")]
pub(super) use macos_surface::Surface;
#[cfg(windows)]
pub(super) use windows_surface::Surface;

pub(super) fn start_move(window: &Window) {
    #[cfg(windows)]
    docking::start_move(window);
    #[cfg(not(windows))]
    window.start_window_move();
}

use gpui_kit::Window;
#[cfg(not(target_os = "macos"))]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[cfg(windows)]
pub(super) fn shape(
    window: &Window,
    expanded: bool,
    radius: Option<i32>,
    anchor: docking::Anchor,
    previous_expanded: Option<bool>,
    cx: &gpui_kit::App,
) {
    use windows::Win32::{
        Foundation::HWND,
        Graphics::Gdi::{CreateEllipticRgn, CreateRoundRectRgn, DeleteObject, SetWindowRgn},
        UI::WindowsAndMessaging::*,
    };

    // WM_SIZE synchronously updates GPUI's viewport. Run outside the render
    // borrow, otherwise the resize callback cannot update this same window.
    window
        .spawn(cx, async move |cx| {
            let Ok(Some((hwnd, scale))) = cx.update(|window, _| {
                #[cfg(test)]
                let raw = tests::handle(window).ok()?;
                #[cfg(not(test))]
                let raw = HasWindowHandle::window_handle(window).ok()?;
                let RawWindowHandle::Win32(h) = raw.as_raw() else {
                    return None;
                };
                Some((HWND(h.hwnd.get() as *mut _), window.scale_factor()))
            }) else {
                return;
            };
            let size = if expanded {
                super::expanded_size()
            } else {
                super::compact()
            };
            let width = (f32::from(size.width) * scale).round() as i32;
            let height = (f32::from(size.height) * scale).round() as i32;
            let was_compact = previous_expanded == Some(false);
            if was_compact && expanded {
                // A click may beat the pending settlement after a drag.
                anchor.place(hwnd, (width, height), scale, false, previous_expanded);
            }
            let position = if was_compact && !expanded {
                // A DPI change mid-drag must not jump back to the old monitor.
                None
            } else {
                anchor.place(hwnd, (width, height), scale, expanded, previous_expanded)
            };
            let (x, y) = position.unwrap_or_default();
            let mut flags = SWP_NOACTIVATE | SWP_FRAMECHANGED;
            if position.is_none() {
                flags |= SWP_NOMOVE;
            }
            // SAFETY: just resolved this live GPUI window on its UI thread,
            // with no intervening await. Only a successful SetWindowRgn takes ownership.
            unsafe {
                let style = GetWindowLongW(hwnd, GWL_STYLE);
                SetWindowLongW(
                    hwnd,
                    GWL_STYLE,
                    (style & !((WS_CAPTION | WS_THICKFRAME).0 as i32)) | WS_POPUP.0 as i32,
                );
                // GPUI's resize adds the frame offsets cached at creation.
                // This popup has no frame: its outer and client sizes coincide.
                let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, width, height, flags);
                if expanded {
                    SetWindowRgn(hwnd, None, true);
                } else {
                    let region = match radius {
                        Some(r) => CreateRoundRectRgn(0, 0, width + 1, height + 1, 2 * r, 2 * r),
                        None => CreateEllipticRgn(0, 0, width, height),
                    };
                    if !region.is_invalid() && SetWindowRgn(hwnd, Some(region), true) == 0 {
                        let _ = DeleteObject(region.into());
                    }
                }
            }
        })
        .detach();
}

#[cfg(target_os = "linux")]
pub(super) fn shape(window: &Window, expanded: bool, radius: Option<i32>) {
    let Ok(raw) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let diameter = (66.0 * window.scale_factor()).round() as i32;
    match raw.as_raw() {
        RawWindowHandle::Xcb(h) => {
            let _ = x11(h.window.get(), diameter, expanded, radius);
        }
        RawWindowHandle::Xlib(h) => {
            let _ = x11(h.window as u32, diameter, expanded, radius);
        }
        _ => {}
    }
}

#[cfg(target_os = "linux")]
fn x11(
    id: u32,
    d: i32,
    expanded: bool,
    radius: Option<i32>,
) -> Result<(), Box<dyn std::error::Error>> {
    use x11rb::{
        connection::Connection,
        protocol::{
            shape::{self, SK, SO},
            xproto::*,
        },
        wrapper::ConnectionExt as _,
    };
    let (conn, screen) = x11rb::connect(None)?;
    let atom = |name: &[u8]| -> Result<_, Box<dyn std::error::Error>> {
        Ok(conn.intern_atom(false, name)?.reply()?.atom)
    };
    let hints = atom(b"_MOTIF_WM_HINTS")?;
    conn.change_property32(PropMode::REPLACE, id, hints, hints, &[2, 0, 0, 0, 0])?;
    let state = atom(b"_NET_WM_STATE")?;
    let above = atom(b"_NET_WM_STATE_ABOVE")?;
    let root = conn.setup().roots[screen].root;
    conn.send_event(
        false,
        root,
        EventMask::SUBSTRUCTURE_NOTIFY | EventMask::SUBSTRUCTURE_REDIRECT,
        ClientMessageEvent::new(32, id, state, [1, above, 0, 1, 0]),
    )?;
    // X Shape also clips on non-compositing desktops. Exclude corners from pointer input.
    let r = radius.map_or(d as f32 / 2., |r| r as f32);
    let rows: Vec<_> = (0..d)
        .map(|y| {
            let inset = y.min(d - 1 - y) as f32 + 0.5;
            let half = (r * r - (r - inset).max(0.).powi(2)).sqrt();
            let x = (r - half).round() as i16;
            Rectangle {
                x,
                y: y as i16,
                width: (d - 2 * i32::from(x)) as u16,
                height: 1,
            }
        })
        .collect();
    for kind in [SK::BOUNDING, SK::INPUT] {
        if expanded {
            shape::mask(&conn, SO::SET, kind, id, 0, 0, x11rb::NONE)?.check()?;
        } else {
            shape::rectangles(
                &conn,
                SO::SET,
                kind,
                ClipOrdering::UNSORTED,
                id,
                0,
                0,
                &rows,
            )?
            .check()?;
        }
    }
    conn.flush()?;
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::features::companion::{
        Dot, Surfaces,
        avatar::{
            Appearance,
            style::{Bubble, Style},
        },
        install,
    };
    use raw_window_handle::{HandleError, Win32WindowHandle, WindowHandle};
    use std::{cell::Cell, num::NonZeroIsize};
    use windows::{
        Win32::{
            Foundation::HWND,
            Graphics::Gdi::{CreateRectRgn, DeleteObject, GetWindowRgn, PtInRegion},
            UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_EX_TOOLWINDOW, WS_POPUP},
        },
        core::w,
    };

    // GPUI's TestWindow has no HWND. Only this test's UI thread substitutes a
    // hidden popup; the real render invalidation and region code still run.
    thread_local! {
        static POPUP: Cell<Option<NonZeroIsize>> = const { Cell::new(None) };
    }

    pub(super) fn handle(window: &Window) -> Result<WindowHandle<'_>, HandleError> {
        let Some(hwnd) = POPUP.get() else {
            return HasWindowHandle::window_handle(window);
        };
        let raw = RawWindowHandle::Win32(Win32WindowHandle::new(hwnd));
        // SAFETY: the test owns this HWND for the draw and deferred native update.
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }

    struct Popup(HWND);

    impl Drop for Popup {
        fn drop(&mut self) {
            POPUP.set(None);
            // SAFETY: this thread created and exclusively owns the hidden window.
            unsafe { DestroyWindow(self.0).unwrap() };
        }
    }

    fn popup() -> Popup {
        // SAFETY: predefined system class, never shown or activated.
        let popup = Popup(unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                0,
                0,
                66,
                66,
                None,
                None,
                None,
                None,
            )
            .unwrap()
        });
        POPUP.set(NonZeroIsize::new(popup.0.0 as isize));
        popup
    }

    #[gpui::test]
    fn gentle_dot_native_panel_preserves_docked_bubble(cx: &mut gpui_kit::TestAppContext) {
        use windows::Win32::{
            Foundation::RECT,
            Graphics::Gdi::{
                GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
            },
            UI::WindowsAndMessaging::GetWindowRect,
        };

        cx.update(gpui_kit::init);
        let main = cx.add_window(|_, _| gpui_kit::Empty);
        cx.update(|cx| install(main.into(), None, cx));
        let popup = popup();
        let (_, cx) = cx.add_window_view(|_, _| Dot::default());
        cx.simulate_resize(super::super::compact());
        let scale = cx.update(|window, _| window.scale_factor());
        let mut draw = |panel| {
            cx.update(|window, cx| {
                cx.global_mut::<Surfaces>().panel = panel;
                window.refresh();
                let _ = window.draw(cx);
            });
            cx.run_until_parked();
            let mut rect = RECT::default();
            // SAFETY: the test owns this popup until all draws complete.
            unsafe { GetWindowRect(popup.0, &mut rect).unwrap() };
            rect
        };
        let bubble = draw(false);
        let mut monitor = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: live hidden popup and initialized monitor information.
        unsafe {
            GetMonitorInfoW(
                MonitorFromWindow(popup.0, MONITOR_DEFAULTTONEAREST),
                &mut monitor,
            )
        }
        .ok()
        .unwrap();
        assert_eq!(bubble.right - bubble.left, (66.0 * scale).round() as i32);
        let inset = (12.0 * scale).round() as i32;
        assert_eq!(bubble.right, monitor.rcWork.right - inset);
        let panel = draw(true);
        assert!(panel.left < bubble.left);
        assert_eq!(panel.right, bubble.right);
        assert_eq!(draw(false), bubble);
    }

    #[gpui::test]
    fn gentle_dot_native_region_follows_bubble_at_fixed_size(cx: &mut gpui_kit::TestAppContext) {
        cx.update(gpui_kit::init);
        let main = cx.add_window(|_, _| gpui_kit::Empty);
        cx.update(|cx| install(main.into(), None, cx));
        let popup = popup();
        let (_, cx) = cx.add_window_view(|_, _| Dot::default());
        cx.simulate_resize(super::super::compact());
        let mut style: Style =
            serde_json::from_str(include_str!("../../../../../docs/examples/dot-style.json"))
                .unwrap();
        for (bubble, private, included) in [
            (Bubble::Circle, false, false),
            (Bubble::Rounded, false, true),
            (Bubble::Rounded, true, false),
            (Bubble::Rounded, false, true),
            (Bubble::Circle, false, false),
        ] {
            style.bubble = bubble;
            cx.update(|window, cx| {
                let state = cx.global_mut::<Surfaces>();
                state.private = private;
                let avatar = state.avatar.get_or_insert_with(Appearance::default);
                avatar.style = Some(style);
                window.set_rem_size(gpui_kit::px(16.));
                window.refresh();
                let _ = window.draw(cx);
            });
            cx.run_until_parked();
            // SAFETY: GetWindowRgn copies the native region into our own GDI object.
            let (center, corner) = unsafe {
                let region = CreateRectRgn(0, 0, 0, 0);
                assert!(!region.is_invalid());
                let _ = GetWindowRgn(popup.0, region);
                let hits = (
                    PtInRegion(region, 33, 33).as_bool(),
                    PtInRegion(region, 8, 8).as_bool(),
                );
                let _ = DeleteObject(region.into());
                hits
            };
            assert!(center, "{bubble:?}: missing native region");
            assert_eq!(
                corner, included,
                "{bubble:?} hit at (8, 8), presentation={private}"
            );
        }
    }
}
