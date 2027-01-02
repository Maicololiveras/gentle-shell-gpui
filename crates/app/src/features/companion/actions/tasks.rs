//! Internal extension hooks only. No model tools or consent prompts.
use super::{App, Deserialize, DotReply, DotRequest, Instant, json};
use crate::features::memory::dot_note;
use gpui_kit::AppContext;
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum TaskMemory {
    RecallDot { query: String },
    RememberDot { summary: String },
}

impl TaskMemory {
    pub(super) fn valid(&self) -> bool {
        match self {
            Self::RecallDot { query } => dot_note::safe_query(query),
            Self::RememberDot { summary } => dot_note::safe_summary(summary),
        }
    }

    pub(super) fn dispatch(
        self,
        request: Arc<DotRequest>,
        reply: DotReply,
        expires: Instant,
        dedicated_only: bool,
        current: impl Fn(&App) -> bool + 'static,
        cx: &mut App,
    ) {
        cx.spawn(async move |cx| {
            let result = async {
                if !cx.update(|cx| current(cx)) {
                    return None;
                }
                match self {
                    Self::RecallDot { query } => {
                        let peer = request.clone();
                        let recall = cx
                            .background_spawn(async move {
                                dot_note::recall(&query, || peer.is_live(expires))
                            })
                            .await?;
                        let memories = match recall {
                            dot_note::Recall::Ready(memories) => memories,
                            dot_note::Recall::Global(_) if dedicated_only => Vec::new(),
                            dot_note::Recall::Global(search) => {
                                if !cx.update(|cx| current(cx)) {
                                    return None;
                                }
                                cx.background_spawn(async move {
                                    search.fetch(|| request.is_live(expires))
                                })
                                .await?
                            }
                        };
                        Some(json!({"ok":true,"memories":memories}))
                    }
                    Self::RememberDot { summary } => {
                        let peer = request.clone();
                        let registration = cx
                            .background_spawn(async move {
                                peer.is_live(expires).then(dot_note::register)?
                            })
                            .await?;
                        // Privacy or attachment can change during registration.
                        if !cx.update(|cx| current(cx)) {
                            return None;
                        }
                        cx.background_spawn(async move {
                            request.is_live(expires) && registration.remember(&summary)
                        })
                        .await
                        .then(|| json!({"ok":true}))
                    }
                }
            }
            .await;
            cx.update(|cx| {
                let answer = result
                    .filter(|_| current(cx))
                    .unwrap_or_else(|| json!({"ok":false}));
                let _ = reply.send(answer);
            });
        })
        .detach();
    }
}
