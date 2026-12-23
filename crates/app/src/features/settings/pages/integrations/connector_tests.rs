use super::connectors::{Registration, inventory, provider_row};
use super::{Snapshot, language};
use gpui_kit::{
    AppContext, Context, IntoElement, Modifiers, ParentElement, Render, TestAppContext, Window,
};

#[gpui::test]
fn dot_connector_refresh_only_after_success(cx: &mut TestAppContext) {
    use crate::features::settings::{McpRegistered, finish_mcp, mcp_generation};

    cx.update(|cx| {
        finish_mcp(false, false, cx);
        finish_mcp(false, true, cx);
        assert_eq!(mcp_generation(cx), 0);
        assert!(!cx.has_global::<McpRegistered>());

        finish_mcp(true, false, cx);
        assert_eq!(mcp_generation(cx), 1);
        assert!(!cx.has_global::<McpRegistered>());

        finish_mcp(true, true, cx);
        assert_eq!(mcp_generation(cx), 2);
        assert!(cx.has_global::<McpRegistered>());
    });
}

#[gpui::test]
fn connector_registration_only_prompts_for_a_valid_endpoint(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
        language::use_for_test("en", cx);
    });
    let (_root, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|_| Form);
        gpui_kit::base::Root::new(view, window, cx)
    });
    cx.run_until_parked();
    let submit = cx.debug_bounds("connector-register").unwrap();
    cx.simulate_click(submit.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    for (id, value) in [
        ("connector-name", "work-mail_2"),
        ("connector-url", "https://mcp.example.org/v1/tools"),
    ] {
        let field = cx.debug_bounds(id).unwrap();
        cx.simulate_click(field.center(), Modifiers::none());
        cx.simulate_input(value);
        cx.run_until_parked();
    }
    assert!(!cx.has_pending_prompt());
    let submit = cx.debug_bounds("connector-register").unwrap();
    cx.simulate_click(submit.center(), Modifiers::none());
    cx.run_until_parked();
    let (_, details) = cx.pending_prompt().unwrap();
    assert!(details.starts_with("work-mail_2\nhttps://mcp.example.org/v1/tools\n\n"));
    let cancel = cx.update(|_, cx| language::text(cx, "settings.connector.cancel"));
    cx.simulate_prompt_answer(&cancel);
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
}

fn fill(cx: &mut gpui_kit::VisualTestContext, fields: &[(&'static str, &str)]) {
    for (id, value) in fields {
        let field = cx.debug_bounds(id).unwrap();
        cx.simulate_click(field.center(), Modifiers::none());
        cx.simulate_input(value);
        cx.run_until_parked();
    }
    let submit = cx.debug_bounds("connector-register").unwrap();
    cx.simulate_click(submit.center(), Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn connector_registration_confirms_an_oauth_client_without_revealing_its_secret(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
        language::use_for_test("en", cx);
    });
    let endpoint = [
        ("connector-name", "work-mail_2"),
        ("connector-url", "https://mcp.example.org/v1/tools"),
    ];
    let secret = "GOCSPX-do-not-show";
    for rejected in [
        &[("connector-oauth-secret", secret)][..],
        &[
            ("connector-oauth-id", "123-abc.apps.googleusercontent.com"),
            ("connector-oauth-secret", "!echo secret"),
        ],
        &[("connector-oauth-id", "bad id")],
    ] {
        let (_root, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|_| Form);
            gpui_kit::base::Root::new(view, window, cx)
        });
        cx.run_until_parked();
        fill(cx, &[&endpoint[..], rejected].concat());
        assert!(!cx.has_pending_prompt());
    }
    let (_root, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|_| Form);
        gpui_kit::base::Root::new(view, window, cx)
    });
    cx.run_until_parked();
    fill(
        cx,
        &[
            &endpoint[..],
            &[
                ("connector-oauth-id", "123-abc.apps.googleusercontent.com"),
                ("connector-oauth-secret", secret),
            ],
        ]
        .concat(),
    );
    let (_, details) = cx.pending_prompt().unwrap();
    assert!(details.contains("OAuth client: 123-abc.apps.googleusercontent.com"));
    assert!(details.contains("Secret: configured"));
    assert!(!details.contains(secret), "{details}");
    let cancel = cx.update(|_, cx| language::text(cx, "settings.connector.cancel"));
    cx.simulate_prompt_answer(&cancel);
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    // Both OAuth inputs are empty again: a kept secret without its ID would
    // be rejected before the dialog, a kept ID would be listed in it.
    fill(cx, &[]);
    let (_, details) = cx.pending_prompt().unwrap();
    assert!(details.starts_with("work-mail_2\nhttps://mcp.example.org/v1/tools\n\n"));
    assert!(
        !details.contains("OAuth") && !details.contains("Secret"),
        "{details}"
    );
    cx.simulate_prompt_answer(&cancel);
    cx.run_until_parked();
    // Accepting also clears them. Tests have no data directory, so the Pi
    // command is never resolved and no profile is touched.
    fill(
        cx,
        &[
            ("connector-oauth-id", "123-abc.apps.googleusercontent.com"),
            ("connector-oauth-secret", secret),
        ],
    );
    let register = cx.update(|_, cx| language::text(cx, "settings.connector.register"));
    cx.simulate_prompt_answer(&register);
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    fill(cx, &[]);
    let (_, details) = cx.pending_prompt().unwrap();
    assert!(
        !details.contains("OAuth") && !details.contains("Secret"),
        "{details}"
    );
    cx.simulate_prompt_answer(&cancel);
    cx.run_until_parked();
}

struct Form;

impl Render for Form {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Registration(None)
    }
}

#[gpui::test]
fn connector_steps_explain_google_denial_without_starting_sign_in(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
        language::use_for_test("es", cx);
    });
    let (_root, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|_| Fixture);
        gpui_kit::base::Root::new(view, window, cx)
    });
    cx.run_until_parked();
    let warning = "remote-error-detail:Error 403 (access_denied): si la aplicación está en pruebas, abre Google Auth Platform → Público → Usuarios de prueba en el proyecto del cliente. Añade el correo exacto de la cuenta, guarda y vuelve a elegir Conectar con esa cuenta. Si no administras el proyecto, pide al responsable que te añada.";
    assert!(cx.debug_bounds(warning).is_none());
    for visible in [true, false] {
        let button = cx.debug_bounds("connector-steps-gmail").unwrap();
        cx.simulate_click(button.center(), Modifiers::none());
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds(warning).is_some(), visible);
        assert!(cx.debug_bounds("connector-configure-gmail").is_some());
        assert!(cx.debug_bounds("connector-register").is_none());
        assert!(!cx.has_pending_prompt());
    }
}

#[gpui::test]
fn connector_steps_pending_sign_in_routes_back_to_settings(cx: &mut TestAppContext) {
    cx.update(|cx| {
        for (locale, action) in [("en", "Connect"), ("es", "Conectar")] {
            language::use_for_test(locale, cx);
            let message = language::text(cx, "settings.connector.login_pending");
            assert!(!message.contains("/mcp"));
            assert!(message.contains(action));
        }
    });
}

struct Fixture;

impl Render for Fixture {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let snapshot = Snapshot {
            enabled_mcp_servers: vec!["work-mail_2".into(), "bad;command".into(), "local".into()],
            disabled_mcp_servers: vec!["gmail".into(), "--all".into()],
            oauth_mcp_servers: ["work-mail_2", "bad;command", "gmail"]
                .map(|name| {
                    (
                        name.to_owned(),
                        super::connection::Endpoint::new("mail", "https://example.invalid/mcp")
                            .unwrap(),
                    )
                })
                .into(),
            ..Default::default()
        };
        let mut panel = inventory(&snapshot, cx);
        for (provider, binding) in [
            ("custom", None),
            ("gmail", None),
            ("outlook", Some(snapshot.enabled_mcp_servers[0].as_str())),
        ] {
            panel = panel.child(provider_row(
                &snapshot,
                provider,
                "settings.connector.custom",
                binding,
                cx,
            ));
        }
        panel
    }
}

#[gpui::test]
fn connector_requires_confirmation_only_for_safe_enabled_oauth_servers(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
        language::use_for_test("en", cx);
    });
    let (_root, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|_| Fixture);
        gpui_kit::base::Root::new(view, window, cx)
    });
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    for id in [
        "connector-connect-1",
        "connector-connect-2",
        "connector-connect-3",
        "connector-connect-4",
        "connector-add-custom",
        "connector-add-gmail",
        "connector-add-outlook",
    ] {
        assert!(cx.debug_bounds(id).is_none());
    }
    for id in [
        "connector-configure-custom",
        "connector-configure-gmail",
        "connector-configure-outlook",
    ] {
        assert!(cx.debug_bounds(id).is_some(), "missing {id}");
    }
    let button = cx.debug_bounds("connector-connect-0").unwrap();
    cx.simulate_click(button.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    let cancel = cx.update(|_, cx| language::text(cx, "settings.connector.cancel"));
    cx.simulate_prompt_answer(&cancel);
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    cx.simulate_click(button.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer(&cancel);
    cx.run_until_parked();
}
