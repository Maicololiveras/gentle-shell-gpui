//! Dot-only packages. Never call the app theme installer or execute scene code.
#[cfg(test)]
mod package_tests;
pub(super) mod style;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::io::Write as _;
use style::Style;

const FRAMES: usize = 16;

pub(super) struct Theme {
    working: Option<[Vec<u8>; FRAMES]>,
    pub png: Vec<u8>,
    pub style: Option<Style>,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Package {
    version: u8,
    avatar: String,
    #[serde(
        default,
        deserialize_with = "present_frames",
        skip_serializing_if = "Option::is_none"
    )]
    working: Option<[String; FRAMES]>,
    #[serde(
        default,
        deserialize_with = "present_style",
        skip_serializing_if = "Option::is_none"
    )]
    style: Option<Style>,
}

fn present_frames<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<[String; FRAMES]>, D::Error> {
    serde::Deserialize::deserialize(d).map(Some)
}

// Missing means v1; an explicit null is never a valid style.
fn present_style<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Style>, D::Error> {
    style::object(d).map(Some)
}

fn parse_object<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Option<T> {
    let mut parser = serde_json::Deserializer::from_slice(bytes);
    let value = style::object(&mut parser).ok()?;
    parser.end().ok()?;
    Some(value)
}

fn unpack(bytes: &[u8]) -> Option<Theme> {
    if bytes.len() > PACKAGE_LIMIT {
        return None;
    }
    let package: Package = parse_object(bytes)?;
    if !matches!(
        (package.version, package.style, package.working.is_some()),
        (1, None, false) | (2, Some(_), false) | (3, Some(_), true)
    ) {
        return None;
    }
    let theme = Theme {
        png: normalize(&STANDARD.decode(package.avatar).ok()?)?,
        working: match package.working {
            None => None,
            Some(frames) => Some(
                frames
                    .into_iter()
                    .map(|frame| normalize(&STANDARD.decode(frame).ok()?))
                    .collect::<Option<Vec<_>>>()?
                    .try_into()
                    .ok()?,
            ),
        },
        style: package.style,
    };
    // A small compressed sequence can expand beyond the on-disk limit after normalization.
    if theme.working.is_some() && pack(&theme)?.len() > PACKAGE_LIMIT {
        return None;
    }
    Some(theme)
}

fn pack(theme: &Theme) -> Option<Vec<u8>> {
    let package = Package {
        version: if theme.working.is_some() {
            3
        } else if theme.style.is_some() {
            2
        } else {
            1
        },
        working: theme
            .working
            .as_ref()
            .map(|frames| frames.each_ref().map(|png| STANDARD.encode(png))),
        avatar: STANDARD.encode(&theme.png),
        style: theme.style,
    };
    serde_json::to_vec(&package).ok()
}

pub(crate) fn cli(args: Vec<String>) -> i32 {
    // Release builds use the Windows GUI subsystem, like the workspace CLI.
    #[cfg(windows)]
    unsafe {
        let _ = windows::Win32::System::Console::AttachConsole(
            windows::Win32::System::Console::ATTACH_PARENT_PROCESS,
        );
    }
    run_cli(&args, std::io::stdout(), std::io::stderr())
}

fn run_cli(args: &[String], mut out: impl std::io::Write, mut err: impl std::io::Write) -> i32 {
    const USAGE: &str =
        "Usage: gentle-shell-gpui --themedot create INPUT.png OUTPUT.themedot [--style STYLE.json]
       gentle-shell-gpui --themedot validate FILE.themedot";
    if matches!(args, [flag] if flag == "--help" || flag == "-h") {
        return i32::from(writeln!(out, "{USAGE}").is_err());
    }
    const LEGACY_USAGE: &str =
        "--themedot create INPUT.png OUTPUT.themedot | --themedot validate FILE.themedot";
    let mut usage = if args
        .iter()
        .any(|arg| matches!(arg.as_str(), "--style" | "--help" | "-h"))
    {
        USAGE
    } else {
        LEGACY_USAGE
    };
    let result = match args {
        [op, source, output, options @ ..] if op == "create" && package_path(Path::new(output)) => {
            match read_theme(Path::new(source)) {
                Some(theme) if theme.style.is_some() => {
                    usage = USAGE;
                    None
                }
                Some(theme) => create(theme, output, options),
                None => None,
            }
        }
        [op, path] if op == "validate" && package_path(Path::new(path)) => {
            read_theme(Path::new(path)).map(|_| ())
        }
        _ => None,
    };
    if result.is_some() {
        return 0;
    }
    let _ = writeln!(err, "{usage}");
    1
}

fn create(mut theme: Theme, output: &str, options: &[String]) -> Option<()> {
    theme.style = match options {
        [] => None,
        [flag, path] if flag == "--style" => {
            Some(parse_object(&bounded_read(Path::new(path), STYLE_LIMIT)?)?)
        }
        _ => return None,
    };
    let bytes = pack(&theme)?;
    unpack(&bytes)?;
    let mut file = fs::File::create_new(output).ok()?;
    if file.write_all(&bytes).is_err() {
        drop(file);
        let _ = fs::remove_file(output);
        return None;
    }
    Some(())
}

fn package_path(path: &Path) -> bool {
    path.extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("themedot"))
}
const PACKAGE_LIMIT: usize = 3 * 1024 * 1024;
const STYLE_LIMIT: usize = 16 * 1024;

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

fn bounded_read(path: &Path, limit: usize) -> Option<Vec<u8>> {
    if !fs::symlink_metadata(path).ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= limit).then_some(bytes)
}

pub(super) fn read_theme(path: &Path) -> Option<Theme> {
    if package_path(path) {
        unpack(&bounded_read(path, PACKAGE_LIMIT)?)
    } else {
        Some(Theme {
            png: normalize(&bounded_read(path, LIMIT as usize)?)?,
            working: None,
            style: None,
        })
    }
}

fn path() -> Option<std::path::PathBuf> {
    crate::shared::data_dir::app().map(|dir| dir.join("gentle-dot.themedot"))
}

pub(crate) fn workspace_image(cx: &App) -> Arc<Image> {
    super::appearance::active(cx).map_or_else(rose, |avatar| avatar.image.clone())
}

pub(super) fn rose() -> Arc<Image> {
    Arc::new(Image::from_bytes(
        ImageFormat::Svg,
        include_bytes!("rose.svg").to_vec(),
    ))
}

#[derive(Clone)]
pub(super) struct Appearance {
    working: Option<[Arc<Image>; FRAMES]>,
    pub(super) image: Arc<Image>,
    pub(super) style: Option<Style>,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            image: rose(),
            working: None,
            style: None,
        }
    }
}

impl From<Theme> for Appearance {
    fn from(theme: Theme) -> Self {
        Self {
            image: Arc::new(Image::from_bytes(ImageFormat::Png, theme.png)),
            working: theme
                .working
                .map(|frames| frames.map(|png| Arc::new(Image::from_bytes(ImageFormat::Png, png)))),
            style: theme.style,
        }
    }
}

const LEGACY: &str = "gentle-dot-v1.png";

pub(super) fn load() -> Appearance {
    path().as_deref().map(load_from).unwrap_or_default()
}

fn load_from(dest: &Path) -> Appearance {
    // Never resurrect an old avatar when the current package is unreadable.
    let theme = match fs::symlink_metadata(dest) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            read_theme(&dest.with_file_name(LEGACY))
        }
        _ => read_theme(dest),
    };
    theme.map(Appearance::from).unwrap_or_default()
}

fn save(candidate: Option<Appearance>) -> Option<Appearance> {
    persist(&path()?, candidate)
}

fn persist(dest: &Path, candidate: Option<Appearance>) -> Option<Appearance> {
    let Some(candidate) = candidate else {
        let legacy = dest.with_file_name(LEGACY);
        let has_package = dest.try_exists().ok()?;
        if has_package && legacy.try_exists().ok()? {
            // Commit the built-in rose before touching either saved image. An empty
            // app-owned file masks the fallback even if legacy cleanup is blocked.
            replace_package(dest, &[])?;
            let _ = fs::remove_file(legacy);
        } else {
            let active = if has_package { dest } else { &legacy };
            if let Err(e) = fs::remove_file(active)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                return None;
            }
        }
        return Some(Appearance::default());
    };
    let bytes = pack(&Theme {
        png: candidate.image.bytes.to_vec(),
        working: candidate
            .working
            .as_ref()
            .map(|frames| frames.each_ref().map(|frame| frame.bytes.to_vec())),
        style: candidate.style,
    })?;
    replace_package(dest, &bytes)?;
    Some(candidate)
}

fn replace_package(dest: &Path, bytes: &[u8]) -> Option<()> {
    if bytes.len() > PACKAGE_LIMIT {
        return None;
    }
    fs::create_dir_all(dest.parent()?).ok()?;
    // Same-directory rename replaces the entire package, including on Windows.
    // A crashed writer's temporary file must never block a later apply.
    use std::hash::{BuildHasher, RandomState};
    let nonce = RandomState::new().hash_one(std::process::id());
    let tmp = dest.with_extension(format!("{nonce:016x}.part"));
    let mut file = fs::File::create_new(&tmp).ok()?;
    let result = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    if result.and_then(|_| fs::rename(&tmp, dest)).is_err() {
        let _ = fs::remove_file(tmp);
        return None;
    }
    Some(())
}

fn next_request(state: &mut Surfaces) -> u64 {
    state.avatar_request = state.avatar_request.wrapping_add(1);
    state.avatar_request
}

fn apply(appearance: Option<Appearance>, cx: &mut App) {
    let state = cx.global_mut::<Surfaces>();
    next_request(state);
    state.candidate = None;
    state.avatar_error = appearance.is_none();
    if let Some(appearance) = appearance {
        state.avatar = Some(appearance);
    }
    cx.refresh_windows();
}

fn discard(cx: &mut App) {
    let state = cx.global_mut::<Surfaces>();
    next_request(state);
    state.candidate = None;
    cx.refresh_windows();
}

fn finish_preview(request: u64, appearance: Option<Appearance>, cx: &mut App) {
    let state = cx.global_mut::<Surfaces>();
    if request != state.avatar_request {
        return;
    }
    state.avatar_error = appearance.is_none();
    state.candidate = appearance;
    cx.refresh_windows();
}

fn preview_file(cx: &mut App) {
    let request = next_request(cx.global_mut::<Surfaces>());
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(text(cx, "dot.import").into()),
    });
    cx.spawn(async move |cx| {
        let appearance = match paths.await {
            Ok(Ok(None)) => return,
            Ok(Ok(Some(paths))) => {
                cx.background_executor()
                    .spawn(async move { read_theme(paths.first()?).map(Appearance::from) })
                    .await
            }
            Ok(Err(_)) | Err(_) => None,
        };
        cx.update(|cx| finish_preview(request, appearance, cx));
    })
    .detach();
}

pub(super) fn face(appearance: Option<&Appearance>, working: bool, cx: &App) -> Div {
    let play = working
        && !cx.reduce_motion()
        && appearance
            .and_then(|a| a.style)
            .is_none_or(|s| s.motion == style::Motion::Subtle);
    if working && let Some(frames) = appearance.and_then(|a| a.working.as_ref()) {
        let index = if play {
            (ui::live_clock() * 10.) as usize % FRAMES
        } else {
            FRAMES / 2
        };
        let face = div()
            .size_full()
            .child(img(frames[index].clone()).size_full());
        return if play {
            face.child(ui::frames_every(std::time::Duration::from_millis(100)))
        } else {
            face
        };
    }
    let avatar = appearance.map_or_else(rose, |a| a.image.clone());
    let image = div().size_full().child(img(avatar).size_full());
    if play { ui::pulse(image) } else { image }
}

fn preview(candidate: &Appearance, cx: &App) -> AnyElement {
    use style::{Bubble, Chat, Motion};
    let image = div().size(px(66.)).overflow_hidden().border_1().child(face(
        Some(candidate),
        candidate.working.is_some(),
        cx,
    ));
    let Some(style) = candidate.style else {
        return image
            .rounded_full()
            .bg(ui::screen_bg())
            .border_color(ui::border())
            .into_any_element();
    };
    let image = match style.bubble {
        Bubble::Circle => image.rounded_full(),
        Bubble::Rounded => image.rounded_lg(),
    };
    let sample = h_flex()
        .rounded_lg()
        .bg(rgb(style.palette.background.0))
        .text_color(rgb(style.palette.foreground.0))
        .child(image.border_color(rgb(style.palette.accent.0)))
        .child(div().min_w_0().truncate().child(text(cx, "dot.agent")));
    let sample = match style.chat {
        Chat::Compact => sample.p_1().gap_1(),
        Chat::Comfortable => sample.p_2().gap_2(),
    };
    if style.motion == Motion::Subtle && !cx.reduce_motion() {
        ui::appear("dot-style-preview", sample).into_any_element()
    } else {
        sample.into_any_element()
    }
}

const FLOWERS: [(&str, Option<&[u8]>); 4] = [
    ("dot.rose_classic", None),
    ("dot.rose_3d", Some(include_bytes!("avatar/rose.png"))),
    ("dot.lotus", Some(include_bytes!("avatar/lotus.png"))),
    (
        "dot.sunflower",
        Some(include_bytes!("avatar/sunflower.png")),
    ),
];

fn flower(png: Option<&[u8]>) -> Appearance {
    match png {
        None => Appearance::default(),
        Some(bytes) => Theme {
            png: bytes.to_vec(),
            working: None,
            style: None,
        }
        .into(),
    }
}

fn gallery(cx: &App) -> Div {
    let mut row = h_flex().gap_2().flex_wrap();
    for (key, png) in FLOWERS {
        let candidate = flower(png);
        row = row.child(
            v_flex()
                .items_center()
                .gap_1()
                .child(div().size(px(48.)).child(face(Some(&candidate), false, cx)))
                .child(
                    ActionButton::new(key)
                        .small()
                        .label(text(cx, key))
                        .on_click(move |_, _, cx| {
                            let request = next_request(cx.global_mut::<Surfaces>());
                            finish_preview(request, Some(candidate.clone()), cx);
                        }),
                ),
        );
    }
    row
}

pub(super) fn controls(cx: &App) -> Div {
    let mut controls = v_flex().gap_2().child(gallery(cx)).child(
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
        controls = controls.child(
            h_flex()
                .gap_2()
                .flex_wrap()
                .child(preview(&candidate, cx))
                .child(
                    ActionButton::new("dot-apply")
                        .small()
                        .label(text(cx, "dot.apply"))
                        .on_click(move |_, _, cx| {
                            if cx
                                .global::<Surfaces>()
                                .candidate
                                .as_ref()
                                .is_some_and(|i| Arc::ptr_eq(&i.image, &candidate.image))
                            {
                                // The original rose is the built-in SVG, not a PNG package.
                                let reset = candidate.image.bytes.as_slice()
                                    == include_bytes!("rose.svg").as_slice();
                                apply(save((!reset).then(|| candidate.clone())), cx);
                            }
                        }),
                )
                .child(
                    ActionButton::new("dot-discard")
                        .small()
                        .label(text(cx, "session.dialogs.hint_cancel"))
                        .on_click(|_, _, cx| discard(cx)),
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
    #[test]
    fn four_builtin_flowers_round_trip_without_replacing_the_original_rose() {
        let dir = crate::TestDir::new();
        let dest = dir.0.join("gentle-dot.themedot");
        assert_eq!(super::FLOWERS.len(), 4);
        let mut images = std::collections::HashSet::new();
        for (_, png) in super::FLOWERS {
            let candidate = super::flower(png);
            assert!(images.insert(candidate.image.bytes.to_vec()));
            if let Some(bytes) = png {
                assert!(normalize(bytes).is_some());
                super::persist(&dest, Some(candidate)).unwrap();
                assert_eq!(super::load_from(&dest).image.bytes.as_slice(), bytes);
            }
        }
        assert!(super::FLOWERS[0].1.is_none());
        super::persist(&dest, None).unwrap();
        assert_eq!(super::load_from(&dest).image.bytes, super::rose().bytes);
    }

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
            state.candidate.clone().unwrap()
        });
        assert!(preview.style.is_none());
        let dest = dir.0.join("gentle-dot.themedot");
        let legacy = dir.0.join("gentle-dot-v1.png");
        std::fs::copy(&source, &legacy).unwrap();
        assert_eq!(super::load_from(&dest).image.bytes, preview.image.bytes);
        assert!(!dest.exists());
        std::fs::write(dest.with_extension("part"), b"interrupted").unwrap();
        cx.update(|cx| {
            super::apply(super::persist(&dest, Some(preview.clone())), cx);
            let state = cx.global::<Surfaces>();
            assert!(
                state.dot.is_none() && state.candidate.is_none() && state.private && !state.panel
            );
            assert_eq!(
                state.avatar.as_ref().unwrap().image.bytes,
                preview.image.bytes
            );
        });
        assert_eq!(super::read_theme(&dest).unwrap().png, preview.image.bytes);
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
        assert_eq!(super::read_theme(&dest).unwrap().png, preview.image.bytes);
        let styled = dir.0.join("styled.themedot");
        value["style"] =
            serde_json::from_str(include_str!("../../../../../docs/examples/dot-style.json"))
                .unwrap();
        std::fs::write(&styled, serde_json::to_vec(&value).unwrap()).unwrap();
        cx.update(super::preview_file);
        cx.simulate_path_prompt_response(|_| Some(vec![styled]));
        cx.run_until_parked();
        let candidate = cx.update(|cx| {
            let state = cx.global::<Surfaces>();
            assert!(state.avatar.as_ref().unwrap().style.is_none());
            state.candidate.clone().unwrap()
        });
        let style = candidate.style.unwrap();
        assert_eq!(style.palette.accent.0, 0xff91ae);
        assert!(super::load_from(&dest).style.is_none());
        cx.update(|cx| super::apply(super::persist(&dest, Some(candidate)), cx));
        let saved = std::fs::read(&dest).unwrap();
        assert_eq!(super::load_from(&dest).style, Some(style));
        cx.update(super::preview_file);
        cx.simulate_path_prompt_response(|_| Some(vec![source]));
        cx.run_until_parked();
        cx.update(|cx| {
            assert!(cx.global::<Surfaces>().candidate.is_some());
            super::discard(cx);
            assert!(cx.global::<Surfaces>().candidate.is_none());
            assert_eq!(
                cx.global::<Surfaces>().avatar.as_ref().unwrap().style,
                Some(style)
            );
            super::apply(
                super::persist(&dest.join("blocked"), Some(preview.clone())),
                cx,
            );
            let state = cx.global::<Surfaces>();
            assert!(state.avatar_error);
            assert_eq!(state.avatar.as_ref().unwrap().style, Some(style));
        });
        assert_eq!(std::fs::read(&dest).unwrap(), saved);
        let invalid = dir.0.join("style.themedot");
        std::fs::write(&invalid, br#"{"version":1,"avatar":"a","style":"global"}"#).unwrap();
        cx.update(super::preview_file);
        cx.simulate_path_prompt_response(|_| Some(vec![invalid]));
        cx.run_until_parked();
        cx.update(|cx| {
            let state = cx.global::<Surfaces>();
            assert!(state.avatar_error && state.candidate.is_none() && state.dot.is_none());
            assert_eq!(
                state.avatar.as_ref().unwrap().image.bytes,
                preview.image.bytes
            );
            assert_eq!(state.avatar.as_ref().unwrap().style, Some(style));
            super::apply(super::persist(&dest, None), cx);
            let reset = cx.global::<Surfaces>().avatar.as_ref().unwrap();
            assert!(reset.style.is_none());
            assert_eq!(reset.image.bytes, super::rose().bytes);
        });
        assert!(!legacy.exists());
        assert!(std::fs::read(&dest).unwrap().is_empty());
        assert_eq!(super::load_from(&dest).image.bytes, super::rose().bytes);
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
