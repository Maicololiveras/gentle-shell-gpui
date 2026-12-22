//! AppKit uses global points (not backing pixels), with y increasing upwards.
//! Store the compact top-left relative to the top of the primary display.
use crate::shared::themes;
use gentle_core::dot_layout::WorkArea;
use gpui_kit::{App, Context, Task, Window};
use objc2::{MainThreadOnly, rc::Retained};
use objc2_app_kit::{NSEvent, NSScreen, NSView, NSWindow};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{cell::Cell, rc::Rc, time::Duration};

const KEY: &str = "gentleDotPosition";
const INSET: i32 = 12;
type Point = (i32, i32);

#[derive(Default, Clone)]
pub(crate) struct Anchor(Rc<Cell<Option<Point>>>);

impl Anchor {
    pub(crate) fn load() -> Self {
        let saved = themes::store_path()
            .and_then(|path| themes::read_key(&path, KEY))
            .and_then(|value| serde_json::from_value::<Point>(value).ok());
        Self(Rc::new(Cell::new(saved)))
    }

    fn remember(&self, target: Point) {
        if self.0.replace(Some(target)) != Some(target)
            && let Some(path) = themes::store_path()
        {
            let _ = themes::write_key(&path, KEY, serde_json::json!(target));
        }
    }

    fn apply(&self, window: &NSWindow, expanded: bool, previous: Option<bool>) {
        let screens = NSScreen::screens(window.mtm()).to_vec();
        let Some(primary) = screens.first() else {
            return;
        };
        let top = primary.frame().size.height;
        let displays: Vec<_> = screens
            .iter()
            .map(|screen| work_area(screen.visibleFrame(), top))
            .collect();
        let frame = window.frame();
        let current = top_left(frame, top);
        let size = dimensions(expanded);
        let target = if expanded && previous == Some(true) {
            // Refit a moved panel on its own screen, not the rose's screen.
            let work = window
                .screen()
                .map_or(displays[0], |screen| work_area(screen.visibleFrame(), top));
            work.fit(current, size, INSET)
        } else {
            // Expansion may beat the pending drag settlement. Never save a panel origin.
            let origin = if previous == Some(false) {
                Some(current)
            } else {
                self.0.get()
            };
            let (target, bubble) = place(&displays, origin, expanded);
            self.remember(bubble);
            target
        };
        let target = native_frame(target, size, top);
        if target != frame {
            window.setFrame_display(target, true);
        }
    }
}

fn dimensions(expanded: bool) -> Point {
    let size = if expanded {
        super::super::expanded_size()
    } else {
        super::super::compact()
    };
    (f32::from(size.width) as i32, f32::from(size.height) as i32)
}

fn top_left(frame: NSRect, top: f64) -> Point {
    (
        frame.origin.x.round() as i32,
        (top - frame.origin.y - frame.size.height).round() as i32,
    )
}

fn native_frame((x, y): Point, (width, height): Point, top: f64) -> NSRect {
    NSRect::new(
        NSPoint::new(x.into(), top - f64::from(y) - f64::from(height)),
        NSSize::new(width.into(), height.into()),
    )
}

fn work_area(frame: NSRect, top: f64) -> WorkArea {
    let (left, y) = top_left(frame, top);
    WorkArea {
        left,
        top: y,
        right: (frame.origin.x + frame.size.width).round() as i32,
        bottom: (top - frame.origin.y).round() as i32,
    }
}

fn place(displays: &[WorkArea], origin: Option<Point>, expanded: bool) -> (Point, Point) {
    let diameter = dimensions(false).0;
    // A saved display may have disappeared. Use the closest visible frame.
    let work = origin
        .and_then(|(x, y)| {
            let half = diameter / 2;
            let (x, y) = (x.saturating_add(half), y.saturating_add(half));
            displays.iter().min_by_key(|area| {
                let dx = x.abs_diff(x.clamp(area.left, area.right));
                let dy = y.abs_diff(y.clamp(area.top, area.bottom));
                u64::from(dx).pow(2) + u64::from(dy).pow(2)
            })
        })
        .unwrap_or(&displays[0]);
    let bubble = work.dock(origin, diameter, INSET);
    let target = if expanded {
        work.fit(bubble, dimensions(true), INSET)
    } else {
        bubble
    };
    (target, bubble)
}

fn native(window: &Window) -> Option<Retained<NSWindow>> {
    let RawWindowHandle::AppKit(h) = HasWindowHandle::window_handle(window).ok()?.as_raw() else {
        return None;
    };
    // SAFETY: GPUI owns this view for the duration of the UI-thread borrow.
    unsafe { &*h.ns_view.cast::<NSView>().as_ptr() }.window()
}

pub(crate) fn shape(
    window: &Window,
    expanded: bool,
    _radius: Option<i32>,
    anchor: Anchor,
    previous: Option<bool>,
    cx: &App,
) {
    window
        .spawn(cx, async move |cx| {
            if let Ok(Some(handle)) = cx.update(|window, _| native(window)) {
                handle.setHasShadow(expanded);
                handle.setLevel(3);
                // A scale or theme change mid-drag must not snap the rose early.
                if expanded || previous != Some(false) {
                    anchor.apply(&handle, expanded, previous);
                }
            }
        })
        .detach();
}

pub(crate) fn settle(window: &Window, cx: &Context<super::super::Dot>) -> Task<()> {
    let weak = cx.weak_entity();
    window.spawn(cx, async move |cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            if NSEvent::pressedMouseButtons() & 1 == 0 {
                break;
            }
        }
        let Ok(Some((handle, anchor))) = cx.update(|window, cx: &mut App| {
            let dot = weak.upgrade()?;
            let view = dot.read(cx);
            if view.expanded {
                return None;
            }
            Some((native(window)?, view.anchor.clone()))
        }) else {
            return;
        };
        anchor.apply(&handle, false, Some(false));
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upper_left_display_excludes_menu_and_dock_and_restores_rose_after_expansion() {
        let visible = NSRect::new(NSPoint::new(-1200., 940.), NSSize::new(1200., 736.));
        let work = work_area(visible, 900.);
        let bubble = work.dock(None, 66, 12);
        assert_eq!(bubble, (-78, -441));
        let frame = native_frame(bubble, (66, 66), 900.);
        assert_eq!(frame.origin, NSPoint::new(-78., 1275.));
        assert_eq!(top_left(frame, 900.), bubble);
        let primary = work_area(
            NSRect::new(NSPoint::new(0., 0.), NSSize::new(1440., 876.)),
            900.,
        );
        let displays = [primary, work];
        let (panel, saved) = place(&displays, Some((-110, -441)), true);
        assert_eq!(panel, (-372, -492));
        assert_eq!(saved, bubble);
        assert_eq!(place(&displays, Some(saved), false).0, bubble);
        assert_eq!(place(&[primary], Some(saved), false).0, (12, 36));
    }
}
