//! X11 and XWayland only. Native Wayland placement belongs to the compositor.
use super::position::{Point, Position};
use gentle_core::dot_layout::WorkArea;
use gpui_kit::{App, Context, Task, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::time::Duration;
use x11rb::{
    protocol::{randr, xproto::*},
    rust_connection::RustConnection,
};

#[derive(Default)]
pub(crate) struct Anchor(Position);

fn xid(window: &Window) -> Option<u32> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Xcb(h) => Some(h.window.get()),
        RawWindowHandle::Xlib(h) => Some(h.window as u32),
        _ => None,
    }
}

impl Anchor {
    pub(crate) fn load() -> Self {
        Self(Position::load())
    }

    pub(crate) fn place(&self, window: &Window, expanded: bool, previous: Option<bool>) {
        // A scale or shape change mid-drag must not snap the bubble.
        if !expanded && previous == Some(false) {
            return;
        }
        if let Some(id) = xid(window)
            && let Ok((conn, _)) = x11rb::connect(None)
        {
            let _ = self.apply(&conn, id, window.scale_factor(), expanded, previous);
        }
    }

    fn apply(
        &self,
        conn: &RustConnection,
        id: u32,
        scale: f32,
        expanded: bool,
        previous: Option<bool>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let geometry = conn.get_geometry(id)?.reply()?;
        let root = geometry.root;
        // GetGeometry is parent-relative under a reparenting window manager.
        let pos = conn.translate_coordinates(id, root, 0, 0)?.reply()?;
        let current = (i32::from(pos.dst_x), i32::from(pos.dst_y));
        let saved = self.0.get();
        // GPUI may already have requested the larger panel size on expansion.
        let origin = match (previous, expanded) {
            (Some(false), _) => Some(current),
            (Some(true), true) => None,
            _ => saved,
        };
        let center = match origin {
            Some((x, y)) => {
                let half = (33. * scale).round() as i32;
                (x.saturating_add(half), y.saturating_add(half))
            }
            None => (
                current.0 + i32::from(geometry.width) / 2,
                current.1 + i32::from(geometry.height) / 2,
            ),
        };
        let screen = conn.get_geometry(root)?.reply()?;
        let bounds = WorkArea {
            left: 0,
            top: 0,
            right: i32::from(screen.width),
            bottom: i32::from(screen.height),
        };
        let desktop = desktop_area(conn, root)
            .and_then(|area| intersect(area, bounds))
            .unwrap_or(bounds);
        let monitors = randr::get_monitors(conn, root, true)
            .ok()
            .and_then(|cookie| cookie.reply().ok());
        let areas = monitors.iter().flat_map(|reply| &reply.monitors).map(|m| {
            let left = i32::from(m.x);
            let top = i32::from(m.y);
            WorkArea {
                left,
                top,
                right: left + i32::from(m.width),
                bottom: top + i32::from(m.height),
            }
        });
        let work = monitor(areas, desktop, center);
        let (target, bubble) = placement(work, saved, current, scale, expanded, previous);
        if target != current {
            let request = ConfigureWindowAux::new().x(target.0).y(target.1);
            conn.configure_window(id, &request)?.check()?;
        }
        if let Some(point) = bubble {
            self.0.remember(point);
        }
        Ok(())
    }
}

fn placement(
    work: WorkArea,
    saved: Option<Point>,
    current: Point,
    scale: f32,
    expanded: bool,
    previous: Option<bool>,
) -> (Point, Option<Point>) {
    let inset = (12. * scale).round() as i32;
    let diameter = (66. * scale).round() as i32;
    // A click can beat the delayed settlement after a drop.
    let bubble = if !expanded || previous == Some(false) {
        let drop = if previous == Some(false) {
            Some(current)
        } else {
            saved
        };
        let target = work.dock(drop, diameter, inset);
        if !expanded {
            return (target, Some(target));
        }
        Some(target)
    } else {
        saved
    };
    let origin = if previous == Some(true) {
        current
    } else {
        bubble.unwrap_or(current)
    };
    let panel = super::super::expanded_size();
    let physical = |p| (f32::from(p) * scale).round() as i32;
    let size = (physical(panel.width), physical(panel.height));
    (work.fit(origin, size, inset), bubble)
}

fn desktop_area(conn: &RustConnection, root: u32) -> Option<WorkArea> {
    let property = |name: &[u8], offset, length| {
        let atom = conn.intern_atom(true, name).ok()?.reply().ok()?.atom;
        conn.get_property(false, root, atom, AtomEnum::CARDINAL, offset, length)
            .ok()?
            .reply()
            .ok()
    };
    let desktop = property(b"_NET_CURRENT_DESKTOP", 0, 1)?.value32()?.next()?;
    let reply = property(b"_NET_WORKAREA", desktop.checked_mul(4)?, 4)?;
    let mut values = reply.value32()?;
    let left = values.next()? as i32;
    let top = values.next()? as i32;
    Some(WorkArea {
        left,
        top,
        right: left.checked_add(i32::try_from(values.next()?).ok()?)?,
        bottom: top.checked_add(i32::try_from(values.next()?).ok()?)?,
    })
}

fn intersect(a: WorkArea, b: WorkArea) -> Option<WorkArea> {
    let area = WorkArea {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    };
    (area.left < area.right && area.top < area.bottom).then_some(area)
}

fn monitor(
    areas: impl IntoIterator<Item = WorkArea>,
    desktop: WorkArea,
    center: Point,
) -> WorkArea {
    areas
        .into_iter()
        .filter_map(|area| intersect(area, desktop))
        .min_by_key(|area| {
            let x = center.0.clamp(area.left, area.right - 1);
            let y = center.1.clamp(area.top, area.bottom - 1);
            i64::from(center.0.abs_diff(x)) + i64::from(center.1.abs_diff(y))
        })
        .unwrap_or(desktop)
}

fn released(mask: KeyButMask) -> bool {
    u16::from(mask) & u16::from(KeyButMask::BUTTON1) == 0
}

pub(crate) fn settle(window: &Window, cx: &Context<super::super::Dot>) -> Task<()> {
    let weak = cx.weak_entity();
    window.spawn(cx, async move |cx| {
        // New bounds replace this task. A motionless held drag isn't a drop.
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let result = cx.update(|window, cx: &mut App| {
                let dot = weak.upgrade()?;
                let view = dot.read(cx);
                if view.expanded {
                    return None;
                }
                let id = xid(window)?;
                let (conn, _) = x11rb::connect(None).ok()?;
                let pointer = conn.query_pointer(id).ok()?.reply().ok()?;
                if !released(pointer.mask) {
                    return Some(false);
                }
                let _ = view
                    .anchor
                    .apply(&conn, id, window.scale_factor(), false, Some(false));
                Some(true)
            });
            if !matches!(result, Ok(Some(false))) {
                break;
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: WorkArea = WorkArea {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };
    const RIGHT: WorkArea = WorkArea {
        left: 1920,
        right: 3840,
        ..LEFT
    };

    #[test]
    fn drop_uses_monitor_edge_and_respects_desktop_panel() {
        let desktop = WorkArea {
            top: 40,
            right: 3840,
            ..LEFT
        };
        let work = monitor([LEFT, RIGHT], desktop, (1950, 300));
        assert_eq!(work.dock(Some((1917, 267)), 66, 12), (1932, 267));
        assert_eq!(work.dock(Some((2500, 10)), 99, 18), (2500, 58));
    }

    #[test]
    fn panel_fits_without_replacing_the_compact_anchor() {
        let drop = (1700, 900);
        let (panel, saved) = placement(LEFT, None, drop, 1., true, Some(false));
        assert_eq!(saved, Some((1700, 1002)));
        assert_eq!(panel, (1548, 628));
        let (restored, _) = placement(LEFT, saved, (60, 100), 1., false, Some(true));
        assert_eq!(restored, (1700, 1002));
    }

    #[test]
    fn a_pause_with_primary_held_is_not_a_drop() {
        assert!(!released(KeyButMask::BUTTON1 | KeyButMask::SHIFT));
        assert!(released(KeyButMask::SHIFT));
    }
}
