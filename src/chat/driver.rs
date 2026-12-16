use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
};

use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
};
use tokio_util::sync::CancellationToken;

use super::{AgentKind, ChatEvent, ChatRuntime, TurnRequest, agy::AgyDriver, claude::ClaudeDriver, codex::CodexDriver};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriverInvocation {
    pub args: Vec<String>,
    pub stdin: Option<String>,
}

#[derive(Debug, Default)]
pub struct ParseOutput {
    pub events: Vec<ChatEvent>,
    pub external_session_id: Option<String>,
    pub discovered_commands: Option<Vec<String>>,
}

pub trait TurnParser: Send {
    fn parse_line(&mut self, line: &str) -> ParseOutput;

    fn finished(&self) -> bool;

    fn external_session_id(&self) -> Option<String>;
}

pub trait AgentDriver: Send + Sync {
    fn id(&self) -> AgentKind;

    fn resolve_bin(&self, home: &Path) -> PathBuf {
        resolve_local_or_path(home, self.id().as_str())
    }

    fn build_invocation(&self, req: &TurnRequest) -> DriverInvocation;

    fn new_parser(&self, req: &TurnRequest) -> Box<dyn TurnParser>;

    fn clean_stderr(&self, raw: &str) -> String {
        default_clean_stderr(raw)
    }
}

static AGY_DRIVER: AgyDriver = AgyDriver;
static CLAUDE_DRIVER: ClaudeDriver = ClaudeDriver;
static CODEX_DRIVER: CodexDriver = CodexDriver;

pub fn driver_for(agent: AgentKind) -> &'static dyn AgentDriver {
    match agent {
        AgentKind::Agy => &AGY_DRIVER,
        AgentKind::Claude => &CLAUDE_DRIVER,
        AgentKind::Codex => &CODEX_DRIVER,
    }
}

pub fn resolve_local_or_path(home: &Path, bin_name: &str) -> PathBuf {
    let candidate = home.join(".local/bin").join(bin_name);
    if candidate.is_file() {
        return candidate;
    }
    PathBuf::from(bin_name)
}

pub fn default_clean_stderr(raw: &str) -> String {
    let useful: Vec<&str> = raw.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if useful.is_empty() {
        raw.trim().chars().take(600).collect()
    } else {
        useful.join("\n").chars().take(600).collect()
    }
}

pub async fn run_turn(
    driver: &dyn AgentDriver,
    chat: Arc<ChatRuntime>,
    home: PathBuf,
    req: TurnRequest,
    cancel: CancellationToken,
) {
    let agent = driver.id();
    let bin = driver.resolve_bin(&home);
    let invocation = driver.build_invocation(&req);

    tracing::info!(
        agent = agent.as_str(),
        turn_id = %req.turn_id,
        cwd = %req.cwd.display(),
        model = ?req.model,
        effort = ?req.effort,
        mode = ?req.mode,
        resumed = req.external_session_id.is_some(),
        "starting structured chat turn"
    );

    if !req.cwd.is_dir() {
        chat.emit(ChatEvent::Error {
            turn_id: Some(req.turn_id.clone()),
            message: format!("Working directory does not exist: {}", req.cwd.display()),
        })
        .await;
        chat.emit(ChatEvent::TurnDone {
            turn_id: req.turn_id,
            status: "ERROR".into(),
            conversation_id: req.external_session_id,
            duration_seconds: None,
            usage: None,
            denied_actions: Vec::new(),
        })
        .await;
        return;
    }

    let mut cmd = Command::new(&bin);
    cmd.args(&invocation.args)
        .current_dir(&req.cwd)
        .stdin(if invocation.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env_remove("LEMON_TOKEN")
        .kill_on_drop(true);

    let local_bin = home.join(".local/bin");
    if let Ok(path) = std::env::var("PATH") {
        let lb = local_bin.to_string_lossy();
        if !path.split(':').any(|p| p == lb.as_ref()) {
            cmd.env("PATH", format!("{lb}:{path}"));
        }
    }

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            chat.emit(ChatEvent::Error {
                turn_id: Some(req.turn_id.clone()),
                message: format!("Failed to launch {}: {e}", bin.display()),
            })
            .await;
            chat.emit(ChatEvent::TurnDone {
                turn_id: req.turn_id,
                status: "ERROR".into(),
                conversation_id: req.external_session_id,
                duration_seconds: None,
                usage: None,
                denied_actions: Vec::new(),
            })
            .await;
            return;
        }
    };

    if let Some(payload) = invocation.stdin
        && let Some(mut stdin) = child.stdin.take()
    {
        tokio::spawn(async move {
            let _ = stdin.write_all(payload.as_bytes()).await;
            let _ = stdin.shutdown().await;
        });
    }

    let stdout = child.stdout.take().expect("stdout piped");
    let stderr = child.stderr.take().expect("stderr piped");

    let stderr_task = tokio::spawn(async move {
        let mut buf = String::new();
        let mut reader = BufReader::new(stderr).lines();
        while let Ok(Some(line)) = reader.next_line().await {
            if buf.len() < 16_384 {
                buf.push_str(&line);
                buf.push('\n');
            }
        }
        buf
    });

    let mut parser = driver.new_parser(&req);
    let mut lines = BufReader::new(stdout).lines();
    let mut cancelled = false;

    loop {
        tokio::select! {
            _ = cancel.cancelled() => {
                cancelled = true;
                let _ = child.start_kill();
                break;
            }
            next = lines.next_line() => {
                let line = match next {
                    Ok(Some(l)) => l,
                    Ok(None) => break,
                    Err(e) => {
                        tracing::warn!(agent = agent.as_str(), turn_id = %req.turn_id, "reading stdout: {e}");
                        break;
                    }
                };
                let parsed = parser.parse_line(&line);
                if let Some(cid) = parsed.external_session_id {
                    chat.set_external_session_id(cid);
                }
                if let Some(cmds) = parsed.discovered_commands {
                    chat.set_discovered_commands(cmds);
                }
                for event in parsed.events {
                    chat.emit(event).await;
                }
            }
        }
    }

    let status = child.wait().await;
    let stderr_out = stderr_task.await.unwrap_or_default();
    let last_conv_id = parser.external_session_id().or(req.external_session_id);

    if cancelled {
        chat.emit(ChatEvent::TurnDone {
            turn_id: req.turn_id,
            status: "CANCELLED".into(),
            conversation_id: last_conv_id,
            duration_seconds: None,
            usage: None,
            denied_actions: Vec::new(),
        })
        .await;
        return;
    }

    if !parser.finished() {
        let ok = status.as_ref().map(|s| s.success()).unwrap_or(false);
        if !ok {
            let code = status.ok().and_then(|s| s.code());
            let detail = driver.clean_stderr(&stderr_out);
            let msg = if detail.is_empty() {
                format!("{} exited with status {:?}", agent.as_str(), code)
            } else {
                detail
            };
            chat.emit(ChatEvent::Error {
                turn_id: Some(req.turn_id.clone()),
                message: msg,
            })
            .await;
        }
        chat.emit(ChatEvent::TurnDone {
            turn_id: req.turn_id,
            status: if ok { "SUCCESS" } else { "ERROR" }.into(),
            conversation_id: last_conv_id,
            duration_seconds: None,
            usage: None,
            denied_actions: Vec::new(),
        })
        .await;
    }
}
