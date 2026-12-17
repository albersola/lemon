use std::{
    collections::{BTreeMap, HashMap},
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use serde_json::Value;
use tokio::{io::AsyncWriteExt, process::Command};

pub use crate::chat::AgentKind;
use super::WorkspaceError;

const FAST_TTL: Duration = Duration::from_secs(60);
const AGY_TTL: Duration = Duration::from_secs(120);
const MIN_FORCE_INTERVAL: Duration = Duration::from_secs(10);
const CURL_TIMEOUT_SECS: u64 = 8;
const AGY_TIMEOUT: Duration = Duration::from_secs(25);

#[derive(Clone, Debug, Serialize)]
pub struct QuotaWindow {
    pub used_percent: f64,
    pub resets_at: Option<u64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct AgentQuota {
    pub agent: AgentKind,
    pub five_hour: Option<QuotaWindow>,
    pub weekly: Option<QuotaWindow>,
    pub loading: bool,
    pub error: Option<String>,
    pub updated_at: Option<u64>,
}

impl AgentQuota {
    fn empty(agent: AgentKind, loading: bool) -> Self {
        Self {
            agent,
            five_hour: None,
            weekly: None,
            loading,
            error: None,
            updated_at: None,
        }
    }

    fn failed(agent: AgentKind, error: impl Into<String>) -> Self {
        Self {
            agent,
            five_hour: None,
            weekly: None,
            loading: false,
            error: Some(error.into()),
            updated_at: Some(now_ms()),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct SessionContext {
    pub agent: AgentKind,
    pub model: Option<String>,
    pub context_tokens: u64,
    pub context_window: Option<u64>,
    pub messages: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_creation_input_tokens: u64,
    pub cache_read_input_tokens: u64,
    pub transcript: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Usage {
    pub agent: Option<AgentKind>,
    pub session: Option<SessionContext>,
    pub quotas: Vec<AgentQuota>,
}

#[derive(Clone, Debug)]
pub struct SessionUsageInput {
    pub id: uuid::Uuid,
    pub name: String,
    pub command: String,
    pub cwd: PathBuf,
    pub project: Option<String>,
    pub branch: Option<String>,
    pub status: crate::session::Status,
    pub running: bool,
    pub started_at: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct SessionUsageSummary {
    pub id: uuid::Uuid,
    pub name: String,
    pub project: Option<String>,
    pub branch: Option<String>,
    pub status: crate::session::Status,
    pub running: bool,
    pub started_at: u64,
    pub agent: Option<AgentKind>,
    pub context: Option<SessionContext>,
}

#[derive(Clone, Debug, Serialize)]
pub struct GlobalUsage {
    pub quotas: Vec<AgentQuota>,
    pub sessions: Vec<SessionUsageSummary>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatsRange {
    Today,
    Days7,
    Days30,
    All,
}

impl StatsRange {
    pub fn parse(s: Option<&str>) -> Self {
        match s {
            Some("today") | Some("1d") => Self::Today,
            Some("30d") => Self::Days30,
            Some("all") => Self::All,
            _ => Self::Days7,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Today => "today",
            Self::Days7 => "7d",
            Self::Days30 => "30d",
            Self::All => "all",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct LemonSessionCounts {
    pub active: usize,
    pub running: usize,
    pub archived: usize,
    pub total: usize,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct TokenTotals {
    pub sessions: u64,
    pub messages: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_creation_tokens: u64,
    pub cache_read_tokens: u64,
    pub total_tokens: u64,
    pub cache_hit_ratio: f64,
}

impl TokenTotals {
    fn add_tokens(&mut self, input: u64, output: u64, cache_creation: u64, cache_read: u64, messages: u64) {
        self.messages = self.messages.saturating_add(messages);
        self.input_tokens = self.input_tokens.saturating_add(input);
        self.output_tokens = self.output_tokens.saturating_add(output);
        self.cache_creation_tokens = self.cache_creation_tokens.saturating_add(cache_creation);
        self.cache_read_tokens = self.cache_read_tokens.saturating_add(cache_read);
        self.recompute();
    }

    fn merge(&mut self, other: &TokenTotals) {
        self.sessions = self.sessions.saturating_add(other.sessions);
        self.messages = self.messages.saturating_add(other.messages);
        self.input_tokens = self.input_tokens.saturating_add(other.input_tokens);
        self.output_tokens = self.output_tokens.saturating_add(other.output_tokens);
        self.cache_creation_tokens = self.cache_creation_tokens.saturating_add(other.cache_creation_tokens);
        self.cache_read_tokens = self.cache_read_tokens.saturating_add(other.cache_read_tokens);
        self.recompute();
    }

    fn recompute(&mut self) {
        self.total_tokens = self
            .input_tokens
            .saturating_add(self.output_tokens)
            .saturating_add(self.cache_creation_tokens)
            .saturating_add(self.cache_read_tokens);
        let denom = self
            .input_tokens
            .saturating_add(self.cache_creation_tokens)
            .saturating_add(self.cache_read_tokens);
        self.cache_hit_ratio = if denom > 0 {
            self.cache_read_tokens as f64 / denom as f64
        } else {
            0.0
        };
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct AgentStats {
    pub agent: AgentKind,
    pub totals: TokenTotals,
}

#[derive(Clone, Debug, Serialize)]
pub struct ModelStats {
    pub agent: AgentKind,
    pub model: String,
    pub totals: TokenTotals,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct DayAgentTokens {
    pub claude: u64,
    pub codex: u64,
    pub agy: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct DayStats {
    pub day: String,
    pub total_tokens: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_creation_tokens: u64,
    pub messages: u64,
    pub sessions: u64,
    pub by_agent: DayAgentTokens,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProjectStats {
    pub project: String,
    pub path: Option<String>,
    pub totals: TokenTotals,
}

#[derive(Clone, Debug, Serialize)]
pub struct StatsResponse {
    pub range: String,
    pub generated_at: u64,
    pub totals: TokenTotals,
    pub by_agent: Vec<AgentStats>,
    pub by_model: Vec<ModelStats>,
    pub by_day: Vec<DayStats>,
    pub by_project: Vec<ProjectStats>,
    pub lemon_sessions: LemonSessionCounts,
}

#[derive(Clone, Debug)]
struct TranscriptRecord {
    agent: AgentKind,
    project: String,
    project_path: Option<String>,
    last_ms: u64,
    totals: TokenTotals,
    models: Vec<(String, TokenTotals)>,
}

#[derive(Clone, Debug)]
struct CachedFile {
    mtime_ms: u64,
    len: u64,
    record: Option<TranscriptRecord>,
}

#[derive(Default)]
pub struct StatsCache {
    files: Mutex<HashMap<PathBuf, CachedFile>>,
}

impl StatsCache {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }
}

#[derive(Default)]
struct CacheEntry {
    quota: Option<AgentQuota>,
    fetched_at: Option<Instant>,
    refreshing: bool,
}

#[derive(Default)]
pub struct QuotaCache {
    entries: Mutex<HashMap<AgentKind, CacheEntry>>,
}

impl QuotaCache {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub async fn all(self: &Arc<Self>, home: PathBuf, force: bool) -> Vec<AgentQuota> {
        let mut wait_claude = false;
        let mut wait_codex = false;
        let mut bg_claude = false;
        let mut bg_codex = false;
        let mut bg_agy = false;

        {
            let mut map = self.entries.lock().unwrap();
            for agent in AgentKind::ALL {
                let entry = map.entry(agent).or_default();
                if entry.refreshing {
                    continue;
                }
                let ttl = if agent == AgentKind::Agy { AGY_TTL } else { FAST_TTL };
                let cold = entry.fetched_at.is_none();
                let stale = entry.fetched_at.is_none_or(|t| t.elapsed() >= ttl);
                let can_force = force && entry.fetched_at.is_none_or(|t| t.elapsed() >= MIN_FORCE_INTERVAL);
                if !(cold || stale || can_force) {
                    continue;
                }
                entry.refreshing = true;
                match agent {
                    AgentKind::Claude if cold || can_force => wait_claude = true,
                    AgentKind::Codex if cold || can_force => wait_codex = true,
                    AgentKind::Claude => bg_claude = true,
                    AgentKind::Codex => bg_codex = true,
                    AgentKind::Agy => bg_agy = true,
                }
            }
        }

        if bg_claude {
            self.spawn_refresh(AgentKind::Claude, home.clone());
        }
        if bg_codex {
            self.spawn_refresh(AgentKind::Codex, home.clone());
        }
        if bg_agy {
            self.spawn_refresh(AgentKind::Agy, home.clone());
        }

        if wait_claude || wait_codex {
            let c_fut = async {
                if wait_claude {
                    let q = fetch_quota(AgentKind::Claude, &home).await;
                    self.finish_refresh(AgentKind::Claude, q);
                }
            };
            let x_fut = async {
                if wait_codex {
                    let q = fetch_quota(AgentKind::Codex, &home).await;
                    self.finish_refresh(AgentKind::Codex, q);
                }
            };
            tokio::join!(c_fut, x_fut);
        }

        let map = self.entries.lock().unwrap();
        AgentKind::ALL
            .into_iter()
            .map(|agent| match map.get(&agent) {
                Some(entry) => match &entry.quota {
                    Some(q) => {
                        let mut out = q.clone();
                        out.loading = entry.refreshing;
                        out
                    }
                    None => AgentQuota::empty(agent, entry.refreshing),
                },
                None => AgentQuota::empty(agent, false),
            })
            .collect()
    }

    fn spawn_refresh(self: &Arc<Self>, agent: AgentKind, home: PathBuf) {
        let cache = Arc::clone(self);
        tokio::spawn(async move {
            let q = fetch_quota(agent, &home).await;
            cache.finish_refresh(agent, q);
        });
    }

    fn finish_refresh(&self, agent: AgentKind, quota: AgentQuota) {
        let mut map = self.entries.lock().unwrap();
        let entry = map.entry(agent).or_default();
        let keep_prev = quota.error.is_some()
            && quota.five_hour.is_none()
            && quota.weekly.is_none()
            && entry
                .quota
                .as_ref()
                .is_some_and(|prev| prev.five_hour.is_some() || prev.weekly.is_some());
        if !keep_prev {
            entry.quota = Some(quota);
        }
        entry.fetched_at = Some(Instant::now());
        entry.refreshing = false;
    }
}

pub async fn for_session(
    home: &Path,
    command: &str,
    cwd: &Path,
    started_at: u64,
    cache: &Arc<QuotaCache>,
    force_refresh: bool,
) -> Result<Usage, WorkspaceError> {
    let cmd_agent = detect_agent_from_command(command);
    let home_bg = home.to_path_buf();
    let cwd_bg = cwd.to_path_buf();
    let since = started_at.saturating_sub(5_000);

    let context_fut = tokio::task::spawn_blocking(move || find_session_context(&home_bg, &cwd_bg, since, cmd_agent));
    let quotas_fut = cache.all(home.to_path_buf(), force_refresh);

    let (context_res, quotas) = tokio::join!(context_fut, quotas_fut);
    let session = context_res.map_err(WorkspaceError::internal)?;
    let agent = session.as_ref().map(|s| s.agent).or(cmd_agent);

    Ok(Usage { agent, session, quotas })
}

pub async fn global_usage(
    home: &Path,
    sessions: Vec<SessionUsageInput>,
    cache: &Arc<QuotaCache>,
    force_refresh: bool,
) -> Result<GlobalUsage, WorkspaceError> {
    let home_bg = home.to_path_buf();
    let sessions_fut = tokio::task::spawn_blocking(move || {
        sessions
            .into_iter()
            .map(|s| {
                let cmd_agent = detect_agent_from_command(&s.command);
                let since = s.started_at.saturating_sub(5_000);
                let context = find_session_context(&home_bg, &s.cwd, since, cmd_agent);
                let agent = context.as_ref().map(|c| c.agent).or(cmd_agent);
                SessionUsageSummary {
                    id: s.id,
                    name: s.name,
                    project: s.project,
                    branch: s.branch,
                    status: s.status,
                    running: s.running,
                    started_at: s.started_at,
                    agent,
                    context,
                }
            })
            .collect::<Vec<_>>()
    });
    let quotas_fut = cache.all(home.to_path_buf(), force_refresh);

    let (sessions_res, quotas) = tokio::join!(sessions_fut, quotas_fut);
    let sessions = sessions_res.map_err(WorkspaceError::internal)?;
    Ok(GlobalUsage { quotas, sessions })
}

pub async fn collect_stats(
    home: &Path,
    range: StatsRange,
    tz_offset_mins: i64,
    lemon_sessions: LemonSessionCounts,
    cache: &Arc<StatsCache>,
) -> Result<StatsResponse, WorkspaceError> {
    let home_bg = home.to_path_buf();
    let cache_bg = Arc::clone(cache);
    tokio::task::spawn_blocking(move || {
        collect_stats_sync(&home_bg, range, tz_offset_mins, now_ms(), lemon_sessions, &cache_bg)
    })
    .await
    .map_err(WorkspaceError::internal)
}

fn collect_stats_sync(
    home: &Path,
    range: StatsRange,
    tz_offset_mins: i64,
    now: u64,
    lemon_sessions: LemonSessionCounts,
    cache: &StatsCache,
) -> StatsResponse {
    let tz = tz_offset_mins.clamp(-840, 840);
    let today_day_num = local_day_number(now, tz);
    let min_day_num: Option<i64> = match range {
        StatsRange::Today => Some(today_day_num),
        StatsRange::Days7 => Some(today_day_num - 6),
        StatsRange::Days30 => Some(today_day_num - 29),
        StatsRange::All => None,
    };

    let records = load_all_transcript_records(home, cache);

    let mut totals = TokenTotals::default();
    let mut agent_map: HashMap<AgentKind, TokenTotals> = HashMap::new();
    let mut model_map: HashMap<(AgentKind, String), TokenTotals> = HashMap::new();
    let mut project_map: HashMap<String, (Option<String>, TokenTotals)> = HashMap::new();
    let mut day_map: BTreeMap<i64, DayStats> = BTreeMap::new();

    if let Some(start_day) = min_day_num {
        for d in start_day..=today_day_num {
            day_map.insert(d, empty_day_stats(d));
        }
    }

    for rec in records {
        let rec_day = local_day_number(rec.last_ms, tz);
        if let Some(min_d) = min_day_num
            && rec_day < min_d
        {
            continue;
        }
        if rec.totals.messages == 0 && rec.totals.total_tokens == 0 {
            continue;
        }

        totals.merge(&rec.totals);
        agent_map.entry(rec.agent).or_default().merge(&rec.totals);

        if rec.models.is_empty() {
            model_map
                .entry((rec.agent, "unknown".to_string()))
                .or_default()
                .merge(&rec.totals);
        } else {
            for (model, mt) in &rec.models {
                model_map.entry((rec.agent, model.clone())).or_default().merge(mt);
            }
        }

        let proj_entry = project_map
            .entry(rec.project.clone())
            .or_insert_with(|| (rec.project_path.clone(), TokenTotals::default()));
        if proj_entry.0.is_none() && rec.project_path.is_some() {
            proj_entry.0 = rec.project_path.clone();
        }
        proj_entry.1.merge(&rec.totals);

        let day_entry = day_map.entry(rec_day).or_insert_with(|| empty_day_stats(rec_day));
        day_entry.total_tokens = day_entry.total_tokens.saturating_add(rec.totals.total_tokens);
        day_entry.input_tokens = day_entry.input_tokens.saturating_add(rec.totals.input_tokens);
        day_entry.output_tokens = day_entry.output_tokens.saturating_add(rec.totals.output_tokens);
        day_entry.cache_read_tokens = day_entry
            .cache_read_tokens
            .saturating_add(rec.totals.cache_read_tokens);
        day_entry.cache_creation_tokens = day_entry
            .cache_creation_tokens
            .saturating_add(rec.totals.cache_creation_tokens);
        day_entry.cache_tokens = day_entry
            .cache_read_tokens
            .saturating_add(day_entry.cache_creation_tokens);
        day_entry.messages = day_entry.messages.saturating_add(rec.totals.messages);
        day_entry.sessions = day_entry.sessions.saturating_add(rec.totals.sessions);
        match rec.agent {
            AgentKind::Claude => {
                day_entry.by_agent.claude = day_entry.by_agent.claude.saturating_add(rec.totals.total_tokens);
            }
            AgentKind::Codex => {
                day_entry.by_agent.codex = day_entry.by_agent.codex.saturating_add(rec.totals.total_tokens);
            }
            AgentKind::Agy => {
                day_entry.by_agent.agy = day_entry.by_agent.agy.saturating_add(rec.totals.total_tokens);
            }
        }
    }

    if range == StatsRange::All
        && let (Some(&first), Some(&last)) = (day_map.keys().next(), day_map.keys().next_back())
        && last - first <= 45
    {
        for d in first..=last {
            day_map.entry(d).or_insert_with(|| empty_day_stats(d));
        }
    }

    let by_agent = AgentKind::ALL
        .into_iter()
        .map(|agent| AgentStats {
            agent,
            totals: agent_map.remove(&agent).unwrap_or_default(),
        })
        .collect();

    let mut by_model: Vec<ModelStats> = model_map
        .into_iter()
        .map(|((agent, model), totals)| ModelStats { agent, model, totals })
        .collect();
    by_model.sort_by(|a, b| {
        b.totals
            .total_tokens
            .cmp(&a.totals.total_tokens)
            .then_with(|| a.model.cmp(&b.model))
    });
    by_model.truncate(15);

    let mut by_project: Vec<ProjectStats> = project_map
        .into_iter()
        .map(|(project, (path, totals))| ProjectStats { project, path, totals })
        .collect();
    by_project.sort_by(|a, b| {
        b.totals
            .total_tokens
            .cmp(&a.totals.total_tokens)
            .then_with(|| a.project.cmp(&b.project))
    });
    by_project.truncate(10);

    let by_day = day_map.into_values().collect();

    StatsResponse {
        range: range.as_str().to_string(),
        generated_at: now,
        totals,
        by_agent,
        by_model,
        by_day,
        by_project,
        lemon_sessions,
    }
}

fn empty_day_stats(day_num: i64) -> DayStats {
    DayStats {
        day: format_ymd(day_num),
        total_tokens: 0,
        input_tokens: 0,
        output_tokens: 0,
        cache_tokens: 0,
        cache_read_tokens: 0,
        cache_creation_tokens: 0,
        messages: 0,
        sessions: 0,
        by_agent: DayAgentTokens::default(),
    }
}

struct TranscriptCandidate {
    agent: AgentKind,
    path: PathBuf,
    mtime_ms: u64,
    len: u64,
    ws_hint: Option<String>,
    db_mtime: Option<u64>,
}

fn load_all_transcript_records(home: &Path, cache: &StatsCache) -> Vec<TranscriptRecord> {
    let mut candidates: Vec<TranscriptCandidate> = Vec::new();

    let claude_root = home.join(".claude/projects");
    if let Ok(proj_dirs) = std::fs::read_dir(&claude_root) {
        for dir_entry in proj_dirs.flatten() {
            let dir_path = dir_entry.path();
            if !dir_entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let Ok(files) = std::fs::read_dir(&dir_path) else { continue };
            for f in files.flatten() {
                let p = f.path();
                if p.extension().is_some_and(|x| x == "jsonl")
                    && let Ok(meta) = f.metadata()
                    && meta.is_file()
                    && let Some(mtime) = modified_ms(&meta)
                {
                    candidates.push(TranscriptCandidate {
                        agent: AgentKind::Claude,
                        path: p,
                        mtime_ms: mtime,
                        len: meta.len(),
                        ws_hint: None,
                        db_mtime: None,
                    });
                }
            }
        }
    }

    let codex_root = home.join(".codex/sessions");
    for (mtime, p) in recent_jsonl_files(&codex_root, 0, 4) {
        if let Ok(meta) = std::fs::metadata(&p) {
            candidates.push(TranscriptCandidate {
                agent: AgentKind::Codex,
                path: p,
                mtime_ms: mtime,
                len: meta.len(),
                ws_hint: None,
                db_mtime: None,
            });
        }
    }

    let agy_dir = home.join(".gemini/antigravity-cli");
    let agy_meta = load_agy_summary_map(&agy_dir);
    let brain_dir = agy_dir.join("brain");
    if let Ok(conv_dirs) = std::fs::read_dir(&brain_dir) {
        for entry in conv_dirs.flatten() {
            if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let conv_id = entry.file_name().to_string_lossy().into_owned();
            let p = entry.path().join(".system_generated/logs/transcript.jsonl");
            if let Ok(meta) = std::fs::metadata(&p)
                && meta.is_file()
                && let Some(mtime) = modified_ms(&meta)
            {
                let (ws_path, db_mtime) = agy_meta.get(&conv_id).cloned().unwrap_or((None, None));
                candidates.push(TranscriptCandidate {
                    agent: AgentKind::Agy,
                    path: p,
                    mtime_ms: mtime,
                    len: meta.len(),
                    ws_hint: ws_path,
                    db_mtime,
                });
            }
        }
    }

    let mut records = Vec::with_capacity(candidates.len());
    let mut to_parse = Vec::new();
    {
        let map = cache.files.lock().unwrap();
        for item in candidates {
            if let Some(hit) = map.get(&item.path)
                && hit.mtime_ms == item.mtime_ms
                && hit.len == item.len
            {
                if let Some(rec) = &hit.record {
                    records.push(rec.clone());
                }
            } else {
                to_parse.push(item);
            }
        }
    }

    if !to_parse.is_empty() {
        let mut parsed = Vec::with_capacity(to_parse.len());
        for c in to_parse {
            let rec = match c.agent {
                AgentKind::Claude => parse_claude_stats(&c.path, c.mtime_ms),
                AgentKind::Codex => parse_codex_stats(&c.path, c.mtime_ms),
                AgentKind::Agy => parse_agy_stats(&c.path, c.mtime_ms, c.ws_hint.as_deref(), c.db_mtime),
            };
            if let Some(r) = &rec {
                records.push(r.clone());
            }
            parsed.push((
                c.path,
                CachedFile { mtime_ms: c.mtime_ms, len: c.len, record: rec },
            ));
        }
        let mut map = cache.files.lock().unwrap();
        for (path, entry) in parsed {
            map.insert(path, entry);
        }
    }

    records
}

fn load_agy_summary_map(agy_dir: &Path) -> HashMap<String, (Option<String>, Option<u64>)> {
    let mut map = HashMap::new();
    let db_path = agy_dir.join("conversation_summaries.db");
    if !db_path.exists() {
        return map;
    }
    let Ok(conn) = Connection::open_with_flags(
        &db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) else {
        return map;
    };
    let _ = conn.busy_timeout(Duration::from_millis(500));
    let Ok(mut stmt) = conn.prepare(
        "SELECT conversation_id, workspace_uris, last_modified_time FROM conversation_summaries",
    ) else {
        return map;
    };
    let Ok(rows) = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    }) else {
        return map;
    };
    for (conv_id, uris_json, modified_str) in rows.flatten() {
        let ws = serde_json::from_str::<Vec<String>>(&uris_json)
            .ok()
            .and_then(|v| v.into_iter().next())
            .map(|u| {
                let raw = u.strip_prefix("file://").unwrap_or(&u);
                percent_decode(raw).trim_end_matches('/').to_string()
            })
            .filter(|s| !s.is_empty());
        let ts = parse_rfc3339_ms(&modified_str);
        map.insert(conv_id, (ws, ts));
    }
    map
}

fn is_scratch_chat_path(path: &Path) -> bool {
    path.parent().is_some_and(|parent| parent.ends_with(".lemon/chats"))
}

fn project_label_from_path(path: Option<&str>, fallback: &str) -> String {
    if let Some(p) = path {
        let trimmed = p.trim_end_matches('/');
        let pb = Path::new(trimmed);
        if is_scratch_chat_path(pb) {
            return "No project".to_string();
        }
        if let Some(name) = pb.file_name().and_then(|n| n.to_str()).filter(|s| !s.is_empty()) {
            return name.to_string();
        }
    }
    if fallback.contains("--lemon-chats-") || fallback.contains("-lemon-chats-") {
        return "No project".to_string();
    }
    fallback.to_string()
}

fn parse_claude_stats(path: &Path, mtime_ms: u64) -> Option<TranscriptRecord> {
    let file = std::fs::File::open(path).ok()?;
    let mut by_id: HashMap<String, (Option<String>, Value)> = HashMap::new();
    let mut cwd: Option<String> = None;
    let mut last_ms: Option<u64> = None;

    for (i, line) in BufReader::new(file).lines().map_while(Result::ok).enumerate() {
        if cwd.is_none() && line.contains("\"cwd\"")
            && let Ok(v) = serde_json::from_str::<Value>(&line)
            && let Some(c) = v["cwd"].as_str().filter(|s| !s.is_empty())
        {
            cwd = Some(c.to_string());
        }
        if !line.contains("\"usage\"") {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        let msg = &v["message"];
        let usage = &msg["usage"];
        if v["type"] != "assistant" || !usage.is_object() {
            continue;
        }
        if cwd.is_none()
            && let Some(c) = v["cwd"].as_str().filter(|s| !s.is_empty())
        {
            cwd = Some(c.to_string());
        }
        if let Some(ts) = v["timestamp"].as_str().and_then(parse_rfc3339_ms) {
            last_ms = Some(last_ms.map_or(ts, |prev| prev.max(ts)));
        }
        let model = msg["model"].as_str().map(str::to_string);
        let id = msg["id"].as_str().map(str::to_string).unwrap_or_else(|| format!("line:{i}"));
        by_id.insert(id, (model, usage.clone()));
    }

    if by_id.is_empty() {
        return None;
    }

    let mut totals = TokenTotals { sessions: 1, ..Default::default() };
    let mut per_model: HashMap<String, TokenTotals> = HashMap::new();
    for (model, u) in by_id.into_values() {
        let n = |k: &str| u[k].as_u64().unwrap_or(0);
        let inp = n("input_tokens");
        let out = n("output_tokens");
        let cw = n("cache_creation_input_tokens");
        let cr = n("cache_read_input_tokens");
        totals.add_tokens(inp, out, cw, cr, 1);
        let m_name = model.unwrap_or_else(|| "claude".to_string());
        let entry = per_model.entry(m_name).or_insert_with(|| TokenTotals {
            sessions: 1,
            ..Default::default()
        });
        entry.add_tokens(inp, out, cw, cr, 1);
    }

    let dir_fallback = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str())
        .unwrap_or("unknown");
    let project = project_label_from_path(cwd.as_deref(), dir_fallback);

    Some(TranscriptRecord {
        agent: AgentKind::Claude,
        project,
        project_path: cwd,
        last_ms: last_ms.unwrap_or(mtime_ms),
        totals,
        models: per_model.into_iter().collect(),
    })
}

fn parse_codex_stats(path: &Path, mtime_ms: u64) -> Option<TranscriptRecord> {
    let file = std::fs::File::open(path).ok()?;
    let mut cwd: Option<String> = None;
    let mut model: Option<String> = None;
    let mut last_ms: Option<u64> = None;
    let mut input_tokens = 0u64;
    let mut output_tokens = 0u64;
    let mut cache_read = 0u64;
    let mut cache_creation = 0u64;
    let mut messages = 0u64;
    let mut last_total = 0u64;

    for line in BufReader::new(file).lines().map_while(Result::ok) {
        if cwd.is_none() && line.contains("\"cwd\"")
            && let Ok(v) = serde_json::from_str::<Value>(&line)
        {
            let t = v["type"].as_str().unwrap_or("");
            if (t == "session_meta" || t == "turn_context")
                && let Some(c) = v["payload"]["cwd"].as_str().filter(|s| !s.is_empty())
            {
                cwd = Some(c.to_string());
            }
            if t == "turn_context"
                && let Some(m) = v["payload"]["model"].as_str()
            {
                model = Some(m.to_string());
            }
            continue;
        }
        if line.contains("\"turn_context\"") {
            if let Ok(v) = serde_json::from_str::<Value>(&line)
                && v["type"] == "turn_context"
                && let Some(m) = v["payload"]["model"].as_str()
            {
                model = Some(m.to_string());
            }
            continue;
        }
        if !line.contains("\"token_count\"") {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        let payload = &v["payload"];
        if v["type"] != "event_msg" || payload["type"] != "token_count" {
            continue;
        }
        if let Some(ts) = v["timestamp"].as_str().and_then(parse_rfc3339_ms) {
            last_ms = Some(last_ms.map_or(ts, |prev| prev.max(ts)));
        }
        let total_u = &payload["info"]["total_token_usage"];
        if total_u.is_object() {
            let total_all = total_u["total_tokens"].as_u64().unwrap_or(0);
            if total_all > last_total {
                messages += 1;
                last_total = total_all;
            }
            let raw_in = total_u["input_tokens"].as_u64().unwrap_or(0);
            let cached = total_u["cached_input_tokens"].as_u64().unwrap_or(0);
            input_tokens = raw_in.saturating_sub(cached);
            cache_read = cached;
            cache_creation = total_u["cache_write_input_tokens"].as_u64().unwrap_or(0);
            output_tokens = total_u["output_tokens"].as_u64().unwrap_or(0);
        }
    }

    if messages == 0 && input_tokens == 0 && output_tokens == 0 && cache_read == 0 {
        return None;
    }

    let mut totals = TokenTotals { sessions: 1, ..Default::default() };
    totals.add_tokens(input_tokens, output_tokens, cache_creation, cache_read, messages.max(1));
    let m_name = model.unwrap_or_else(|| "codex".to_string());
    let project = project_label_from_path(cwd.as_deref(), "unknown");

    Some(TranscriptRecord {
        agent: AgentKind::Codex,
        project,
        project_path: cwd,
        last_ms: last_ms.unwrap_or(mtime_ms),
        totals,
        models: vec![(m_name, totals)],
    })
}

fn parse_agy_stats(
    path: &Path,
    mtime_ms: u64,
    ws_hint: Option<&str>,
    db_mtime: Option<u64>,
) -> Option<TranscriptRecord> {
    let file = std::fs::File::open(path).ok()?;
    let mut totals = TokenTotals { sessions: 1, ..Default::default() };
    let mut per_model: HashMap<String, TokenTotals> = HashMap::new();
    let mut last_ms: Option<u64> = db_mtime;

    for line in BufReader::new(file).lines().map_while(Result::ok) {
        if !line.contains("\"PLANNER_RESPONSE\"") {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        if v["type"] != "PLANNER_RESPONSE" {
            continue;
        }
        let inp = v["input_tokens"].as_u64().unwrap_or(0);
        let cached = v["cache_read_tokens"].as_u64().unwrap_or(0);
        let out = v["output_tokens"].as_u64().unwrap_or(0);
        if inp == 0 && cached == 0 && out == 0 {
            continue;
        }
        if let Some(ts) = v["timestamp"].as_str().and_then(parse_rfc3339_ms) {
            last_ms = Some(last_ms.map_or(ts, |prev| prev.max(ts)));
        }
        totals.add_tokens(inp, out, 0, cached, 1);
        let m_name = v["model"].as_str().unwrap_or("agy").to_string();
        let entry = per_model.entry(m_name).or_insert_with(|| TokenTotals {
            sessions: 1,
            ..Default::default()
        });
        entry.add_tokens(inp, out, 0, cached, 1);
    }

    if totals.messages == 0 {
        return None;
    }

    let project_path = ws_hint.map(str::to_string);
    let project = project_label_from_path(ws_hint, "unknown");

    Some(TranscriptRecord {
        agent: AgentKind::Agy,
        project,
        project_path,
        last_ms: last_ms.map_or(mtime_ms, |t| t.max(mtime_ms)),
        totals,
        models: per_model.into_iter().collect(),
    })
}

pub fn detect_agent_from_command(command: &str) -> Option<AgentKind> {
    AgentKind::from_command(command)
}

fn find_session_context(
    home: &Path,
    cwd: &Path,
    since_ms: u64,
    hint: Option<AgentKind>,
) -> Option<SessionContext> {
    if let Some(agent) = hint {
        return match agent {
            AgentKind::Claude => claude_context(home, cwd, since_ms).map(|(_, ctx)| ctx),
            AgentKind::Codex => codex_context(home, cwd, since_ms).map(|(_, ctx)| ctx),
            AgentKind::Agy => agy_context(home, cwd, since_ms).map(|(_, ctx)| ctx),
        };
    }
    [
        claude_context(home, cwd, since_ms),
        codex_context(home, cwd, since_ms),
        agy_context(home, cwd, since_ms),
    ]
    .into_iter()
    .flatten()
    .max_by_key(|(mtime, _)| *mtime)
    .map(|(_, ctx)| ctx)
}

fn encode_claude_cwd(cwd: &Path) -> String {
    cwd.to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

fn claude_context(home: &Path, cwd: &Path, since_ms: u64) -> Option<(u64, SessionContext)> {
    let dir = home.join(".claude/projects").join(encode_claude_cwd(cwd));
    let (mtime, path) = std::fs::read_dir(&dir)
        .ok()?
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
        .filter_map(|e| {
            let ms = modified_ms(&e.metadata().ok()?)?;
            (ms >= since_ms).then_some((ms, e.path()))
        })
        .max_by_key(|(ms, _)| *ms)?;
    parse_claude_transcript(&path).map(|ctx| (mtime, ctx))
}

fn parse_claude_transcript(path: &Path) -> Option<SessionContext> {
    let file = std::fs::File::open(path).ok()?;
    let mut by_id: HashMap<String, Value> = HashMap::new();
    let mut model: Option<String> = None;
    let mut context_tokens = 0u64;

    for (i, line) in BufReader::new(file).lines().map_while(Result::ok).enumerate() {
        if !line.contains("\"usage\"") {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        let msg = &v["message"];
        let usage = &msg["usage"];
        if v["type"] != "assistant" || !usage.is_object() {
            continue;
        }
        if v["isSidechain"] != true {
            context_tokens = ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens"]
                .iter()
                .map(|k| usage[k].as_u64().unwrap_or(0))
                .sum();
            if let Some(m) = msg["model"].as_str() {
                model = Some(m.to_string());
            }
        }
        let id = msg["id"].as_str().map(str::to_string).unwrap_or_else(|| format!("line:{i}"));
        by_id.insert(id, usage.clone());
    }

    let (mut messages, mut input_tokens, mut output_tokens, mut cache_creation, mut cache_read) =
        (0, 0, 0, 0, 0);
    for u in by_id.values() {
        let n = |k: &str| u[k].as_u64().unwrap_or(0);
        messages += 1;
        input_tokens += n("input_tokens");
        output_tokens += n("output_tokens");
        cache_creation += n("cache_creation_input_tokens");
        cache_read += n("cache_read_input_tokens");
    }

    if messages == 0 {
        return None;
    }

    let context_window = Some(claude_context_window(model.as_deref(), context_tokens));

    Some(SessionContext {
        agent: AgentKind::Claude,
        model,
        context_tokens,
        context_window,
        messages,
        input_tokens,
        output_tokens,
        cache_creation_input_tokens: cache_creation,
        cache_read_input_tokens: cache_read,
        transcript: path.file_name()?.to_string_lossy().into_owned(),
    })
}

fn claude_context_window(model: Option<&str>, context_tokens: u64) -> u64 {
    let lower = model.unwrap_or("").to_ascii_lowercase();
    if lower.contains("[1m]") || lower.ends_with("-1m") || context_tokens > 200_000 {
        1_000_000
    } else {
        200_000
    }
}

fn agy_context_window(model: Option<&str>, context_tokens: u64) -> u64 {
    let lower = model.unwrap_or("").to_ascii_lowercase();
    if lower.contains("claude") {
        claude_context_window(model, context_tokens)
    } else {
        1_000_000
    }
}

fn codex_context(home: &Path, cwd: &Path, since_ms: u64) -> Option<(u64, SessionContext)> {
    let root = home.join(".codex/sessions");
    let mut candidates = recent_jsonl_files(&root, since_ms, 4);
    candidates.sort_by_key(|a| std::cmp::Reverse(a.0));

    let target = normalize_path(cwd);
    for (mtime, path) in candidates {
        if codex_session_matches_cwd(&path, &target)
            && let Some(ctx) = parse_codex_transcript(&path)
        {
            return Some((mtime, ctx));
        }
    }
    None
}

fn codex_session_matches_cwd(path: &Path, target: &Path) -> bool {
    let Ok(file) = std::fs::File::open(path) else { return false };
    for line in BufReader::new(file).lines().take(20).map_while(Result::ok) {
        if !line.contains("\"cwd\"") {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        let t = v["type"].as_str().unwrap_or("");
        if (t == "session_meta" || t == "turn_context")
            && let Some(c) = v["payload"]["cwd"].as_str()
        {
            return normalize_path(Path::new(c)) == target;
        }
    }
    false
}

fn parse_codex_transcript(path: &Path) -> Option<SessionContext> {
    let file = std::fs::File::open(path).ok()?;
    let mut model: Option<String> = None;
    let mut context_tokens = 0u64;
    let mut context_window: Option<u64> = None;
    let mut input_tokens = 0u64;
    let mut output_tokens = 0u64;
    let mut cache_read = 0u64;
    let mut cache_creation = 0u64;
    let mut messages = 0u64;
    let mut last_total = 0u64;

    for line in BufReader::new(file).lines().map_while(Result::ok) {
        if line.contains("\"turn_context\"") {
            if let Ok(v) = serde_json::from_str::<Value>(&line)
                && v["type"] == "turn_context"
                && let Some(m) = v["payload"]["model"].as_str()
            {
                model = Some(m.to_string());
            }
            continue;
        }
        if !line.contains("\"token_count\"") {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        let payload = &v["payload"];
        if v["type"] != "event_msg" || payload["type"] != "token_count" {
            continue;
        }
        let info = &payload["info"];
        if !info.is_object() {
            continue;
        }
        if let Some(w) = info["model_context_window"].as_u64().filter(|&n| n > 0) {
            context_window = Some(w);
        }
        let last = &info["last_token_usage"];
        if last.is_object() {
            let total = last["total_tokens"].as_u64().unwrap_or(0);
            let input = last["input_tokens"].as_u64().unwrap_or(0);
            context_tokens = if total > 0 { total } else { input };
        }
        let total_u = &info["total_token_usage"];
        if total_u.is_object() {
            let total_all = total_u["total_tokens"].as_u64().unwrap_or(0);
            if total_all > last_total {
                messages += 1;
                last_total = total_all;
            }
            let raw_in = total_u["input_tokens"].as_u64().unwrap_or(0);
            let cached = total_u["cached_input_tokens"].as_u64().unwrap_or(0);
            input_tokens = raw_in.saturating_sub(cached);
            cache_read = cached;
            cache_creation = total_u["cache_write_input_tokens"].as_u64().unwrap_or(0);
            output_tokens = total_u["output_tokens"].as_u64().unwrap_or(0);
        }
    }

    if messages == 0 && context_tokens == 0 {
        return None;
    }

    let context_window = context_window.or_else(|| {
        Some(if context_tokens > 200_000 { 475_000 } else { 200_000 })
    });

    Some(SessionContext {
        agent: AgentKind::Codex,
        model,
        context_tokens,
        context_window,
        messages,
        input_tokens,
        output_tokens,
        cache_creation_input_tokens: cache_creation,
        cache_read_input_tokens: cache_read,
        transcript: path.file_name()?.to_string_lossy().into_owned(),
    })
}

fn agy_context(home: &Path, cwd: &Path, since_ms: u64) -> Option<(u64, SessionContext)> {
    let agy_dir = home.join(".gemini/antigravity-cli");
    let db_path = agy_dir.join("conversation_summaries.db");
    if !db_path.exists() {
        return None;
    }
    let conn = Connection::open_with_flags(
        &db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;
    let _ = conn.busy_timeout(Duration::from_millis(500));

    let mut stmt = conn
        .prepare(
            "SELECT conversation_id, workspace_uris, last_modified_time \
             FROM conversation_summaries \
             WHERE parent_conversation_id = '' \
             ORDER BY last_modified_time DESC \
             LIMIT 100",
        )
        .ok()?;

    let target = normalize_path(cwd);
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })
        .ok()?;

    for row in rows.flatten() {
        let (conv_id, uris_json, modified_str) = row;
        if !agy_uris_match_cwd(&uris_json, &target) {
            continue;
        }
        let transcript_path = agy_dir
            .join("brain")
            .join(&conv_id)
            .join(".system_generated/logs/transcript.jsonl");
        let file_mtime = std::fs::metadata(&transcript_path).ok().and_then(|m| modified_ms(&m));
        let db_mtime = parse_rfc3339_ms(&modified_str);
        let best_mtime = file_mtime.into_iter().chain(db_mtime).max()?;
        if best_mtime < since_ms {
            continue;
        }
        if let Some(ctx) = parse_agy_transcript(&transcript_path, &conv_id) {
            return Some((best_mtime, ctx));
        }
    }
    None
}

fn agy_uris_match_cwd(uris_json: &str, target: &Path) -> bool {
    let Ok(uris) = serde_json::from_str::<Vec<String>>(uris_json) else { return false };
    uris.iter().any(|u| {
        let raw = u.strip_prefix("file://").unwrap_or(u);
        let decoded = percent_decode(raw);
        normalize_path(Path::new(&decoded)) == target
    })
}

fn parse_agy_transcript(path: &Path, conv_id: &str) -> Option<SessionContext> {
    let file = std::fs::File::open(path).ok()?;
    let mut model: Option<String> = None;
    let mut context_tokens = 0u64;
    let mut messages = 0u64;
    let mut input_tokens = 0u64;
    let mut output_tokens = 0u64;
    let mut cache_read = 0u64;

    for line in BufReader::new(file).lines().map_while(Result::ok) {
        if !line.contains("\"PLANNER_RESPONSE\"") {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        if v["type"] != "PLANNER_RESPONSE" {
            continue;
        }
        let inp = v["input_tokens"].as_u64().unwrap_or(0);
        let cached = v["cache_read_tokens"].as_u64().unwrap_or(0);
        let out = v["output_tokens"].as_u64().unwrap_or(0);
        if inp == 0 && cached == 0 && out == 0 {
            continue;
        }
        messages += 1;
        input_tokens += inp;
        cache_read += cached;
        output_tokens += out;
        context_tokens = inp + cached;
        if let Some(m) = v["model"].as_str() {
            model = Some(m.to_string());
        }
    }

    if messages == 0 {
        return None;
    }

    let context_window = Some(agy_context_window(model.as_deref(), context_tokens));

    Some(SessionContext {
        agent: AgentKind::Agy,
        model,
        context_tokens,
        context_window,
        messages,
        input_tokens,
        output_tokens,
        cache_creation_input_tokens: 0,
        cache_read_input_tokens: cache_read,
        transcript: conv_id.to_string(),
    })
}

async fn fetch_quota(agent: AgentKind, home: &Path) -> AgentQuota {
    match agent {
        AgentKind::Claude => fetch_claude_quota(home).await,
        AgentKind::Codex => fetch_codex_quota(home).await,
        AgentKind::Agy => fetch_agy_quota(home).await,
    }
}

async fn fetch_claude_quota(home: &Path) -> AgentQuota {
    let creds_path = home.join(".claude/.credentials.json");
    let Ok(raw) = tokio::fs::read_to_string(&creds_path).await else {
        return AgentQuota::failed(AgentKind::Claude, "Not logged in");
    };
    let token = serde_json::from_str::<Value>(&raw)
        .ok()
        .and_then(|v| v["claudeAiOauth"]["accessToken"].as_str().map(str::to_string));
    let Some(token) = token.filter(|t| !t.is_empty()) else {
        return AgentQuota::failed(AgentKind::Claude, "No OAuth token");
    };

    let headers = [
        ("Authorization", format!("Bearer {token}")),
        ("anthropic-beta", "oauth-2025-04-20".into()),
        ("User-Agent", format!("lemon/{}", env!("CARGO_PKG_VERSION"))),
    ];
    let body = match curl_get("https://api.anthropic.com/api/oauth/usage", &headers).await {
        Ok(b) => b,
        Err(e) => return AgentQuota::failed(AgentKind::Claude, e),
    };
    parse_claude_quota_json(&body)
}

fn parse_claude_quota_json(body: &str) -> AgentQuota {
    let Ok(v) = serde_json::from_str::<Value>(body) else {
        return AgentQuota::failed(AgentKind::Claude, "Invalid usage response");
    };
    let window = |key: &str| {
        let obj = &v[key];
        let pct = obj["utilization"]
            .as_f64()
            .or_else(|| obj["utilization_precise"].as_f64())?;
        let resets_at = obj["resets_at"].as_str().and_then(parse_rfc3339_ms);
        Some(QuotaWindow {
            used_percent: pct.clamp(0.0, 100.0),
            resets_at,
        })
    };
    let five_hour = window("five_hour");
    let weekly = window("seven_day");
    if five_hour.is_none() && weekly.is_none() {
        return AgentQuota::failed(AgentKind::Claude, "Quota unavailable");
    }
    AgentQuota {
        agent: AgentKind::Claude,
        five_hour,
        weekly,
        loading: false,
        error: None,
        updated_at: Some(now_ms()),
    }
}

async fn fetch_codex_quota(home: &Path) -> AgentQuota {
    let auth_path = home.join(".codex/auth.json");
    let mut remote_err: Option<String> = None;

    if let Ok(raw) = tokio::fs::read_to_string(&auth_path).await
        && let Ok(v) = serde_json::from_str::<Value>(&raw)
        && let Some(token) = v["tokens"]["access_token"].as_str().filter(|t| !t.is_empty())
    {
        let mut headers = vec![
            ("Authorization", format!("Bearer {token}")),
            ("User-Agent", "codex-cli".into()),
        ];
        if let Some(acc) = v["tokens"]["account_id"].as_str().filter(|a| !a.is_empty()) {
            headers.push(("ChatGPT-Account-Id", acc.to_string()));
        }
        match curl_get("https://chatgpt.com/backend-api/wham/usage", &headers).await {
            Ok(body) => {
                let q = parse_codex_wham_json(&body);
                if q.error.is_none() {
                    return q;
                }
                remote_err = q.error;
            }
            Err(e) => remote_err = Some(e),
        }
    }

    let home_bg = home.to_path_buf();
    if let Ok(Some(local)) = tokio::task::spawn_blocking(move || codex_local_quota(&home_bg)).await {
        return local;
    }

    AgentQuota::failed(
        AgentKind::Codex,
        remote_err.unwrap_or_else(|| "Not logged in".into()),
    )
}

fn parse_codex_wham_json(body: &str) -> AgentQuota {
    let Ok(v) = serde_json::from_str::<Value>(body) else {
        return AgentQuota::failed(AgentKind::Codex, "Invalid usage response");
    };
    let rl = &v["rate_limit"];
    let mut five_hour = None;
    let mut weekly = None;

    for key in ["primary_window", "secondary_window"] {
        let w = &rl[key];
        let Some(pct) = w["used_percent"].as_f64() else { continue };
        let secs = w["limit_window_seconds"].as_u64().unwrap_or(0);
        let resets_at = w["reset_at"]
            .as_u64()
            .filter(|&s| s > 0)
            .map(|s| s.saturating_mul(1000));
        let qw = QuotaWindow {
            used_percent: pct.clamp(0.0, 100.0),
            resets_at,
        };
        if secs > 86_400 {
            weekly = Some(qw);
        } else if secs > 0 || key == "primary_window" {
            five_hour = Some(qw);
        } else {
            weekly = Some(qw);
        }
    }

    if five_hour.is_none() && weekly.is_none() {
        return AgentQuota::failed(AgentKind::Codex, "Quota unavailable");
    }
    AgentQuota {
        agent: AgentKind::Codex,
        five_hour,
        weekly,
        loading: false,
        error: None,
        updated_at: Some(now_ms()),
    }
}

fn codex_local_quota(home: &Path) -> Option<AgentQuota> {
    let root = home.join(".codex/sessions");
    let mut files = recent_jsonl_files(&root, 0, 4);
    files.sort_by_key(|a| std::cmp::Reverse(a.0));

    for (mtime, path) in files.into_iter().take(5) {
        let Ok(file) = std::fs::File::open(&path) else { continue };
        let mut last_rl: Option<Value> = None;
        for line in BufReader::new(file).lines().map_while(Result::ok) {
            if !line.contains("\"rate_limits\"") {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            let rl = &v["payload"]["rate_limits"];
            if v["type"] == "event_msg" && v["payload"]["type"] == "token_count" && rl.is_object() {
                last_rl = Some(rl.clone());
            }
        }
        let Some(rl) = last_rl else { continue };
        let now = now_ms();
        let mut five_hour = None;
        let mut weekly = None;
        for key in ["primary", "secondary"] {
            let w = &rl[key];
            let Some(mut pct) = w["used_percent"].as_f64() else { continue };
            let mins = w["window_minutes"].as_u64().unwrap_or(0);
            let mut resets_at = w["resets_at"]
                .as_u64()
                .filter(|&s| s > 0)
                .map(|s| s.saturating_mul(1000));
            if resets_at.is_some_and(|r| r <= now) {
                pct = 0.0;
                resets_at = None;
            }
            let qw = QuotaWindow {
                used_percent: pct.clamp(0.0, 100.0),
                resets_at,
            };
            if mins > 1_440 {
                weekly = Some(qw);
            } else {
                five_hour = Some(qw);
            }
        }
        if five_hour.is_some() || weekly.is_some() {
            return Some(AgentQuota {
                agent: AgentKind::Codex,
                five_hour,
                weekly,
                loading: false,
                error: None,
                updated_at: Some(mtime),
            });
        }
    }
    None
}

async fn fetch_agy_quota(home: &Path) -> AgentQuota {
    let bin = resolve_agy_bin(home);
    let mut cmd = Command::new(&bin);
    cmd.args(["usage", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let output = match tokio::time::timeout(AGY_TIMEOUT, cmd.output()).await {
        Ok(Ok(out)) => out,
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => {
            return AgentQuota::failed(AgentKind::Agy, "agy CLI not found");
        }
        Ok(Err(e)) => return AgentQuota::failed(AgentKind::Agy, format!("agy failed: {e}")),
        Err(_) => return AgentQuota::failed(AgentKind::Agy, "Timed out"),
    };

    if !output.status.success() {
        return AgentQuota::failed(AgentKind::Agy, "agy usage failed");
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_agy_quota_json(&stdout)
}

fn resolve_agy_bin(home: &Path) -> PathBuf {
    let local = home.join(".local/bin/agy");
    if local.is_file() {
        return local;
    }
    PathBuf::from("agy")
}

fn parse_agy_quota_json(stdout: &str) -> AgentQuota {
    let v = serde_json::from_str::<Value>(stdout.trim()).or_else(|_| {
        stdout
            .lines()
            .rev()
            .find(|l| l.trim_start().starts_with('{'))
            .ok_or_else(|| serde_json::Error::io(std::io::Error::other("no json")))
            .and_then(serde_json::from_str::<Value>)
    });
    let Ok(v) = v else {
        return AgentQuota::failed(AgentKind::Agy, "Invalid agy usage output");
    };

    let Some(raw_groups) = v["command"]["data"]["groups"].as_array() else {
        return AgentQuota::failed(AgentKind::Agy, "Quota unavailable");
    };

    let primary = raw_groups
        .iter()
        .find(|g| g["name"].as_str().is_some_and(|n| n.to_ascii_lowercase().contains("gemini")))
        .or_else(|| raw_groups.first());

    let mut five_hour = None;
    let mut weekly = None;
    if let Some(buckets) = primary.and_then(|g| g["buckets"].as_array()) {
        for b in buckets {
            let Some(rem) = b["remaining_fraction"].as_f64() else { continue };
            let used_percent = ((1.0 - rem) * 100.0).clamp(0.0, 100.0);
            let resets_at = b["reset_time"]
                .as_str()
                .and_then(parse_rfc3339_ms)
                .filter(|&ms| ms > 0);
            let qw = QuotaWindow { used_percent, resets_at };
            match b["window"].as_str() {
                Some("5h") => five_hour = Some(qw),
                Some("weekly") => weekly = Some(qw),
                _ => {}
            }
        }
    }

    if five_hour.is_none() && weekly.is_none() {
        return AgentQuota::failed(AgentKind::Agy, "Quota unavailable");
    }

    AgentQuota {
        agent: AgentKind::Agy,
        five_hour,
        weekly,
        loading: false,
        error: None,
        updated_at: Some(now_ms()),
    }
}

async fn curl_get(url: &str, headers: &[(&str, String)]) -> Result<String, String> {
    let mut cfg = format!(
        "silent\nshow-error\nfail\nmax-time = {CURL_TIMEOUT_SECS}\nurl = \"{}\"\n",
        escape_curl_str(url)
    );
    for (k, v) in headers {
        cfg.push_str(&format!("header = \"{}: {}\"\n", escape_curl_str(k), escape_curl_str(v)));
    }

    let mut child = Command::new("curl")
        .args(["--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("curl unavailable: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(cfg.as_bytes()).await;
    }

    let output = tokio::time::timeout(Duration::from_secs(CURL_TIMEOUT_SECS + 2), child.wait_with_output())
        .await
        .map_err(|_| "Request timed out".to_string())?
        .map_err(|e| format!("curl failed: {e}"))?;

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        if err.contains("401") || err.contains("403") {
            return Err("Session expired".into());
        }
        if err.contains("429") {
            return Err("Rate limited".into());
        }
        return Err("Request failed".into());
    }

    String::from_utf8(output.stdout).map_err(|_| "Invalid UTF-8 response".into())
}

fn escape_curl_str(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"").replace(['\r', '\n'], "")
}

fn recent_jsonl_files(root: &Path, since_ms: u64, max_depth: usize) -> Vec<(u64, PathBuf)> {
    let mut out = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            let path = entry.path();
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_dir() && depth < max_depth {
                stack.push((path, depth + 1));
            } else if ft.is_file()
                && path.extension().is_some_and(|x| x == "jsonl")
                && let Ok(meta) = entry.metadata()
                && let Some(ms) = modified_ms(&meta)
                && ms >= since_ms
            {
                out.push((ms, path));
            }
        }
    }
    out
}

fn modified_ms(meta: &std::fs::Metadata) -> Option<u64> {
    meta.modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|d| d.as_millis() as u64)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_millis() as u64
}

fn normalize_path(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| {
        let s = p.to_string_lossy();
        let trimmed = s.trim_end_matches('/');
        if trimmed.is_empty() {
            PathBuf::from("/")
        } else {
            PathBuf::from(trimmed)
        }
    })
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(hex, 16)
        {
            out.push(val);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_rfc3339_ms(s: &str) -> Option<u64> {
    let s = s.trim();
    if s.len() < 19 {
        return None;
    }
    let b = s.as_bytes();
    if b[4] != b'-' || b[7] != b'-' || (b[10] != b'T' && b[10] != b't' && b[10] != b' ') || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let year: i64 = s[0..4].parse().ok()?;
    let month: u32 = s[5..7].parse().ok()?;
    let day: u32 = s[8..10].parse().ok()?;
    let hour: i64 = s[11..13].parse().ok()?;
    let min: i64 = s[14..16].parse().ok()?;
    let sec: i64 = s[17..19].parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || min > 59 || sec > 60 {
        return None;
    }

    let mut rest = &s[19..];
    let mut millis: i64 = 0;
    if let Some(after_dot) = rest.strip_prefix('.') {
        let digits: String = after_dot.chars().take_while(|c| c.is_ascii_digit()).collect();
        rest = &after_dot[digits.len()..];
        let mut scale = 100i64;
        for ch in digits.chars().take(3) {
            millis += (ch as i64 - '0' as i64) * scale;
            scale /= 10;
        }
    }

    let tz_offset_secs: i64 = if rest.is_empty() || rest == "Z" || rest == "z" {
        0
    } else if rest.len() >= 6 && (rest.starts_with('+') || rest.starts_with('-')) {
        let sign = if rest.starts_with('+') { 1 } else { -1 };
        let tz_h: i64 = rest[1..3].parse().ok()?;
        let tz_m: i64 = rest[4..6].parse().ok()?;
        sign * (tz_h * 3600 + tz_m * 60)
    } else {
        return None;
    };

    let days = days_from_civil(year, month, day);
    let total_secs = days * 86_400 + hour * 3600 + min * 60 + sec - tz_offset_secs;
    if total_secs < 0 {
        return None;
    }
    Some((total_secs as u64) * 1000 + (millis as u64))
}

fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = month as u64;
    let d = day as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year, m as u32, d as u32)
}

fn local_day_number(utc_ms: u64, tz_offset_mins: i64) -> i64 {
    let local_secs = (utc_ms / 1000) as i64 - tz_offset_mins * 60;
    local_secs.div_euclid(86_400)
}

fn format_ymd(day_num: i64) -> String {
    let (y, m, d) = civil_from_days(day_num);
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_agents_from_command() {
        assert_eq!(detect_agent_from_command("claude"), Some(AgentKind::Claude));
        assert_eq!(detect_agent_from_command("claude --continue"), Some(AgentKind::Claude));
        assert_eq!(detect_agent_from_command("/usr/local/bin/codex --full-auto"), Some(AgentKind::Codex));
        assert_eq!(detect_agent_from_command("FOO=1 exec ~/.local/bin/agy"), Some(AgentKind::Agy));
        assert_eq!(detect_agent_from_command("bash"), None);
    }

    #[test]
    fn parses_rfc3339_timestamps() {
        assert_eq!(parse_rfc3339_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_rfc3339_ms("2000-01-02T12:00:00Z"), Some(946_814_400_000));
        assert_eq!(
            parse_rfc3339_ms("2000-01-02T12:30:00.123456+00:00"),
            Some(946_816_200_123)
        );
        assert_eq!(
            parse_rfc3339_ms("2000-01-02 14:00:00.123456789+00:00"),
            Some(946_821_600_123)
        );
        assert_eq!(
            parse_rfc3339_ms("2000-01-02T13:00:00+01:00"),
            Some(946_814_400_000)
        );
    }

    #[test]
    fn parses_claude_quota_payload() {
        let json = r#"{
            "five_hour": {"utilization": 3.0, "resets_at": "2000-01-02T12:30:00.123456+00:00"},
            "seven_day": {"utilization": 26.5, "resets_at": "2000-01-07T20:00:00+00:00"}
        }"#;
        let q = parse_claude_quota_json(json);
        assert!(q.error.is_none());
        assert_eq!(q.five_hour.as_ref().unwrap().used_percent, 3.0);
        assert_eq!(q.five_hour.as_ref().unwrap().resets_at, Some(946_816_200_123));
        assert_eq!(q.weekly.as_ref().unwrap().used_percent, 26.5);
    }

    #[test]
    fn parses_codex_wham_payload() {
        let json = r#"{
            "rate_limit": {
                "primary_window": {"used_percent": 12, "limit_window_seconds": 18000, "reset_at": 946814400},
                "secondary_window": {"used_percent": 2, "limit_window_seconds": 604800, "reset_at": 947419200}
            }
        }"#;
        let q = parse_codex_wham_json(json);
        assert!(q.error.is_none());
        assert_eq!(q.five_hour.as_ref().unwrap().used_percent, 12.0);
        assert_eq!(q.five_hour.as_ref().unwrap().resets_at, Some(946_814_400_000));
        assert_eq!(q.weekly.as_ref().unwrap().used_percent, 2.0);
        assert_eq!(q.weekly.as_ref().unwrap().resets_at, Some(947_419_200_000));
    }

    #[test]
    fn parses_agy_quota_payload() {
        let json = r#"{
            "command": {
                "name": "usage",
                "data": {
                    "groups": [
                        {
                            "name": "Gemini Models",
                            "buckets": [
                                {"window": "weekly", "remaining_fraction": 0.9525, "reset_time": "2000-01-09T12:00:00Z"},
                                {"window": "5h", "remaining_fraction": 0.825, "reset_time": "2000-01-02T12:00:00Z"}
                            ]
                        },
                        {
                            "name": "Claude and GPT models",
                            "buckets": [
                                {"window": "weekly", "remaining_fraction": 1.0, "reset_time": "1970-01-01T00:00:00Z"},
                                {"window": "5h", "remaining_fraction": 1.0, "reset_time": "1970-01-01T00:00:00Z"}
                            ]
                        }
                    ]
                }
            }
        }"#;
        let q = parse_agy_quota_json(json);
        assert!(q.error.is_none());
        assert!((q.five_hour.as_ref().unwrap().used_percent - 17.5).abs() < 0.01);
        assert!((q.weekly.as_ref().unwrap().used_percent - 4.75).abs() < 0.01);
        assert_eq!(q.five_hour.as_ref().unwrap().resets_at, Some(946_814_400_000));
    }

    #[test]
    fn parses_claude_codex_and_agy_transcripts() {
        let dir = std::env::temp_dir().join(format!("lemon-usage-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let claude_path = dir.join("claude.jsonl");
        std::fs::write(
            &claude_path,
            concat!(
                r#"{"type":"assistant","isSidechain":false,"message":{"id":"m1","model":"claude-sonnet-5-5","usage":{"input_tokens":10,"cache_creation_input_tokens":100,"cache_read_input_tokens":500,"output_tokens":40}}}"#, "\n",
                r#"{"type":"assistant","isSidechain":false,"message":{"id":"m1","model":"claude-sonnet-5-5","usage":{"input_tokens":10,"cache_creation_input_tokens":100,"cache_read_input_tokens":500,"output_tokens":40}}}"#, "\n",
                r#"{"type":"assistant","isSidechain":true,"message":{"id":"m2","model":"claude-haiku","usage":{"input_tokens":5,"cache_creation_input_tokens":0,"cache_read_input_tokens":20,"output_tokens":10}}}"#, "\n",
            ),
        )
        .unwrap();
        let c = parse_claude_transcript(&claude_path).unwrap();
        assert_eq!(c.agent, AgentKind::Claude);
        assert_eq!(c.model.as_deref(), Some("claude-sonnet-5-5"));
        assert_eq!(c.context_tokens, 610);
        assert_eq!(c.context_window, Some(200_000));
        assert_eq!(c.messages, 2);
        assert_eq!(c.output_tokens, 50);

        let codex_path = dir.join("rollout.jsonl");
        std::fs::write(
            &codex_path,
            concat!(
                r#"{"type":"session_meta","payload":{"cwd":"/tmp/demo"}}"#, "\n",
                r#"{"type":"turn_context","payload":{"cwd":"/tmp/demo","model":"gpt-6.1-sol"}}"#, "\n",
                r#"{"type":"event_msg","payload":{"type":"token_count","info":{"model_context_window":475000,"last_token_usage":{"input_tokens":30000,"cached_input_tokens":29000,"output_tokens":34,"total_tokens":30034},"total_token_usage":{"input_tokens":140000,"cached_input_tokens":120000,"cache_write_input_tokens":0,"output_tokens":750,"total_tokens":140750}}}}"#, "\n",
            ),
        )
        .unwrap();
        assert!(codex_session_matches_cwd(&codex_path, Path::new("/tmp/demo")));
        let x = parse_codex_transcript(&codex_path).unwrap();
        assert_eq!(x.agent, AgentKind::Codex);
        assert_eq!(x.model.as_deref(), Some("gpt-6.1-sol"));
        assert_eq!(x.context_tokens, 30034);
        assert_eq!(x.context_window, Some(475000));
        assert_eq!(x.cache_read_input_tokens, 120000);
        assert_eq!(x.input_tokens, 140000 - 120000);
        assert_eq!(x.output_tokens, 750);
        assert_eq!(x.messages, 1);

        let agy_path = dir.join("transcript.jsonl");
        std::fs::write(
            &agy_path,
            concat!(
                r#"{"type":"USER_INPUT","content":"hi"}"#, "\n",
                r#"{"type":"PLANNER_RESPONSE","model":"gemini-4-neon-high","input_tokens":9000,"cache_read_tokens":0,"output_tokens":200}"#, "\n",
                r#"{"type":"PLANNER_RESPONSE","model":"gemini-4-neon-high","input_tokens":3500,"cache_read_tokens":9100,"output_tokens":80}"#, "\n",
            ),
        )
        .unwrap();
        let a = parse_agy_transcript(&agy_path, "conv-123").unwrap();
        assert_eq!(a.agent, AgentKind::Agy);
        assert_eq!(a.model.as_deref(), Some("gemini-4-neon-high"));
        assert_eq!(a.context_tokens, 3500 + 9100);
        assert_eq!(a.context_window, Some(1_000_000));
        assert_eq!(a.messages, 2);
        assert_eq!(a.output_tokens, 280);
        assert!(agy_uris_match_cwd(r#"["file:///tmp/my%20repo/"]"#, Path::new("/tmp/my repo")));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn roundtrips_civil_days_and_formats_ymd() {
        for (y, m, d, expected) in [
            (1970, 1, 1, "1970-01-01"),
            (2024, 2, 29, "2024-02-29"),
            (2000, 1, 4, "2000-01-04"),
        ] {
            let days = days_from_civil(y, m, d);
            assert_eq!(civil_from_days(days), (y, m, d));
            assert_eq!(format_ymd(days), expected);
        }
        let ts = parse_rfc3339_ms("2000-01-04T23:30:00Z").unwrap();
        assert_eq!(format_ymd(local_day_number(ts, 0)), "2000-01-04");
        assert_eq!(format_ymd(local_day_number(ts, -60)), "2000-01-05");
    }

    #[test]
    fn aggregates_stats_across_agents_and_ranges() {
        let home = std::env::temp_dir().join(format!("lemon-stats-test-{}", uuid::Uuid::new_v4()));
        let claude_dir = home.join(".claude/projects/-tmp-lemon");
        let codex_dir = home.join(".codex/sessions/2000/01/04");
        let agy_dir = home.join(".gemini/antigravity-cli/brain/c1/.system_generated/logs");
        std::fs::create_dir_all(&claude_dir).unwrap();
        std::fs::create_dir_all(&codex_dir).unwrap();
        std::fs::create_dir_all(&agy_dir).unwrap();

        std::fs::write(
            claude_dir.join("s1.jsonl"),
            concat!(
                r#"{"type":"assistant","cwd":"/tmp/lemon","timestamp":"2000-01-04T10:00:00Z","message":{"id":"m1","model":"claude-sonnet-5-5","usage":{"input_tokens":100,"cache_creation_input_tokens":50,"cache_read_input_tokens":850,"output_tokens":200}}}"#, "\n",
            ),
        )
        .unwrap();

        std::fs::write(
            codex_dir.join("r1.jsonl"),
            concat!(
                r#"{"type":"session_meta","payload":{"cwd":"/tmp/lemon"}}"#, "\n",
                r#"{"type":"turn_context","payload":{"cwd":"/tmp/lemon","model":"gpt-6.1-sol"}}"#, "\n",
                r#"{"type":"event_msg","timestamp":"2000-01-02T12:00:00Z","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":500,"cached_input_tokens":400,"cache_write_input_tokens":0,"output_tokens":100,"total_tokens":600}}}}"#, "\n",
            ),
        )
        .unwrap();

        std::fs::write(
            agy_dir.join("transcript.jsonl"),
            r#"{"type":"PLANNER_RESPONSE","timestamp":"2000-01-04T12:00:00Z","model":"gemini-4-neon-high","input_tokens":300,"cache_read_tokens":700,"output_tokens":50}"#,
        )
        .unwrap();

        let cache = StatsCache::new();
        let now = parse_rfc3339_ms("2000-01-04T18:00:00Z").unwrap();
        std::fs::File::open(agy_dir.join("transcript.jsonl"))
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_millis(now))
            .unwrap();
        let counts = LemonSessionCounts { active: 2, running: 1, archived: 3, total: 5 };

        let stats_7d = collect_stats_sync(&home, StatsRange::Days7, 0, now, counts, &cache);
        assert_eq!(stats_7d.by_day.len(), 7);
        assert_eq!(stats_7d.totals.sessions, 3);
        assert_eq!(stats_7d.totals.messages, 3);
        assert_eq!(stats_7d.totals.total_tokens, 2850);
        let day_sum: u64 = stats_7d.by_day.iter().map(|d| d.total_tokens).sum();
        assert_eq!(day_sum, stats_7d.totals.total_tokens);
        for d in &stats_7d.by_day {
            assert_eq!(d.cache_tokens, d.cache_read_tokens + d.cache_creation_tokens);
            assert_eq!(
                d.total_tokens,
                d.input_tokens + d.output_tokens + d.cache_read_tokens + d.cache_creation_tokens
            );
        }
        assert_eq!(stats_7d.by_project[0].project, "lemon");

        let stats_today = collect_stats_sync(&home, StatsRange::Today, 0, now, counts, &cache);
        assert_eq!(stats_today.by_day.len(), 1);
        assert_eq!(stats_today.totals.sessions, 2);
        assert_eq!(stats_today.totals.total_tokens, 2250);
        let today = &stats_today.by_day[0];
        assert_eq!(today.input_tokens, 400);
        assert_eq!(today.output_tokens, 250);
        assert_eq!(today.cache_read_tokens, 1550);
        assert_eq!(today.cache_creation_tokens, 50);
        assert_eq!(today.cache_tokens, 1600);

        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn scratch_chat_paths_group_under_no_project() {
        assert_eq!(
            project_label_from_path(Some("/home/alice/.lemon/chats/550e8400-e29b-41d4-a716-446655440000"), "unknown"),
            "No project"
        );
        assert_eq!(
            project_label_from_path(Some("/home/alice/dev/lemon"), "unknown"),
            "lemon"
        );
    }
}
