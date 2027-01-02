//! The compact rose's settled origin, shared by every platform's docking.
use crate::shared::themes;
use std::{cell::Cell, io};

const KEY: &str = "gentleDotPosition";
pub(super) type Point = (i32, i32);

#[derive(Default)]
pub(super) struct Position {
    point: Cell<Option<Point>>,
    unsaved: Cell<bool>,
}

impl Position {
    pub(super) fn new(point: Option<Point>) -> Self {
        Self {
            point: Cell::new(point),
            unsaved: Cell::new(false),
        }
    }

    pub(super) fn load() -> Self {
        let saved = themes::store_path()
            .and_then(|path| themes::read_key(&path, KEY))
            .and_then(|value| serde_json::from_value::<Point>(value).ok());
        Self::new(saved)
    }

    pub(super) fn get(&self) -> Option<Point> {
        self.point.get()
    }

    pub(super) fn remember(&self, point: Point) {
        let failed = self.record(point, |point| match themes::store_path() {
            Some(path) => themes::write_key(&path, KEY, serde_json::json!(point)),
            None => Ok(()),
        });
        if let Some(err) = failed {
            eprintln!("gentle-shell-gpui: could not save Gentle Dot's position: {err}");
        }
    }

    /// Keep the point even when the write fails, and write it again on the next
    /// settle. Returns the error to report: the first since the last save.
    fn record(
        &self,
        point: Point,
        write: impl FnOnce(Point) -> io::Result<()>,
    ) -> Option<io::Error> {
        if self.point.replace(Some(point)) == Some(point) && !self.unsaved.get() {
            return None;
        }
        let failed = write(point).err();
        let reported = self.unsaved.replace(failed.is_some());
        failed.filter(|_| !reported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_save_keeps_the_point_retries_and_reports_once() {
        let position = Position::default();
        let denied = |_| Err(io::ErrorKind::PermissionDenied.into());
        assert!(position.record((12, 300), denied).is_some());
        assert_eq!(position.get(), Some((12, 300)));
        assert!(position.record((12, 300), denied).is_none());

        // The same point is written again until a save succeeds, then left alone.
        let mut saved = vec![];
        for _ in 0..2 {
            let failed = position.record((12, 300), |point| {
                saved.push(point);
                Ok(())
            });
            assert!(failed.is_none());
        }
        assert_eq!(saved, [(12, 300)]);
        // A later failure is a new one.
        assert!(position.record((40, 12), denied).is_some());
        // Moving on while a save is pending writes only the newest point.
        let failed = position.record((70, 5), |point| {
            saved.push(point);
            Ok(())
        });
        assert!(failed.is_none());
        assert_eq!(position.get(), Some((70, 5)));
        assert_eq!(saved, [(12, 300), (70, 5)]);
    }
}
