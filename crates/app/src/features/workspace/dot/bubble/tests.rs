use super::super::super::{Space, render::tests::drawn_workspaces, view::tests::isolated};
use super::{ENABLED, State, clicked, install, is_bubble, toggle};
use crate::shared::themes;
use gpui_kit::{AnyWindowHandle, TestAppContext, VisualTestContext};
use std::sync::atomic::{AtomicUsize, Ordering};

fn saved() -> Option<serde_json::Value> {
    themes::read_key(&themes::store_path().unwrap(), ENABLED)
}

fn bubble(cx: &mut VisualTestContext) -> Option<AnyWindowHandle> {
    cx.update(|_, cx| {
        let open = cx.windows().into_iter().find(|open| is_bubble(*open, cx));
        assert_eq!(cx.windows().len(), 1 + usize::from(open.is_some()));
        open
    })
}

#[gpui::test]
fn the_bubble_is_opt_in_and_never_outlives_the_main_window(cx: &mut TestAppContext) {
    if isolated(
        "features::workspace::dot::bubble::tests::the_bubble_is_opt_in_and_never_outlives_the_main_window",
    ) {
        return;
    }
    let data = crate::shared::data_dir::app().unwrap();
    std::fs::create_dir_all(&data).unwrap();
    let spaces = vec![Space::new("Project".into(), data.clone())];
    let (workspace, mut main) = drawn_workspaces(cx, spaces, 0, 1200., 1.);
    main.update(|window, cx| install(window.window_handle(), workspace.downgrade(), cx));
    main.run_until_parked();
    assert_eq!((bubble(&mut main), saved()), (None, None));

    for on in [true, false, true] {
        main.update(|_, cx| toggle(cx));
        main.run_until_parked();
        assert_eq!(bubble(&mut main).is_some(), on);
        assert_eq!(saved(), Some(on.into()));
    }
    assert!(
        !data.join("dot-workspace").exists(),
        "showing it opens nothing"
    );

    // Closed by itself (Alt+F4): off, also next time.
    let open = bubble(&mut main).unwrap();
    main.update(|_, cx| open.update(cx, |_, window, _| window.remove_window()))
        .unwrap();
    main.run_until_parked();
    assert_eq!((bubble(&mut main), saved()), (None, Some(false.into())));

    main.update(|_, cx| toggle(cx));
    main.run_until_parked();
    // The next launch shows it again, from what was saved.
    main.update(|_, cx| {
        let open = cx.global_mut::<State>().window.take().unwrap();
        open.update(cx, |_, window, _| window.remove_window())
            .unwrap();
    });
    main.run_until_parked();
    assert_eq!(bubble(&mut main), None);
    main.update(|window, cx| install(window.window_handle(), workspace.downgrade(), cx));
    main.run_until_parked();
    assert!(bubble(&mut main).is_some());

    main.update(|window, _| window.remove_window());
    main.run_until_parked();
    cx.update(|cx| assert!(cx.windows().is_empty()));
    assert_eq!(saved(), Some(true.into()), "still on for the next launch");
}

#[gpui::test]
fn the_bubble_returns_to_the_same_draft(cx: &mut TestAppContext) {
    static MINIMIZED: AtomicUsize = AtomicUsize::new(0);

    if isolated("features::workspace::dot::bubble::tests::the_bubble_returns_to_the_same_draft") {
        return;
    }
    let data = crate::shared::data_dir::app().unwrap();
    std::fs::create_dir_all(&data).unwrap();
    let spaces = vec![Space::new("Project".into(), data.clone())];
    let (workspace, mut main) = drawn_workspaces(cx, spaces, 0, 1200., 1.);
    main.update(|window, cx| {
        install(window.window_handle(), workspace.downgrade(), cx);
        // GPUI's test window can't minimize.
        cx.global_mut::<State>().minimize = |_| {
            MINIMIZED.fetch_add(1, Ordering::Relaxed);
        };
    });
    let mut click = |in_front: bool| {
        main.update(|_, cx| clicked(in_front, cx));
        main.run_until_parked();
        workspace.update_in(&mut main, |ws, _, cx| {
            let editor = ws.pane_agent(ws.focused_pane().unwrap(), cx).unwrap();
            let composer = editor.read(cx).composer();
            (ws.dot_shown(), editor, composer)
        })
    };
    // The project is in front: open Dot, don't minimize the project.
    let (shown, editor, composer) = click(true);
    assert!(shown);
    assert_eq!(MINIMIZED.load(Ordering::Relaxed), 0);
    // Dot is in front: minimize, and come back to the same editor.
    for (in_front, minimized) in [(true, 1), (false, 1), (true, 2)] {
        let now = click(in_front);
        assert_eq!(now, (true, editor.clone(), composer.clone()));
        assert_eq!(MINIMIZED.load(Ordering::Relaxed), minimized);
    }
    workspace.update_in(&mut main, |ws, window, cx| {
        composer.update(cx, |state, cx| state.set_value("unsent", window, cx));
        ws.switch_workspace(0, window, cx);
        assert!(!ws.dot_shown());
    });
    main.update(|_, cx| clicked(true, cx));
    main.run_until_parked();
    workspace.update_in(&mut main, |ws, _, cx| {
        assert!(ws.dot_shown());
        assert_eq!(ws.spaces.len(), 2);
        let now = ws.pane_agent(ws.focused_pane().unwrap(), cx).unwrap();
        assert_eq!(now, editor);
        let draft = now.read(cx).composer().read(cx).value().to_string();
        assert_eq!(draft, "unsent");
    });
    assert_eq!(MINIMIZED.load(Ordering::Relaxed), 2);
}
