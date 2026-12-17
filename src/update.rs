//! Lemon's own update check (GitHub Releases) and one-click self-update.
//!
//! The self-update re-runs the release's `install.sh` inside a transient systemd user unit
//! (`systemd-run --user`). It has to live outside Lemon's own cgroup: the installer restarts
//! the Lemon service, health-checks the new version and rolls back on failure, and all of
//! that would be killed together with Lemon if it ran as a child process.

use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

use serde::Serialize;
use serde_json::Value;
use tokio::process::Command;

use crate::{
    config::Config,
    workspace::{
        WorkspaceError,
        providers::{curl_get, extract_semver, is_newer_version},
    },
};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

const REMOTE_TTL: Duration = Duration::from_secs(60 * 60);
const MIN_FORCE_INTERVAL: Duration = Duration::from_secs(30);
const CMD_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone, Debug)]
struct LatestRelease {
    version: String,
    tag: String,
    url: String,
    published_at: Option<String>,
}

#[derive(Clone, Debug)]
struct RemoteProbe {
    latest: Option<LatestRelease>,
    error: Option<String>,
    fetched_at: Instant,
    checked_at_ms: u64,
}

/// How this process was installed, when it can update itself.
#[derive(Clone, Debug)]
struct SelfUpdateTarget {
    /// systemd user unit running Lemon (e.g. `lemon`).
    unit: String,
    /// Installer root holding `releases/<ver>/lemon` (e.g. `~/.lemon`).
    lemon_home: PathBuf,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum JobState {
    Running,
    Failed,
}

#[derive(Clone, Debug, Serialize)]
pub struct UpdateJob {
    pub state: JobState,
    pub log: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct UpdateStatus {
    pub enabled: bool,
    pub current_version: String,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub release_url: Option<String>,
    pub published_at: Option<String>,
    pub checked_at: Option<u64>,
    pub error: Option<String>,
    /// Whether `POST /api/update` can install the release in place.
    pub can_self_update: bool,
    /// Shell command to update by hand (shown when self-update isn't possible).
    pub manual_command: String,
    pub job: Option<UpdateJob>,
}

pub struct Updater {
    repo: String,
    enabled: bool,
    remote: Mutex<Option<RemoteProbe>>,
    /// Serializes GitHub requests so concurrent callers share one fetch.
    fetch_lock: tokio::sync::Mutex<()>,
    target: OnceLock<Option<SelfUpdateTarget>>,
}

impl Updater {
    pub fn new(config: &Config) -> Updater {
        Updater {
            repo: config.repo.clone(),
            enabled: config.update_check,
            remote: Mutex::new(None),
            fetch_lock: tokio::sync::Mutex::new(()),
            target: OnceLock::new(),
        }
    }

    fn target(&self) -> Option<&SelfUpdateTarget> {
        self.target.get_or_init(detect_self_update_target).as_ref()
    }

    fn manual_command(&self) -> String {
        format!(
            "curl -fsSL https://github.com/{}/releases/latest/download/install.sh | bash",
            self.repo
        )
    }

    pub async fn status(&self, refresh: bool) -> UpdateStatus {
        let remote = if self.enabled { Some(self.remote(refresh).await) } else { None };
        let latest = remote.as_ref().and_then(|r| r.latest.clone());
        let target = self.target();
        let job = match target {
            Some(t) => job_status(&job_unit(&t.unit)).await,
            None => None,
        };
        UpdateStatus {
            enabled: self.enabled,
            current_version: CURRENT_VERSION.into(),
            update_available: latest
                .as_ref()
                .is_some_and(|l| is_newer_version(CURRENT_VERSION, &l.version)),
            latest_version: latest.as_ref().map(|l| l.version.clone()),
            release_url: latest.as_ref().map(|l| l.url.clone()),
            published_at: latest.as_ref().and_then(|l| l.published_at.clone()),
            checked_at: remote.as_ref().map(|r| r.checked_at_ms),
            error: remote.and_then(|r| r.error),
            can_self_update: target.is_some(),
            manual_command: self.manual_command(),
            job,
        }
    }

    async fn remote(&self, refresh: bool) -> RemoteProbe {
        let fresh = |r: &RemoteProbe| {
            let age = r.fetched_at.elapsed();
            if refresh { age < MIN_FORCE_INTERVAL } else { age < REMOTE_TTL }
        };
        if let Some(r) = self.remote.lock().unwrap().as_ref().filter(|r| fresh(r)) {
            return r.clone();
        }
        let _guard = self.fetch_lock.lock().await;
        // Another caller may have fetched while we waited for the lock.
        if let Some(r) = self.remote.lock().unwrap().as_ref().filter(|r| fresh(r)) {
            return r.clone();
        }
        let probe = match fetch_latest(&self.repo).await {
            Ok(latest) => RemoteProbe {
                latest: Some(latest),
                error: None,
                fetched_at: Instant::now(),
                checked_at_ms: now_ms(),
            },
            Err(error) => {
                tracing::debug!(%error, repo = %self.repo, "lemon update check failed");
                // Keep the last known release so a transient network error doesn't hide it.
                let previous = self.remote.lock().unwrap().as_ref().and_then(|r| r.latest.clone());
                RemoteProbe {
                    latest: previous,
                    error: Some(error),
                    fetched_at: Instant::now(),
                    checked_at_ms: now_ms(),
                }
            }
        };
        *self.remote.lock().unwrap() = Some(probe.clone());
        probe
    }

    /// Starts installing the latest release in a detached systemd unit. Lemon is restarted by
    /// the installer, so the caller should expect the connection to drop shortly after.
    pub async fn start(&self) -> Result<UpdateStatus, WorkspaceError> {
        let Some(target) = self.target().cloned() else {
            return Err(WorkspaceError::Conflict(format!(
                "Lemon isn't running as the systemd service set up by install.sh, so it can't update itself. \
                 Update it from a shell instead: {}",
                self.manual_command()
            )));
        };
        let unit = job_unit(&target.unit);
        if matches!(job_status(&unit).await, Some(UpdateJob { state: JobState::Running, .. })) {
            return Err(WorkspaceError::Conflict("An update is already in progress".into()));
        }

        let latest = self
            .remote(true)
            .await
            .latest
            .ok_or_else(|| WorkspaceError::Internal("Could not find the latest Lemon release".into()))?;
        if !is_newer_version(CURRENT_VERSION, &latest.version) {
            return Err(WorkspaceError::Conflict(format!(
                "Lemon {CURRENT_VERSION} is already up to date"
            )));
        }

        // Use the installer shipped with the target release: it knows that release's layout.
        let script_url = format!(
            "https://github.com/{}/releases/download/{}/install.sh",
            self.repo, latest.tag
        );
        let script = curl_get(&script_url, &[])
            .await
            .map_err(|e| WorkspaceError::Internal(format!("Downloading install.sh: {e}")))?;
        let script_path = target.lemon_home.join(".update-install.sh");
        tokio::fs::write(&script_path, script)
            .await
            .map_err(|e| WorkspaceError::internal(format!("Writing {}: {e}", script_path.display())))?;

        // A previous failed run would otherwise block reusing the unit name.
        let _ = run(Command::new("systemctl").args(["--user", "reset-failed", &unit])).await;

        let mut cmd = Command::new("systemd-run");
        cmd.arg("--user")
            .arg(format!("--unit={unit}"))
            .arg(format!("--description=Lemon self-update to {}", latest.tag))
            .arg(format!("--setenv=LEMON_HOME={}", target.lemon_home.display()))
            .arg(format!("--setenv=LEMON_UNIT={}", target.unit))
            .arg(format!("--setenv=LEMON_REPO={}", self.repo));
        for key in ["HOME", "PATH", "XDG_RUNTIME_DIR"] {
            if let Some(v) = std::env::var_os(key) {
                cmd.arg(format!("--setenv={key}={}", v.to_string_lossy()));
            }
        }
        cmd.arg("bash")
            .arg(&script_path)
            .args(["--version", &latest.tag, "--yes"])
            .env_remove("LEMON_TOKEN");
        let out = run(&mut cmd).await?;
        if !out.status.success() {
            let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(WorkspaceError::Internal(if msg.is_empty() {
                format!("systemd-run failed ({})", out.status)
            } else {
                format!("systemd-run failed: {msg}")
            }));
        }
        tracing::info!(
            from = CURRENT_VERSION,
            to = %latest.version,
            %unit,
            "started lemon self-update; follow it with `journalctl --user -u {unit} -f`"
        );
        Ok(self.status(false).await)
    }
}

fn job_unit(service: &str) -> String {
    format!("{service}-update")
}

async fn fetch_latest(repo: &str) -> Result<LatestRelease, String> {
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let headers = [
        ("Accept", "application/vnd.github+json".to_string()),
        ("X-GitHub-Api-Version", "2022-11-28".to_string()),
    ];
    let body = curl_get(&url, &headers).await?;
    parse_release(&body, repo).ok_or_else(|| "Could not parse the latest Lemon release".into())
}

fn parse_release(body: &str, repo: &str) -> Option<LatestRelease> {
    let val: Value = serde_json::from_str(body).ok()?;
    let tag = val.get("tag_name").and_then(Value::as_str)?.to_string();
    let version = extract_semver(&tag)?;
    Some(LatestRelease {
        version,
        url: val
            .get("html_url")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| format!("https://github.com/{repo}/releases/tag/{tag}")),
        published_at: val.get("published_at").and_then(Value::as_str).map(str::to_string),
        tag,
    })
}

/// Self-update needs the layout created by `scripts/install.sh`: the binary lives at
/// `<LEMON_HOME>/releases/<ver>/lemon` and runs as a systemd *user* service.
fn detect_self_update_target() -> Option<SelfUpdateTarget> {
    let exe = std::env::current_exe().ok()?;
    let lemon_home = installer_home(&exe)?;
    let cgroup = std::fs::read_to_string("/proc/self/cgroup").ok()?;
    let unit = user_service_from_cgroup(&cgroup)?;
    if !in_path("systemd-run") || !in_path("systemctl") {
        return None;
    }
    tracing::debug!(%unit, home = %lemon_home.display(), "self-update available");
    Some(SelfUpdateTarget { unit, lemon_home })
}

fn installer_home(exe: &Path) -> Option<PathBuf> {
    let version_dir = exe.parent()?;
    let releases = version_dir.parent()?;
    (exe.file_name()? == "lemon" && releases.file_name()? == "releases")
        .then(|| releases.parent().map(Path::to_path_buf))
        .flatten()
}

/// `0::/user.slice/user-1000.slice/user@1000.service/app.slice/lemon.service` → `lemon`.
fn user_service_from_cgroup(cgroup: &str) -> Option<String> {
    cgroup.lines().find_map(|line| {
        let path = line.strip_prefix("0::")?;
        if !path.contains("/user@") {
            return None;
        }
        let unit = path.rsplit('/').next()?.strip_suffix(".service")?;
        (!unit.is_empty() && !unit.starts_with("user@")).then(|| unit.to_string())
    })
}

fn in_path(bin: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file()))
}

async fn job_status(unit: &str) -> Option<UpdateJob> {
    let out = run(Command::new("systemctl").args(["--user", "show", "-p", "ActiveState", "--value", unit]))
        .await
        .ok()?;
    match String::from_utf8_lossy(&out.stdout).trim() {
        "active" | "activating" | "deactivating" | "reloading" => Some(UpdateJob {
            state: JobState::Running,
            log: None,
        }),
        "failed" => Some(UpdateJob {
            state: JobState::Failed,
            log: job_log(unit).await,
        }),
        _ => None,
    }
}

/// Last lines of the update unit's log, limited to its latest run when journalctl supports
/// `-I` (systemd 257+).
async fn job_log(unit: &str) -> Option<String> {
    let base = ["--user", "-u", unit, "-n", "15", "-o", "cat", "--no-pager"];
    let mut out = run(Command::new("journalctl").args(base).arg("-I")).await.ok()?;
    if !out.status.success() {
        out = run(Command::new("journalctl").args(base)).await.ok()?;
    }
    Some(strip_ansi(&String::from_utf8_lossy(&out.stdout)).trim().to_string()).filter(|s| !s.is_empty())
}

async fn run(cmd: &mut Command) -> Result<std::process::Output, WorkspaceError> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    tokio::time::timeout(CMD_TIMEOUT, cmd.output())
        .await
        .map_err(|_| WorkspaceError::Internal("command timed out".into()))?
        .map_err(|e| WorkspaceError::Internal(format!("failed to run command: {e}")))
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            for ch in chars.by_ref() {
                if ch.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_github_release() {
        let body = r#"{"tag_name":"v0.1.2","html_url":"https://github.com/a/b/releases/tag/v0.1.2","published_at":"2026-12-01T10:00:00Z"}"#;
        let r = parse_release(body, "a/b").unwrap();
        assert_eq!(r.version, "0.1.2");
        assert_eq!(r.tag, "v0.1.2");
        assert_eq!(r.url, "https://github.com/a/b/releases/tag/v0.1.2");
        assert!(parse_release(r#"{"message":"Not Found"}"#, "a/b").is_none());
    }

    #[test]
    fn detects_user_service() {
        let cg = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/lemon.service\n";
        assert_eq!(user_service_from_cgroup(cg).as_deref(), Some("lemon"));
        assert_eq!(user_service_from_cgroup("0::/system.slice/lemon.service\n"), None);
        assert_eq!(
            user_service_from_cgroup("0::/user.slice/user-1000.slice/user@1000.service/app.slice/vte-spawn-x.scope\n"),
            None
        );
    }

    #[test]
    fn detects_installer_layout() {
        assert_eq!(
            installer_home(Path::new("/home/u/.lemon/releases/0.1.0/lemon")),
            Some(PathBuf::from("/home/u/.lemon"))
        );
        assert_eq!(installer_home(Path::new("/home/u/dev/lemon/target/debug/lemon")), None);
    }
}
