//! Gentle's face: the app's pixel rose (`gentle_core::rose`), or the one the
//! user has in `<app data>/mascot/mascot.json` (`gentle_core::mascot`), read
//! again when it changes.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::LazyLock;
use std::time::Duration;

use gentle_core::mascot::{MAX_BYTES, Mascot};
use gentle_core::rose::{SMALL, small};
use gpui_kit::*;

use super::{rose, themes, ui};

const FILE: &str = "mascot.json";
/// Where what to fix in the user's is told, for the agent that made it.
const ERROR: &str = "error.txt";
/// How often the user's is looked at, as their themes are.
const POLL: Duration = Duration::from_secs(2);
/// How long it takes to open.
const OPENS: Duration = Duration::from_millis(900);
/// Seconds of a breath: it closes and opens again.
const BREATH: f32 = 3.2;
/// How open the rose is at the top of a breath: past it nothing seems to move.
const BREATHES_TO: f32 = 0.65;

/// The user's; none while the rose is.
struct Own(Option<Rc<Mascot>>);

impl Global for Own {}

pub fn directory() -> Option<PathBuf> {
    super::data_dir::app().map(|root| root.join("mascot"))
}

/// The user's in `dir`, when it is well made; what is wrong with it is left
/// beside it.
fn load(dir: &Path) -> Option<Mascot> {
    let (path, error) = (dir.join(FILE), dir.join(ERROR));
    let read = match std::fs::metadata(&path) {
        Err(_) => Ok(None),
        Ok(file) if file.len() > MAX_BYTES => Err(format!("more than {MAX_BYTES} bytes")),
        Ok(_) => std::fs::read_to_string(&path)
            .map_err(|error| error.to_string())
            .and_then(|text| Mascot::parse(&text).map(Some)),
    };
    match read {
        Ok(mascot) => {
            let _ = std::fs::remove_file(error);
            mascot
        }
        Err(why) => {
            let _ = std::fs::write(error, format!("{FILE}: {why}\n"));
            None
        }
    }
}

pub fn init(cx: &mut App) {
    let Some(dir) = directory() else {
        return;
    };
    cx.spawn(async move |cx| {
        let mut last = None;
        loop {
            let (at, before) = (dir.clone(), last.clone());
            let read = cx.background_executor().spawn(async move {
                let mut now = themes::dir_stamp(&at);
                now.retain(|(path, ..)| path.ends_with(FILE));
                (before.as_ref() != Some(&now)).then(|| (now, load(&at)))
            });
            if let Some((now, mascot)) = read.await {
                last = Some(now);
                cx.update(|cx| {
                    cx.set_global(Own(mascot.map(Rc::new)));
                    cx.refresh_windows();
                });
            }
            cx.background_executor().timer(POLL).await;
        }
    })
    .detach();
}

/// The mascot, in a square of `side` px at 100 %. It opens when it shows, and
/// breathes while it `works`: it closes and opens, over and over.
pub fn mascot(id: impl Into<ElementId>, side: f32, works: bool, cx: &App) -> AnyElement {
    let own = cx.try_global::<Own>().and_then(|own| own.0.clone());
    let square = move || div().flex_none().size(rems(side / 16.));
    if rose::still(cx) {
        return square().child(drawn(own, 1.)).into_any_element();
    }
    if works {
        let breath = (ui::live_phase(BREATH) * std::f32::consts::TAU).cos();
        let open = (breath + 1.) / 2.;
        let open = if own.is_some() {
            open
        } else {
            open * BREATHES_TO
        };
        return square()
            .child(drawn(own, open))
            .child(ui::frames_every(ui::SLOW_FRAME))
            .into_any_element();
    }
    square()
        .with_animation(id, Animation::new(OPENS), move |square, part| {
            square.child(drawn(own.clone(), part))
        })
        .into_any_element()
}

/// What is painted of `own`, or of the rose, this `open`: how many columns and
/// rows, and the pixels.
fn pixels(own: Option<Rc<Mascot>>, open: f32) -> (usize, usize, Vec<(usize, usize, Hsla)>) {
    if let Some(own) = own {
        let frame = (open * (own.frames.len() - 1) as f32).round() as usize;
        let pixels = own.frames[frame].iter();
        let pixels = pixels.map(|&(x, y, color)| (x, y, rgb(color).into()));
        return (own.columns, own.rows, pixels.collect());
    }
    // The open one is drawn with every frame of the window.
    static OPEN: LazyLock<Vec<(usize, usize, f32)>> = LazyLock::new(|| small(1.));
    let petal = ui::petal();
    let moving = (open < 1.).then(|| small(open));
    let dots = moving.as_ref().unwrap_or(&OPEN).iter();
    let dots = dots.map(|&(x, y, tone)| (x, y, petal.opacity(tone)));
    (SMALL, SMALL, dots.collect())
}

fn drawn(own: Option<Rc<Mascot>>, open: f32) -> impl IntoElement {
    let (columns, rows, pixels) = pixels(own, open);
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            // Whole pixels of the screen, so no lines show between them.
            let scale = window.scale_factor();
            let on_screen = |length: Pixels| (f32::from(length) * scale).round();
            let most = columns.max(rows) as f32;
            let dot = on_screen(bounds.size.width) / most;
            let left = on_screen(bounds.origin.x) + (most - columns as f32) * dot / 2.;
            let top = on_screen(bounds.origin.y) + (most - rows as f32) * dot;
            let edge = |start: f32, at: usize| px((start + at as f32 * dot).round() / scale);
            window.paint_layer(|window| {
                for &(x, y, color) in &pixels {
                    let corner = point(edge(left, x), edge(top, y));
                    let end = point(edge(left, x + 1), edge(top, y + 1));
                    window.paint_quad(fill(Bounds::from_corners(corner, end), color));
                }
            });
        },
    )
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::{ERROR, FILE, Mascot, load};

    #[test]
    fn the_users_is_used_while_it_is_well_made() {
        let dir = std::env::temp_dir().join(format!("mascot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(load(&dir), None);

        let cat = r##"{"colors": {"c": "#ffaa00"}, "frames": [["c.c", "ccc"]]}"##;
        std::fs::write(dir.join(FILE), cat).unwrap();
        assert_eq!(load(&dir), Mascot::parse(cat).ok());

        std::fs::write(dir.join(FILE), cat.replace("#ffaa00", "orange")).unwrap();
        assert_eq!(load(&dir), None);
        let told = std::fs::read_to_string(dir.join(ERROR)).unwrap();
        assert!(told.contains("not #rrggbb"), "{told}");

        std::fs::remove_file(dir.join(FILE)).unwrap();
        assert_eq!(load(&dir), None);
        assert!(!dir.join(ERROR).exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
