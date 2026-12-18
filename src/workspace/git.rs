use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, bail};
use serde::Serialize;
use tokio::process::Command;

const SKIP_DIRS: &[&str] = &["node_modules", "target", "dist", "build", "vendor", "venv", "__pycache__"];
const MAX_SCAN_DEPTH: usize = 4;

pub fn repo_root(dir: &Path) -> Option<PathBuf> {
    dir.ancestors().find(|d| d.join(".git").exists()).map(Path::to_path_buf)
}

fn git_dir(root: &Path) -> Option<PathBuf> {
    let dot = root.join(".git");
    if dot.is_dir() {
        return Some(dot);
    }
    let text = std::fs::read_to_string(&dot).ok()?;
    let target = text.strip_prefix("gitdir:")?.trim();
    Some(root.join(target))
}

pub fn current_branch(dir: &Path) -> Option<String> {
    let head = std::fs::read_to_string(git_dir(&repo_root(dir)?)?.join("HEAD")).ok()?;
    let head = head.trim();
    match head.strip_prefix("ref: ") {
        Some(r) => Some(r.strip_prefix("refs/heads/").unwrap_or(r).to_string()),
        None => Some(head.chars().take(7).collect()),
    }
}

#[derive(Serialize, Clone)]
pub struct Project {
    pub name: String,
    pub path: String,
    pub branch: Option<String>,
    pub modified: u64,
}

fn unix_ms(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO).as_millis() as u64
}

pub fn scan_projects(roots: &[PathBuf]) -> Vec<Project> {
    let mut out = Vec::new();
    let mut stack: Vec<(PathBuf, usize)> = roots.iter().map(|r| (r.clone(), 0)).collect();
    while let Some((dir, depth)) = stack.pop() {
        let dot = dir.join(".git");
        if dot.exists() {
            let modified = std::fs::metadata(dot.join("index"))
                .or_else(|_| std::fs::metadata(&dot))
                .and_then(|m| m.modified())
                .map(unix_ms)
                .unwrap_or(0);
            out.push(Project {
                name: dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                path: dir.to_string_lossy().into_owned(),
                branch: current_branch(&dir),
                modified,
            });
            continue;
        }
        if depth >= MAX_SCAN_DEPTH {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') || SKIP_DIRS.contains(&name.as_ref()) {
                continue;
            }
            if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                stack.push((e.path(), depth + 1));
            }
        }
    }
    out
}

async fn git(dir: &Path, args: &[&str]) -> anyhow::Result<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .await
        .context("running git")?;
    if !out.status.success() {
        bail!("git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

pub async fn init(dir: &Path) -> anyhow::Result<()> {
    git(dir, &["init"]).await?;
    Ok(())
}

pub async fn unique_branch(repo: &Path, branch: &str, root: &Path) -> String {
    let base = branch.trim();
    let repo_name = repo.file_name();
    for i in 1..=20u32 {
        let candidate = if i == 1 { base.to_string() } else { format!("{base}-{i}") };
        let path_exists = repo_name
            .map(|rn| root.join(rn).join(candidate.replace('/', "-")).exists())
            .unwrap_or(false);
        if path_exists {
            continue;
        }
        let ref_exists = git(repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{candidate}")])
            .await
            .is_ok();
        if !ref_exists {
            return candidate;
        }
    }
    let short = &uuid::Uuid::new_v4().simple().to_string()[..4];
    format!("{base}-{short}")
}

pub async fn worktree_add(repo: &Path, branch: &str, root: &Path) -> anyhow::Result<PathBuf> {
    let branch = branch.trim();
    git(repo, &["check-ref-format", "--branch", branch])
        .await
        .with_context(|| format!("invalid branch name {branch:?}"))?;
    let repo_name = repo.file_name().context("repo has no name")?;
    let path = root.join(repo_name).join(branch.replace('/', "-"));

    if path.exists() {
        if path.join(".git").exists() {
            tracing::info!(path = %path.display(), "reusing existing worktree");
            return Ok(path);
        }
        bail!("{} already exists and is not a worktree", path.display());
    }
    tokio::fs::create_dir_all(path.parent().unwrap()).await?;
    let path_str = path.to_string_lossy();
    let exists = git(repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")])
        .await
        .is_ok();
    if exists {
        git(repo, &["worktree", "add", &path_str, branch]).await?;
    } else {
        if git(repo, &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]).await.is_err() {
            bail!("repository has no commits yet — use Direct mode for the first session");
        }
        git(repo, &["worktree", "add", &path_str, "-b", branch]).await?;
    }
    tracing::info!(repo = %repo.display(), path = %path.display(), branch, "worktree created");
    Ok(path)
}

pub async fn worktree_remove(repo: &Path, path: &Path, force: bool) -> anyhow::Result<()> {
    if !path.try_exists()? {
        return Ok(());
    }
    let path_str = path.to_string_lossy();
    let mut args = vec!["worktree", "remove"];
    if force {
        args.push("--force");
    }
    args.push(&path_str);
    git(repo, &args).await?;
    tracing::info!(path = %path.display(), "worktree removed");
    Ok(())
}

pub async fn ignored_entries(dir: &Path, names: &[String]) -> std::collections::HashSet<String> {
    use tokio::io::AsyncWriteExt;
    let mut set = std::collections::HashSet::new();
    if names.is_empty() || repo_root(dir).is_none() {
        return set;
    }
    let Ok(mut child) = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["check-ignore", "-z", "--stdin"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return set;
    };
    let mut input = Vec::new();
    for n in names {
        input.extend_from_slice(n.as_bytes());
        input.push(0);
    }
    let mut stdin = child.stdin.take().unwrap();
    let writer = tokio::spawn(async move {
        let _ = stdin.write_all(&input).await;
    });
    if let Ok(out) = child.wait_with_output().await {
        for p in out.stdout.split(|b| *b == 0).filter(|p| !p.is_empty()) {
            set.insert(String::from_utf8_lossy(p).into_owned());
        }
    }
    let _ = writer.await;
    set
}
