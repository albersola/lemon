pub mod agy;
pub mod attachments;
pub mod claude;
pub mod codex;
pub mod commands;
pub mod driver;

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub use self::driver::{driver_for, run_turn};
use crate::{db::Db, session::now_ms};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentKind {
    Claude,
    Codex,
    Agy,
}

impl AgentKind {
    pub const ALL: [AgentKind; 3] = [AgentKind::Claude, AgentKind::Codex, AgentKind::Agy];

    pub fn as_str(self) -> &'static str {
        match self {
            AgentKind::Claude => "claude",
            AgentKind::Codex => "codex",
            AgentKind::Agy => "agy",
        }
    }

    pub fn parse(s: &str) -> Option<AgentKind> {
        match s.trim().to_ascii_lowercase().as_str() {
            "claude" => Some(AgentKind::Claude),
            "codex" => Some(AgentKind::Codex),
            "agy" => Some(AgentKind::Agy),
            _ => None,
        }
    }

    pub fn from_command(command: &str) -> Option<AgentKind> {
        for tok in command.split_whitespace() {
            if tok == "exec" || tok == "env" || tok.contains('=') {
                continue;
            }
            let bin = Path::new(tok)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(tok);
            return AgentKind::parse(bin);
        }
        None
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TurnUsage {
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub thinking_tokens: u64,
    #[serde(default)]
    pub cache_read_tokens: u64,
    #[serde(default)]
    pub total_tokens: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeniedAction {
    pub action: String,
    #[serde(default)]
    pub display_name: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChatEvent {
    UserMessage {
        turn_id: String,
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        images: Vec<attachments::ImageRef>,
        #[serde(skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        effort: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        mode: Option<String>,
    },
    TurnStarted {
        turn_id: String,
        agent: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        effort: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        mode: Option<String>,
    },
    Init {
        turn_id: String,
        conversation_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        permission_mode: Option<String>,
    },
    ThinkingDelta {
        turn_id: String,
        step_index: u64,
        text: String,
    },
    TextDelta {
        turn_id: String,
        step_index: u64,
        text: String,
    },
    ToolCall {
        turn_id: String,
        step_index: u64,
        tool_name: String,
        parameters: serde_json::Value,
    },
    ToolResult {
        turn_id: String,
        step_index: u64,
        tool_name: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        output: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        duration_seconds: Option<f64>,
    },
    TurnDone {
        turn_id: String,
        status: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        conversation_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        duration_seconds: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        usage: Option<TurnUsage>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        denied_actions: Vec<DeniedAction>,
    },
    Error {
        #[serde(skip_serializing_if = "Option::is_none")]
        turn_id: Option<String>,
        message: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StoredChatEvent {
    pub seq: i64,
    pub ts: u64,
    pub event: ChatEvent,
}

#[derive(Clone, Debug, Serialize)]
pub struct ChatConfig {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Option<String>,
    pub external_session_id: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChatWsOut {
    Snapshot {
        events: Vec<StoredChatEvent>,
        busy: bool,
        config: ChatConfig,
    },
    Event {
        event: StoredChatEvent,
    },
    Status {
        busy: bool,
        config: ChatConfig,
    },
}

#[derive(Clone, Debug)]
pub struct TurnRequest {
    pub turn_id: String,
    pub prompt: String,
    pub images: Vec<attachments::TurnImage>,
    pub cwd: PathBuf,
    pub home: PathBuf,
    pub external_session_id: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Option<String>,
    /// Global instructions from Settings → Sessions, applied by each driver
    /// through its native mechanism (system prompt, developer instructions…).
    pub instructions: Option<String>,
}

struct ChatInner {
    loaded: bool,
    events: Vec<StoredChatEvent>,
    busy: bool,
    cancel: Option<CancellationToken>,
    external_session_id: Option<String>,
    discovered_commands: Vec<String>,
    model: Option<String>,
    effort: Option<String>,
    mode: Option<String>,
}

pub struct ChatRuntime {
    session_id: Uuid,
    db: Option<Db>,
    inner: Mutex<ChatInner>,
    tx: broadcast::Sender<ChatWsOut>,
}

impl ChatRuntime {
    pub fn new(
        session_id: Uuid,
        db: Option<Db>,
        external_session_id: Option<String>,
        model: Option<String>,
        effort: Option<String>,
        mode: Option<String>,
    ) -> Arc<ChatRuntime> {
        Arc::new(ChatRuntime {
            session_id,
            db,
            inner: Mutex::new(ChatInner {
                loaded: false,
                events: Vec::new(),
                busy: false,
                cancel: None,
                external_session_id,
                discovered_commands: Vec::new(),
                model,
                effort,
                mode,
            }),
            tx: broadcast::channel(512).0,
        })
    }

    pub fn config(&self) -> ChatConfig {
        let g = self.inner.lock().unwrap();
        ChatConfig {
            model: g.model.clone(),
            effort: g.effort.clone(),
            mode: g.mode.clone(),
            external_session_id: g.external_session_id.clone(),
        }
    }

    pub fn is_busy(&self) -> bool {
        self.inner.lock().unwrap().busy
    }

    pub fn set_config(&self, model: Option<String>, effort: Option<String>, mode: Option<String>) {
        let (busy, cfg) = {
            let mut g = self.inner.lock().unwrap();
            if model.is_some() {
                g.model = model;
            }
            if effort.is_some() {
                g.effort = effort;
            }
            if mode.is_some() {
                g.mode = mode;
            }
            let cfg = ChatConfig {
                model: g.model.clone(),
                effort: g.effort.clone(),
                mode: g.mode.clone(),
                external_session_id: g.external_session_id.clone(),
            };
            (g.busy, cfg)
        };
        if let Some(db) = &self.db {
            db.set_chat_config(self.session_id, cfg.model.clone(), cfg.effort.clone(), cfg.mode.clone());
        }
        let _ = self.tx.send(ChatWsOut::Status { busy, config: cfg });
    }

    pub fn set_external_session_id(&self, conv_id: String) {
        let (changed, busy, cfg) = {
            let mut g = self.inner.lock().unwrap();
            let changed = g.external_session_id.as_deref() != Some(conv_id.as_str());
            if changed {
                g.external_session_id = Some(conv_id.clone());
            }
            let cfg = ChatConfig {
                model: g.model.clone(),
                effort: g.effort.clone(),
                mode: g.mode.clone(),
                external_session_id: g.external_session_id.clone(),
            };
            (changed, g.busy, cfg)
        };
        if changed {
            if let Some(db) = &self.db {
                db.set_external_session_id(self.session_id, Some(conv_id));
            }
            let _ = self.tx.send(ChatWsOut::Status { busy, config: cfg });
        }
    }

    pub fn clear_external_session_id(&self) {
        let (changed, busy, cfg) = {
            let mut g = self.inner.lock().unwrap();
            let changed = g.external_session_id.take().is_some();
            let cfg = ChatConfig {
                model: g.model.clone(),
                effort: g.effort.clone(),
                mode: g.mode.clone(),
                external_session_id: None,
            };
            (changed, g.busy, cfg)
        };
        if changed {
            if let Some(db) = &self.db {
                db.set_external_session_id(self.session_id, None);
            }
            let _ = self.tx.send(ChatWsOut::Status { busy, config: cfg });
        }
    }

    pub fn discovered_commands(&self) -> Vec<String> {
        self.inner.lock().unwrap().discovered_commands.clone()
    }

    pub fn set_discovered_commands(&self, commands: Vec<String>) {
        let mut g = self.inner.lock().unwrap();
        g.discovered_commands = commands;
    }

    pub async fn ensure_loaded(&self) {
        if self.inner.lock().unwrap().loaded {
            return;
        }
        let rows = match &self.db {
            Some(db) => db.load_chat_events(self.session_id).await.unwrap_or_else(|e| {
                tracing::error!(id = %self.session_id, "loading chat events: {e:#}");
                Vec::new()
            }),
            None => Vec::new(),
        };
        let parsed: Vec<StoredChatEvent> = rows
            .into_iter()
            .filter_map(|r| match serde_json::from_str::<ChatEvent>(&r.event_json) {
                Ok(event) => Some(StoredChatEvent { seq: r.seq, ts: r.ts, event }),
                Err(e) => {
                    tracing::warn!(id = %self.session_id, seq = r.seq, "skipping malformed chat event: {e}");
                    None
                }
            })
            .collect();
        let mut g = self.inner.lock().unwrap();
        if !g.loaded {
            if g.events.is_empty() {
                g.events = parsed;
            } else {
                let mut merged = parsed;
                let max_db_seq = merged.last().map(|e| e.seq).unwrap_or(0);
                for ev in g.events.drain(..) {
                    if ev.seq > max_db_seq {
                        merged.push(ev);
                    }
                }
                g.events = merged;
            }
            g.loaded = true;
        }
    }

    pub async fn attach(&self) -> (ChatWsOut, broadcast::Receiver<ChatWsOut>) {
        self.ensure_loaded().await;
        let g = self.inner.lock().unwrap();
        let rx = self.tx.subscribe();
        let snap = ChatWsOut::Snapshot {
            events: g.events.clone(),
            busy: g.busy,
            config: ChatConfig {
                model: g.model.clone(),
                effort: g.effort.clone(),
                mode: g.mode.clone(),
                external_session_id: g.external_session_id.clone(),
            },
        };
        (snap, rx)
    }

    pub async fn emit(&self, event: ChatEvent) {
        self.ensure_loaded().await;
        let ts = now_ms();
        let json = match serde_json::to_string(&event) {
            Ok(j) => j,
            Err(e) => {
                tracing::error!(id = %self.session_id, "serializing chat event: {e}");
                return;
            }
        };
        let seq = match &self.db {
            Some(db) => db.append_chat_event(self.session_id, ts, json).await.unwrap_or(0),
            None => 0,
        };
        let mut g = self.inner.lock().unwrap();
        let effective_seq = if seq > 0 {
            seq
        } else {
            g.events.last().map(|e| e.seq + 1).unwrap_or(1)
        };
        let stored = StoredChatEvent { seq: effective_seq, ts, event };
        g.events.push(stored.clone());
        let _ = self.tx.send(ChatWsOut::Event { event: stored });
    }

    pub fn begin_turn(
        &self,
        model: Option<String>,
        effort: Option<String>,
        mode: Option<String>,
    ) -> Option<(CancellationToken, ChatConfig)> {
        let mut g = self.inner.lock().unwrap();
        if g.busy {
            return None;
        }
        if model.is_some() {
            g.model = model;
        }
        if effort.is_some() {
            g.effort = effort;
        }
        if mode.is_some() {
            g.mode = mode;
        }
        let cancel = CancellationToken::new();
        g.busy = true;
        g.cancel = Some(cancel.clone());
        let cfg = ChatConfig {
            model: g.model.clone(),
            effort: g.effort.clone(),
            mode: g.mode.clone(),
            external_session_id: g.external_session_id.clone(),
        };
        drop(g);
        if let Some(db) = &self.db {
            db.set_chat_config(self.session_id, cfg.model.clone(), cfg.effort.clone(), cfg.mode.clone());
        }
        let _ = self.tx.send(ChatWsOut::Status { busy: true, config: cfg.clone() });
        Some((cancel, cfg))
    }

    pub fn end_turn(&self) {
        let cfg = {
            let mut g = self.inner.lock().unwrap();
            g.busy = false;
            g.cancel = None;
            ChatConfig {
                model: g.model.clone(),
                effort: g.effort.clone(),
                mode: g.mode.clone(),
                external_session_id: g.external_session_id.clone(),
            }
        };
        let _ = self.tx.send(ChatWsOut::Status { busy: false, config: cfg });
    }

    pub fn cancel_turn(&self) -> bool {
        let token = self.inner.lock().unwrap().cancel.clone();
        if let Some(t) = token {
            t.cancel();
            true
        } else {
            false
        }
    }
}
