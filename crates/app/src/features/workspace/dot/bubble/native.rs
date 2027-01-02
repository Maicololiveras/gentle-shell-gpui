//! Frame, place and drag the bubble in physical pixels. Moving a window calls
//! back into GPUI, so each change runs once the current update is over.
use super::{SIDE, save};
use crate::shared::themes;
use gpui_kit::{App, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde_json::json;
use windows::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Gdi::{
        CreateEllipticRgn, DeleteObject, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO,
        MonitorFromPoint, SetWindowRgn,
    },
    UI::WindowsAndMessaging::{
        GWL_STYLE, GetWindowLongW, GetWindowRect, HWND_TOPMOST, SET_WINDOW_POS_FLAGS,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowLongW, SetWindowPos,
        WS_CAPTION, WS_POPUP, WS_THICKFRAME,
    },
};

const POSITION: &str = "gentleDotBubblePosition";
const MARGIN: f32 = 12.;

/// Make the window exactly the round bubble. The first time, also put it
/// where it was left, or by the right edge.
pub(super) fn shape(window: &Window, first: bool, cx: &App) {
    later(window, cx, move |hwnd, scale| {
        let side = (SIDE * scale).round() as i32;
        let now = rect(hwnd)?;
        let saved = (themes::store_path().filter(|_| first))
            .and_then(|path| themes::read_key(&path, POSITION))
            .and_then(|point| serde_json::from_value::<(i32, i32)>(point).ok());
        let at = saved.unwrap_or((now.left, now.top));
        let work = work_area(at, side)?;
        let at = match saved {
            None if first => (work.right, work.top.midpoint(work.bottom - side)),
            _ => at,
        };
        let (x, y) = fit(work, at, side, scale);
        // SAFETY: the caller just resolved this live window on its UI thread.
        // Only a successful `SetWindowRgn` takes the region.
        unsafe {
            let style = GetWindowLongW(hwnd, GWL_STYLE);
            let frame = (WS_CAPTION | WS_THICKFRAME).0 as i32;
            SetWindowLongW(hwnd, GWL_STYLE, (style & !frame) | WS_POPUP.0 as i32);
            let flags = SWP_NOACTIVATE | SWP_FRAMECHANGED;
            SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, side, side, flags).ok()?;
            let round = CreateEllipticRgn(0, 0, side + 1, side + 1);
            if !round.is_invalid() && SetWindowRgn(hwnd, Some(round), true) == 0 {
                let _ = DeleteObject(round.into());
            }
        }
        Some(())
    });
}

/// Follow the pointer, which moved this far from where it pressed the window.
pub(super) fn drag(window: &Window, dx: f32, dy: f32, cx: &App) {
    // Measured before the move is queued: two queued moves must not add up.
    let Some(from) = handle(window).and_then(rect) else {
        return;
    };
    later(window, cx, move |hwnd, scale| {
        let x = from.left + (dx * scale).round() as i32;
        let y = from.top + (dy * scale).round() as i32;
        move_to(hwnd, x, y, SWP_NOSIZE)
    });
}

/// After a drag: back inside the screen it was left on, and remember where.
pub(super) fn settle(window: &Window, cx: &App) {
    later(window, cx, |hwnd, scale| {
        let now = rect(hwnd)?;
        let side = now.right - now.left;
        let at = (now.left, now.top);
        let (x, y) = fit(work_area(at, side)?, at, side, scale);
        move_to(hwnd, x, y, SWP_NOSIZE)?;
        save(POSITION, json!((x, y)));
        Some(())
    });
}

fn later(window: &Window, cx: &App, act: impl FnOnce(HWND, f32) -> Option<()> + 'static) {
    window
        .spawn(cx, async move |cx| {
            let found = cx.update(|window, _| Some((handle(window)?, window.scale_factor())));
            if let Ok(Some((hwnd, scale))) = found {
                act(hwnd, scale);
            }
        })
        .detach();
}

/// None in tests, whose windows have no native one.
fn handle(window: &Window) -> Option<HWND> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(raw) => Some(HWND(raw.hwnd.get() as *mut _)),
        _ => None,
    }
}

fn rect(hwnd: HWND) -> Option<RECT> {
    let mut rect = RECT::default();
    // SAFETY: a live window of this thread, and a local to fill in.
    unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
    Some(rect)
}

fn move_to(hwnd: HWND, x: i32, y: i32, flags: SET_WINDOW_POS_FLAGS) -> Option<()> {
    let flags = flags | SWP_NOACTIVATE | SWP_NOZORDER;
    // SAFETY: a live window of this thread; neither focused nor raised.
    unsafe { SetWindowPos(hwnd, None, x, y, 0, 0, flags) }.ok()
}

/// The usable part of the nearest screen, also after one was disconnected.
fn work_area((x, y): (i32, i32), side: i32) -> Option<RECT> {
    let center = POINT {
        x: x.saturating_add(side / 2),
        y: y.saturating_add(side / 2),
    };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the system picks the monitor; `info` has its size set.
    let found = unsafe {
        GetMonitorInfoW(
            MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST),
            &mut info,
        )
    };
    found.as_bool().then_some(info.rcWork)
}

fn fit(work: RECT, (x, y): (i32, i32), side: i32, scale: f32) -> (i32, i32) {
    let margin = (MARGIN * scale).round() as i32;
    let axis = |at: i32, start: i32, end: i32| {
        let first = start + margin;
        at.clamp(first, (end - side - margin).max(first))
    };
    (
        axis(x, work.left, work.right),
        axis(y, work.top, work.bottom),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bubble_stays_inside_its_screen() {
        // A screen to the left of the main one, at 150 %.
        let work = RECT {
            left: -1920,
            top: -100,
            right: 0,
            bottom: 940,
        };
        assert_eq!(fit(work, (-900, 300), 99, 1.5), (-900, 300));
        assert_eq!(fit(work, (i32::MAX, 300), 99, 1.5), (-117, 300));
        assert_eq!(fit(work, (-5000, 5000), 99, 1.5), (-1902, 823));
        // Too small for the margins: the top left corner wins, without a panic.
        let tiny = RECT {
            left: 0,
            top: 0,
            right: 50,
            bottom: 50,
        };
        assert_eq!(fit(tiny, (40, 40), 66, 1.), (12, 12));
    }
}
