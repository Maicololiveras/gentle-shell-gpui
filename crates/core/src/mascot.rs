//! A face of the user's own for the coordinator, in place of the app's rose:
//! pixel art that opens in frames, the last one the one at rest. It is
//! `mascot.json` in the app's data folder (crates/app/mascot/GUIDE.md).

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::theme::parse_hex;

/// The most text a file may have, pixels in a side, and frames.
pub const MAX_BYTES: u64 = 64 * 1024;
const MAX_SIDE: usize = 32;
const MAX_FRAMES: usize = 24;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mascot {
    pub columns: usize,
    pub rows: usize,
    /// At least one. The pixels of each: column, row and `0xRRGGBB`.
    pub frames: Vec<Vec<(usize, usize, u32)>>,
}

#[derive(Deserialize)]
struct Written {
    colors: BTreeMap<char, String>,
    frames: Vec<Vec<String>>,
}

impl Mascot {
    /// The one in `text`, or what to fix in it.
    pub fn parse(text: &str) -> Result<Self, String> {
        let written: Written = serde_json::from_str(text).map_err(|error| error.to_string())?;
        let mut colors = BTreeMap::new();
        for (letter, color) in &written.colors {
            let read = parse_hex(color);
            let read = read.ok_or(format!("color {letter:?}: {color:?} is not #rrggbb"))?;
            colors.insert(*letter, read);
        }
        let first = written.frames.first().ok_or("there are no frames")?;
        let (rows, columns) = (first.len(), first.first().map_or(0, |r| r.chars().count()));
        if written.frames.len() > MAX_FRAMES {
            return Err(format!("more than {MAX_FRAMES} frames"));
        }
        if !(1..=MAX_SIDE).contains(&rows) || !(1..=MAX_SIDE).contains(&columns) {
            return Err(format!("a frame has 1 to {MAX_SIDE} rows and columns"));
        }
        let mut frames = Vec::new();
        for (n, frame) in written.frames.iter().enumerate() {
            if frame.len() != rows || frame.iter().any(|row| row.chars().count() != columns) {
                return Err(format!(
                    "frame {}: not {columns} columns by {rows} rows, as the first",
                    n + 1
                ));
            }
            let mut pixels = Vec::new();
            for (y, row) in frame.iter().enumerate() {
                for (x, letter) in row.chars().enumerate().filter(|(_, letter)| *letter != '.') {
                    let color = colors.get(&letter);
                    let color = color.ok_or(format!("frame {}: no color {letter:?}", n + 1))?;
                    pixels.push((x, y, *color));
                }
            }
            frames.push(pixels);
        }
        Ok(Self {
            columns,
            rows,
            frames,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the guide shows works.
    #[test]
    fn the_guides_example_is_well_made() {
        let guide = include_str!("../../app/mascot/GUIDE.md");
        let example = guide.split("```json").nth(1).unwrap();
        Mascot::parse(example.split("```").next().unwrap()).unwrap();
    }

    #[test]
    fn a_mascot_is_read_or_says_what_to_fix() {
        let parse = |colors: &str, frames: &str| {
            Mascot::parse(&format!(r#"{{"colors": {colors}, "frames": {frames}}}"#))
        };
        let read = parse(r##"{"a": "#ff0080"}"##, r#"[["..", "a."], [".a", "aa"]]"#).unwrap();
        assert_eq!((read.columns, read.rows), (2, 2));
        assert_eq!(read.frames[0], [(0, 1, 0xff0080)]);
        assert_eq!(read.frames[1].len(), 3);
        let wide = format!("[[{:?}]]", "a".repeat(33));
        for (colors, frames, says) in [
            (r#"{"a": "pink"}"#, r#"[["a"]]"#, "not #rrggbb"),
            (r##"{"a": "#ff0080"}"##, "[]", "no frames"),
            (
                r##"{"a": "#ff0080"}"##,
                r#"[["b"]]"#,
                "frame 1: no color 'b'",
            ),
            (
                r##"{"a": "#ff0080"}"##,
                r#"[["a"], ["aa"]]"#,
                "frame 2: not 1",
            ),
            (r##"{"a": "#ff0080"}"##, &wide, "1 to 32"),
        ] {
            let error = parse(colors, frames).unwrap_err();
            assert!(error.contains(says), "{error}");
        }
    }
}
