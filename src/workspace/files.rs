use std::{
    io::Read,
    path::{Component, Path, PathBuf},
};

use serde::Serialize;

use super::{WorkspaceError, git};
use crate::config::expand_tilde;

const MAX_TEXT_BYTES: u64 = 1024 * 1024;
const MAX_RAW_BYTES: u64 = 50 * 1024 * 1024;
const MAX_ENTRIES: usize = 5000;
const SNIFF_BYTES: usize = 8192;

pub(crate) fn resolve_in_root(root: &Path, rel: &str) -> Result<PathBuf, WorkspaceError> {
    let rel = Path::new(rel.trim_start_matches('/'));
    if rel.components().any(|c| !matches!(c, Component::Normal(_) | Component::CurDir)) {
        return Err(WorkspaceError::BadRequest("invalid path".into()));
    }
    let root = root
        .canonicalize()
        .map_err(|e| WorkspaceError::NotFound(format!("session dir: {e}")))?;
    let full = root
        .join(rel)
        .canonicalize()
        .map_err(|_| WorkspaceError::NotFound("not found".into()))?;
    if !full.starts_with(&root) {
        return Err(WorkspaceError::Forbidden("path escapes the session directory".into()));
    }
    Ok(full)
}

struct ResolvedFile {
    full: PathBuf,
    display_path: String,
    in_cwd: bool,
}

fn resolve_file(cwd: &Path, home: &Path, req: &str) -> Result<ResolvedFile, WorkspaceError> {
    let req = req.trim();
    if req.is_empty() {
        return Err(WorkspaceError::BadRequest("empty path".into()));
    }
    let cwd_canon = cwd
        .canonicalize()
        .map_err(|e| WorkspaceError::NotFound(format!("session dir: {e}")))?;
    let home_canon = home.canonicalize().ok();

    let candidate = if req.starts_with("~/") || req == "~" {
        expand_tilde(req, home)
    } else if req.starts_with('/') {
        PathBuf::from(req)
    } else {
        cwd_canon.join(req)
    };

    let full = candidate
        .canonicalize()
        .map_err(|_| WorkspaceError::NotFound("not found".into()))?;

    let in_cwd = full.starts_with(&cwd_canon);
    let in_home = home_canon.as_ref().is_some_and(|h| full.starts_with(h));
    if !in_cwd && !in_home {
        return Err(WorkspaceError::Forbidden(
            "path escapes the session directory and $HOME".into(),
        ));
    }

    let display_path = if in_cwd {
        full.strip_prefix(&cwd_canon)
            .unwrap_or(&full)
            .to_string_lossy()
            .into_owned()
    } else {
        full.to_string_lossy().into_owned()
    };

    Ok(ResolvedFile { full, display_path, in_cwd })
}

fn mime_and_kind(path: &Path) -> (&'static str, &'static str) {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    match ext.as_deref() {
        Some("png") => ("image/png", "image"),
        Some("jpg" | "jpeg") => ("image/jpeg", "image"),
        Some("gif") => ("image/gif", "image"),
        Some("webp") => ("image/webp", "image"),
        Some("avif") => ("image/avif", "image"),
        Some("bmp") => ("image/bmp", "image"),
        Some("ico") => ("image/x-icon", "image"),
        Some("svg") => ("image/svg+xml", "image"),
        Some("pdf") => ("application/pdf", "pdf"),
        Some("mp4" | "m4v") => ("video/mp4", "video"),
        Some("webm") => ("video/webm", "video"),
        Some("ogv") => ("video/ogg", "video"),
        Some("mov") => ("video/quicktime", "video"),
        Some("mp3") => ("audio/mpeg", "audio"),
        Some("wav") => ("audio/wav", "audio"),
        Some("ogg" | "oga") => ("audio/ogg", "audio"),
        Some("flac") => ("audio/flac", "audio"),
        Some("m4a") => ("audio/mp4", "audio"),
        Some("aac") => ("audio/aac", "audio"),
        Some("html" | "htm") => ("text/html; charset=utf-8", "text"),
        Some("css") => ("text/css; charset=utf-8", "text"),
        Some("js" | "mjs" | "cjs") => ("text/javascript; charset=utf-8", "text"),
        Some("json" | "jsonl") => ("application/json; charset=utf-8", "text"),
        Some("xml") => ("application/xml; charset=utf-8", "text"),
        Some("md" | "markdown" | "txt" | "log" | "csv") => ("text/plain; charset=utf-8", "text"),
        Some("zip") => ("application/zip", "binary"),
        Some("gz" | "tgz") => ("application/gzip", "binary"),
        Some("tar") => ("application/x-tar", "binary"),
        Some("wasm") => ("application/wasm", "binary"),
        Some("sqlite" | "db" | "db-wal" | "db-shm") => ("application/octet-stream", "binary"),
        _ => ("application/octet-stream", "unknown"),
    }
}

fn sanitize_filename(path: &Path) -> String {
    let raw = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    raw.chars()
        .map(|c| match c {
            '"' | '\\' | '\r' | '\n' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect()
}

#[derive(Serialize)]
pub struct Entry {
    name: String,
    path: String,
    dir: bool,
    symlink: bool,
    size: u64,
    ignored: bool,
}

#[derive(Serialize)]
pub struct Tree {
    path: String,
    entries: Vec<Entry>,
    truncated: bool,
}

pub async fn tree(cwd: &Path, rel_path: &str) -> Result<Tree, WorkspaceError> {
    let dir = resolve_in_root(cwd, rel_path)?;
    if !dir.is_dir() {
        return Err(WorkspaceError::BadRequest("not a directory".into()));
    }
    let prefix = rel_path.trim_matches('/').to_string();

    let (mut entries, truncated) = tokio::task::spawn_blocking({
        let dir = dir.clone();
        let prefix = prefix.clone();
        move || -> std::io::Result<(Vec<Entry>, bool)> {
            let mut out = Vec::new();
            let mut truncated = false;
            for e in std::fs::read_dir(&dir)?.flatten() {
                if out.len() >= MAX_ENTRIES {
                    truncated = true;
                    break;
                }
                let name = e.file_name().to_string_lossy().into_owned();
                let symlink = e.file_type().map(|t| t.is_symlink()).unwrap_or(false);
                let meta = std::fs::metadata(e.path()).ok();
                let dir = meta.as_ref().is_some_and(|m| m.is_dir());
                out.push(Entry {
                    path: if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") },
                    size: meta.as_ref().map(|m| m.len()).unwrap_or(0),
                    ignored: name == ".git",
                    name,
                    dir,
                    symlink,
                });
            }
            Ok((out, truncated))
        }
    })
    .await
    .map_err(WorkspaceError::internal)?
    .map_err(WorkspaceError::internal)?;

    if prefix.split('/').any(|p| p == ".git") {
        entries.iter_mut().for_each(|e| e.ignored = true);
    } else {
        let names: Vec<String> = entries.iter().map(|e| e.name.clone()).collect();
        let ignored = git::ignored_entries(&dir, &names).await;
        for e in &mut entries {
            e.ignored |= ignored.contains(&e.name);
        }
    }

    entries.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(Tree { path: prefix, entries, truncated })
}

#[derive(Serialize)]
pub struct FileContent {
    path: String,
    in_cwd: bool,
    size: u64,
    mime: String,
    kind: &'static str,
    text: Option<String>,
    too_large: bool,
}

fn read_utf8_text(path: &Path, size: u64) -> Result<(Option<String>, bool, bool), WorkspaceError> {
    if size > MAX_TEXT_BYTES {
        let mut head = Vec::with_capacity(SNIFF_BYTES);
        std::fs::File::open(path)
            .and_then(|f| f.take(SNIFF_BYTES as u64).read_to_end(&mut head))
            .map_err(WorkspaceError::internal)?;
        let is_binary = head.contains(&0);
        return Ok((None, !is_binary, is_binary));
    }
    let mut buf = Vec::with_capacity(size as usize);
    std::fs::File::open(path)
        .and_then(|f| f.take(MAX_TEXT_BYTES).read_to_end(&mut buf))
        .map_err(WorkspaceError::internal)?;
    if buf.contains(&0) {
        return Ok((None, false, true));
    }
    match String::from_utf8(buf) {
        Ok(text) => Ok((Some(text), false, false)),
        Err(_) => Ok((None, false, true)),
    }
}

pub async fn file(cwd: &Path, home: &Path, req_path: &str) -> Result<FileContent, WorkspaceError> {
    let resolved = resolve_file(cwd, home, req_path)?;
    tokio::task::spawn_blocking(move || {
        let meta = std::fs::metadata(&resolved.full).map_err(WorkspaceError::internal)?;
        if !meta.is_file() {
            return Err(WorkspaceError::BadRequest("not a regular file".into()));
        }
        let size = meta.len();
        let (guessed_mime, guessed_kind) = mime_and_kind(&resolved.full);

        let (kind, mime, text, too_large) = match guessed_kind {
            "image" if guessed_mime == "image/svg+xml" => {
                let (text, too_large, _) = read_utf8_text(&resolved.full, size)?;
                ("image", guessed_mime.to_string(), text, too_large)
            }
            "image" | "pdf" | "video" | "audio" | "binary" => {
                (guessed_kind, guessed_mime.to_string(), None, false)
            }
            "text" | "unknown" => {
                let (text, too_large, is_binary) = read_utf8_text(&resolved.full, size)?;
                if is_binary {
                    ("binary", "application/octet-stream".to_string(), None, false)
                } else {
                    let mime = if guessed_kind == "unknown" {
                        "text/plain; charset=utf-8"
                    } else {
                        guessed_mime
                    };
                    ("text", mime.to_string(), text, too_large)
                }
            }
            _ => ("binary", guessed_mime.to_string(), None, false),
        };

        Ok(FileContent {
            path: resolved.display_path,
            in_cwd: resolved.in_cwd,
            size,
            mime,
            kind,
            text,
            too_large,
        })
    })
    .await
    .map_err(WorkspaceError::internal)?
}

pub struct RawFile {
    pub bytes: Vec<u8>,
    pub mime: &'static str,
    pub filename: String,
}

pub async fn raw(cwd: &Path, home: &Path, req_path: &str) -> Result<RawFile, WorkspaceError> {
    let resolved = resolve_file(cwd, home, req_path)?;
    let meta = tokio::fs::metadata(&resolved.full)
        .await
        .map_err(WorkspaceError::internal)?;
    if !meta.is_file() {
        return Err(WorkspaceError::BadRequest("not a regular file".into()));
    }
    if meta.len() > MAX_RAW_BYTES {
        return Err(WorkspaceError::TooLarge(format!(
            "file is {} bytes; the raw limit is {MAX_RAW_BYTES}",
            meta.len()
        )));
    }

    let bytes = tokio::fs::read(&resolved.full)
        .await
        .map_err(WorkspaceError::internal)?;
    let (guessed_mime, guessed_kind) = mime_and_kind(&resolved.full);
    let mime = if guessed_kind == "unknown" {
        let head = &bytes[..bytes.len().min(SNIFF_BYTES)];
        let utf8_ok = match std::str::from_utf8(head) {
            Ok(_) => true,
            Err(e) => e.error_len().is_none(),
        };
        if !head.contains(&0) && utf8_ok {
            "text/plain; charset=utf-8"
        } else {
            "application/octet-stream"
        }
    } else {
        guessed_mime
    };

    let filename = sanitize_filename(&resolved.full);
    Ok(RawFile { bytes, mime, filename })
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn resolve_file_allows_cwd_and_home_and_blocks_outside() {
        let base = std::env::temp_dir().join(format!("lemon-files-test-{}", Uuid::new_v4()));
        let home = base.join("home");
        let cwd = home.join("repo");
        let outside = base.join("outside");
        std::fs::create_dir_all(&cwd).unwrap();
        std::fs::create_dir_all(&outside).unwrap();

        let in_repo = cwd.join("a.rs");
        let in_home = home.join("pic.jpg");
        let in_outside = outside.join("secret.txt");
        std::fs::write(&in_repo, "fn main() {}").unwrap();
        std::fs::write(&in_home, b"img").unwrap();
        std::fs::write(&in_outside, "nope").unwrap();

        let r1 = resolve_file(&cwd, &home, "a.rs").unwrap();
        assert!(r1.in_cwd);
        assert_eq!(r1.display_path, "a.rs");

        let r2 = resolve_file(&cwd, &home, "~/pic.jpg").unwrap();
        assert!(!r2.in_cwd);
        assert_eq!(r2.full, in_home.canonicalize().unwrap());

        let r3 = resolve_file(&cwd, &home, in_home.to_str().unwrap()).unwrap();
        assert!(!r3.in_cwd);

        let err = resolve_file(&cwd, &home, in_outside.to_str().unwrap()).err().unwrap();
        assert!(matches!(err, WorkspaceError::Forbidden(_)));

        let _ = std::fs::remove_dir_all(&base);
    }
}
