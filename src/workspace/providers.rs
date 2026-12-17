use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
    ffi::OsString,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::Serialize;
use serde_json::Value;
use tokio::{io::AsyncWriteExt, process::Command};

use crate::chat::AgentKind;
use super::WorkspaceError;

const LOCAL_TTL: Duration = Duration::from_secs(30);
const REMOTE_TTL: Duration = Duration::from_secs(15 * 60);
const MIN_FORCE_REMOTE_INTERVAL: Duration = Duration::from_secs(5);
const VERSION_CMD_TIMEOUT: Duration = Duration::from_secs(5);
const CURL_TIMEOUT_SECS: u64 = 8;
const INSTALL_CMD_TIMEOUT: Duration = Duration::from_secs(180);

const CLAUDE_GCS_LATEST_URL: &str =
    "https://storage.googleapis.com/claude-code-dist-86c565f3-f756-42ad-8dfa-d59b1c096819/claude-code-releases/latest";
const CLAUDE_NPM_LATEST_URL: &str = "https://registry.npmjs.org/@anthropic-ai/claude-code/latest";
const CODEX_NPM_LATEST_URL: &str = "https://registry.npmjs.org/@openai/codex/latest";
const CODEX_GITHUB_LATEST_URL: &str = "https://api.github.com/repos/openai/codex/releases/latest";
const AGY_MANIFEST_BASE_URL: &str =
    "https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests";
const AGY_RELEASES_URL: &str = "https://antigravity.google/api/releases.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderAction {
    Install,
    Update,
}

impl ProviderAction {
    pub fn as_str(self) -> &'static str {
        match self {
            ProviderAction::Install => "install",
            ProviderAction::Update => "update",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ProviderInfo {
    pub id: AgentKind,
    pub installed: bool,
    pub path: Option<String>,
    pub install_method: Option<String>,
    pub version: Option<String>,
    pub raw_version: Option<String>,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub busy: bool,
    pub error: Option<String>,
    pub checked_at: Option<u64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProvidersResponse {
    pub providers: Vec<ProviderInfo>,
    pub updates_available: usize,
    pub checked_at: Option<u64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProviderActionResponse {
    pub provider: ProviderInfo,
    pub action: String,
    pub previous_version: Option<String>,
    pub output: String,
}

#[derive(Clone, Debug)]
struct LocalProbe {
    installed: bool,
    path: Option<PathBuf>,
    install_method: Option<String>,
    version: Option<String>,
    raw_version: Option<String>,
    probed_at: Instant,
}

#[derive(Clone, Debug)]
struct RemoteProbe {
    latest_version: Option<String>,
    error: Option<String>,
    fetched_at: Instant,
}

#[derive(Clone, Debug, Default)]
struct CachedEntry {
    local: Option<LocalProbe>,
    remote: Option<RemoteProbe>,
    checked_at_ms: Option<u64>,
}

pub struct ProviderCache {
    entries: Mutex<HashMap<AgentKind, CachedEntry>>,
    busy: Mutex<HashSet<AgentKind>>,
}

struct BusyGuard {
    cache: Arc<ProviderCache>,
    agent: AgentKind,
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        self.cache.busy.lock().unwrap().remove(&self.agent);
    }
}

impl ProviderCache {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            entries: Mutex::new(HashMap::new()),
            busy: Mutex::new(HashSet::new()),
        })
    }

    fn try_acquire_busy(self: &Arc<Self>, agent: AgentKind) -> Result<BusyGuard, WorkspaceError> {
        let mut guard = self.busy.lock().unwrap();
        if !guard.insert(agent) {
            return Err(WorkspaceError::Conflict(format!(
                "{} install or update is already in progress",
                agent.as_str()
            )));
        }
        Ok(BusyGuard {
            cache: Arc::clone(self),
            agent,
        })
    }

    pub async fn list(self: &Arc<Self>, home: &Path, refresh: bool) -> ProvidersResponse {
        let (claude, codex, agy) = tokio::join!(
            self.probe_provider(AgentKind::Claude, home, refresh),
            self.probe_provider(AgentKind::Codex, home, refresh),
            self.probe_provider(AgentKind::Agy, home, refresh),
        );

        let providers = vec![claude, agy, codex];
        let updates_available = providers.iter().filter(|p| p.update_available).count();
        let checked_at = providers.iter().filter_map(|p| p.checked_at).max();

        ProvidersResponse {
            providers,
            updates_available,
            checked_at,
        }
    }

    async fn probe_provider(&self, agent: AgentKind, home: &Path, refresh: bool) -> ProviderInfo {
        let now = Instant::now();
        let cached = self.entries.lock().unwrap().get(&agent).cloned().unwrap_or_default();

        let need_local = refresh
            || cached
                .local
                .as_ref()
                .is_none_or(|l| now.duration_since(l.probed_at) >= LOCAL_TTL);

        let need_remote = match &cached.remote {
            None => true,
            Some(r) if refresh => {
                r.latest_version.is_none()
                    || now.duration_since(r.fetched_at) >= MIN_FORCE_REMOTE_INTERVAL
            }
            Some(r) => now.duration_since(r.fetched_at) >= REMOTE_TTL,
        };

        let (local, remote) = tokio::join!(
            async {
                if need_local {
                    probe_local(agent, home).await
                } else {
                    cached.local.clone().expect("checked above")
                }
            },
            async {
                if need_remote {
                    probe_remote(agent).await
                } else {
                    cached.remote.clone().expect("checked above")
                }
            }
        );

        let checked_at_ms = if need_local || need_remote || cached.checked_at_ms.is_none() {
            Some(now_ms())
        } else {
            cached.checked_at_ms
        };

        {
            let mut map = self.entries.lock().unwrap();
            map.insert(
                agent,
                CachedEntry {
                    local: Some(local.clone()),
                    remote: Some(remote.clone()),
                    checked_at_ms,
                },
            );
        }

        let busy = self.busy.lock().unwrap().contains(&agent);
        build_provider_info(agent, &local, &remote, busy, checked_at_ms)
    }

    pub async fn install_or_update(
        self: &Arc<Self>,
        agent: AgentKind,
        home: &Path,
        requested: ProviderAction,
    ) -> Result<ProviderActionResponse, WorkspaceError> {
        let _busy_guard = self.try_acquire_busy(agent)?;

        let before = probe_local(agent, home).await;
        let previous_version = before.version.clone();

        let effective_action = match (requested, before.installed) {
            (ProviderAction::Install, true) => ProviderAction::Update,
            (ProviderAction::Update, false) => ProviderAction::Install,
            (other, _) => other,
        };

        let output = run_install_or_update_cmd(agent, home, &before, effective_action).await?;

        let after_local = probe_local(agent, home).await;
        let cached_remote = self
            .entries
            .lock()
            .unwrap()
            .get(&agent)
            .and_then(|e| e.remote.clone());
        let after_remote = match cached_remote {
            Some(r) if r.latest_version.is_some() => r,
            _ => probe_remote(agent).await,
        };

        let ts = now_ms();
        {
            let mut map = self.entries.lock().unwrap();
            map.insert(
                agent,
                CachedEntry {
                    local: Some(after_local.clone()),
                    remote: Some(after_remote.clone()),
                    checked_at_ms: Some(ts),
                },
            );
        }

        // busy will become false as soon as _busy_guard drops on return
        let info = build_provider_info(agent, &after_local, &after_remote, false, Some(ts));

        Ok(ProviderActionResponse {
            provider: info,
            action: effective_action.as_str().to_string(),
            previous_version,
            output,
        })
    }
}

fn build_provider_info(
    agent: AgentKind,
    local: &LocalProbe,
    remote: &RemoteProbe,
    busy: bool,
    checked_at: Option<u64>,
) -> ProviderInfo {
    let update_available = match (local.installed, local.version.as_deref(), remote.latest_version.as_deref()) {
        (true, Some(cur), Some(lat)) => is_newer_version(cur, lat),
        _ => false,
    };

    ProviderInfo {
        id: agent,
        installed: local.installed,
        path: local.path.as_ref().map(|p| p.display().to_string()),
        install_method: local.install_method.clone(),
        version: local.version.clone(),
        raw_version: local.raw_version.clone(),
        latest_version: remote.latest_version.clone(),
        update_available,
        busy,
        error: remote.error.clone(),
        checked_at,
    }
}

async fn probe_local(agent: AgentKind, home: &Path) -> LocalProbe {
    let home_owned = home.to_path_buf();
    let bin = tokio::task::spawn_blocking(move || find_provider_binary(agent, &home_owned))
        .await
        .ok()
        .flatten();

    let Some(bin_path) = bin else {
        return LocalProbe {
            installed: false,
            path: None,
            install_method: None,
            version: None,
            raw_version: None,
            probed_at: Instant::now(),
        };
    };

    let install_method = Some(detect_install_method(agent, &bin_path, home));
    let (version, raw_version) = read_binary_version(&bin_path, home).await;

    LocalProbe {
        installed: true,
        path: Some(bin_path),
        install_method,
        version,
        raw_version,
        probed_at: Instant::now(),
    }
}

pub fn find_provider_binary(agent: AgentKind, home: &Path) -> Option<PathBuf> {
    let bin_name = agent.as_str();

    // 1. Check ~/.local/bin/<agent> first (matches chat::driver::resolve_local_or_path)
    let local_bin = home.join(".local/bin").join(bin_name);
    if is_executable_file(&local_bin) {
        return Some(local_bin);
    }

    // 2. Check PATH entries
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            if dir.as_os_str().is_empty() {
                continue;
            }
            let candidate = dir.join(bin_name);
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
    }

    // 3. Provider-specific fallback locations
    if agent == AgentKind::Claude {
        let claude_local = home.join(".claude/local/claude");
        if is_executable_file(&claude_local) {
            return Some(claude_local);
        }
    }

    None
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    meta.is_file() && (meta.permissions().mode() & 0o111 != 0)
}

fn detect_install_method(agent: AgentKind, bin_path: &Path, home: &Path) -> String {
    let canonical = std::fs::canonicalize(bin_path).unwrap_or_else(|_| bin_path.to_path_buf());
    let lower = canonical.to_string_lossy().to_ascii_lowercase();

    if lower.contains("node_modules") {
        return "npm".into();
    }
    match agent {
        AgentKind::Claude => {
            if lower.contains(".local/share/claude") || lower.contains("/.claude/") {
                return "native".into();
            }
        }
        AgentKind::Codex => {
            if lower.contains(".codex/packages/standalone") {
                return "standalone".into();
            }
        }
        AgentKind::Agy => {
            if bin_path.starts_with(home.join(".local/bin")) {
                return "native".into();
            }
        }
    }
    "path".into()
}

fn path_with_local_bin(home: &Path) -> OsString {
    let local_bin = home.join(".local/bin");
    let mut paths: Vec<PathBuf> = vec![local_bin.clone()];
    if let Some(existing) = std::env::var_os("PATH") {
        for p in std::env::split_paths(&existing) {
            if p != local_bin {
                paths.push(p);
            }
        }
    }
    std::env::join_paths(paths).unwrap_or_else(|_| local_bin.into_os_string())
}

async fn read_binary_version(bin_path: &Path, home: &Path) -> (Option<String>, Option<String>) {
    let mut cmd = Command::new(bin_path);
    cmd.arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("PATH", path_with_local_bin(home))
        .env_remove("LEMON_TOKEN")
        .kill_on_drop(true);

    let Ok(Ok(output)) = tokio::time::timeout(VERSION_CMD_TIMEOUT, cmd.output()).await else {
        return (None, None);
    };

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let raw_line = first_useful_line(&stdout)
        .or_else(|| first_useful_line(&stderr))
        .map(|s| s.chars().take(120).collect::<String>());

    let semver = raw_line
        .as_deref()
        .and_then(extract_semver)
        .or_else(|| extract_semver(&stdout))
        .or_else(|| extract_semver(&stderr));

    (semver, raw_line)
}

fn first_useful_line(s: &str) -> Option<String> {
    s.lines()
        .map(strip_ansi)
        .map(|l| l.trim().to_string())
        .find(|l| !l.is_empty())
}

async fn probe_remote(agent: AgentKind) -> RemoteProbe {
    let res = match agent {
        AgentKind::Claude => fetch_claude_latest().await,
        AgentKind::Codex => fetch_codex_latest().await,
        AgentKind::Agy => fetch_agy_latest().await,
    };
    match res {
        Ok(ver) => RemoteProbe {
            latest_version: Some(ver),
            error: None,
            fetched_at: Instant::now(),
        },
        Err(err) => RemoteProbe {
            latest_version: None,
            error: Some(err),
            fetched_at: Instant::now(),
        },
    }
}

async fn fetch_claude_latest() -> Result<String, String> {
    if let Ok(body) = curl_get(CLAUDE_GCS_LATEST_URL, &[]).await
        && let Some(ver) = extract_semver(&body)
    {
        return Ok(ver);
    }

    let body = curl_get(CLAUDE_NPM_LATEST_URL, &[]).await?;
    parse_npm_latest_version(&body).ok_or_else(|| "Could not parse Claude latest version".into())
}

async fn fetch_codex_latest() -> Result<String, String> {
    if let Ok(body) = curl_get(CODEX_NPM_LATEST_URL, &[]).await
        && let Some(ver) = parse_npm_latest_version(&body)
    {
        return Ok(ver);
    }

    let headers = [
        ("Accept", "application/vnd.github+json".to_string()),
        ("User-Agent", format!("lemon/{}", env!("CARGO_PKG_VERSION"))),
    ];
    let body = curl_get(CODEX_GITHUB_LATEST_URL, &headers).await?;
    parse_github_latest_version(&body).ok_or_else(|| "Could not parse Codex latest version".into())
}

async fn fetch_agy_latest() -> Result<String, String> {
    if let Some(platform) = agy_manifest_platform() {
        let url = format!("{AGY_MANIFEST_BASE_URL}/{platform}.json");
        if let Ok(body) = curl_get(&url, &[]).await
            && let Some(ver) = parse_agy_manifest_version(&body)
        {
            return Ok(ver);
        }
    }

    let body = curl_get(AGY_RELEASES_URL, &[]).await?;
    parse_agy_releases_version(&body).ok_or_else(|| "Could not parse Agy latest version".into())
}

fn agy_manifest_platform() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => {
            if Path::new("/lib/libc.musl-x86_64.so.1").exists() {
                Some("linux_amd64_musl")
            } else {
                Some("linux_amd64")
            }
        }
        ("linux", "aarch64") => {
            if Path::new("/lib/libc.musl-aarch64.so.1").exists() {
                Some("linux_arm64_musl")
            } else {
                Some("linux_arm64")
            }
        }
        ("macos", "x86_64") => Some("darwin_amd64"),
        ("macos", "aarch64") => Some("darwin_arm64"),
        _ => None,
    }
}

fn parse_npm_latest_version(body: &str) -> Option<String> {
    let val = serde_json::from_str::<Value>(body).ok()?;
    val.get("version").and_then(Value::as_str).and_then(extract_semver)
}

fn parse_github_latest_version(body: &str) -> Option<String> {
    let val = serde_json::from_str::<Value>(body).ok()?;
    val.get("tag_name")
        .or_else(|| val.get("name"))
        .and_then(Value::as_str)
        .and_then(extract_semver)
}

fn parse_agy_manifest_version(body: &str) -> Option<String> {
    let val = serde_json::from_str::<Value>(body).ok()?;
    val.get("version").and_then(Value::as_str).and_then(extract_semver)
}

fn parse_agy_releases_version(body: &str) -> Option<String> {
    let val = serde_json::from_str::<Value>(body).ok()?;
    val.pointer("/latest/cli/version")
        .and_then(Value::as_str)
        .and_then(extract_semver)
}

async fn run_install_or_update_cmd(
    agent: AgentKind,
    home: &Path,
    before: &LocalProbe,
    action: ProviderAction,
) -> Result<String, WorkspaceError> {
    let (program, args) = build_install_command(agent, before, action);

    tracing::info!(
        agent = agent.as_str(),
        action = action.as_str(),
        program = %program,
        args = ?args,
        "running provider install/update"
    );

    let mut cmd = Command::new(&program);
    cmd.args(&args)
        .current_dir(home)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("PATH", path_with_local_bin(home))
        .env("HOME", home)
        .env_remove("LEMON_TOKEN")
        .kill_on_drop(true);

    let output = tokio::time::timeout(INSTALL_CMD_TIMEOUT, cmd.output())
        .await
        .map_err(|_| {
            WorkspaceError::Internal(format!(
                "{} {} timed out after {}s",
                agent.as_str(),
                action.as_str(),
                INSTALL_CMD_TIMEOUT.as_secs()
            ))
        })?
        .map_err(|e| WorkspaceError::Internal(format!("Failed to launch {program}: {e}")))?;

    let combined = combine_output(&output.stdout, &output.stderr);
    if !output.status.success() {
        let code = output.status.code();
        let detail = if combined.is_empty() {
            format!("{} {} failed (exit {:?})", agent.as_str(), action.as_str(), code)
        } else {
            combined
        };
        return Err(WorkspaceError::Internal(detail));
    }

    Ok(combined)
}

fn build_install_command(
    agent: AgentKind,
    before: &LocalProbe,
    action: ProviderAction,
) -> (String, Vec<String>) {
    let is_npm = before.install_method.as_deref() == Some("npm");
    match (agent, action) {
        (AgentKind::Claude, ProviderAction::Update) if is_npm => (
            "npm".into(),
            vec!["install".into(), "-g".into(), "@anthropic-ai/claude-code@latest".into()],
        ),
        (AgentKind::Claude, ProviderAction::Update) => {
            let bin = before
                .path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "claude".into());
            (bin, vec!["update".into()])
        }
        (AgentKind::Claude, ProviderAction::Install) => (
            "bash".into(),
            vec!["-c".into(), "curl -fsSL https://claude.ai/install.sh | bash".into()],
        ),
        (AgentKind::Codex, ProviderAction::Update) if is_npm => (
            "npm".into(),
            vec!["install".into(), "-g".into(), "@openai/codex@latest".into()],
        ),
        (AgentKind::Codex, ProviderAction::Install | ProviderAction::Update) => (
            "sh".into(),
            vec!["-c".into(), "curl -fsSL https://chatgpt.com/codex/install.sh | sh".into()],
        ),
        (AgentKind::Agy, ProviderAction::Update) => {
            let bin = before
                .path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "agy".into());
            (bin, vec!["update".into()])
        }
        (AgentKind::Agy, ProviderAction::Install) => (
            "bash".into(),
            vec!["-c".into(), "curl -fsSL https://antigravity.google/cli/install.sh | bash".into()],
        ),
    }
}

fn combine_output(stdout: &[u8], stderr: &[u8]) -> String {
    let out = strip_ansi(&String::from_utf8_lossy(stdout));
    let err = strip_ansi(&String::from_utf8_lossy(stderr));
    let mut lines: Vec<String> = out
        .lines()
        .chain(err.lines())
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect();
    if lines.len() > 20 {
        lines = lines.split_off(lines.len() - 20);
    }
    let joined = lines.join("\n");
    if joined.len() > 1600 {
        let start = joined.len() - 1600;
        let idx = joined.ceil_char_boundary(start);
        joined[idx..].to_string()
    } else {
        joined
    }
}

pub(crate) async fn curl_get(url: &str, headers: &[(&str, String)]) -> Result<String, String> {
    let mut cfg = format!(
        "silent\nshow-error\nfail\nlocation\nmax-time = {CURL_TIMEOUT_SECS}\nurl = \"{}\"\n",
        escape_curl_str(url)
    );
    for (k, v) in headers {
        cfg.push_str(&format!(
            "header = \"{}: {}\"\n",
            escape_curl_str(k),
            escape_curl_str(v)
        ));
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

    let output = tokio::time::timeout(
        Duration::from_secs(CURL_TIMEOUT_SECS + 2),
        child.wait_with_output(),
    )
    .await
    .map_err(|_| "Update check timed out".to_string())?
    .map_err(|e| format!("curl failed: {e}"))?;

    if !output.status.success() {
        return Err("Could not reach update server".into());
    }

    String::from_utf8(output.stdout).map_err(|_| "Invalid UTF-8 response".into())
}

fn escape_curl_str(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace(['\r', '\n'], "")
}

pub fn extract_semver(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        if bytes[i].is_ascii_digit() {
            // Avoid matching in the middle of a larger numeric token or word like "sha512"
            let valid_start = i == 0
                || !bytes[i - 1].is_ascii_alphanumeric()
                || matches!(bytes[i - 1], b'v' | b'V');
            if valid_start
                && let Some((ver, end)) = parse_semver_at(text, i)
            {
                let valid_end = end == len || !bytes[end].is_ascii_alphanumeric();
                if valid_end {
                    return Some(ver);
                }
            }
        }
        i += 1;
    }

    None
}

fn parse_semver_at(text: &str, start: usize) -> Option<(String, usize)> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = start;

    let read_digits = |pos: &mut usize| -> Option<()> {
        let begin = *pos;
        while *pos < len && bytes[*pos].is_ascii_digit() {
            *pos += 1;
        }
        (*pos > begin).then_some(())
    };

    read_digits(&mut i)?;
    if i >= len || bytes[i] != b'.' {
        return None;
    }
    i += 1;
    read_digits(&mut i)?;
    if i >= len || bytes[i] != b'.' {
        return None;
    }
    i += 1;
    read_digits(&mut i)?;

    // Optional prerelease tag like -alpha.1, -beta.2, -rc.1 (stop before +build)
    if i < len && bytes[i] == b'-' {
        let dash_pos = i;
        i += 1;
        let pre_start = i;
        while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.' || bytes[i] == b'-') {
            i += 1;
        }
        if i == pre_start {
            i = dash_pos;
        }
    }

    Some((text[start..i].to_string(), i))
}

#[derive(Debug, PartialEq, Eq)]
enum PreId {
    Num(u64),
    Alpha(String),
}

impl Ord for PreId {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (PreId::Num(a), PreId::Num(b)) => a.cmp(b),
            (PreId::Num(_), PreId::Alpha(_)) => Ordering::Less,
            (PreId::Alpha(_), PreId::Num(_)) => Ordering::Greater,
            (PreId::Alpha(a), PreId::Alpha(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PreId {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, PartialEq, Eq)]
struct SemVer {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Option<Vec<PreId>>,
}

impl SemVer {
    fn parse(s: &str) -> Option<Self> {
        let clean = s.trim().trim_start_matches(['v', 'V']);
        let without_build = clean.split('+').next().unwrap_or(clean);
        let (core, pre_str) = match without_build.split_once('-') {
            Some((c, p)) => (c, Some(p)),
            None => (without_build, None),
        };
        let mut parts = core.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        let pre = pre_str.map(|p| {
            p.split('.')
                .map(|seg| match seg.parse::<u64>() {
                    Ok(n) => PreId::Num(n),
                    Err(_) => PreId::Alpha(seg.to_string()),
                })
                .collect()
        });
        Some(Self {
            major,
            minor,
            patch,
            pre,
        })
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (&self.pre, &other.pre) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => a.cmp(b),
            })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (SemVer::parse(current), SemVer::parse(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for ch in chars.by_ref() {
                    if ('@'..='~').contains(&ch) {
                        break;
                    }
                }
            }
            continue;
        }
        if c == '\r' {
            continue;
        }
        out.push(c);
    }
    out
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_semver_from_provider_outputs() {
        assert_eq!(extract_semver("2.1.348 (Claude Code)").as_deref(), Some("2.1.348"));
        assert_eq!(extract_semver("codex-cli 0.172.0").as_deref(), Some("0.172.0"));
        assert_eq!(extract_semver("1.5.32\n").as_deref(), Some("1.5.32"));
        assert_eq!(extract_semver("rust-v0.178.0").as_deref(), Some("0.178.0"));
        assert_eq!(extract_semver("v1.2.3-beta.4+build.9").as_deref(), Some("1.2.3-beta.4"));
        assert_eq!(extract_semver("no version here"), None);
    }

    #[test]
    fn compares_semver_correctly() {
        assert!(is_newer_version("2.1.341", "2.1.348"));
        assert!(is_newer_version("0.172.0", "0.178.0"));
        assert!(is_newer_version("1.5.30", "1.5.32"));
        assert!(is_newer_version("1.5.32-beta.1", "1.5.32"));
        assert!(is_newer_version("1.5.32-beta.1", "1.5.32-beta.2"));

        assert!(!is_newer_version("1.5.32", "1.5.32"));
        assert!(!is_newer_version("1.5.32", "1.5.30"));
        assert!(!is_newer_version("2.1.348", "2.1.341"));
        assert!(!is_newer_version("1.5.32", "1.5.32-rc.1"));
    }

    #[test]
    fn parses_remote_version_payloads() {
        assert_eq!(
            parse_npm_latest_version(r#"{"name":"@openai/codex","version":"0.178.0"}"#).as_deref(),
            Some("0.178.0")
        );
        assert_eq!(
            parse_github_latest_version(r#"{"tag_name":"rust-v0.178.0"}"#).as_deref(),
            Some("0.178.0")
        );
        assert_eq!(
            parse_agy_manifest_version(r#"{"version":"1.5.32","url":"https://example.com"}"#).as_deref(),
            Some("1.5.32")
        );
        assert_eq!(
            parse_agy_releases_version(r#"{"latest":{"cli":{"version":"1.5.30"}}}"#).as_deref(),
            Some("1.5.30")
        );
    }

    #[test]
    fn selects_expected_install_and_update_commands() {
        let missing = LocalProbe {
            installed: false,
            path: None,
            install_method: None,
            version: None,
            raw_version: None,
            probed_at: Instant::now(),
        };
        let (prog, args) = build_install_command(AgentKind::Claude, &missing, ProviderAction::Install);
        assert_eq!(prog, "bash");
        assert!(args[1].contains("claude.ai/install.sh"));

        let native_agy = LocalProbe {
            installed: true,
            path: Some(PathBuf::from("/home/u/.local/bin/agy")),
            install_method: Some("native".into()),
            version: Some("1.5.30".into()),
            raw_version: Some("1.5.30".into()),
            probed_at: Instant::now(),
        };
        let (prog, args) = build_install_command(AgentKind::Agy, &native_agy, ProviderAction::Update);
        assert_eq!(prog, "/home/u/.local/bin/agy");
        assert_eq!(args, vec!["update"]);

        let npm_codex = LocalProbe {
            installed: true,
            path: Some(PathBuf::from("/usr/local/bin/codex")),
            install_method: Some("npm".into()),
            version: Some("0.172.0".into()),
            raw_version: Some("codex-cli 0.172.0".into()),
            probed_at: Instant::now(),
        };
        let (prog, args) = build_install_command(AgentKind::Codex, &npm_codex, ProviderAction::Update);
        assert_eq!(prog, "npm");
        assert_eq!(args, vec!["install", "-g", "@openai/codex@latest"]);
    }

    #[test]
    fn strips_ansi_sequences() {
        assert_eq!(strip_ansi("\x1b[32m✓ Updated\x1b[0m\r\n"), "✓ Updated\n");
    }
}
