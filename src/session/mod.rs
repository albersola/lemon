use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, RwLock},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::Serialize;
use tokio::sync::broadcast;
use uuid::Uuid;

use crate::{
    chat::{
        AgentKind, ChatEvent, ChatRuntime, TurnRequest,
        attachments::{self, PendingImage},
        commands, driver_for, run_turn,
    },
    db::{Db, SessionRow, SessionState},
    shell::Shell,
    workspace::git,
};

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum AppEvent {
    Snapshot { sessions: Vec<SessionInfo> },
    Created { session: SessionInfo },
    Updated { session: SessionInfo },
    Exited { session: SessionInfo },
    Removed { id: Uuid },
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Working,
    Idle,
    Done,
    Failed,
}

pub struct SpawnOpts {
    pub id: Option<Uuid>,
    pub name: String,
    pub agent: AgentKind,
    pub initial_prompt: Option<String>,
    pub initial_images: Vec<PendingImage>,
    pub chat_model: Option<String>,
    pub chat_effort: Option<String>,
    pub chat_mode: Option<String>,
    pub cwd: PathBuf,
    pub project: Option<String>,
    pub repo: Option<PathBuf>,
    pub worktree: Option<PathBuf>,
    pub branch: Option<String>,
    pub base_ref: Option<String>,
}

struct Lifecycle {
    running: bool,
    ended_at: Option<u64>,
    exit_code: Option<i64>,
}

pub struct Session {
    pub id: Uuid,
    pub agent: AgentKind,
    pub command: String,
    pub cwd: PathBuf,
    pub project: Option<String>,
    pub repo: Option<PathBuf>,
    pub worktree: Option<PathBuf>,
    pub base_ref: Option<String>,
    pub started_at: u64,
    last_activity_at: Mutex<u64>,
    name: RwLock<String>,
    branch: Mutex<Option<String>>,
    archived_at: Mutex<Option<u64>>,
    lifecycle: Mutex<Lifecycle>,
    pub chat: Arc<ChatRuntime>,
    bus: broadcast::Sender<AppEvent>,
    db: Db,
    shell: Mutex<Option<Arc<Shell>>>,
    removed: Mutex<bool>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SessionInfo {
    pub id: Uuid,
    pub agent: AgentKind,
    pub name: String,
    pub command: String,
    pub cwd: String,
    pub project: Option<String>,
    pub repo: Option<String>,
    pub branch: Option<String>,
    pub worktree: Option<String>,
    pub base_ref: Option<String>,
    pub status: Status,
    pub running: bool,
    pub exit_code: Option<i64>,
    pub started_at: u64,
    pub last_activity_at: u64,
    pub ended_at: Option<u64>,
    pub archived_at: Option<u64>,
    pub external_session_id: Option<String>,
    pub chat_model: Option<String>,
    pub chat_effort: Option<String>,
    pub chat_mode: Option<String>,
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_millis() as u64
}

fn path_string(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

impl Session {
    #[allow(clippy::too_many_arguments)]
    fn build(
        id: Uuid,
        started_at: u64,
        last_activity_at: u64,
        opts: SpawnOpts,
        running: bool,
        ended_at: Option<u64>,
        exit_code: Option<i64>,
        archived_at: Option<u64>,
        external_session_id: Option<String>,
        bus: broadcast::Sender<AppEvent>,
        db: Db,
    ) -> Arc<Session> {
        let chat = ChatRuntime::new(
            id,
            Some(db.clone()),
            external_session_id,
            opts.chat_model,
            opts.chat_effort,
            opts.chat_mode,
        );
        Arc::new(Session {
            id,
            agent: opts.agent,
            command: opts.agent.as_str().into(),
            cwd: opts.cwd,
            project: opts.project,
            repo: opts.repo,
            worktree: opts.worktree,
            base_ref: opts.base_ref,
            started_at,
            last_activity_at: Mutex::new(last_activity_at),
            name: RwLock::new(opts.name),
            branch: Mutex::new(opts.branch),
            archived_at: Mutex::new(archived_at),
            lifecycle: Mutex::new(Lifecycle {
                running,
                ended_at,
                exit_code,
            }),
            chat,
            bus,
            db,
            shell: Mutex::new(None),
            removed: Mutex::new(false),
        })
    }

    pub async fn launch(
        mut opts: SpawnOpts,
        bus: broadcast::Sender<AppEvent>,
        db: Db,
        home: PathBuf,
        attachments_root: PathBuf,
    ) -> anyhow::Result<Arc<Session>> {
        let id = opts.id.unwrap_or_else(Uuid::new_v4);
        let initial_prompt = opts.initial_prompt.take();
        let initial_images = std::mem::take(&mut opts.initial_images);
        let started_at = now_ms();
        let session = Session::build(
            id,
            started_at,
            started_at,
            opts,
            true,
            None,
            None,
            None,
            None,
            bus,
            db.clone(),
        );
        let cfg = session.chat.config();
        db.insert_session(SessionRow {
            id,
            name: session.name(),
            command: session.command.clone(),
            cwd: path_string(&session.cwd),
            project: session.project.clone(),
            repo: session.repo.as_deref().map(path_string),
            worktree: session.worktree.as_deref().map(path_string),
            branch: session.branch.lock().unwrap().clone(),
            base_ref: session.base_ref.clone(),
            started_at,
            last_activity_at: started_at,
            ended_at: None,
            exit_code: None,
            state: SessionState::Live,
            archived_at: None,
            external_session_id: None,
            chat_model: cfg.model.clone(),
            chat_effort: cfg.effort.clone(),
            chat_mode: cfg.mode.clone(),
        });
        let _ = db.flush().await;
        let prompt = initial_prompt.unwrap_or_default();
        if !prompt.trim().is_empty() || !initial_images.is_empty() {
            let _ = session.clone().send_chat_prompt(
                home,
                &attachments_root,
                prompt,
                initial_images,
                cfg.model,
                cfg.effort,
                cfg.mode,
            );
        }
        Ok(session)
    }

    pub fn restore(row: SessionRow, bus: broadcast::Sender<AppEvent>, db: Db) -> Arc<Session> {
        let agent = AgentKind::from_command(&row.command).unwrap_or(AgentKind::Agy);
        let running = row.state == SessionState::Live && row.archived_at.is_none();
        let opts = SpawnOpts {
            id: Some(row.id),
            name: row.name,
            agent,
            initial_prompt: None,
            initial_images: Vec::new(),
            chat_model: row.chat_model,
            chat_effort: row.chat_effort,
            chat_mode: row.chat_mode,
            cwd: PathBuf::from(row.cwd),
            project: row.project,
            repo: row.repo.map(PathBuf::from),
            worktree: row.worktree.map(PathBuf::from),
            branch: row.branch,
            base_ref: row.base_ref,
        };
        Session::build(
            row.id,
            row.started_at,
            row.last_activity_at.max(row.started_at),
            opts,
            running,
            row.ended_at,
            row.exit_code,
            row.archived_at,
            row.external_session_id,
            bus,
            db,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn send_chat_prompt(
        self: Arc<Self>,
        home: PathBuf,
        attachments_root: &Path,
        prompt: String,
        images: Vec<PendingImage>,
        model: Option<String>,
        effort: Option<String>,
        mode: Option<String>,
    ) -> Result<String, &'static str> {
        if self.archived_at().is_some() {
            return Err("archived sessions are read-only");
        }
        let trimmed = prompt.trim().to_string();
        if trimmed.is_empty() && images.is_empty() {
            return Err("prompt is empty");
        }
        let attachments_dir = attachments::session_dir(attachments_root, self.id);
        let Some((cancel, cfg)) = self.chat.begin_turn(model, effort, mode) else {
            return Err("a turn is already in progress");
        };
        let turn_id = Uuid::new_v4().to_string();
        self.touch_activity();
        self.publish(|info| AppEvent::Updated { session: info });

        let driver = driver_for(self.agent);
        let agent_name = self.agent.as_str().to_string();
        let tid = turn_id.clone();

        if images.is_empty() && commands::is_session_clear_command(&trimmed) {
            tokio::spawn(async move {
                self.chat
                    .emit(ChatEvent::UserMessage {
                        turn_id: tid.clone(),
                        text: trimmed,
                        images: Vec::new(),
                        model: cfg.model.clone(),
                        effort: cfg.effort.clone(),
                        mode: cfg.mode.clone(),
                    })
                    .await;
                self.chat.clear_external_session_id();
                self.chat
                    .emit(ChatEvent::TextDelta {
                        turn_id: tid.clone(),
                        step_index: 1,
                        text: "Conversation context cleared. The next message will start a fresh session.".into(),
                    })
                    .await;
                self.chat
                    .emit(ChatEvent::TurnDone {
                        turn_id: tid,
                        status: "SUCCESS".into(),
                        conversation_id: None,
                        duration_seconds: Some(0.0),
                        usage: None,
                        denied_actions: Vec::new(),
                    })
                    .await;
                self.finish_turn();
            });
            return Ok(turn_id);
        }

        tokio::spawn(async move {
            let saved = match attachments::save_images(&attachments_dir, images).await {
                Ok(saved) => saved,
                Err(e) => {
                    tracing::error!(id = %self.id, "saving chat images: {e}");
                    self.chat
                        .emit(ChatEvent::Error {
                            turn_id: Some(tid.clone()),
                            message: format!("Could not save attached images: {e}"),
                        })
                        .await;
                    self.chat
                        .emit(ChatEvent::TurnDone {
                            turn_id: tid,
                            status: "ERROR".into(),
                            conversation_id: cfg.external_session_id,
                            duration_seconds: None,
                            usage: None,
                            denied_actions: Vec::new(),
                        })
                        .await;
                    self.finish_turn();
                    return;
                }
            };
            let (image_refs, turn_images): (Vec<_>, Vec<_>) = saved.into_iter().unzip();
            self.chat
                .emit(ChatEvent::UserMessage {
                    turn_id: tid.clone(),
                    text: trimmed.clone(),
                    images: image_refs,
                    model: cfg.model.clone(),
                    effort: cfg.effort.clone(),
                    mode: cfg.mode.clone(),
                })
                .await;
            self.chat
                .emit(ChatEvent::TurnStarted {
                    turn_id: tid.clone(),
                    agent: agent_name,
                    model: cfg.model.clone(),
                    effort: cfg.effort.clone(),
                    mode: cfg.mode.clone(),
                })
                .await;
            let req = TurnRequest {
                turn_id: tid,
                prompt: trimmed,
                images: turn_images,
                cwd: self.cwd.clone(),
                home: home.clone(),
                external_session_id: cfg.external_session_id,
                model: cfg.model,
                effort: cfg.effort,
                mode: cfg.mode,
            };
            run_turn(driver, self.chat.clone(), home, req, cancel).await;
            self.finish_turn();
        });
        Ok(turn_id)
    }

    fn finish_turn(&self) {
        self.chat.end_turn();
        self.touch_activity();
        self.publish(|info| AppEvent::Updated { session: info });
    }

    /// Records user or agent activity so the sidebar can surface recently active sessions.
    fn touch_activity(&self) {
        let now = now_ms();
        let mut last = self.last_activity_at.lock().unwrap();
        if now > *last {
            *last = now;
            drop(last);
            self.db.set_last_activity(self.id, now);
        }
    }

    pub fn last_activity_at(&self) -> u64 {
        *self.last_activity_at.lock().unwrap()
    }

    pub fn cancel_chat(&self) -> bool {
        self.chat.cancel_turn()
    }

    pub fn relaunch_opts(&self) -> SpawnOpts {
        let cfg = self.chat.config();
        SpawnOpts {
            id: None,
            name: self.name(),
            agent: self.agent,
            initial_prompt: None,
            initial_images: Vec::new(),
            chat_model: cfg.model,
            chat_effort: cfg.effort,
            chat_mode: cfg.mode,
            cwd: self.cwd.clone(),
            project: self.project.clone(),
            repo: self.repo.clone(),
            worktree: self.worktree.clone(),
            branch: self.project.as_ref().and_then(|_| git::current_branch(&self.cwd)),
            base_ref: self.base_ref.clone(),
        }
    }

    pub fn tick(&self) {
        if !self.running() || self.project.is_none() {
            return;
        }
        let now = git::current_branch(&self.cwd);
        let mut b = self.branch.lock().unwrap();
        if *b != now {
            self.db.set_branch(self.id, now.clone());
            *b = now;
            drop(b);
            self.publish(|info| AppEvent::Updated { session: info });
        }
    }

    fn publish(&self, ev: impl FnOnce(SessionInfo) -> AppEvent) {
        let info = self.info();
        let removed = self.removed.lock().unwrap();
        if !*removed {
            let _ = self.bus.send(ev(info));
        }
    }

    pub fn mark_removed(&self) {
        let mut removed = self.removed.lock().unwrap();
        if !*removed {
            *removed = true;
            self.db.delete_session(self.id);
            let _ = self.bus.send(AppEvent::Removed { id: self.id });
        }
    }

    pub fn running(&self) -> bool {
        self.lifecycle.lock().unwrap().running
    }

    pub fn name(&self) -> String {
        self.name.read().unwrap().clone()
    }

    pub fn rename(&self, name: String) {
        self.db.set_name(self.id, name.clone());
        *self.name.write().unwrap() = name;
        self.publish(|info| AppEvent::Updated { session: info });
    }

    pub fn archived_at(&self) -> Option<u64> {
        *self.archived_at.lock().unwrap()
    }

    pub fn set_archived(&self, archived_at: Option<u64>) {
        self.db.set_archived(self.id, archived_at);
        *self.archived_at.lock().unwrap() = archived_at;
        if archived_at.is_none() {
            let mut lc = self.lifecycle.lock().unwrap();
            lc.running = true;
            lc.ended_at = None;
            lc.exit_code = None;
            drop(lc);
            self.db.mark_live(self.id);
        }
        self.publish(|info| AppEvent::Updated { session: info });
    }

    pub fn shell(&self, scrollback_lines: usize) -> anyhow::Result<Arc<Shell>> {
        let mut shell = self.shell.lock().unwrap();
        if let Some(s) = shell.as_ref().filter(|s| s.running()) {
            return Ok(s.clone());
        }
        let s = Shell::spawn(&self.cwd, scrollback_lines)?;
        tracing::info!(id = %self.id, pid = ?s.pid(), "shell started");
        *shell = Some(s.clone());
        Ok(s)
    }

    pub async fn terminate_shell(&self, grace: Duration) {
        let shell = self.shell.lock().unwrap().clone();
        if let Some(sh) = shell {
            sh.terminate(grace).await;
        }
    }

    pub async fn terminate(&self, grace: Duration) {
        self.cancel_chat();
        let should_finish = {
            let mut lc = self.lifecycle.lock().unwrap();
            if lc.running {
                let ended_at = now_ms();
                lc.running = false;
                lc.ended_at = Some(ended_at);
                lc.exit_code = Some(0);
                Some(ended_at)
            } else {
                None
            }
        };
        if let Some(ended_at) = should_finish {
            self.db.mark_exited(self.id, 0, ended_at);
            self.publish(|info| AppEvent::Exited { session: info });
        }
        self.terminate_shell(grace).await;
    }

    pub fn info(&self) -> SessionInfo {
        let (running, ended_at, exit_code) = {
            let lc = self.lifecycle.lock().unwrap();
            (lc.running, lc.ended_at, lc.exit_code)
        };
        let working = self.chat.is_busy();
        let status = if running {
            if working { Status::Working } else { Status::Idle }
        } else if exit_code.unwrap_or(0) == 0 {
            Status::Done
        } else {
            Status::Failed
        };
        let cfg = self.chat.config();
        SessionInfo {
            id: self.id,
            agent: self.agent,
            name: self.name(),
            command: self.command.clone(),
            cwd: self.cwd.to_string_lossy().into_owned(),
            project: self.project.clone(),
            repo: self.repo.as_ref().map(|p| p.to_string_lossy().into_owned()),
            branch: self.branch.lock().unwrap().clone(),
            worktree: self.worktree.as_ref().map(|p| p.to_string_lossy().into_owned()),
            base_ref: self.base_ref.clone(),
            status,
            running,
            exit_code,
            started_at: self.started_at,
            last_activity_at: self.last_activity_at(),
            ended_at,
            archived_at: self.archived_at(),
            external_session_id: cfg.external_session_id,
            chat_model: cfg.model,
            chat_effort: cfg.effort,
            chat_mode: cfg.mode,
        }
    }
}
