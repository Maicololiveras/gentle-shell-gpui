//! Keep the compact rose's physical origin separate from the larger activity panel.
use super::position::{Point, Position};
use gentle_core::dot_layout::WorkArea;
use gpui_kit::{App, Context, Task, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{rc::Rc, time::Duration};
use windows::Win32::{
    Foundation::{HWND, POINT, RECT, WPARAM},
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint},
    UI::{
        Input::KeyboardAndMouse::{GetAsyncKeyState, ReleaseCapture, VK_LBUTTON, VK_RBUTTON},
        WindowsAndMessaging::*,
    },
};

#[derive(Default, Clone)]
pub(crate) struct Anchor(Rc<Position>);

impl Anchor {
    pub(crate) fn load() -> Self {
        Self(Rc::new(Position::load()))
    }

    pub(super) fn place(
        &self,
        hwnd: HWND,
        size: Point,
        scale: f32,
        expanded: bool,
        previous_expanded: Option<bool>,
    ) -> Option<Point> {
        let mut rect = RECT::default();
        // SAFETY: the caller resolved the live Dot HWND on this UI thread.
        unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
        self.place_in(rect, size, scale, expanded, previous_expanded, work_area)
    }

    fn place_in(
        &self,
        rect: RECT,
        size: Point,
        scale: f32,
        expanded: bool,
        previous_expanded: Option<bool>,
        work_area: impl FnOnce(POINT) -> Option<WorkArea>,
    ) -> Option<Point> {
        let origin = match (expanded, previous_expanded) {
            // Refit an open panel around its current origin and select the
            // monitor by its actual center, not the compact bubble's center.
            (true, Some(true)) => None,
            // Settling a compact drag records the actual drop position.
            (false, Some(false)) => Some((rect.left, rect.top)),
            _ => self.0.get(),
        };
        let diameter = (66. * scale).round() as i32;
        let inset = (12. * scale).round() as i32;
        let collapsing = !expanded && previous_expanded == Some(true);
        let center = match origin {
            Some((x, y)) if collapsing => POINT { x, y },
            Some((x, y)) => POINT {
                x: x.saturating_add(diameter / 2),
                y: y.saturating_add(diameter / 2),
            },
            None => POINT {
                x: rect.left.midpoint(rect.right),
                y: rect.top.midpoint(rect.bottom),
            },
        };
        let work = work_area(center)?;
        if expanded {
            return Some(work.fit(origin.unwrap_or((rect.left, rect.top)), size, inset));
        }
        // The panel still reports its source DPI. Restore the saved physical
        // origin before the destination DPI resize; only refit a displaced anchor.
        if collapsing
            && let Some((x, y)) = origin
            && (work.left..work.right).contains(&x)
            && (work.top..work.bottom).contains(&y)
        {
            return Some((x, y));
        }
        let target = work.dock(origin, diameter, inset);
        self.0.remember(target);
        (target != (rect.left, rect.top)).then_some(target)
    }
}

fn work_area(center: POINT) -> Option<WorkArea> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the OS selects a monitor, including after a display disconnect.
    unsafe {
        GetMonitorInfoW(
            MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST),
            &mut info,
        )
    }
    .ok()
    .ok()?;
    let RECT {
        left,
        top,
        right,
        bottom,
    } = info.rcWork;
    Some(WorkArea {
        left,
        top,
        right,
        bottom,
    })
}

pub(in crate::features::companion) fn reveal_chat(window: &Window) {
    let Some(handle) = hwnd(window) else {
        return;
    };
    // SAFETY: the handle belongs to this live GPUI window on its UI thread.
    unsafe {
        if IsIconic(handle).as_bool() {
            let _ = ShowWindow(handle, SW_RESTORE);
        } else if !IsWindowVisible(handle).as_bool() {
            let _ = ShowWindow(handle, SW_SHOW);
        }
    }
}

fn hwnd(window: &Window) -> Option<HWND> {
    let RawWindowHandle::Win32(h) = HasWindowHandle::window_handle(window).ok()?.as_raw() else {
        return None;
    };
    Some(HWND(h.hwnd.get() as *mut _))
}

/// Keep GPUI's mouse capture until button-up, even on a frameless popup.
pub(crate) fn drag(window: &Window, dx: f32, dy: f32, cx: &App) {
    let Some(handle) = hwnd(window) else {
        return;
    };
    let mut rect = RECT::default();
    // SAFETY: this event belongs to the live Dot window on the UI thread.
    if unsafe { GetWindowRect(handle, &mut rect) }.is_err() {
        return;
    }
    let scale = window.scale_factor();
    let x = rect.left + (dx * scale).round() as i32;
    let y = rect.top + (dy * scale).round() as i32;
    if (x, y) == (rect.left, rect.top) {
        return;
    }
    // SetWindowPos sends synchronous bounds notifications. Leave the input borrow first.
    window
        .spawn(cx, async move |cx| {
            if let Ok(Some(handle)) = cx.update(|window, _| hwnd(window)) {
                // SAFETY: the window was resolved again without an intervening await.
                unsafe {
                    let _ = SetWindowPos(
                        handle,
                        None,
                        x,
                        y,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
                    );
                }
            }
        })
        .detach();
}

pub(crate) fn start_move(window: &Window) {
    if let Some(hwnd) = hwnd(window) {
        // SAFETY: defer the native move loop until GPUI has released the event borrow.
        unsafe {
            let _ = ReleaseCapture();
            let _ = PostMessageW(
                Some(hwnd),
                WM_SYSCOMMAND,
                WPARAM((SC_MOVE | HTCAPTION) as usize),
                Default::default(),
            );
        }
    }
}

fn primary_released(swapped: bool, key_state: impl FnOnce(i32) -> i16) -> bool {
    // GetAsyncKeyState reports physical buttons, unlike GPUI's logical events.
    let primary = if swapped { VK_RBUTTON } else { VK_LBUTTON };
    key_state(primary.0.into()) >= 0
}

pub(crate) fn settle(window: &Window, cx: &Context<super::super::Dot>) -> Task<()> {
    let weak = cx.weak_entity();
    window.spawn(cx, async move |cx| {
        // New bounds cancel this task. A pause while dragging isn't a drop.
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
            if primary_released(swapped, |key| unsafe { GetAsyncKeyState(key) }) {
                break;
            }
        }
        let Ok(Some((hwnd, scale, anchor))) = cx.update(|window, cx: &mut App| {
            let dot = weak.upgrade()?;
            let view = dot.read(cx);
            if view.expanded {
                return None;
            }
            Some((hwnd(window)?, window.scale_factor(), view.anchor.clone()))
        }) else {
            return;
        };
        if let Some((x, y)) = anchor.place(hwnd, (0, 0), scale, false, Some(false)) {
            // SAFETY: no await since resolving the window; don't focus or resize it.
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    x,
                    y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
                );
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_primary_drag_cannot_settle_until_release() {
        for (swapped, primary) in [(false, VK_LBUTTON), (true, VK_RBUTTON)] {
            let held = |key| {
                if key == i32::from(primary.0) {
                    i16::MIN
                } else {
                    0
                }
            };
            assert!(!primary_released(swapped, held), "swapped={swapped}");
            assert!(primary_released(swapped, |_| 1));
        }
    }

    fn monitor(point: POINT) -> Option<WorkArea> {
        let left = if point.x < 1920 { 0 } else { 1920 };
        Some(WorkArea {
            left,
            top: 0,
            right: left + 1920,
            bottom: 1200,
        })
    }

    #[test]
    fn collapse_before_destination_dpi_preserves_saved_bubble() {
        let bubble = (1842, 1120);
        let anchor = Anchor(Rc::new(Position::new(Some(bubble))));
        let panel = RECT {
            left: 3282,
            top: 522,
            right: 3822,
            bottom: 1182,
        };
        // Collapse runs at the panel's scale before Windows reports the
        // destination monitor's DPI. This is not a user drag.
        let (left, top) = anchor
            .place_in(panel, (99, 99), 1.5, false, Some(true), monitor)
            .unwrap();
        let saved_after_collapse = anchor.0.get();
        // The compact DPI update resizes without moving, then bounds settle.
        let compact = RECT {
            left,
            top,
            right: left + 66,
            bottom: top + 66,
        };
        let restored = anchor
            .place_in(compact, (66, 66), 1., false, Some(false), monitor)
            .unwrap_or((left, top));
        assert_eq!((saved_after_collapse, restored), (Some(bubble), bubble));
    }

    #[test]
    fn expanded_dpi_change_fits_current_monitor_and_preserves_bubble() {
        let bubble = (1842, 300);
        let anchor = Anchor(Rc::new(Position::new(Some(bubble))));
        let compact = RECT {
            left: bubble.0,
            top: bubble.1,
            right: bubble.0 + 66,
            bottom: bubble.1 + 66,
        };
        assert_eq!(
            anchor.place_in(compact, (360, 440), 1., true, Some(false), monitor),
            Some((1548, 300))
        );

        // Drag the open 100% panel onto the second display, where 150%
        // requires a larger window and an 18 px inset on both axes.
        let moved = RECT {
            left: 3400,
            top: 600,
            right: 3760,
            bottom: 1040,
        };
        let fitted = anchor.place_in(moved, (540, 660), 1.5, true, Some(true), monitor);
        let (left, top) = fitted.unwrap();
        let panel = RECT {
            left,
            top,
            right: left + 540,
            bottom: top + 660,
        };
        // Collapse back to the bubble on its original 100% display.
        let restored = anchor.place_in(panel, (66, 66), 1., false, Some(true), monitor);
        assert_eq!(restored, Some(bubble));
        assert_eq!(fitted, Some((3282, 522)));
    }
}
