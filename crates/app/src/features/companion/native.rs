//! Native frame and hit-test policy, applied only when the surface or scale changes.
use gpui_kit::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub(super) fn shape(window: &Window, expanded: bool) {
    let Ok(raw) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let diameter = (66.0 * window.scale_factor()).round() as i32;
    match raw.as_raw() {
        #[cfg(target_os = "linux")]
        RawWindowHandle::Xcb(h) => {
            let _ = x11(h.window.get(), diameter, expanded);
        }
        #[cfg(target_os = "linux")]
        RawWindowHandle::Xlib(h) => {
            let _ = x11(h.window as u32, diameter, expanded);
        }
        #[cfg(target_os = "windows")]
        RawWindowHandle::Win32(h) => {
            use windows::Win32::{
                Foundation::HWND,
                Graphics::Gdi::{CreateEllipticRgn, DeleteObject, SetWindowRgn},
                UI::WindowsAndMessaging::*,
            };
            let hwnd = HWND(h.hwnd.get() as *mut _);
            // SAFETY: borrowed GPUI HWND, called on its UI thread. Only the shape transfers ownership.
            unsafe {
                let style = GetWindowLongW(hwnd, GWL_STYLE);
                SetWindowLongW(
                    hwnd,
                    GWL_STYLE,
                    style & !((WS_CAPTION | WS_THICKFRAME).0 as i32),
                );
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
                if expanded {
                    SetWindowRgn(hwnd, None, true);
                } else {
                    let region = CreateEllipticRgn(0, 0, diameter, diameter);
                    if !region.is_invalid() && SetWindowRgn(hwnd, Some(region), true) == 0 {
                        let _ = DeleteObject(region.into());
                    }
                }
            }
        }
        #[cfg(target_os = "macos")]
        RawWindowHandle::AppKit(h) => {
            use objc2_app_kit::NSView;
            // SAFETY: the window owns this view for the duration of the borrow.
            let view = unsafe { &*h.ns_view.cast::<NSView>().as_ptr() };
            if let Some(w) = view.window() {
                w.setHasShadow(expanded);
                w.setLevel(3);
            }
            let _ = diameter;
        }
        _ => {}
    }
}

#[cfg(target_os = "linux")]
fn x11(id: u32, d: i32, expanded: bool) -> Result<(), Box<dyn std::error::Error>> {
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
    let r = d as f32 / 2.;
    let rows: Vec<_> = (0..d)
        .map(|y| {
            let half = (r * r - (y as f32 + 0.5 - r).powi(2)).sqrt();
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
