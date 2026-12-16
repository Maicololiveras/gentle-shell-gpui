//! Only an original bundled rose or normalized raster bytes reach GPUI.
use super::*;
use ::image::{ImageFormat as Format, ImageReader, Limits};
use std::{
    fs,
    io::{Cursor, Read},
    path::Path,
    sync::Arc,
};

const LIMIT: u64 = 2 * 1024 * 1024;

fn normalize(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() as u64 > LIMIT {
        return None;
    }
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    if !matches!(reader.format(), Some(Format::Png | Format::Jpeg)) {
        return None;
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let bitmap = reader.decode().ok()?.thumbnail(192, 192).to_rgba8();
    let mut png = Cursor::new(Vec::new());
    bitmap.write_to(&mut png, Format::Png).ok()?;
    Some(png.into_inner())
}

fn read(path: &Path) -> Option<Vec<u8>> {
    if !fs::symlink_metadata(path).ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    normalize(&bytes)
}

fn path() -> Option<std::path::PathBuf> {
    crate::shared::data_dir::app().map(|dir| dir.join("gentle-dot-v1.png"))
}

pub(super) fn rose() -> Arc<Image> {
    Arc::new(Image::from_bytes(
        ImageFormat::Svg,
        include_bytes!("rose.svg").to_vec(),
    ))
}

pub(super) fn load() -> Arc<Image> {
    path()
        .and_then(|file| read(&file))
        .map_or_else(rose, |png| {
            Arc::new(Image::from_bytes(ImageFormat::Png, png))
        })
}

fn save(bytes: Option<Vec<u8>>) -> Option<Arc<Image>> {
    let dest = path()?;
    if let Some(bytes) = bytes {
        fs::create_dir_all(dest.parent()?).ok()?;
        let tmp = dest.with_extension("part");
        let mut file = fs::File::create_new(&tmp).ok()?;
        let result = std::io::Write::write_all(&mut file, &bytes);
        drop(file);
        if result.and_then(|_| fs::rename(&tmp, &dest)).is_err() {
            let _ = fs::remove_file(tmp);
            return None;
        }
        Some(Arc::new(Image::from_bytes(ImageFormat::Png, bytes)))
    } else {
        if let Err(e) = fs::remove_file(dest)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return None;
        }
        Some(rose())
    }
}

fn apply(image: Option<Arc<Image>>, cx: &mut App) {
    let state = cx.global_mut::<Surfaces>();
    state.avatar_error = image.is_none();
    if let Some(image) = image {
        state.avatar = image;
    }
    cx.refresh_windows();
}

pub(super) fn controls(cx: &App) -> Div {
    let mut controls = v_flex().gap_2().child(text(cx, "dot.limits")).child(
        h_flex()
            .gap_2()
            .flex_wrap()
            .child(
                ActionButton::new("dot-import")
                    .label(text(cx, "dot.import"))
                    .on_click(|_, _, cx| {
                        let paths = cx.prompt_for_paths(PathPromptOptions {
                            files: true,
                            directories: false,
                            multiple: false,
                            prompt: Some(text(cx, "dot.import").into()),
                        });
                        cx.spawn(async move |cx| {
                            let Ok(Ok(Some(paths))) = paths.await else {
                                return;
                            };
                            let image = cx
                                .background_executor()
                                .spawn(async move {
                                    let png = read(paths.first()?)?;
                                    save(Some(png))
                                })
                                .await;
                            cx.update(|cx| apply(image, cx));
                        })
                        .detach();
                    }),
            )
            .child(
                ActionButton::new("dot-reset")
                    .label(text(cx, "dot.reset"))
                    .on_click(|_, _, cx| apply(save(None), cx)),
            ),
    );
    if cx.global::<Surfaces>().avatar_error {
        controls = controls.child(text(cx, "dot.invalid"));
    }
    controls
}

#[cfg(test)]
mod tests {
    use super::{Cursor, Format, LIMIT, normalize};
    #[test]
    fn gentle_dot_rejects_active_oversize_and_broken_imports() {
        assert!(normalize(include_bytes!("rose.svg")).is_none());
        assert!(normalize(&vec![0; LIMIT as usize + 1]).is_none());
        assert!(normalize(b"\x89PNG\r\n\x1a\n").is_none());
        for width in [256, 2049] {
            let mut png = Cursor::new(Vec::new());
            ::image::RgbaImage::new(width, 32)
                .write_to(&mut png, Format::Png)
                .unwrap();
            let actual = normalize(png.get_ref());
            assert_eq!(actual.is_some(), width == 256);
            if let Some(bytes) = actual {
                assert_eq!(::image::load_from_memory(&bytes).unwrap().width(), 192);
            }
        }
    }
}
