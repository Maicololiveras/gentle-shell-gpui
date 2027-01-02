//! What the coordinator says and does to another session, in its conversation:
//! who, the words, and the way to that session.

use gentle_core::command_center::{one_line, without_marks};
use gentle_core::transcript::{Item, ToolStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::Value;

use crate::features::remote;
use crate::features::session::SessionView;
use crate::features::workspace::session_ref;
use crate::shared::{language, ui};

/// Letters of a message shown, and its lines; the session has it whole.
const LETTERS: usize = 400;
const LINES: usize = 6;

/// The icon, the key of the title and the words of call `name`.
fn says(name: &str, args: &Value, answer: &Value) -> (IconName, &'static str, Option<String>) {
    let text = |value: &Value| value.as_str().map(str::to_owned);
    match name {
        "session_open" => (
            IconName::Plus,
            "session.coordinated.open",
            text(&args["message"]),
        ),
        "session_message" => (
            IconName::Send,
            "session.coordinated.message",
            text(&args["message"]),
        ),
        "session_answer" => (
            IconName::Check,
            "session.coordinated.answer",
            text(&args["answer"]).or_else(|| args["answer"].as_bool().map(|yes| yes.to_string())),
        ),
        "session_read" => (
            IconName::MessageSquare,
            "session.coordinated.read",
            text(&answer["said"]),
        ),
        "session_stop" => (IconName::CircleStop, "session.coordinated.stop", None),
        "session_sleep" => (IconName::Moon, "session.coordinated.sleep", None),
        _ => (IconName::X, "session.coordinated.close", None),
    }
}

impl SessionView {
    pub(super) fn render_coordinated(
        &self,
        ix: usize,
        item: &Item,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Item::Tool {
            name,
            args,
            status,
            output,
            ..
        } = item
        else {
            return div().into_any_element();
        };
        let failed = *status == ToolStatus::Failed;
        // A note of Gentle Shell may come after it.
        let mut answers = serde_json::Deserializer::from_str(output).into_iter::<Value>();
        let answer = answers.next().and_then(Result::ok).unwrap_or_default();
        let (icon, title, words) = says(name, args, &answer);
        let id = args["session"].as_str().or(answer["session"].as_str());
        // Where the session is: another machine, when the call says so, else
        // the coordinator's own.
        let other = args["machine"].as_str().or(answer["machine"].as_str());
        let own = self.remote_session().map(|own| own.machine.as_str());
        let at = id
            .zip(other.or(own))
            .and_then(|(id, machine)| session_ref(machine, id, cx));
        let machine = other.map(|other| {
            let mut machines = remote::get(cx).into_iter().flat_map(|it| it.machines());
            let named = machines.find(|machine| machine.saved.fingerprint == other);
            named
                .map_or(other, |machine| &machine.saved.name)
                .to_owned()
        });
        let folder = args["folder"].as_str().and_then(|it| it.rsplit('/').next());
        let who = answer["title"]
            .as_str()
            .or(at.as_ref().map(|at| at.title.as_str()))
            .or(folder)
            .unwrap_or_default()
            .to_owned();
        let words = if failed { Some(output.clone()) } else { words };
        let words = words.map(|words| one_line(&without_marks(&words), LETTERS));
        let title = language::text(cx, title).replace("{}", &who);
        let tone = if failed {
            ui::danger()
        } else {
            ui::accent_icon()
        };
        let selector = format!("coordinated:{title}");
        v_flex()
            .id(("coordinated", ix))
            .debug_selector(move || selector)
            .w_full()
            .min_w_0()
            .px_3()
            .py_2()
            .gap_1()
            .rounded_lg()
            .border_1()
            .border_color(ui::border())
            .child(
                h_flex()
                    .gap_2()
                    .text_sm()
                    .child(Icon::new(icon).xsmall().text_color(tone))
                    .child(div().min_w_0().truncate().child(title.clone()))
                    .children(machine.map(|name| {
                        let on = format!("coordinated-machine:{name}");
                        div()
                            .debug_selector(move || on)
                            .flex_none()
                            .text_color(ui::muted())
                            .child(name)
                    })),
            )
            .children(words.map(|words| {
                let said = format!("coordinated-words:{words}");
                div()
                    .debug_selector(move || said)
                    .text_sm()
                    .text_color(ui::muted())
                    .line_clamp(LINES)
                    .child(words)
            }))
            .when_some(at, |card, at| {
                card.role(Role::Button)
                    .aria_label(title)
                    .cursor_pointer()
                    .hover(|s| s.bg(ui::surface_hover()))
                    .on_click(move |_, window, cx| {
                        window.dispatch_action(Box::new(remote::OpenSession(at.clone())), cx)
                    })
            })
            .test_support()
            .into_any_element()
    }
}
