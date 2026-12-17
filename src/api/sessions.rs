use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use axum::{
    Json,
    body::Body,
    extract::{Path as UrlPath, Query, State},
    http::{StatusCode, header},
    response::Response,
};
use serde::Deserialize;
use uuid::Uuid;

use super::{ApiError, require_session, settings::UI_SETTINGS_KEY};
use crate::{
    chat::{
        AgentKind,
        attachments::{self, ImageInput},
    },
    config::expand_tilde,
    session::{Session, SessionInfo, SpawnOpts, now_ms},
    state::{AppState, KILL_GRACE},
    workspace::git,
};

pub async fn list(State(st): State<AppState>) -> Json<Vec<SessionInfo>> {
    Json(st.snapshot())
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize, Default)]
pub struct NamingOpts {
    #[serde(default = "default_true")]
    enabled: bool,
    agent: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    instructions: Option<String>,
}

#[derive(Deserialize)]
pub struct CreateReq {
    #[serde(default)]
    agent: Option<AgentKind>,
    #[serde(default)]
    command: Option<String>,
    chat_model: Option<String>,
    chat_effort: Option<String>,
    chat_mode: Option<String>,
    #[serde(alias = "cwd")]
    project: Option<String>,
    worktree: Option<String>,
    #[serde(default)]
    auto_worktree: bool,
    name: Option<String>,
    prompt: Option<String>,
    #[serde(default)]
    images: Vec<ImageInput>,
    #[serde(default)]
    naming: Option<NamingOpts>,
}

fn non_empty(s: Option<String>) -> Option<String> {
    s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn file_name(p: &Path) -> Option<String> {
    p.file_name().map(|n| n.to_string_lossy().into_owned())
}

fn fold_ascii(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'Á' | 'À' | 'Ä' | 'Â' => 'a',
            'é' | 'è' | 'ë' | 'ê' | 'É' | 'È' | 'Ë' | 'Ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' | 'Í' | 'Ì' | 'Ï' | 'Î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'Ó' | 'Ò' | 'Ö' | 'Ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' | 'Ú' | 'Ù' | 'Ü' | 'Û' => 'u',
            'ñ' | 'Ñ' => 'n',
            'ç' | 'Ç' => 'c',
            other => other,
        })
        .collect()
}

fn derive_names_heuristic(prompt: &str) -> (String, String) {
    const STOP: &[&str] = &[
        "a", "an", "and", "are", "as", "at", "be", "by", "can", "could", "do", "for", "from", "have", "i", "in",
        "into", "is", "it", "make", "me", "my", "need", "of", "on", "or", "please", "should", "so", "that", "the",
        "this", "to", "want", "we", "with", "would", "you", "al", "como", "con", "de", "del", "el", "en", "es",
        "esta", "este", "hacer", "hay", "la", "las", "le", "lo", "los", "me", "mi", "necesito", "o", "para", "pero",
        "por", "que", "quiero", "se", "si", "sin", "sobre", "su", "un", "una", "unos", "unas", "y", "ya",
    ];

    let normalized = fold_ascii(prompt).to_lowercase();
    let words: Vec<String> = normalized
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();

    let has = |needles: &[&str]| words.iter().any(|w| needles.iter().any(|n| w.starts_with(n)));
    let prefix = if has(&["fix", "bug", "error", "crash", "broken", "arregl", "correg", "fallo"]) {
        "fix"
    } else if has(&["refactor", "clean", "limpi", "reorgan", "simplif", "migrat"]) {
        "refactor"
    } else if has(&["test", "spec", "prueb"]) {
        "test"
    } else if has(&["doc", "readme"]) {
        "docs"
    } else if has(&["chore", "bump", "deps", "ci", "deploy"]) {
        "chore"
    } else {
        "feat"
    };

    let mut slug_parts: Vec<&str> = Vec::new();
    for w in &words {
        if w.len() < 2 || STOP.contains(&w.as_str()) {
            continue;
        }
        if slug_parts.iter().any(|p| p == w) {
            continue;
        }
        slug_parts.push(w.as_str());
        if slug_parts.len() == 4 {
            break;
        }
    }
    let slug = if slug_parts.is_empty() {
        let short = &Uuid::new_v4().simple().to_string()[..6];
        format!("session-{short}")
    } else {
        slug_parts
            .join("-")
            .chars()
            .take(34)
            .collect::<String>()
            .trim_end_matches('-')
            .to_string()
    };
    let branch = format!("{prefix}/{slug}");

    let first_line = prompt
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or(prompt)
        .trim_matches(|c: char| matches!(c, '"' | '\'' | '`' | '#' | '-' | '*' | ' '));
    let collapsed: String = first_line.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut title = collapsed;
    if title.chars().count() > 42 {
        let clipped: String = title.chars().take(42).collect();
        title = match clipped.rfind(' ') {
            Some(idx) if idx > 14 => format!("{}…", &clipped[..idx]),
            _ => format!("{clipped}…"),
        };
    }
    let mut chars = title.chars();
    let title = match chars.next() {
        Some(c) => format!("{}{}", c.to_uppercase(), chars.as_str()),
        None => "New chat".into(),
    };

    (title, branch)
}

fn sanitize_branch(raw: &str) -> Option<String> {
    let folded = fold_ascii(raw.trim()).to_lowercase();
    let mut out = String::new();
    let mut prev_sep = true;
    for c in folded.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
            prev_sep = false;
        } else if (c == '/' || c == '-' || c == '_' || c.is_whitespace()) && !prev_sep {
            let sep = if c == '/' { '/' } else { '-' };
            if sep == '/' && out.contains('/') {
                out.push('-');
            } else {
                out.push(sep);
            }
            prev_sep = true;
        }
        if out.len() >= 42 {
            break;
        }
    }
    let cleaned = out.trim_matches(|c| c == '-' || c == '/').to_string();
    if cleaned.len() >= 3 && !cleaned.contains("..") { Some(cleaned) } else { None }
}

fn looks_like_branch(s: &str) -> bool {
    if s.contains(' ') {
        return false;
    }
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("feat/")
        || lower.starts_with("fix/")
        || lower.starts_with("refactor/")
        || lower.starts_with("docs/")
        || lower.starts_with("chore/")
        || lower.starts_with("test/")
        || lower.starts_with("perf/")
    {
        return true;
    }
    (s.contains('/') || s.contains('-'))
        && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '/' | '.'))
}

fn sanitize_title(raw: &str) -> Option<String> {
    let line = raw.lines().find(|l| !l.trim().is_empty())?.trim().trim_matches('"').trim();
    if line.is_empty() || looks_like_branch(line) {
        return None;
    }
    let clipped: String = line.chars().take(48).collect();
    Some(clipped.trim().to_string())
}

#[derive(Deserialize)]
struct CliNamingJson {
    title: Option<String>,
    branch: Option<String>,
}

fn parse_naming_json(stdout: &str) -> Option<(Option<String>, Option<String>)> {
    let start = stdout.find('{')?;
    let end = stdout.rfind('}')?;
    if end <= start {
        return None;
    }
    let parsed: CliNamingJson = serde_json::from_str(&stdout[start..=end]).ok()?;
    let title = parsed.title.as_deref().and_then(sanitize_title);
    let branch = parsed.branch.as_deref().and_then(sanitize_branch);
    if title.is_none() && branch.is_none() {
        return None;
    }
    Some((title, branch))
}

const CLI_NAMING_TIMEOUT: Duration = Duration::from_secs(12);
const CLAUDE_NAMING_EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];
const CODEX_NAMING_EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max", "ultra"];

fn build_naming_command(agent: &str, model: Option<&str>, effort: Option<&str>, quoted_prompt: &str) -> Option<String> {
    let effort = effort.map(str::trim).filter(|s| !s.is_empty() && *s != "default");
    match agent {
        "claude" => {
            let m = shell_quote(model.unwrap_or("haiku"));
            let eff = effort
                .filter(|e| CLAUDE_NAMING_EFFORTS.contains(e))
                .unwrap_or("low");
            Some(format!(
                "claude -p --no-session-persistence --tools '' --model {m} --effort {} {quoted_prompt}",
                shell_quote(eff)
            ))
        }
        "agy" => {
            let base_model = model.unwrap_or("gemini-4-hydrogen");
            let flags = crate::chat::agy::resolve_model_args(base_model, effort, Some("low"))
                .into_iter()
                .map(|a| shell_quote(&a))
                .collect::<Vec<_>>()
                .join(" ");
            Some(format!("agy -p --disable-slash-commands {flags} {quoted_prompt}"))
        }
        "codex" => {
            let m = shell_quote(model.unwrap_or("gpt-6-luna"));
            let eff = effort
                .filter(|e| CODEX_NAMING_EFFORTS.contains(e))
                .unwrap_or("low");
            let eff_cfg = shell_quote(&format!(r#"model_reasoning_effort="{eff}""#));
            Some(format!(
                "codex exec --skip-git-repo-check -m {m} -c {eff_cfg} {quoted_prompt}"
            ))
        }
        other => {
            tracing::warn!(agent = other, "unsupported naming CLI agent, using fallback");
            None
        }
    }
}

async fn cli_derive_names(
    prompt: &str,
    opts: &NamingOpts,
    need_branch: bool,
) -> Option<(Option<String>, Option<String>)> {
    let agent = opts.agent.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("claude");
    let model = opts.model.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let effort = opts.effort.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let extra = opts
        .instructions
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("\nExtra rules: {s}"))
        .unwrap_or_default();

    let meta_prompt = if need_branch {
        format!(
            "Generate a short semantic session title (2-5 words) and a git branch name (conventional prefix like feat/, fix/, refactor/, docs/, chore/ + short lowercase kebab-case slug, max 32 chars) for this coding task.\n\
            Reply with ONLY raw JSON, no markdown or explanation: {{\"title\":\"...\",\"branch\":\"...\"}}{extra}\n\
            Task: {prompt}"
        )
    } else {
        format!(
            "Generate a short semantic chat title (2-5 words) summarizing this message.\n\
            Reply with ONLY raw JSON, no markdown or explanation: {{\"title\":\"...\"}}{extra}\n\
            Message: {prompt}"
        )
    };

    let quoted = shell_quote(&meta_prompt);
    let cmd_str = build_naming_command(agent, model, effort, &quoted)?;

    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
    let started = std::time::Instant::now();
    let child = tokio::process::Command::new(shell)
        .args(["-lc", &cmd_str])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .env_remove("LEMON_TOKEN")
        .kill_on_drop(true)
        .spawn()
        .ok()?;

    let out = match tokio::time::timeout(CLI_NAMING_TIMEOUT, child.wait_with_output()).await {
        Ok(Ok(out)) => out,
        Ok(Err(e)) => {
            tracing::warn!("cli naming failed: {e}");
            return None;
        }
        Err(_) => {
            tracing::warn!(agent, elapsed_ms = started.elapsed().as_millis(), "cli naming timed out, using fallback");
            return None;
        }
    };

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        tracing::warn!(agent, code = ?out.status.code(), stderr = stderr.trim(), "cli naming exited non-zero");
        return None;
    }

    let stdout = String::from_utf8_lossy(&out.stdout);
    let parsed = parse_naming_json(&stdout);
    tracing::info!(
        agent,
        ?model,
        ?effort,
        elapsed_ms = started.elapsed().as_millis(),
        ok = parsed.is_some(),
        "cli naming finished"
    );
    parsed
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn scratch_dir_for(chats_root: &Path, id: Uuid) -> PathBuf {
    chats_root.join(id.to_string())
}

fn is_managed_scratch_dir(
    cwd: &Path,
    project: Option<&str>,
    repo: Option<&Path>,
    worktree: Option<&Path>,
    chats_root: &Path,
    id: Uuid,
) -> bool {
    project.is_none() && repo.is_none() && worktree.is_none() && cwd == scratch_dir_for(chats_root, id)
}

pub async fn create(State(st): State<AppState>, Json(req): Json<CreateReq>) -> Result<Json<SessionInfo>, ApiError> {
    let bad = |m: String| ApiError(StatusCode::BAD_REQUEST, m);
    let agent = req
        .agent
        .or_else(|| req.command.as_deref().and_then(AgentKind::from_command))
        .ok_or_else(|| bad("unsupported agent; expected claude, codex, or agy".into()))?;

    let prompt = non_empty(req.prompt);
    let images = attachments::decode_images(req.images).map_err(bad)?;
    let project_input = non_empty(req.project);
    let manual_worktree = non_empty(req.worktree);
    let manual_name = non_empty(req.name);
    if project_input.is_none() && (manual_worktree.is_some() || req.auto_worktree) {
        return Err(bad("worktrees require a project with a git repo".into()));
    }
    let need_auto_branch = project_input.is_some() && manual_worktree.is_none() && req.auto_worktree;
    let need_auto_name = manual_name.is_none();

    let derived = match &prompt {
        Some(p) if need_auto_branch || need_auto_name => {
            let (fallback_title, fallback_branch) = derive_names_heuristic(p);
            let naming = req.naming.unwrap_or_default();
            if naming.enabled {
                match cli_derive_names(p, &naming, need_auto_branch).await {
                    Some((t, b)) => Some((t.unwrap_or(fallback_title), b.unwrap_or(fallback_branch))),
                    None => Some((fallback_title, fallback_branch)),
                }
            } else {
                Some((fallback_title, fallback_branch))
            }
        }
        _ => None,
    };

    let (id, cwd, project, repo, worktree, branch, base_ref, touch_base, created_scratch) =
        if let Some(p) = project_input {
            let base = expand_tilde(&p, &st.config.home);
            if !base.is_dir() {
                return Err(bad(format!("{} is not a directory", base.display())));
            }
            let repo = git::repo_root(&base);

            let (cwd, worktree, base_ref) = if let Some(branch) = manual_worktree {
                let repo = repo.as_ref().ok_or_else(|| bad("worktrees need a git repo".into()))?;
                let base_ref = git::current_branch(repo);
                let path = git::worktree_add(repo, &branch, &st.config.worktrees)
                    .await
                    .map_err(|e| bad(format!("{e:#}")))?;
                (path.clone(), Some(path), base_ref)
            } else if req.auto_worktree {
                let repo = repo.as_ref().ok_or_else(|| bad("worktrees need a git repo".into()))?;
                let base_ref = git::current_branch(repo);
                let raw_branch = match &derived {
                    Some((_, b)) => b.clone(),
                    None => format!("feat/session-{}", &Uuid::new_v4().simple().to_string()[..6]),
                };
                let branch = git::unique_branch(repo, &raw_branch, &st.config.worktrees).await;
                let path = git::worktree_add(repo, &branch, &st.config.worktrees)
                    .await
                    .map_err(|e| bad(format!("{e:#}")))?;
                (path.clone(), Some(path), base_ref)
            } else {
                (base.clone(), None, None)
            };

            let project = repo.as_deref().and_then(file_name).or_else(|| file_name(&base));
            let branch = git::current_branch(&cwd);
            let should_touch = repo.is_some() || base != st.config.home;
            (None, cwd, project, repo, worktree, branch, base_ref, should_touch.then_some(base), None)
        } else {
            let id = Uuid::new_v4();
            let scratch = scratch_dir_for(&st.config.chats, id);
            tokio::fs::create_dir_all(&scratch)
                .await
                .map_err(|e| ApiError::internal(format!("creating chat scratch directory: {e}")))?;
            (Some(id), scratch.clone(), None, None, None, None, None, None, Some(scratch))
        };

    let name = manual_name
        .or_else(|| derived.map(|(t, _)| t))
        .unwrap_or_else(|| "New chat".into());

    let opts = SpawnOpts {
        id,
        name,
        agent,
        initial_prompt: prompt,
        initial_images: images,
        chat_model: non_empty(req.chat_model),
        chat_effort: non_empty(req.chat_effort),
        chat_mode: non_empty(req.chat_mode),
        cwd,
        project,
        repo,
        worktree,
        branch,
        base_ref,
    };
    let info = match st.start(opts).await {
        Ok(info) => info,
        Err(e) => {
            if let Some(dir) = created_scratch {
                let _ = tokio::fs::remove_dir_all(&dir).await;
            }
            return Err(ApiError::internal(e));
        }
    };
    if let Some(base) = touch_base {
        st.db.touch_project(base.to_string_lossy().into_owned(), now_ms());
    }
    Ok(Json(info))
}

fn is_placeholder_chat_name(s: &Session, current: &str) -> bool {
    let trimmed = current.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("new chat")
        || trimmed.eq_ignore_ascii_case("new session")
        || trimmed == s.command
    {
        return true;
    }
    if let Some(proj) = s.project.as_deref() {
        if trimmed == proj {
            return true;
        }
        if let Some(branch) = s.info().branch
            && trimmed == format!("{proj}/{branch}")
        {
            return true;
        }
    }
    looks_like_branch(trimmed)
}

#[derive(Deserialize)]
struct StoredUiNamingWrapper {
    naming: Option<NamingOpts>,
}

pub(crate) fn maybe_auto_name_chat(st: AppState, s: Arc<Session>, prompt: String) {
    let prompt = prompt.trim().to_string();
    if prompt.is_empty() {
        return;
    }
    let naming_prompt = if let Some((cmd, args)) = crate::chat::commands::parse_slash_command(&prompt) {
        if args.is_empty() && matches!(cmd.to_ascii_lowercase().as_str(), "clear" | "new" | "compact") {
            return;
        }
        if args.is_empty() {
            cmd.to_string()
        } else {
            args.to_string()
        }
    } else {
        prompt
    };
    let current = s.name();
    if !is_placeholder_chat_name(&s, &current) {
        return;
    }
    let (fallback_title, _) = derive_names_heuristic(&naming_prompt);
    s.rename(fallback_title.clone());

    tokio::spawn(async move {
        let naming = match st.db.get_setting(UI_SETTINGS_KEY.into()).await {
            Ok(Some((raw, _))) => serde_json::from_str::<StoredUiNamingWrapper>(&raw)
                .ok()
                .and_then(|w| w.naming)
                .unwrap_or_default(),
            _ => NamingOpts::default(),
        };
        if !naming.enabled {
            return;
        }
        if let Some((Some(title), _)) = cli_derive_names(&naming_prompt, &naming, false).await
            && s.name() == fallback_title
            && title != fallback_title
        {
            s.rename(title);
        }
    });
}

pub async fn relaunch(
    State(st): State<AppState>,
    UrlPath(id): UrlPath<Uuid>,
) -> Result<Json<SessionInfo>, ApiError> {
    let old = require_session(&st, &id)?;
    if old.archived_at().is_none() && old.running() {
        return Err(ApiError(StatusCode::CONFLICT, "only archived or stopped sessions can be relaunched".into()));
    }
    let mut opts = old.relaunch_opts();
    let created_scratch = if old.project.is_none() {
        let new_id = Uuid::new_v4();
        let scratch = scratch_dir_for(&st.config.chats, new_id);
        tokio::fs::create_dir_all(&scratch)
            .await
            .map_err(|e| ApiError::internal(format!("creating chat scratch directory: {e}")))?;
        opts.id = Some(new_id);
        opts.cwd = scratch.clone();
        Some(scratch)
    } else {
        if !old.cwd.is_dir() {
            return Err(ApiError(StatusCode::BAD_REQUEST, format!("{} no longer exists", old.cwd.display())));
        }
        None
    };
    let info = match st.start(opts).await {
        Ok(info) => info,
        Err(e) => {
            if let Some(dir) = created_scratch {
                let _ = tokio::fs::remove_dir_all(&dir).await;
            }
            return Err(ApiError::internal(e));
        }
    };
    tracing::info!(old = %id, new = %info.id, "session relaunched");
    Ok(Json(info))
}

#[derive(Deserialize)]
pub struct RenameReq {
    name: String,
}

pub async fn rename(
    State(st): State<AppState>,
    UrlPath(id): UrlPath<Uuid>,
    Json(req): Json<RenameReq>,
) -> Result<Json<SessionInfo>, ApiError> {
    let name = req.name.trim();
    if name.is_empty() {
        return Err(ApiError(StatusCode::BAD_REQUEST, "name is empty".into()));
    }
    let s = require_session(&st, &id)?;
    s.rename(name.to_string());
    Ok(Json(s.info()))
}

#[derive(Deserialize)]
pub struct RemoveQuery {
    #[serde(default)]
    worktree: bool,
    #[serde(default)]
    force: bool,
}

pub async fn archive(
    State(st): State<AppState>,
    UrlPath(id): UrlPath<Uuid>,
    Query(q): Query<RemoveQuery>,
) -> Result<Json<SessionInfo>, ApiError> {
    let s = require_session(&st, &id)?;
    if q.worktree {
        let (Some(repo), Some(wt)) = (&s.repo, &s.worktree) else {
            return Err(ApiError(StatusCode::BAD_REQUEST, "session has no worktree".into()));
        };
        s.terminate(KILL_GRACE).await;
        git::worktree_remove(repo, wt, q.force)
            .await
            .map_err(|e| ApiError(StatusCode::CONFLICT, format!("{e:#}")))?;
    }
    s.set_archived(Some(now_ms()));
    tracing::info!(%id, name = %s.name(), "session archived");
    let info = s.info();
    if !q.worktree {
        tokio::spawn(async move {
            s.terminate(KILL_GRACE).await;
        });
    }
    Ok(Json(info))
}

pub async fn unarchive(
    State(st): State<AppState>,
    UrlPath(id): UrlPath<Uuid>,
) -> Result<Json<SessionInfo>, ApiError> {
    let s = require_session(&st, &id)?;
    s.set_archived(None);
    tracing::info!(%id, name = %s.name(), "session unarchived");
    Ok(Json(s.info()))
}

pub async fn remove(
    State(st): State<AppState>,
    UrlPath(id): UrlPath<Uuid>,
    Query(q): Query<RemoveQuery>,
) -> Result<StatusCode, ApiError> {
    let s = require_session(&st, &id)?;
    if q.worktree {
        let (Some(repo), Some(wt)) = (&s.repo, &s.worktree) else {
            return Err(ApiError(StatusCode::BAD_REQUEST, "session has no worktree".into()));
        };
        s.terminate(KILL_GRACE).await;
        git::worktree_remove(repo, wt, q.force)
            .await
            .map_err(|e| ApiError(StatusCode::CONFLICT, format!("{e:#}")))?;
    }
    let cleanup_scratch = is_managed_scratch_dir(
        &s.cwd,
        s.project.as_deref(),
        s.repo.as_deref(),
        s.worktree.as_deref(),
        &st.config.chats,
        s.id,
    )
    .then(|| s.cwd.clone());

    if st.remove_session(&id).is_none() {
        return Err(ApiError(StatusCode::NOT_FOUND, "no such session".into()));
    }
    s.mark_removed();
    tracing::info!(%id, name = %s.name(), "session removed");
    let attachments_dir = attachments::session_dir(&st.config.attachments, id);
    tokio::spawn(async move {
        s.terminate(KILL_GRACE).await;
        if let Err(e) = tokio::fs::remove_dir_all(&attachments_dir).await
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(dir = %attachments_dir.display(), "failed to remove chat attachments: {e}");
        }
        if let Some(dir) = cleanup_scratch
            && let Err(e) = tokio::fs::remove_dir_all(&dir).await
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(dir = %dir.display(), "failed to remove chat scratch directory: {e}");
        }
    });
    Ok(StatusCode::NO_CONTENT)
}

/// Serves an image previously attached to a chat prompt.
pub async fn attachment(
    State(st): State<AppState>,
    UrlPath((id, file)): UrlPath<(Uuid, String)>,
) -> Result<Response, ApiError> {
    require_session(&st, &id)?;
    let media_type = attachments::parse_image_id(&file)
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "no such attachment".into()))?;
    let path = attachments::session_dir(&st.config.attachments, id).join(&file);
    let bytes = match tokio::fs::read(&path).await {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(ApiError(StatusCode::NOT_FOUND, "no such attachment".into()));
        }
        Err(e) => return Err(ApiError::internal(e)),
    };
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, media_type)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CACHE_CONTROL, "private, max-age=31536000, immutable")
        .body(Body::from(bytes))
        .map_err(ApiError::internal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_title_rejects_branch_slugs_and_keeps_descriptive_names() {
        assert_eq!(sanitize_title("feat/new-session-ui"), None);
        assert_eq!(sanitize_title("fix/login-bug"), None);
        assert_eq!(sanitize_title("lemon/main"), None);
        assert_eq!(
            sanitize_title("Optimize new session dialog"),
            Some("Optimize new session dialog".into())
        );
    }

    #[test]
    fn heuristic_title_is_short_and_never_a_branch_slug() {
        let (title, branch) = derive_names_heuristic("Arregla el nombre de las sesiones web para que sea descriptivo");
        assert!(branch.starts_with("fix/"));
        assert!(!looks_like_branch(&title));
        assert!(title.starts_with("Arregla"));
    }

    #[test]
    fn naming_commands_use_lightweight_defaults_and_effort() {
        assert_eq!(
            build_naming_command("claude", None, None, "'p'").as_deref(),
            Some("claude -p --no-session-persistence --tools '' --model 'haiku' --effort 'low' 'p'")
        );
        assert_eq!(
            build_naming_command("agy", None, None, "'p'").as_deref(),
            Some("agy -p --disable-slash-commands '--model' 'gemini-4-hydrogen-low' 'p'")
        );
        assert_eq!(
            build_naming_command("agy", Some("gemini-4-neon"), Some("medium"), "'p'").as_deref(),
            Some("agy -p --disable-slash-commands '--model' 'gemini-4-neon-medium' 'p'")
        );
        assert_eq!(
            build_naming_command("agy", Some("gemini-pro-orchestrator-neon"), Some("low"), "'p'").as_deref(),
            Some("agy -p --disable-slash-commands '--model' 'gemini-pro-orchestrator-neon' 'p'")
        );
        assert_eq!(
            build_naming_command("codex", None, None, "'p'").as_deref(),
            Some(r#"codex exec --skip-git-repo-check -m 'gpt-6-luna' -c 'model_reasoning_effort="low"' 'p'"#)
        );
        assert_eq!(
            build_naming_command("codex", Some("gpt-5.6-luna"), Some("medium"), "'p'").as_deref(),
            Some(r#"codex exec --skip-git-repo-check -m 'gpt-5.6-luna' -c 'model_reasoning_effort="medium"' 'p'"#)
        );
    }

    #[test]
    fn managed_scratch_dir_matches_only_projectless_session_folder() {
        let chats = PathBuf::from("/home/alice/.lemon/chats");
        let id = Uuid::new_v4();
        let scratch = scratch_dir_for(&chats, id);

        assert!(is_managed_scratch_dir(&scratch, None, None, None, &chats, id));
        assert!(!is_managed_scratch_dir(&scratch, Some("proj"), None, None, &chats, id));
        assert!(!is_managed_scratch_dir(&scratch, None, Some(Path::new("/repo")), None, &chats, id));
        assert!(!is_managed_scratch_dir(&scratch, None, None, Some(Path::new("/wt")), &chats, id));
        assert!(!is_managed_scratch_dir(Path::new("/home/alice"), None, None, None, &chats, id));
        assert!(!is_managed_scratch_dir(&scratch_dir_for(&chats, Uuid::new_v4()), None, None, None, &chats, id));
    }

    #[tokio::test]
    async fn projectless_session_creates_and_cleans_up_scratch_dir() {
        let tmp = std::env::temp_dir().join(format!("lemon-projless-test-{}", Uuid::new_v4()));
        let chats = tmp.join("chats");
        let db = crate::db::Db::open(&tmp.join("lemon.db")).unwrap();
        let cfg = crate::config::Config {
            host: "127.0.0.1".into(),
            port: 0,
            token: None,
            roots: vec![tmp.clone()],
            worktrees: tmp.join("worktrees"),
            chats: chats.clone(),
            attachments: tmp.join("attachments"),
            db: tmp.join("lemon.db"),
            scrollback_lines: 100,
            home: tmp.clone(),
            repo: "albersola/lemon".into(),
            update_check: false,
        };
        let st = AppState::new(cfg, db);

        // Worktrees are rejected when no project is selected.
        let wt_err = create(
            State(st.clone()),
            Json(CreateReq {
                agent: Some(AgentKind::Claude),
                command: None,
                chat_model: None,
                chat_effort: None,
                chat_mode: None,
                project: None,
                worktree: None,
                auto_worktree: true,
                name: None,
                prompt: None,
                images: Vec::new(),
                naming: None,
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(wt_err.0, StatusCode::BAD_REQUEST);

        // Creating without a project provisions an isolated scratch dir.
        let Json(info) = create(
            State(st.clone()),
            Json(CreateReq {
                agent: Some(AgentKind::Claude),
                command: None,
                chat_model: None,
                chat_effort: None,
                chat_mode: None,
                project: None,
                worktree: None,
                auto_worktree: false,
                name: Some("Quick question".into()),
                prompt: None,
                images: Vec::new(),
                naming: None,
            }),
        )
        .await
        .unwrap();

        assert_eq!(info.project, None);
        assert_eq!(info.repo, None);
        assert_eq!(info.branch, None);
        assert_eq!(info.worktree, None);
        let scratch = PathBuf::from(&info.cwd);
        assert_eq!(scratch, scratch_dir_for(&chats, info.id));
        assert!(scratch.is_dir());
        assert!(st.db.recent_projects().await.unwrap().is_empty());

        // Deleting permanently cleans up the scratch dir.
        let status = remove(
            State(st.clone()),
            UrlPath(info.id),
            Query(RemoveQuery { worktree: false, force: false }),
        )
        .await
        .unwrap();
        assert_eq!(status, StatusCode::NO_CONTENT);

        for _ in 0..40 {
            if !scratch.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(!scratch.exists(), "scratch dir should be removed after delete");

        let _ = tokio::fs::remove_dir_all(&tmp).await;
    }
}
