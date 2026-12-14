use std::{
    collections::HashMap,
    path::{Component, Path, PathBuf},
};

use axum::{Json, extract::State, http::StatusCode};
use serde::{Deserialize, Serialize};

use super::ApiError;
use crate::{config::expand_tilde, session::now_ms, state::AppState, workspace::git};

fn default_true() -> bool {
    true
}

#[derive(Serialize)]
pub struct ProjectsResponse {
    pub projects: Vec<git::Project>,
    pub roots: Vec<String>,
    pub home: String,
}

pub async fn list(State(st): State<AppState>) -> Result<Json<ProjectsResponse>, ApiError> {
    let roots = st.config.roots.clone();
    let mut projects = tokio::task::spawn_blocking(move || git::scan_projects(&roots))
        .await
        .map_err(ApiError::internal)?;
    let recent: HashMap<String, usize> = st
        .db
        .recent_projects()
        .await
        .map_err(ApiError::internal)?
        .into_iter()
        .enumerate()
        .map(|(i, p)| (p, i))
        .collect();
    let rank = |p: &git::Project| recent.get(&p.path).copied().unwrap_or(usize::MAX);
    projects.sort_by(|a, b| rank(a).cmp(&rank(b)).then(b.modified.cmp(&a.modified)));

    let roots = st
        .config
        .roots
        .iter()
        .map(|r| r.to_string_lossy().into_owned())
        .collect();
    let home = st.config.home.to_string_lossy().into_owned();

    Ok(Json(ProjectsResponse { projects, roots, home }))
}

#[derive(Deserialize)]
pub struct CreateReq {
    pub name: String,
    pub root: Option<String>,
    #[serde(default = "default_true")]
    pub git_init: bool,
}

fn normalize_absolute(path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute() {
        return Err("path must be absolute".into());
    }
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::RootDir | Component::Normal(_) => out.push(c),
            Component::ParentDir | Component::CurDir => {
                return Err("path cannot contain '.' or '..'".into());
            }
            Component::Prefix(p) => out.push(p.as_os_str()),
        }
    }
    Ok(out)
}

fn resolve_target(name: &str, root: Option<&str>, roots: &[PathBuf], home: &Path) -> Result<PathBuf, String> {
    let raw = name.trim();
    if raw.is_empty() {
        return Err("project name is empty".into());
    }
    if raw.contains('\0') || raw.contains('\\') {
        return Err("project name contains invalid characters".into());
    }

    let target = if raw.starts_with('/') || raw == "~" || raw.starts_with("~/") {
        let expanded = expand_tilde(raw, home);
        let normalized = normalize_absolute(&expanded)?;
        if normalized == home || normalized.file_name().is_none() {
            return Err("enter a new directory path".into());
        }
        normalized
    } else {
        let rel = Path::new(raw);
        let mut clean_rel = PathBuf::new();
        for c in rel.components() {
            match c {
                Component::Normal(seg) => clean_rel.push(seg),
                _ => return Err("project name cannot contain '.' or '..'".into()),
            }
        }
        if clean_rel.as_os_str().is_empty() {
            return Err("project name is empty".into());
        }
        let base = match root.map(str::trim).filter(|s| !s.is_empty()) {
            Some(r) => normalize_absolute(&expand_tilde(r, home))?,
            None => {
                let default_root = roots.first().map(PathBuf::as_path).unwrap_or(home);
                normalize_absolute(default_root)?
            }
        };
        base.join(clean_rel)
    };

    Ok(target)
}

pub async fn create(
    State(st): State<AppState>,
    Json(req): Json<CreateReq>,
) -> Result<(StatusCode, Json<git::Project>), ApiError> {
    let target = resolve_target(&req.name, req.root.as_deref(), &st.config.roots, &st.config.home)
        .map_err(|m| ApiError(StatusCode::BAD_REQUEST, m))?;

    if tokio::fs::symlink_metadata(&target).await.is_ok() {
        return Err(ApiError(
            StatusCode::CONFLICT,
            format!("{} already exists", target.display()),
        ));
    }

    tokio::fs::create_dir_all(&target)
        .await
        .map_err(|e| ApiError(StatusCode::BAD_REQUEST, format!("could not create directory: {e}")))?;

    if req.git_init
        && let Err(e) = git::init(&target).await
    {
        let _ = tokio::fs::remove_dir(&target).await;
        return Err(ApiError::internal(format!("git init failed: {e:#}")));
    }

    let path = target.to_string_lossy().into_owned();
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.clone());
    let branch = git::current_branch(&target);
    let modified = now_ms();

    st.db.touch_project(path.clone(), modified);
    tracing::info!(%path, git_init = req.git_init, "project created");

    Ok((
        StatusCode::CREATED,
        Json(git::Project { name, path, branch, modified }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn resolves_relative_names_against_default_or_explicit_root() {
        let home = PathBuf::from("/home/alice");
        let roots = vec![PathBuf::from("/home/alice/dev"), PathBuf::from("/srv/work")];

        assert_eq!(
            resolve_target("my-app", None, &roots, &home).unwrap(),
            PathBuf::from("/home/alice/dev/my-app")
        );
        assert_eq!(
            resolve_target("org/my-app/", Some("~/other"), &roots, &home).unwrap(),
            PathBuf::from("/home/alice/other/org/my-app")
        );
        assert_eq!(
            resolve_target("  ~/exp/demo/ ", None, &roots, &home).unwrap(),
            PathBuf::from("/home/alice/exp/demo")
        );
        assert_eq!(
            resolve_target("/tmp/demo", Some("/ignored"), &roots, &home).unwrap(),
            PathBuf::from("/tmp/demo")
        );
    }

    #[test]
    fn rejects_invalid_or_traversal_names() {
        let home = PathBuf::from("/home/alice");
        let roots = vec![PathBuf::from("/home/alice/dev")];

        for bad in ["", "   ", ".", "..", "../escape", "a/../b", "~", "~/", "/", "foo\\bar", "~/a/../b"] {
            assert!(
                resolve_target(bad, None, &roots, &home).is_err(),
                "expected {bad:?} to be rejected"
            );
        }
        assert!(resolve_target("ok", Some("/home/alice/../etc"), &roots, &home).is_err());
    }

    #[tokio::test]
    async fn git_init_sets_branch_and_worktree_reports_unborn_head() {
        let dir = std::env::temp_dir().join(format!("lemon-proj-test-{}", Uuid::new_v4()));
        let wt_root = std::env::temp_dir().join(format!("lemon-wt-test-{}", Uuid::new_v4()));
        tokio::fs::create_dir_all(&dir).await.unwrap();

        git::init(&dir).await.unwrap();
        assert!(dir.join(".git").is_dir());
        assert!(git::current_branch(&dir).is_some());

        let err = git::worktree_add(&dir, "feat/first", &wt_root).await.unwrap_err();
        assert!(
            err.to_string().contains("no commits yet"),
            "unexpected error: {err:#}"
        );

        let _ = tokio::fs::remove_dir_all(&dir).await;
        let _ = tokio::fs::remove_dir_all(&wt_root).await;
    }
}
