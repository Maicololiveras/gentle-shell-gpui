//! Avatar-only packages. Never call the app theme installer or execute scene code.
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::io::Write as _;
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Package {
    version: u8,
    avatar: String,
}

fn unpack(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() > PACKAGE_LIMIT {
        return None;
    }
    let package: Package = serde_json::from_slice(bytes).ok()?;
    if package.version != 1 {
        return None;
    }
    normalize(&STANDARD.decode(package.avatar).ok()?)
}
fn pack(png: &[u8]) -> Option<Vec<u8>> {
    let package = Package {
        version: 1,
        avatar: STANDARD.encode(png),
    };
    serde_json::to_vec(&package).ok()
}

pub(crate) fn cli(args: Vec<String>) -> i32 {
    if command(&args).is_some() {
        return 0;
    }
    eprintln!("--themedot create INPUT.png OUTPUT.themedot | --themedot validate FILE.themedot");
    1
}

fn command(args: &[String]) -> Option<()> {
    match args {
        [op, source, output] if op == "create" && package_path(Path::new(output)) => {
            let bytes = pack(&read(Path::new(source))?)?;
            unpack(&bytes)?;
            let mut file = fs::File::create_new(output).ok()?;
            if file.write_all(&bytes).is_err() {
                drop(file);
                let _ = fs::remove_file(output);
                return None;
            }
        }
        [op, path] if op == "validate" && package_path(Path::new(path)) => {
            read(Path::new(path))?;
        }
        _ => return None,
    }
    Some(())
}
fn package_path(path: &Path) -> bool {
    path.extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("themedot"))
}
const PACKAGE_LIMIT: usize = 3 * 1024 * 1024;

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
        .take(if package_path(path) {
            PACKAGE_LIMIT as u64 + 1
        } else {
            LIMIT + 1
        })
        .read_to_end(&mut bytes)
        .ok()?;
    if package_path(path) {
        unpack(&bytes)
    } else {
        normalize(&bytes)
    }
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
    persist(path()?, bytes)
}
fn persist(dest: std::path::PathBuf, bytes: Option<Vec<u8>>) -> Option<Arc<Image>> {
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
    state.candidate = None;
    state.avatar_error = image.is_none();
    if let Some(image) = image {
        state.avatar = Some(image);
    }
    cx.refresh_windows();
}

fn preview_file(cx: &mut App) {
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
                Some(Arc::new(Image::from_bytes(ImageFormat::Png, png)))
            })
            .await;
        cx.update(|cx| {
            let state = cx.global_mut::<Surfaces>();
            state.avatar_error = image.is_none();
            state.candidate = image;
            cx.refresh_windows();
        });
    })
    .detach();
}

pub(super) fn controls(cx: &App) -> Div {
    let mut controls = v_flex().gap_2().child(
        h_flex()
            .gap_2()
            .flex_wrap()
            .child(
                ActionButton::new("dot-import")
                    .label(text(cx, "dot.import"))
                    .on_click(|_, _, cx| {
                        preview_file(cx);
                    }),
            )
            .child(
                ActionButton::new("dot-reset")
                    .label(text(cx, "dot.reset"))
                    .on_click(|_, _, cx| apply(save(None), cx)),
            ),
    );
    if let Some(candidate) = cx.global::<Surfaces>().candidate.clone() {
        let preview = candidate.clone();
        controls = controls.child(
            h_flex()
                .gap_2()
                .child(
                    div()
                        .size(px(66.))
                        .rounded_full()
                        .overflow_hidden()
                        .bg(ui::screen_bg())
                        .border_1()
                        .border_color(ui::border())
                        .child(img(preview).size_full()),
                )
                .child(
                    ActionButton::new("dot-apply")
                        .small()
                        .label(text(cx, "dot.apply"))
                        .on_click(move |_, _, cx| {
                            if cx
                                .global::<Surfaces>()
                                .candidate
                                .as_ref()
                                .is_some_and(|i| Arc::ptr_eq(i, &candidate))
                            {
                                apply(save(Some(candidate.bytes.to_vec())), cx);
                            }
                        }),
                )
                .child(
                    ActionButton::new("dot-discard")
                        .small()
                        .label(text(cx, "session.dialogs.hint_cancel"))
                        .on_click(|_, _, cx| {
                            cx.global_mut::<Surfaces>().candidate = None;
                            cx.refresh_windows();
                        }),
                ),
        );
    }
    if cx.global::<Surfaces>().avatar_error {
        controls = controls.child(text(cx, "dot.invalid"));
    }
    controls
}

#[cfg(test)]
mod tests {
    use super::{Cursor, Format, LIMIT, normalize};
    #[gpui::test]
    fn gentle_dot_avatar_cli_preview_apply_and_reset(cx: &mut gpui_kit::TestAppContext) {
        use super::Surfaces;
        cx.update(gpui_kit::init);
        let main = cx.add_window(|_, _| gpui_kit::Empty);
        cx.update(|cx| super::super::install(main.into(), None, cx));
        let dir = crate::TestDir::new();
        let source = dir.0.join("flower.png");
        ::image::RgbaImage::from_pixel(18, 18, ::image::Rgba([210, 100, 120, 255]))
            .save(&source)
            .unwrap();
        let package = dir.0.join("sample.themedot");
        let output = package.to_string_lossy().to_string();
        assert_eq!(
            super::cli(vec![
                "create".into(),
                source.display().to_string(),
                output.clone()
            ]),
            0
        );
        assert_eq!(super::cli(vec!["validate".into(), output]), 0);
        cx.update(super::preview_file);
        assert!(cx.did_prompt_for_paths());
        cx.simulate_path_prompt_response(|opts| {
            assert!(!opts.multiple);
            Some(vec![package.clone()])
        });
        cx.run_until_parked();
        let preview = cx.update(|cx| {
            let state = cx.global::<Surfaces>();
            assert!(state.dot.is_none() && state.avatar.is_none() && state.close.is_none());
            state.candidate.as_ref().unwrap().bytes.clone()
        });
        let dest = dir.0.join("avatar.png");
        assert!(!dest.exists());
        cx.update(|cx| {
            super::apply(super::persist(dest.clone(), Some(preview.clone())), cx);
            let state = cx.global::<Surfaces>();
            assert!(
                state.dot.is_none() && state.candidate.is_none() && state.private && !state.panel
            );
            assert_eq!(state.avatar.as_ref().unwrap().bytes, preview);
        });
        assert_eq!(super::read(&dest).unwrap(), preview);
        let mut value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(package).unwrap()).unwrap();
        for field in [
            "style",
            "colors",
            "url",
            "script",
            "permissions",
            "path",
            "rpc",
            "model",
        ] {
            value[field] = serde_json::json!("rejected");
            assert!(super::unpack(&serde_json::to_vec(&value).unwrap()).is_none());
            value.as_object_mut().unwrap().remove(field);
        }
        value["version"] = serde_json::json!(2);
        assert!(super::unpack(&serde_json::to_vec(&value).unwrap()).is_none());
        assert_eq!(super::read(&dest).unwrap(), preview);
        let invalid = dir.0.join("style.themedot");
        std::fs::write(&invalid, br#"{"version":1,"avatar":"a","style":"global"}"#).unwrap();
        cx.update(super::preview_file);
        cx.simulate_path_prompt_response(|_| Some(vec![invalid]));
        cx.run_until_parked();
        cx.update(|cx| {
            let state = cx.global::<Surfaces>();
            assert!(state.avatar_error && state.candidate.is_none() && state.dot.is_none());
            assert_eq!(state.avatar.as_ref().unwrap().bytes, preview);
            super::apply(super::persist(dest.clone(), None), cx);
            assert_eq!(
                cx.global::<Surfaces>().avatar.as_ref().unwrap().bytes,
                super::rose().bytes
            );
        });
        assert!(!dest.exists());
    }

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
