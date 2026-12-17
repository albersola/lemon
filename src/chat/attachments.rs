//! Images pasted into the chat composer.
//!
//! The browser sends images inline (base64) with the prompt. They are decoded
//! and validated here, written under `<attachments root>/<session id>/`, and
//! referenced from the stored `UserMessage` event by file name only, so the
//! chat log stays small and the UI can fetch them back over HTTP.

use std::path::{Path, PathBuf};

use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Max decoded size of a single image. Claude rejects images above ~5 MB, so
/// the frontend downsizes before sending; this is a backstop.
pub const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_IMAGES_PER_PROMPT: usize = 10;

/// Image as it arrives from the browser.
#[derive(Clone, Debug, Deserialize)]
pub struct ImageInput {
    pub media_type: String,
    /// Base64 payload, optionally as a `data:` URL.
    pub data: String,
}

/// Decoded image waiting to be written to disk.
#[derive(Clone, Debug)]
pub struct PendingImage {
    pub media_type: String,
    pub bytes: Vec<u8>,
}

/// Reference stored in the chat log. `id` is the file name inside the
/// session's attachments directory (e.g. `<uuid>.png`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageRef {
    pub id: String,
    pub media_type: String,
}

/// Image handed to an agent driver for a turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnImage {
    pub path: PathBuf,
    pub media_type: String,
}

pub fn ext_for(media_type: &str) -> Option<&'static str> {
    match media_type {
        "image/png" => Some("png"),
        "image/jpeg" | "image/jpg" => Some("jpg"),
        "image/gif" => Some("gif"),
        "image/webp" => Some("webp"),
        _ => None,
    }
}

pub fn media_type_for_ext(ext: &str) -> Option<&'static str> {
    match ext {
        "png" => Some("image/png"),
        "jpg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

fn normalize_media_type(mt: &str) -> String {
    let mt = mt.trim().to_ascii_lowercase();
    if mt == "image/jpg" { "image/jpeg".into() } else { mt }
}

pub fn decode_images(inputs: Vec<ImageInput>) -> Result<Vec<PendingImage>, String> {
    if inputs.len() > MAX_IMAGES_PER_PROMPT {
        return Err(format!("too many images (max {MAX_IMAGES_PER_PROMPT} per message)"));
    }
    inputs
        .into_iter()
        .map(|img| {
            let media_type = normalize_media_type(&img.media_type);
            if ext_for(&media_type).is_none() {
                return Err(format!("unsupported image type: {}", img.media_type));
            }
            let raw = img.data.trim();
            let b64 = match raw.strip_prefix("data:") {
                Some(rest) => rest.split_once(',').map(|(_, d)| d).unwrap_or(""),
                None => raw,
            };
            let bytes = STANDARD.decode(b64).map_err(|e| format!("invalid image data: {e}"))?;
            if bytes.is_empty() {
                return Err("image is empty".into());
            }
            if bytes.len() > MAX_IMAGE_BYTES {
                return Err(format!(
                    "image too large ({} MB, max {} MB)",
                    bytes.len() / (1024 * 1024),
                    MAX_IMAGE_BYTES / (1024 * 1024)
                ));
            }
            Ok(PendingImage { media_type, bytes })
        })
        .collect()
}

pub fn session_dir(root: &Path, session_id: Uuid) -> PathBuf {
    root.join(session_id.to_string())
}

/// Writes images to `dir`, returning the log reference and on-disk path for each.
pub async fn save_images(dir: &Path, images: Vec<PendingImage>) -> std::io::Result<Vec<(ImageRef, TurnImage)>> {
    if images.is_empty() {
        return Ok(Vec::new());
    }
    tokio::fs::create_dir_all(dir).await?;
    let mut out = Vec::with_capacity(images.len());
    for img in images {
        let ext = ext_for(&img.media_type).unwrap_or("png");
        let id = format!("{}.{ext}", Uuid::new_v4());
        let path = dir.join(&id);
        tokio::fs::write(&path, &img.bytes).await?;
        out.push((
            ImageRef { id, media_type: img.media_type.clone() },
            TurnImage { path, media_type: img.media_type },
        ));
    }
    Ok(out)
}

/// Validates a file name requested over HTTP: `<uuid>.<known ext>` only.
pub fn parse_image_id(id: &str) -> Option<&'static str> {
    let (stem, ext) = id.rsplit_once('.')?;
    Uuid::parse_str(stem).ok()?;
    if stem.len() != 36 {
        return None;
    }
    media_type_for_ext(ext)
}

pub fn read_base64(path: &Path) -> Option<String> {
    std::fs::read(path).ok().map(|b| STANDARD.encode(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_and_validates() {
        let ok = decode_images(vec![ImageInput {
            media_type: "image/JPG".into(),
            data: format!("data:image/jpeg;base64,{}", STANDARD.encode(b"abc")),
        }])
        .unwrap();
        assert_eq!(ok[0].media_type, "image/jpeg");
        assert_eq!(ok[0].bytes, b"abc");

        assert!(decode_images(vec![ImageInput { media_type: "image/svg+xml".into(), data: "AA==".into() }]).is_err());
        assert!(decode_images(vec![ImageInput { media_type: "image/png".into(), data: "!!".into() }]).is_err());
    }

    #[test]
    fn image_ids_are_strict() {
        let id = format!("{}.png", Uuid::new_v4());
        assert_eq!(parse_image_id(&id), Some("image/png"));
        assert_eq!(parse_image_id("../etc/passwd"), None);
        assert_eq!(parse_image_id(&format!("{}.svg", Uuid::new_v4())), None);
        assert_eq!(parse_image_id(&format!("{}.png", Uuid::new_v4().simple())), None);
    }

    #[tokio::test]
    async fn saves_into_session_dir() {
        let root = std::env::temp_dir().join(format!("lemon-attach-test-{}", Uuid::new_v4()));
        let dir = session_dir(&root, Uuid::new_v4());
        let saved = save_images(&dir, vec![PendingImage { media_type: "image/png".into(), bytes: vec![1, 2, 3] }])
            .await
            .unwrap();
        assert_eq!(saved.len(), 1);
        assert!(saved[0].1.path.starts_with(&dir));
        assert_eq!(std::fs::read(&saved[0].1.path).unwrap(), vec![1, 2, 3]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
