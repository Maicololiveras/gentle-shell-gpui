use super::style::{Bubble, Chat, Motion};
use super::{LIMIT, PACKAGE_LIMIT, STYLE_LIMIT, cli, read_theme};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::fs;

const EXAMPLE: &str = include_str!("../../../../../../docs/examples/dot-style.json");

fn compat_package(version: u8) -> std::path::PathBuf {
    use std::hash::{BuildHasher, RandomState};
    let nonce = RandomState::new().hash_one(std::process::id());
    let dir = std::env::temp_dir().join(format!("avatar-compat-{nonce:016x}"));
    fs::create_dir(&dir).unwrap();
    eprintln!("Retained avatar fixture: {}", dir.display());
    let mut png = std::io::Cursor::new(Vec::new());
    ::image::RgbaImage::new(8, 8)
        .write_to(&mut png, ::image::ImageFormat::Png)
        .unwrap();
    let avatar = STANDARD.encode(png.into_inner());
    let mut package = serde_json::json!({"version": version, "avatar": avatar});
    if version >= 2 {
        package["style"] = serde_json::from_str(EXAMPLE).unwrap();
    }
    if version == 3 {
        let frames: Vec<_> = (0..16)
            .map(|i| {
                let mut png = std::io::Cursor::new(Vec::new());
                ::image::RgbaImage::from_pixel(8, 8, ::image::Rgba([i, 0, 0, 255]))
                    .write_to(&mut png, ::image::ImageFormat::Png)
                    .unwrap();
                STANDARD.encode(png.into_inner())
            })
            .collect();
        package["working"] = serde_json::json!(frames);
    }
    let source = dir.join("source.themedot");
    fs::write(&source, package.to_string()).unwrap();
    source
}

#[test]
fn avatar_compat_create_rejects_rich_sources_without_writing() {
    let usage = b"Usage: gentle-shell-gpui --themedot create INPUT.png OUTPUT.themedot [--style STYLE.json]\n       gentle-shell-gpui --themedot validate FILE.themedot\n";
    for version in [2, 3] {
        let source = compat_package(version);
        let original = fs::read(&source).unwrap();
        let style = source.with_file_name("style.json");
        fs::write(&style, EXAMPLE).unwrap();
        let output = source.with_file_name("copy.themedot");
        let mut args = vec![
            "create".into(),
            source.display().to_string(),
            output.display().to_string(),
        ];
        assert_eq!(cli(vec!["validate".into(), args[1].clone()]), 0);
        for restyle in [false, true] {
            if restyle {
                args.extend(["--style".into(), style.display().to_string()]);
            }
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let code = super::run_cli(&args, &mut out, &mut err);
            assert_eq!(code, 1, "v{version}, restyle={restyle}");
            assert!(out.is_empty());
            assert_eq!(err, usage);
            assert!(!output.try_exists().unwrap());
            assert_eq!(fs::read(&source).unwrap(), original);
        }
    }
}

#[test]
fn avatar_compat_create_preserves_legacy_package_input() {
    let source = compat_package(1);
    let output = source.with_file_name("copy.themedot");
    let args = [
        "create".into(),
        source.display().to_string(),
        output.display().to_string(),
    ];
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(super::run_cli(&args, &mut out, &mut err), 0);
    assert!(out.is_empty() && err.is_empty());
    let copy = read_theme(&output).unwrap();
    assert_eq!(copy.png, read_theme(&source).unwrap().png);
    assert!(copy.style.is_none() && copy.working.is_none());
}

#[gpui::test]
fn avatar_compat_picker_accepts_v2(cx: &mut gpui_kit::TestAppContext) {
    check_picker(cx, 2);
}

#[gpui::test]
fn avatar_compat_picker_accepts_v3(cx: &mut gpui_kit::TestAppContext) {
    check_picker(cx, 3);
}

fn check_picker(cx: &mut gpui_kit::TestAppContext, version: u8) {
    cx.update(gpui_kit::init);
    let main = cx.add_window(|_, _| gpui_kit::Empty);
    cx.update(|cx| super::super::install(main.into(), None, cx));
    let source = compat_package(version);
    let original = fs::read(&source).unwrap();
    let expected = read_theme(&source).unwrap();
    let dest = source.with_file_name("gentle-dot.themedot");
    let check = |appearance: &super::Appearance| {
        assert_eq!(appearance.image.bytes, expected.png);
        assert_eq!(appearance.style, expected.style);
        assert!(appearance.style.is_some());
        if version == 3 {
            let frames = appearance.working.as_ref().unwrap();
            assert_eq!(frames.len(), 16);
            for (index, frame) in frames.iter().enumerate() {
                let bitmap = ::image::load_from_memory(&frame.bytes).unwrap().to_rgba8();
                assert_eq!(bitmap.get_pixel(0, 0)[0], index as u8);
            }
        } else {
            assert!(appearance.working.is_none());
        }
    };
    cx.update(super::preview_file);
    cx.simulate_path_prompt_response(|_| Some(vec![source.clone()]));
    cx.run_until_parked();
    assert_eq!(fs::read(&source).unwrap(), original);
    cx.update(|cx| {
        let state = cx.global::<super::Surfaces>();
        assert!(state.avatar.is_none());
        assert!(!state.avatar_error, "picker rejected valid v{version}");
        let preview = state.candidate.clone().unwrap();
        check(&preview);
        assert!(!dest.try_exists().unwrap());
        super::apply(super::persist(&dest, Some(preview)), cx);
        let state = cx.global::<super::Surfaces>();
        assert!(!state.avatar_error && state.candidate.is_none());
        check(state.avatar.as_ref().unwrap());
    });
    check(&super::load_from(&dest));
    let check_reset = |appearance: &super::Appearance| {
        assert_eq!(appearance.image.bytes, super::rose().bytes);
        assert!(appearance.style.is_none() && appearance.working.is_none());
    };
    cx.update(|cx| {
        super::apply(super::persist(&dest, None), cx);
        let state = cx.global::<super::Surfaces>();
        assert!(!state.avatar_error && state.candidate.is_none());
        check_reset(state.avatar.as_ref().unwrap());
    });
    check_reset(&super::load_from(&dest));
    assert_eq!(fs::read(&source).unwrap(), original);
}

#[test]
fn avatar_compat_legacy_failures_keep_exact_diagnostic() {
    let usage =
        b"--themedot create INPUT.png OUTPUT.themedot | --themedot validate FILE.themedot\n";
    for args in [
        vec![],
        vec!["create".into(), "input.png".into(), "bad.txt".into()],
        vec!["validate".into(), "bad.txt".into()],
    ] {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(super::run_cli(&args, &mut out, &mut err), 1);
        assert!(out.is_empty());
        assert_eq!(err, usage);
    }
}

#[test]
fn gentle_dot_working_frames_round_trip_and_require_a_complete_sequence() {
    let dir = crate::TestDir::new();
    let path = dir.0.join("rose.themedot");
    let png = dir.0.join("rose.png");
    ::image::RgbaImage::new(8, 8).save(&png).unwrap();
    let encoded = STANDARD.encode(fs::read(&png).unwrap());
    let style: serde_json::Value = serde_json::from_str(EXAMPLE).unwrap();
    let frames: Vec<_> = (0..16)
        .map(|i| {
            ::image::RgbaImage::from_pixel(8, 8, ::image::Rgba([i, 0, 0, 255]))
                .save(&png)
                .unwrap();
            STANDARD.encode(fs::read(&png).unwrap())
        })
        .collect();
    let mut package =
        serde_json::json!({"version":3,"style":style,"avatar":encoded,"working":frames});
    fs::write(&path, package.to_string()).unwrap();
    let validate = || cli(vec!["validate".into(), path.display().to_string()]);
    assert_eq!(validate(), 0);
    let saved = dir.0.join("saved.themedot");
    super::persist(&saved, Some(read_theme(&path).unwrap().into())).unwrap();
    let reloaded = super::load_from(&saved);
    for (index, frame) in reloaded.working.unwrap().iter().enumerate() {
        let bitmap = ::image::load_from_memory(&frame.bytes).unwrap().to_rgba8();
        assert_eq!(bitmap.get_pixel(0, 0)[0], index as u8);
    }
    for invalid in [
        serde_json::Value::Null,
        serde_json::json!([encoded]),
        serde_json::json!(vec!["bad"; 16]),
    ] {
        package["working"] = invalid;
        fs::write(&path, package.to_string()).unwrap();
        assert_eq!(validate(), 1);
    }
}

#[test]
fn gentle_dot_cli_help_uses_stdout_only_for_a_help_request() {
    let usage = b"Usage: gentle-shell-gpui --themedot create INPUT.png OUTPUT.themedot [--style STYLE.json]\n       gentle-shell-gpui --themedot validate FILE.themedot\n";
    for flag in ["--help", "-h"] {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = super::run_cli(&[flag.into()], &mut out, &mut err);
        assert_eq!(code, 0);
        assert_eq!(out, usage);
        assert!(err.is_empty());
    }
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = super::run_cli(&["--help".into(), "extra".into()], &mut out, &mut err);
    assert_eq!(code, 1);
    assert!(out.is_empty());
    assert_eq!(err, usage);
}

#[test]
fn gentle_dot_agent_creates_validates_and_never_replaces_packages() {
    let dir = crate::TestDir::new();
    let source = dir.0.join("flower.png");
    ::image::RgbaImage::new(256, 256).save(&source).unwrap();
    let style = dir.0.join("style.json");
    fs::write(&style, EXAMPLE).unwrap();
    let output = dir.0.join("flower.themedot");
    let create = vec![
        "create".into(),
        source.display().to_string(),
        output.display().to_string(),
        "--style".into(),
        style.display().to_string(),
    ];
    let validate = vec!["validate".into(), output.display().to_string()];
    assert_eq!(cli(create.clone()), 0);
    assert_eq!(cli(validate.clone()), 0);
    let bytes = fs::read(&output).unwrap();
    let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(value["version"], 2);
    assert_eq!(
        value["style"],
        serde_json::from_str::<serde_json::Value>(EXAMPLE).unwrap()
    );
    let theme = read_theme(&output).unwrap();
    assert_eq!(::image::load_from_memory(&theme.png).unwrap().width(), 192);
    let style = theme.style.unwrap();
    assert_eq!(style.palette.accent.0, 0xff91ae);
    assert_eq!(style.bubble, Bubble::Circle);
    assert_eq!(style.motion, Motion::Subtle);
    assert_eq!(style.chat, Chat::Compact);
    assert_eq!(cli(create), 1);
    assert_eq!(fs::read(&output).unwrap(), bytes);
    let legacy = dir.0.join("legacy.themedot");
    assert_eq!(
        cli(vec![
            "create".into(),
            source.display().to_string(),
            legacy.display().to_string()
        ]),
        0
    );
    assert!(read_theme(&legacy).unwrap().style.is_none());
    assert_eq!(
        cli(vec!["validate".into(), legacy.display().to_string()]),
        0
    );
    for (key, invalid) in [
        ("version", serde_json::json!(1)),
        ("version", serde_json::json!(3)),
        ("style", serde_json::Value::Null),
        (
            "avatar",
            serde_json::json!(STANDARD.encode(include_bytes!("../rose.svg"))),
        ),
        (
            "avatar",
            serde_json::json!(STANDARD.encode(vec![0; LIMIT as usize + 1])),
        ),
        ("avatar", serde_json::json!("https://example.org/image")),
        ("script", serde_json::json!("run")),
    ] {
        let mut bad = value.clone();
        bad[key] = invalid;
        fs::write(&output, serde_json::to_vec(&bad).unwrap()).unwrap();
        assert_eq!(cli(validate.clone()), 1, "{key}");
    }
    let mut alternate = value;
    alternate["style"]["bubble"] = "rounded".into();
    alternate["style"]["motion"] = "off".into();
    alternate["style"]["chat"] = "comfortable".into();
    alternate["style"]["palette"]["accent"] = "#89CFFF".into();
    fs::write(&output, format!("{alternate}\n")).unwrap();
    assert_eq!(cli(validate.clone()), 0);
    let style = read_theme(&output).unwrap().style.unwrap();
    assert_eq!(style.bubble, Bubble::Rounded);
    assert_eq!(style.motion, Motion::Off);
    assert_eq!(style.chat, Chat::Comfortable);
    assert_eq!(style.palette.accent.0, 0x89cfff);
    fs::write(&output, format!("{alternate}\n{{}}")).unwrap();
    assert_eq!(cli(validate.clone()), 1);
    let mut padded = bytes;
    padded.resize(PACKAGE_LIMIT + 1, b' ');
    fs::write(&output, padded).unwrap();
    assert_eq!(cli(validate), 1);
}

#[cfg(windows)]
#[test]
fn gentle_dot_locked_package_reset_preserves_both_files() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = crate::TestDir::new();
    let legacy = dir.0.join("gentle-dot-v1.png");
    ::image::RgbaImage::new(16, 16).save(&legacy).unwrap();
    let original = fs::read(&legacy).unwrap();
    let dest = dir.0.join("gentle-dot.themedot");
    let mut theme = read_theme(&legacy).unwrap();
    theme.style = Some(serde_json::from_str(EXAMPLE).unwrap());
    let package = super::pack(&theme).unwrap();
    fs::write(&dest, &package).unwrap();
    let lock = fs::File::options()
        .read(true)
        .share_mode(0)
        .open(&dest)
        .unwrap();
    assert!(super::persist(&dest, None).is_none());
    drop(lock);
    assert_eq!(fs::read(&dest).unwrap(), package);
    assert_eq!(fs::read(&legacy).unwrap(), original);
    assert!(super::load_from(&dest).style.is_some());
}

#[gpui::test]
fn gentle_dot_ignores_superseded_previews_and_reports_picker_failure(
    cx: &mut gpui_kit::TestAppContext,
) {
    use super::{Appearance, Surfaces, discard, finish_preview, preview_file};
    cx.update(gpui_kit::init);
    let main = cx.add_window(|_, _| gpui_kit::Empty);
    cx.update(|cx| super::super::install(main.into(), None, cx));
    let dir = crate::TestDir::new();
    let image = dir.0.join("preview.png");
    ::image::RgbaImage::new(16, 16).save(&image).unwrap();
    cx.update(preview_file);
    let old = cx.update(|cx| cx.global::<Surfaces>().avatar_request);
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    cx.update(|cx| assert!(!cx.global::<Surfaces>().avatar_error));
    cx.update(preview_file);
    cx.simulate_path_prompt_response(|_| Some(vec![image.clone()]));
    cx.run_until_parked();
    cx.update(|cx| {
        finish_preview(old, None, cx);
        let state = cx.global::<Surfaces>();
        assert!(!state.avatar_error);
        assert_eq!(
            state.candidate.as_ref().unwrap().image.bytes,
            read_theme(&image).unwrap().png
        );
    });
    cx.update(preview_file);
    cx.update(discard);
    cx.simulate_path_prompt_response(|_| Some(vec![image]));
    cx.run_until_parked();
    cx.update(|cx| {
        assert!(cx.global::<Surfaces>().candidate.is_none());
        let request = cx.global::<Surfaces>().avatar_request;
        finish_preview(request, None, cx);
        assert!(cx.global::<Surfaces>().avatar_error);
        super::apply(Some(Appearance::default()), cx);
        finish_preview(request, Some(Appearance::default()), cx);
        let state = cx.global::<Surfaces>();
        assert!(state.candidate.is_none() && !state.avatar_error);
    });
}

#[test]
fn gentle_dot_bad_style_never_creates_output() {
    let dir = crate::TestDir::new();
    let source = dir.0.join("flower.png");
    ::image::RgbaImage::new(16, 16).save(&source).unwrap();
    let style = dir.0.join("style.json");
    let output = dir.0.join("bad.themedot");
    for invalid in [
        EXAMPLE.replace("#ff91ae", "#00000000"),
        EXAMPLE.replace("#ff91ae", "#zzzzzz"),
        EXAMPLE.replace("#ff91ae", "#-12345"),
        EXAMPLE.replace("circle", "../image"),
        EXAMPLE.replace("\"circle\"", "{\"circle\":null}"),
        "[{},\"circle\",\"subtle\",\"compact\"]".into(),
        EXAMPLE.replace("subtle", "javascript:run()"),
        EXAMPLE.replace("compact", "https://example.org"),
        EXAMPLE.replace("\"accent\"", "\"url\":\"x\",\"accent\""),
        EXAMPLE.replace("\"chat\"", "\"script\":false,\"chat\""),
        EXAMPLE.replace("\"chat\"", "\"chat\":\"compact\",\"chat\""),
        format!("{EXAMPLE}{{}}"),
        format!("{EXAMPLE}{}", " ".repeat(STYLE_LIMIT)),
    ] {
        fs::write(&style, &invalid).unwrap();
        assert_eq!(
            cli(vec![
                "create".into(),
                source.display().to_string(),
                output.display().to_string(),
                "--style".into(),
                style.display().to_string()
            ]),
            1,
            "{invalid}"
        );
        assert!(!output.exists());
    }
}
