use std::{collections::HashMap, io::Read, path::Path};

use serde::{Deserialize, Serialize};
use tokio::process::Command;

use super::{WorkspaceError, files};

const MAX_TEXT_BYTES: u64 = 1024 * 1024;
const MAX_DIFF_BYTES: usize = 2 * 1024 * 1024;
const MAX_UNTRACKED: usize = 2000;
const SNIFF_BYTES: usize = 8192;
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

#[derive(Deserialize, Clone, Copy, Default, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Base {
    #[default]
    Head,
    Fork,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Change {
    path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    old_path: Option<String>,
    status: &'static str,
    additions: u64,
    deletions: u64,
    binary: bool,
}

#[derive(Serialize)]
pub struct FileDiff {
    path: String,
    diff: Option<String>,
    binary: bool,
    too_large: bool,
}

fn bad(m: impl Into<String>) -> WorkspaceError {
    WorkspaceError::BadRequest(m.into())
}

async fn git(dir: &Path, args: &[&str]) -> Result<Vec<u8>, WorkspaceError> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["--no-pager", "--literal-pathspecs", "-c", "core.quotepath=off"])
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .map_err(WorkspaceError::internal)?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(WorkspaceError::Conflict(format!("git {}: {}", args.join(" "), err.trim())));
    }
    Ok(out.stdout)
}

fn trimmed(b: Vec<u8>) -> String {
    String::from_utf8_lossy(&b).trim().to_string()
}

async fn resolve(cwd: &Path, base_ref: Option<&str>, base: Base) -> Result<(std::path::PathBuf, String), WorkspaceError> {
    if !cwd.is_dir() {
        return Err(bad(format!("{} no longer exists", cwd.display())));
    }
    let root = match git(cwd, &["rev-parse", "--show-toplevel"]).await {
        Ok(out) => std::path::PathBuf::from(trimmed(out)),
        Err(_) => return Err(bad("not a git repository")),
    };
    let base = match base {
        Base::Head => match git(&root, &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]).await {
            Ok(out) => trimmed(out),
            Err(_) => EMPTY_TREE.to_string(),
        },
        Base::Fork => {
            let base_ref = base_ref.ok_or_else(|| bad("this session has no base branch"))?;
            trimmed(git(&root, &["merge-base", base_ref, "HEAD"]).await?)
        }
    };
    Ok((root, base))
}

fn status_letter(s: &str) -> &'static str {
    match s.as_bytes().first() {
        Some(b'A' | b'C') => "A",
        Some(b'D') => "D",
        Some(b'R') => "R",
        _ => "M",
    }
}

fn parse_name_status(out: &[u8]) -> Vec<(String, Option<String>, &'static str)> {
    let mut tokens = out.split(|b| *b == 0).map(|t| String::from_utf8_lossy(t).into_owned());
    let mut v = Vec::new();
    while let Some(status) = tokens.next() {
        if status.is_empty() {
            continue;
        }
        if matches!(status.as_bytes()[0], b'R' | b'C') {
            let (Some(old), Some(new)) = (tokens.next(), tokens.next()) else { break };
            let letter = status_letter(&status);
            v.push((new, (letter == "R").then_some(old), letter));
        } else {
            let Some(path) = tokens.next() else { break };
            v.push((path, None, status_letter(&status)));
        }
    }
    v
}

fn parse_numstat(out: &[u8]) -> HashMap<String, (u64, u64, bool)> {
    let mut tokens = out.split(|b| *b == 0).map(|t| String::from_utf8_lossy(t).into_owned());
    let mut m = HashMap::new();
    while let Some(t) = tokens.next() {
        let mut parts = t.splitn(3, '\t');
        let (Some(add), Some(del), Some(path)) = (parts.next(), parts.next(), parts.next()) else { continue };
        let path = if path.is_empty() {
            let _old = tokens.next();
            match tokens.next() {
                Some(new) => new,
                None => break,
            }
        } else {
            path.to_string()
        };
        let binary = add == "-" || del == "-";
        m.insert(path, (add.parse().unwrap_or(0), del.parse().unwrap_or(0), binary));
    }
    m
}

fn untracked_stats(path: &Path) -> (u64, bool) {
    let Ok(meta) = std::fs::metadata(path) else { return (0, false) };
    if !meta.is_file() {
        return (0, false);
    }
    let mut buf = Vec::new();
    let limit = if meta.len() > MAX_TEXT_BYTES { SNIFF_BYTES as u64 } else { MAX_TEXT_BYTES };
    if std::fs::File::open(path).and_then(|f| f.take(limit).read_to_end(&mut buf)).is_err() {
        return (0, false);
    }
    if buf[..buf.len().min(SNIFF_BYTES)].contains(&0) {
        return (0, true);
    }
    if meta.len() > MAX_TEXT_BYTES {
        return (0, false);
    }
    let lines = buf.iter().filter(|b| **b == b'\n').count() as u64 + u64::from(!buf.is_empty() && !buf.ends_with(b"\n"));
    (lines, false)
}

async fn untracked(root: &Path) -> Result<Vec<String>, WorkspaceError> {
    let out = git(root, &["ls-files", "--others", "--exclude-standard", "-z"]).await?;
    Ok(out
        .split(|b| *b == 0)
        .filter(|p| !p.is_empty())
        .take(MAX_UNTRACKED)
        .map(|p| String::from_utf8_lossy(p).into_owned())
        .collect())
}

pub async fn list(cwd: &Path, base_ref: Option<&str>, base: Base) -> Result<Vec<Change>, WorkspaceError> {
    let (root, base) = resolve(cwd, base_ref, base).await?;
    let diff_args = |kind: &'static str| ["diff", "--no-ext-diff", "--no-textconv", "-M", kind, "-z", base.as_str()];
    let (name_args, stat_args) = (diff_args("--name-status"), diff_args("--numstat"));
    let (names, stats, new_files) = tokio::join!(git(&root, &name_args), git(&root, &stat_args), untracked(&root));
    let stats = parse_numstat(&stats?);
    let mut out: Vec<Change> = parse_name_status(&names?)
        .into_iter()
        .map(|(path, old_path, status)| {
            let (additions, deletions, binary) = stats.get(&path).copied().unwrap_or_default();
            Change { path, old_path, status, additions, deletions, binary }
        })
        .collect();

    let new_files = new_files?;
    let root2 = root.clone();
    let untracked: Vec<Change> = tokio::task::spawn_blocking(move || {
        new_files
            .into_iter()
            .map(|path| {
                let (additions, binary) = untracked_stats(&root2.join(&path));
                Change { path, old_path: None, status: "?", additions, deletions: 0, binary }
            })
            .collect()
    })
    .await
    .map_err(WorkspaceError::internal)?;
    out.extend(untracked);
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

fn added_file_diff(path: &str, text: &str) -> String {
    let mut d = format!("diff --git a/{path} b/{path}\nnew file\n--- /dev/null\n+++ b/{path}\n");
    if text.is_empty() {
        return d;
    }
    let lines: Vec<&str> = text.strip_suffix('\n').unwrap_or(text).split('\n').collect();
    d.push_str(&format!("@@ -0,0 +1,{} @@\n", lines.len()));
    for l in &lines {
        d.push('+');
        d.push_str(l);
        d.push('\n');
    }
    if !text.ends_with('\n') {
        d.push_str("\\ No newline at end of file\n");
    }
    d
}

pub async fn diff(
    cwd: &Path,
    base_ref: Option<&str>,
    base: Base,
    path: &str,
    old_path: Option<&str>,
) -> Result<FileDiff, WorkspaceError> {
    let path = path.trim().to_string();
    let relative = |p: &str| {
        !p.is_empty() && Path::new(p).components().all(|c| matches!(c, std::path::Component::Normal(_)))
    };
    if !relative(&path) || old_path.is_some_and(|o| !o.is_empty() && !relative(o)) {
        return Err(bad("paths must be relative to the repo root"));
    }
    let (root, base) = resolve(cwd, base_ref, base).await?;

    let is_untracked = !git(&root, &["ls-files", "--others", "--exclude-standard", "-z", "--", &path])
        .await?
        .is_empty();
    if is_untracked {
        let full = files::resolve_in_root(&root, &path)?;
        let p = path.clone();
        return tokio::task::spawn_blocking(move || {
            let size = std::fs::metadata(&full).map_err(WorkspaceError::internal)?.len();
            if size > MAX_TEXT_BYTES {
                return Ok(FileDiff { path: p, diff: None, binary: false, too_large: true });
            }
            let bytes = std::fs::read(&full).map_err(WorkspaceError::internal)?;
            match String::from_utf8(bytes) {
                Ok(text) if !text.as_bytes()[..text.len().min(SNIFF_BYTES)].contains(&0) => {
                    Ok(FileDiff { diff: Some(added_file_diff(&p, &text)), path: p, binary: false, too_large: false })
                }
                _ => Ok(FileDiff { path: p, diff: None, binary: true, too_large: false }),
            }
        })
        .await
        .map_err(WorkspaceError::internal)?;
    }

    let mut args = vec!["diff", "--no-ext-diff", "--no-textconv", "--no-color", "-M", base.as_str(), "--"];
    if let Some(old) = old_path.filter(|o| !o.is_empty() && *o != path) {
        args.push(old);
    }
    args.push(&path);
    let out = git(&root, &args).await?;
    if out.len() > MAX_DIFF_BYTES {
        return Ok(FileDiff { path, diff: None, binary: false, too_large: true });
    }
    let text = String::from_utf8_lossy(&out).into_owned();
    let binary = text.lines().any(|l| l.starts_with("Binary files ") || l == "GIT binary patch");
    Ok(FileDiff { path, diff: (!binary).then_some(text), binary, too_large: false })
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn parses_name_status_with_renames() {
        let out = b"M\0src/a.rs\0R087\0old name.txt\0new name.txt\0D\0gone\0A\0new\0C100\0x\0y\0";
        assert_eq!(
            parse_name_status(out),
            vec![
                ("src/a.rs".to_string(), None, "M"),
                ("new name.txt".to_string(), Some("old name.txt".to_string()), "R"),
                ("gone".to_string(), None, "D"),
                ("new".to_string(), None, "A"),
                ("y".to_string(), None, "A"),
            ]
        );
    }

    #[test]
    fn parses_numstat_with_renames_and_binaries() {
        let out = b"3\t1\tsrc/a.rs\x002\t2\t\0old name.txt\0new name.txt\0-\t-\timg.png\0";
        let m = parse_numstat(out);
        assert_eq!(m["src/a.rs"], (3, 1, false));
        assert_eq!(m["new name.txt"], (2, 2, false));
        assert_eq!(m["img.png"], (0, 0, true));
        assert_eq!(m.len(), 3);
    }

    #[test]
    fn added_file_diff_marks_missing_newline() {
        assert_eq!(
            added_file_diff("a", "x\ny"),
            "diff --git a/a b/a\nnew file\n--- /dev/null\n+++ b/a\n@@ -0,0 +1,2 @@\n+x\n+y\n\\ No newline at end of file\n"
        );
        assert!(added_file_diff("a", "x\n").ends_with("@@ -0,0 +1,1 @@\n+x\n"));
        assert!(!added_file_diff("a", "").contains("@@"));
    }

    #[test]
    fn untracked_line_counts() {
        let dir = std::env::temp_dir().join(format!("lemon-changes-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a"), "1\n2\n3").unwrap();
        std::fs::write(dir.join("b"), b"\x00\x01").unwrap();
        std::fs::write(dir.join("c"), "").unwrap();
        assert_eq!(untracked_stats(&dir.join("a")), (3, false));
        assert_eq!(untracked_stats(&dir.join("b")), (0, true));
        assert_eq!(untracked_stats(&dir.join("c")), (0, false));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
