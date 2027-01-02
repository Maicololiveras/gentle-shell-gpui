//! Gentle Dot geometry in physical desktop pixels, including negative monitors.
#[derive(Clone, Copy)]
pub struct WorkArea {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl WorkArea {
    /// The margin yields before the window does on very small displays.
    pub fn fit(self, (x, y): (i32, i32), size: (i32, i32), inset: i32) -> (i32, i32) {
        let axis = |p: i32, start: i32, end: i32, length: i32| {
            let last = (end - length).max(start);
            let margin = inset.min((last - start) / 2);
            p.clamp(start + margin, last - margin)
        };
        (
            axis(x, self.left, self.right, size.0),
            axis(y, self.top, self.bottom, size.1),
        )
    }

    /// Snap even when dropped in the middle. Compare signed gaps before clamping
    /// so an off-screen drop favors the edge it crossed.
    pub fn dock(self, origin: Option<(i32, i32)>, diameter: i32, inset: i32) -> (i32, i32) {
        let right = self.right - diameter;
        let bottom = self.bottom - diameter;
        let (x, y) = origin.unwrap_or((right, self.top.midpoint(bottom)));
        let gaps = [
            i64::from(x) - i64::from(self.left),
            i64::from(right) - i64::from(x),
            i64::from(y) - i64::from(self.top),
            i64::from(bottom) - i64::from(y),
        ];
        let point = match gaps.iter().min() {
            Some(d) if *d == gaps[0] => (self.left, y),
            Some(d) if *d == gaps[1] => (right, y),
            Some(d) if *d == gaps[2] => (x, self.top),
            _ => (x, bottom),
        };
        self.fit(point, (diameter, diameter), inset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SCREEN: WorkArea = WorkArea {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1040,
    };

    #[test]
    fn first_open_and_drops_keep_the_free_axis() {
        assert_eq!(SCREEN.dock(None, 66, 12), (1842, 487));
        for (drop, expected) in [
            ((80, 320), (12, 320)),
            ((1700, 520), (1842, 520)),
            ((680, 200), (680, 12)),
            ((730, 900), (730, 962)),
            ((200, 200), (12, 200)),
            ((-200, 1600), (12, 962)),
        ] {
            assert_eq!(SCREEN.dock(Some(drop), 66, 12), expected);
        }
    }

    #[test]
    fn scaled_left_monitor_keeps_panel_inside_and_restores_the_rose() {
        let screen = WorkArea {
            left: -1920,
            top: -100,
            right: 0,
            bottom: 940,
        };
        let orb = screen.dock(Some((-100, 800)), 99, 18);
        assert_eq!(orb, (-117, 800));
        assert_eq!(screen.fit(orb, (540, 660), 18), (-558, 262));
        assert_eq!(screen.dock(Some(orb), 99, 18), orb);
    }
}
