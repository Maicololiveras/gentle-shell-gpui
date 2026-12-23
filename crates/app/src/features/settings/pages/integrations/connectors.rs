//! Local provider labels and explicit, confirmed Pi profile actions.
use super::{Snapshot, Tone, connection, note, section, setting};
use crate::shared::{button::ActionButton, language::text, themes};
use gpui_kit::assets::IconName;
use gpui_kit::component::h_flex;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::*;
use std::collections::BTreeMap;

const KEY: &str = "mcpConnectorBindings";
type Bindings = BTreeMap<String, String>;

struct SaveFailed(bool);
impl Global for SaveFailed {}

fn bindings() -> Option<Bindings> {
    match themes::settings_to_update(&themes::store_path()?)
        .ok()?
        .remove(KEY)
    {
        Some(value) => serde_json::from_value(value).ok(),
        None => Some(Bindings::new()),
    }
}

fn bind(provider: &str, server: Option<&str>, cx: &mut App) {
    save_binding(bindings(), provider, server, cx);
}

fn save_binding(
    current: Option<Bindings>,
    provider: &str,
    server: Option<&str>,
    cx: &mut App,
) -> bool {
    let saved = current.and_then(|mut current| {
        if let Some(server) = server {
            current.insert(provider.to_owned(), server.to_owned());
        } else {
            current.remove(provider);
        }
        themes::write_key(
            &themes::store_path()?,
            KEY,
            serde_json::to_value(current).ok()?,
        )
        .ok()
    });
    cx.set_global(SaveFailed(saved.is_none()));
    cx.refresh_windows();
    saved.is_some()
}

fn servers(snapshot: &Snapshot) -> impl Iterator<Item = &String> {
    snapshot
        .enabled_mcp_servers
        .iter()
        .chain(&snapshot.disabled_mcp_servers)
}

// Only offer literal server names as action targets and local labels.
fn safe_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

// Profile-wide so switching pages or windows cannot submit a second operation.
// Bind feedback to the reviewed server without keeping the URL or credentials.
#[derive(Default)]
struct Operation {
    login: Option<(String, connection::Endpoint)>,
    pending: bool,
    message: Option<(Tone, &'static str)>,
}
impl Global for Operation {}

fn can_link(current: &Bindings, provider: &str, reviewed: Option<&str>) -> bool {
    current.get(provider).map(String::as_str) == reviewed
}

fn busy(cx: &App) -> bool {
    cx.try_global::<Operation>().is_some_and(|op| op.pending)
}

fn status(login: Option<(&str, &connection::Endpoint)>, cx: &App) -> Option<Div> {
    let op = cx.try_global::<Operation>()?;
    let (tone, key) = op.message?;
    let reviewed = op.login.as_ref().map(|(name, ep)| (name.as_str(), ep));
    (login == reviewed).then(|| note(tone, text(cx, key)))
}

enum Request {
    /// URL, linked provider and optional pre-registered OAuth client.
    Register(
        String,
        Option<&'static str>,
        Option<connection::OAuthClient>,
    ),
    Login(connection::Endpoint),
}

pub(crate) fn request_mcp_registration(
    name: String,
    url: String,
    window: &mut Window,
    cx: &mut App,
    still_allowed: impl Fn(&App) -> bool + 'static,
    complete: impl FnOnce(bool) + 'static,
) {
    confirm_checked(
        name,
        Request::Register(url, None, None),
        window,
        cx,
        still_allowed,
        |ok, _| complete(ok),
    );
}

// The client ID is public; the secret is only ever reported as configured.
fn oauth_details(oauth: Option<&connection::OAuthClient>, cx: &App) -> String {
    let Some(client) = oauth else {
        return String::new();
    };
    let mut details = format!(
        "\n{}: {}",
        text(cx, "settings.connector.oauth_client"),
        client.id
    );
    if client.has_secret() {
        details = details + "\n" + &text(cx, "settings.connector.oauth_secret_set");
    }
    details
}

fn confirm(name: String, request: Request, window: &mut Window, cx: &mut App) {
    confirm_checked(name, request, window, cx, |_| true, |_, _| {});
}

fn confirm_checked(
    name: String,
    request: Request,
    window: &mut Window,
    cx: &mut App,
    still_allowed: impl Fn(&App) -> bool + 'static,
    complete: impl FnOnce(bool, &mut App) + 'static,
) {
    if busy(cx) || !still_allowed(cx) {
        complete(false, cx);
        return;
    }
    let reviewed = match &request {
        Request::Register(_, Some(provider), _) => {
            let Some(current) = bindings() else {
                complete(false, cx);
                return;
            };
            current.get(*provider).cloned()
        }
        _ => None,
    };
    let (title, action, details) = match &request {
        Request::Register(url, provider, oauth) => {
            if !connection::validate(&name, url) {
                cx.set_global(Operation {
                    message: Some((Tone::Danger, "settings.mcp.invalid_address")),
                    ..Default::default()
                });
                cx.refresh_windows();
                complete(false, cx);
                return;
            }
            (
                "settings.connector.confirm_register",
                "settings.connector.register",
                match provider {
                    Some(key) => {
                        let change = match &reviewed {
                            Some(old) if safe_name(old) => format!("{old} → {name}"),
                            Some(_) => {
                                complete(false, cx);
                                return;
                            }
                            None => name.clone(),
                        };
                        format!(
                            "{} {key}\n{change}\n{url}",
                            text(cx, "settings.connector.link_confirm")
                        )
                    }
                    None => format!("{name}\n{url}"),
                } + &oauth_details(oauth.as_ref(), cx),
            )
        }
        Request::Login(endpoint) => (
            "settings.connector.confirm_login",
            "settings.connector.login",
            format!("{name}\nhttps://{}", endpoint.host),
        ),
    };
    let agent = pi_rpc::resolve_homes().agent;
    let details = format!("{details}\n\n{}", agent.display());
    let answer = window.prompt(
        PromptLevel::Warning,
        &text(cx, title),
        Some(&details),
        &[
            PromptButton::cancel(text(cx, "settings.connector.cancel")),
            PromptButton::ok(text(cx, action)),
        ],
        cx,
    );
    cx.set_global(Operation {
        login: match &request {
            Request::Login(endpoint) => Some((name.clone(), endpoint.clone())),
            Request::Register(..) => None,
        },
        pending: true,
        message: Some((Tone::Info, "settings.connector.wait")),
    });
    cx.refresh_windows();
    cx.spawn(async move |cx| {
        if !matches!(answer.await, Ok(1)) || !cx.update(|cx| still_allowed(cx)) {
            cx.update(|cx| {
                complete(false, cx);
                cx.set_global(Operation::default());
                cx.refresh_windows();
            });
            return;
        }
        cx.update(|cx| {
            cx.global_mut::<Operation>().message = Some((Tone::Info, "settings.connector.pending"));
            cx.refresh_windows();
        });
        let registering = matches!(request, Request::Register(..));
        let link = match &request {
            Request::Register(_, Some(provider), _) => Some((*provider, name.clone())),
            _ => None,
        };
        let result = cx
            .background_executor()
            .spawn(async move {
                match request {
                    Request::Register(url, _, oauth) => {
                        connection::register(&agent, &name, &url, oauth.as_ref())
                            .map(|()| "settings.connector.registered")
                    }
                    Request::Login(endpoint) => connection::login(&agent, &name, &endpoint)
                        .map(|()| "settings.connector.connected"),
                }
            })
            .await;
        cx.update(|cx| {
            let op = cx.global_mut::<Operation>();
            op.pending = false;
            op.message = Some(match result {
                Ok(key) => (Tone::Success, key),
                Err(key) if key == connection::LOGIN_PENDING => (Tone::Warning, key),
                Err(key) => (Tone::Danger, key),
            });
            if result.is_ok()
                && let Some((provider, name)) = link
            {
                let current =
                    bindings().filter(|current| can_link(current, provider, reviewed.as_deref()));
                if !save_binding(current, provider, Some(&name), cx) {
                    cx.global_mut::<Operation>().message =
                        Some((Tone::Danger, "settings.connector.partial"));
                }
            }
            super::super::super::finish_mcp(result.is_ok(), registering, cx);
            complete(result.is_ok(), cx);
            cx.refresh_windows();
        });
    })
    .detach();
}

#[derive(IntoElement)]
pub(super) struct Registration(pub Option<&'static str>);

fn defaults(provider: &str) -> (&'static str, &'static str) {
    match provider {
        "gmail" => (
            "https://gmailmcp.googleapis.com/mcp/v1",
            "settings.connector.google_hint",
        ),
        "google-calendar" => (
            "https://calendarmcp.googleapis.com/mcp/v1",
            "settings.connector.google_hint",
        ),
        "google-drive" => (
            "https://drivemcp.googleapis.com/mcp/v1",
            "settings.connector.google_hint",
        ),
        "slack" => ("https://mcp.slack.com/mcp", "settings.connector.slack_hint"),
        "teams" | "onedrive" | "outlook" => ("", "settings.connector.ms_hint"),
        _ => ("", "settings.connector.endpoint"),
    }
}

impl RenderOnce for Registration {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let provider = self.0.unwrap_or("");
        let (url, help) = defaults(provider);
        let initial = if provider == "custom" { "" } else { provider };
        let oauth_help = match provider {
            "gmail" | "google-calendar" | "google-drive" => "settings.connector.oauth_google_hint",
            "slack" => "settings.connector.oauth_slack_hint",
            _ => "settings.connector.oauth_hint",
        };
        let fields =
            window.use_keyed_state(format!("connector-fields-{provider}"), cx, |window, cx| {
                [
                    ("settings.connector.name", initial, false),
                    ("settings.connector.url", url, false),
                    ("settings.connector.oauth_client_id", "", false),
                    ("settings.connector.oauth_client_secret", "", true),
                ]
                .map(|(key, value, secret)| {
                    cx.new(|cx| {
                        InputState::new(window, cx)
                            .masked(secret)
                            .placeholder(text(cx, key))
                            .default_value(value)
                    })
                })
            });
        let [name, url, client_id, client_secret] = fields.read(cx).clone();
        section(IconName::Settings, text(cx, "settings.connector.register"))
            .child(note(Tone::Info, text(cx, help)))
            .child(
                div()
                    .debug_selector(|| "connector-name".into())
                    .child(Input::new(&name)),
            )
            .child(
                div()
                    .debug_selector(|| "connector-url".into())
                    .child(Input::new(&url)),
            )
            .child(note(Tone::Info, text(cx, oauth_help)))
            .child(
                div()
                    .debug_selector(|| "connector-oauth-id".into())
                    .child(Input::new(&client_id)),
            )
            .child(
                div()
                    .debug_selector(|| "connector-oauth-secret".into())
                    .child(Input::new(&client_secret)),
            )
            .child(
                h_flex().child(
                    ActionButton::new("connector-register")
                        .debug_selector(|| "connector-register".to_owned())
                        .label(text(cx, "settings.connector.register"))
                        .disabled(busy(cx))
                        .on_click(move |_, window, cx| {
                            let oauth = connection::OAuthClient::new(
                                &client_id.read(cx).value(),
                                &client_secret.read(cx).value(),
                            );
                            let oauth = match oauth {
                                Ok(oauth) => oauth,
                                Err(key) => {
                                    if !busy(cx) {
                                        cx.set_global(Operation {
                                            message: Some((Tone::Danger, key)),
                                            ..Default::default()
                                        });
                                        cx.refresh_windows();
                                    }
                                    return;
                                }
                            };
                            // Never keep OAuth credentials once the attempt ends.
                            let handle = window.window_handle();
                            let fields = [client_id.clone(), client_secret.clone()];
                            confirm_checked(
                                name.read(cx).value().to_string(),
                                Request::Register(url.read(cx).value().to_string(), self.0, oauth),
                                window,
                                cx,
                                |_| true,
                                move |_, cx| {
                                    cx.defer(move |cx| {
                                        let _ = handle.update(cx, |_, window, cx| {
                                            for field in fields {
                                                field.update(cx, |field, cx| {
                                                    field.set_value("", window, cx)
                                                });
                                            }
                                        });
                                    })
                                },
                            );
                        }),
                ),
            )
            .children(status(None, cx))
    }
}

pub(super) fn setup(snapshot: &Snapshot, cx: &App) -> Div {
    let mut panel = section(IconName::Settings, text(cx, "settings.connector.title"))
        .child(note(Tone::Info, text(cx, "settings.connector.guide")));
    let Some(current) = bindings() else {
        return panel.child(note(
            Tone::Danger,
            text(cx, "settings.connector.unavailable"),
        ));
    };
    if cx.try_global::<SaveFailed>().is_some_and(|error| error.0) {
        panel = panel.child(note(Tone::Danger, text(cx, "settings.connector.failed")));
    }
    for (provider, label) in [
        ("gmail", "settings.connector.gmail"),
        ("outlook", "settings.connector.outlook"),
        ("google-calendar", "settings.connector.calendar"),
        ("google-drive", "settings.connector.drive"),
        ("onedrive", "settings.connector.onedrive"),
        ("teams", "settings.connector.teams"),
        ("slack", "settings.connector.slack"),
        ("custom", "settings.connector.custom"),
    ] {
        panel = panel.child(provider_row(
            snapshot,
            provider,
            label,
            current.get(provider).map(String::as_str),
            cx,
        ));
    }
    panel
}

pub(super) fn provider_row(
    snapshot: &Snapshot,
    provider: &'static str,
    label: &'static str,
    selected: Option<&str>,
    cx: &App,
) -> Div {
    let names: Vec<_> = servers(snapshot)
        .filter(|name| safe_name(name))
        .cloned()
        .collect();
    let mut controls = h_flex().min_w_0().gap_2().flex_wrap();
    let hint = if let Some(name) = selected {
        if names.iter().any(|candidate| candidate == name) {
            name.to_owned()
        } else {
            text(cx, "settings.connector.missing")
        }
    } else if names.iter().any(|name| name == provider) {
        text(cx, "settings.connector.taken")
    } else {
        text(cx, "settings.connector.unconfigured")
    };
    if !names.is_empty() || selected.is_some() {
        let selected = selected.map(str::to_owned);
        controls = controls.child(
            ActionButton::new(format!("connector-bind-{provider}"))
                .secondary()
                .small()
                .dropdown_caret(true)
                .label(text(cx, "settings.connector.bind"))
                .dropdown_menu(move |menu, _, cx| {
                    let mut menu = menu.item(
                        PopupMenuItem::new(text(cx, "settings.connector.clear"))
                            .checked(selected.is_none())
                            .on_click(move |_, _, cx| bind(provider, None, cx)),
                    );
                    for name in &names {
                        let name = name.clone();
                        menu = menu.item(
                            PopupMenuItem::new(name.clone())
                                .checked(selected.as_ref() == Some(&name))
                                .on_click(move |_, _, cx| bind(provider, Some(&name), cx)),
                        );
                    }
                    menu
                }),
        );
    }
    let login = selected.and_then(|name| {
        snapshot
            .oauth_mcp_servers
            .get(name)
            .map(|endpoint| (name.to_owned(), endpoint.clone()))
    });
    div().child(div().id(format!("provider-{provider}")).child(ProviderRow {
        provider,
        label,
        hint,
        controls,
        login,
    }))
}

#[derive(IntoElement)]
struct ProviderRow {
    provider: &'static str,
    label: &'static str,
    hint: String,
    controls: Div,
    login: Option<(String, connection::Endpoint)>,
}

fn setup_steps(provider: &str, label: &str, cx: &App) -> Div {
    let (prepare, troubleshoot) = match provider {
        "gmail" | "google-calendar" | "google-drive" => (
            "settings.connector.steps_google",
            "settings.connector.steps_google_denied",
        ),
        "teams" | "onedrive" | "outlook" => (
            "settings.connector.steps_microsoft",
            "settings.connector.steps_microsoft_denied",
        ),
        "slack" => (
            "settings.connector.steps_slack",
            "settings.connector.steps_slack_denied",
        ),
        _ => (
            "settings.connector.steps_custom",
            "settings.connector.steps_custom_error",
        ),
    };
    let instructions = [
        text(cx, "settings.connector.steps_existing"),
        text(cx, prepare).replace("{service}", label),
        text(cx, "settings.connector.steps_register"),
        text(cx, "settings.connector.steps_connect"),
    ];
    gpui_kit::component::v_flex()
        .min_w_0()
        .gap_2()
        .child(note(Tone::Info, instructions.join("\n\n")))
        .child(note(Tone::Warning, text(cx, troubleshoot)))
}

impl RenderOnce for ProviderRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let provider = self.provider;
        let expanded = window.use_keyed_state("configure-provider", cx, |_, _| false);
        let open = *expanded.read(cx);
        let steps = window.use_keyed_state("provider-steps", cx, |_, _| false);
        let show_steps = *steps.read(cx);
        let mut controls = self.controls.child(
            ActionButton::new(format!("connector-steps-{provider}"))
                .debug_selector(move || format!("connector-steps-{provider}"))
                .small()
                .secondary()
                .label(text(
                    cx,
                    if show_steps {
                        "settings.connector.hide_steps"
                    } else {
                        "settings.connector.steps"
                    },
                ))
                .on_click(move |_, _, cx| {
                    steps.update(cx, |value, cx| {
                        *value = !*value;
                        cx.notify();
                    });
                    cx.refresh_windows();
                }),
        );
        if let Some((name, endpoint)) = self.login {
            controls = controls.child(
                ActionButton::new(format!("provider-login-{provider}"))
                    .small()
                    .label(text(cx, "settings.connector.login"))
                    .disabled(busy(cx))
                    .on_click(move |_, window, cx| {
                        confirm(name.clone(), Request::Login(endpoint.clone()), window, cx)
                    }),
            );
        }
        controls = controls.child(
            ActionButton::new(format!("connector-configure-{provider}"))
                .debug_selector(move || format!("connector-configure-{provider}"))
                .small()
                .secondary()
                .disabled(busy(cx))
                .label(text(
                    cx,
                    if open {
                        "settings.connector.cancel"
                    } else {
                        "settings.connector.configure"
                    },
                ))
                .on_click(move |_, _, cx| {
                    expanded.update(cx, |value, cx| {
                        *value = !*value;
                        cx.notify();
                    });
                    cx.refresh_windows();
                }),
        );
        gpui_kit::component::v_flex()
            .child(setting(
                text(cx, self.label),
                Some(self.hint.into()),
                controls,
            ))
            .children(show_steps.then(|| setup_steps(provider, &text(cx, self.label), cx)))
            .children(open.then_some(Registration(Some(provider))))
    }
}

pub(super) fn inventory(snapshot: &Snapshot, cx: &App) -> Div {
    let mut panel = section(IconName::Bot, text(cx, "settings.integrations.mcp.section"))
        .child(note(Tone::Info, text(cx, "settings.integrations.mcp.note")));
    if snapshot.mcp_unreadable {
        return panel.child(note(Tone::Danger, text(cx, "settings.mcp.unreadable")));
    }
    if servers(snapshot).next().is_none() {
        return panel.child(note(Tone::Info, text(cx, "settings.mcp.empty")));
    }
    for (index, name) in servers(snapshot).enumerate() {
        let state = if index >= snapshot.enabled_mcp_servers.len() {
            "settings.integrations.mcp.disabled"
        } else if snapshot.local_mcp_servers.contains(name) {
            "settings.mcp.local"
        } else if snapshot.oauth_mcp_servers.contains_key(name) {
            "settings.integrations.mcp.enabled"
        } else {
            "settings.mcp.external"
        };
        let mut controls = h_flex().min_w_0().gap_2().flex_wrap();
        let mut feedback = None;
        if !safe_name(name) {
            controls = controls.child(text(cx, "settings.connector.manual"));
        } else if index < snapshot.enabled_mcp_servers.len()
            && let Some(endpoint) = snapshot.oauth_mcp_servers.get(name).cloned()
        {
            feedback = status(Some((name, &endpoint)), cx);
            let server = name.clone();
            controls = controls.child(
                ActionButton::new(format!("connector-connect-{index}"))
                    .debug_selector(move || format!("connector-connect-{index}"))
                    .small()
                    .secondary()
                    .label(text(cx, "settings.connector.login"))
                    .disabled(busy(cx))
                    .on_click(move |_, window, cx| {
                        confirm(server.clone(), Request::Login(endpoint.clone()), window, cx)
                    }),
            );
        }
        panel = panel
            .child(setting(name.clone(), Some(text(cx, state).into()), controls).py_1())
            .children(feedback);
    }
    if !snapshot.oauth_mcp_servers.is_empty() {
        panel = panel.child(note(Tone::Info, text(cx, "settings.connector.auth")));
    }
    panel
}

#[cfg(test)]
mod tests {
    use super::{Bindings, Operation, Snapshot, Tone, can_link, connection, inventory, text};
    use gpui_kit::{AppContext, Context, IntoElement, Render, TestAppContext, Window};

    #[gpui::test]
    fn login_status_does_not_follow_a_replaced_server(cx: &mut TestAppContext) {
        struct Inventory(Snapshot);
        impl Render for Inventory {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                inventory(&self.0, cx)
            }
        }

        let reviewed = connection::Endpoint::new("mail", "https://example.org/a").unwrap();
        let replacement = connection::Endpoint::new("mail", "https://example.org/b").unwrap();
        let selector = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::shared::language::use_for_test("en", cx);
            let key = "settings.connector.connected";
            cx.set_global(Operation {
                login: Some(("mail".into(), reviewed.clone())),
                pending: false,
                message: Some((Tone::Success, key)),
            });
            format!("remote-error-detail:{}", text(cx, key)).leak()
        });
        for (name, endpoint, enabled, visible) in [
            ("mail", Some(reviewed.clone()), true, true),
            ("mail", Some(replacement), true, false),
            ("mail", None, true, false),
            ("mail", Some(reviewed.clone()), false, false),
            ("other", Some(reviewed), true, false),
        ] {
            let mut snapshot = Snapshot::default();
            if enabled {
                snapshot.enabled_mcp_servers.push(name.into());
            } else {
                snapshot.disabled_mcp_servers.push(name.into());
            }
            if let Some(endpoint) = endpoint {
                snapshot.oauth_mcp_servers.insert(name.into(), endpoint);
            }
            let (_, window) = cx.add_window_view(|window, cx| {
                let view = cx.new(|_| Inventory(snapshot));
                gpui_kit::base::Root::new(view, window, cx)
            });
            window.run_until_parked();
            assert_eq!(window.debug_bounds(selector).is_some(), visible);
        }
    }

    #[test]
    fn connector_link_requires_the_reviewed_binding() {
        for name in ["old-mail", "deleted-mail"] {
            let current = Bindings::from([("gmail".into(), name.into())]);
            assert!(can_link(&current, "gmail", Some(name)));
            assert!(!can_link(&current, "gmail", Some("different")));
            assert!(!can_link(&current, "gmail", None));
        }
        assert!(can_link(&Bindings::new(), "gmail", None));
    }
}
