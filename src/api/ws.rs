use std::sync::Arc;

use axum::{
    extract::{
        Path as UrlPath, Query, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{ApiError, require_session};
use crate::{
    chat::{ChatEvent, attachments::{self, ImageInput}},
    session::{AppEvent, Session},
    shell::{Shell, ShellEvent},
    state::AppState,
};

fn json_msg(v: &impl serde::Serialize) -> Message {
    Message::Text(serde_json::to_string(v).unwrap().into())
}

pub async fn events_ws(State(st): State<AppState>, up: WebSocketUpgrade) -> Response {
    up.on_upgrade(move |socket| handle_events(socket, st))
}

async fn handle_events(mut socket: WebSocket, st: AppState) {
    tracing::debug!("events ws connected");
    let mut rx = st.subscribe();
    let snapshot = || json_msg(&AppEvent::Snapshot { sessions: st.snapshot() });
    if socket.send(snapshot()).await.is_err() {
        return;
    }
    loop {
        tokio::select! {
            ev = rx.recv() => {
                let msg = match ev {
                    Ok(ev) => json_msg(&ev),
                    Err(RecvError::Lagged(_)) => snapshot(),
                    Err(RecvError::Closed) => break,
                };
                if socket.send(msg).await.is_err() { break; }
            }
            msg = socket.recv() => match msg {
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                Some(Ok(_)) => {}
            },
            _ = st.shutdown.cancelled() => {
                let _ = socket.send(Message::Close(None)).await;
                break;
            }
        }
    }
    tracing::debug!("events ws closed");
}

#[derive(Deserialize, Clone, Copy)]
pub struct SizeQuery {
    cols: Option<u16>,
    rows: Option<u16>,
}

impl SizeQuery {
    fn get(self) -> Option<(u16, u16)> {
        match (self.cols, self.rows) {
            (Some(c), Some(r)) if c > 0 && r > 0 => Some((c, r)),
            _ => None,
        }
    }
}

pub async fn shell_ws(
    State(st): State<AppState>,
    UrlPath(id): UrlPath<Uuid>,
    Query(size): Query<SizeQuery>,
    up: WebSocketUpgrade,
) -> Response {
    let lines = st.config.scrollback_lines;
    let shell = match require_session(&st, &id).and_then(|s| s.shell(lines).map_err(ApiError::internal)) {
        Ok(sh) => sh,
        Err(e) => return e.into_response(),
    };
    up.on_upgrade(move |socket| handle_shell(socket, id, shell, size.get(), st.shutdown.clone()))
}

pub async fn chat_ws(
    State(st): State<AppState>,
    UrlPath(id): UrlPath<Uuid>,
    up: WebSocketUpgrade,
) -> Response {
    match require_session(&st, &id) {
        // Prompts may carry base64 images, well above the default frame cap.
        Ok(s) => up
            .max_message_size(CHAT_WS_MAX_MESSAGE)
            .max_frame_size(CHAT_WS_MAX_MESSAGE)
            .on_upgrade(move |socket| handle_chat(socket, s, st)),
        Err(e) => e.into_response(),
    }
}

const CHAT_WS_MAX_MESSAGE: usize =
    attachments::MAX_IMAGES_PER_PROMPT * attachments::MAX_IMAGE_BYTES * 4 / 3 + 4 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ChatWsIn {
    Prompt {
        #[serde(default)]
        text: String,
        #[serde(default)]
        images: Vec<ImageInput>,
        model: Option<String>,
        effort: Option<String>,
        mode: Option<String>,
    },
    Cancel,
    Config {
        model: Option<String>,
        effort: Option<String>,
        mode: Option<String>,
    },
}

async fn handle_chat(mut socket: WebSocket, s: Arc<Session>, st: AppState) {
    tracing::debug!(id = %s.id, "chat ws connected");
    let (snapshot, mut rx) = s.chat.attach().await;
    if socket.send(json_msg(&snapshot)).await.is_err() {
        return;
    }

    loop {
        tokio::select! {
            ev = rx.recv() => match ev {
                Ok(out) => {
                    if socket.send(json_msg(&out)).await.is_err() { break; }
                }
                Err(RecvError::Lagged(_)) => {
                    let (snap, _) = s.chat.attach().await;
                    if socket.send(json_msg(&snap)).await.is_err() { break; }
                }
                Err(RecvError::Closed) => break,
            },
            msg = socket.recv() => match msg {
                Some(Ok(Message::Text(t))) => {
                    match serde_json::from_str::<ChatWsIn>(t.as_str()) {
                        Ok(ChatWsIn::Prompt { text, images, model, effort, mode }) => {
                            let images = match attachments::decode_images(images) {
                                Ok(images) => images,
                                Err(message) => {
                                    s.chat.emit(ChatEvent::Error { turn_id: None, message }).await;
                                    continue;
                                }
                            };
                            let prompt_for_name = text.clone();
                            match s.clone().send_chat_prompt(
                                st.config.home.clone(),
                                &st.config.attachments,
                                text,
                                images,
                                model,
                                effort,
                                mode,
                            ) {
                                Ok(_) => {
                                    super::sessions::maybe_auto_name_chat(st.clone(), s.clone(), prompt_for_name);
                                }
                                Err(err) => {
                                    s.chat.emit(ChatEvent::Error { turn_id: None, message: err.into() }).await;
                                }
                            }
                        }
                        Ok(ChatWsIn::Cancel) => {
                            s.cancel_chat();
                        }
                        Ok(ChatWsIn::Config { model, effort, mode }) => {
                            s.chat.set_config(model, effort, mode);
                        }
                        Err(e) => {
                            tracing::debug!(id = %s.id, "invalid chat ws msg: {e}");
                        }
                    }
                }
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                Some(Ok(_)) => {}
            },
            _ = st.shutdown.cancelled() => {
                let _ = socket.send(Message::Close(None)).await;
                break;
            }
        }
    }
    tracing::debug!(id = %s.id, "chat ws closed");
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Control {
    Resize { cols: u16, rows: u16 },
}

async fn handle_shell(
    mut socket: WebSocket,
    session_id: Uuid,
    shell: Arc<Shell>,
    size: Option<(u16, u16)>,
    shutdown: CancellationToken,
) {
    tracing::debug!(id = %session_id, "shell ws connected");
    if let Some((cols, rows)) = size
        && shell.running()
    {
        let _ = shell.resize(cols, rows);
    }
    let (snapshot, exit_code, mut rx) = shell.attach();
    if socket.send(Message::Binary(snapshot)).await.is_err() {
        return;
    }
    if let Some(code) = exit_code {
        let _ = socket.send(json_msg(&serde_json::json!({ "type": "exit", "code": code }))).await;
        return;
    }

    loop {
        tokio::select! {
            ev = rx.recv() => match ev {
                Ok(ShellEvent::Data(b)) => {
                    if socket.send(Message::Binary(b)).await.is_err() { break; }
                }
                Ok(ShellEvent::Exited(code)) => {
                    let _ = socket.send(json_msg(&serde_json::json!({ "type": "exit", "code": code }))).await;
                    break;
                }
                Err(RecvError::Lagged(n)) => {
                    tracing::warn!(id = %session_id, skipped = n, "shell ws lagging, closing it");
                    break;
                }
                Err(RecvError::Closed) => break,
            },
            msg = socket.recv() => match msg {
                Some(Ok(Message::Binary(b))) => { let _ = shell.write(&b); }
                Some(Ok(Message::Text(t))) => {
                    if let Ok(Control::Resize { cols, rows }) = serde_json::from_str(t.as_str()) {
                        let _ = shell.resize(cols, rows);
                    }
                }
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                Some(Ok(_)) => {}
            },
            _ = shutdown.cancelled() => {
                let _ = socket.send(Message::Close(None)).await;
                break;
            }
        }
    }
    tracing::debug!(id = %session_id, "shell ws closed");
}
