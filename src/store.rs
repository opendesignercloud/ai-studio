//! Settings and the generated-file history, both plain files on disk.

use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf, time::SystemTime};

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Settings {
    pub gemini_key: String,
    pub local_host: String,
    pub local_key: String,
    pub use_local: bool,
    pub gemini_model: usize,
    pub local_model: String,
    pub aspect: String,
    pub video_aspect: String,
    pub video_resolution: String,
    pub video_seconds: u32,
    pub audio_model: usize,
    pub audio_voice: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            gemini_key: String::new(),
            local_host: "http://localhost:11434".into(),
            local_key: String::new(),
            use_local: false,
            gemini_model: 0,
            local_model: String::new(),
            aspect: "1:1".into(),
            video_aspect: "16:9".into(),
            video_resolution: "720p".into(),
            video_seconds: 5,
            audio_model: 0,
            audio_voice: "Kore".into(),
        }
    }
}

fn settings_path() -> PathBuf {
    dirs::config_dir().unwrap_or_default().join("AI Studio/settings.json")
}

impl Settings {
    pub fn load() -> Self {
        fs::read_to_string(settings_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = settings_path();
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(&path, serde_json::to_string_pretty(self)?)?;
        // The file holds API keys: owner only.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        }
        Ok(())
    }
}

/// Saved next to each picture as `<name>.json`.
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
pub struct Info {
    pub prompt: String,
    pub model: String,
    pub aspect: String,
    /// Lyrics or other text that came back with the file.
    pub notes: String,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Media {
    Image,
    Video,
    Audio,
}

impl Media {
    pub fn of_ext(ext: &str) -> Media {
        match ext {
            "mp4" => Media::Video,
            "wav" | "mp3" | "ogg" => Media::Audio,
            _ => Media::Image,
        }
    }

    pub fn of(path: &std::path::Path) -> Media {
        Media::of_ext(path.extension().and_then(|e| e.to_str()).unwrap_or_default())
    }

    pub fn dir(self) -> PathBuf {
        match self {
            Media::Image => dirs::picture_dir(),
            Media::Video => dirs::video_dir(),
            Media::Audio => dirs::audio_dir(),
        }
        .unwrap_or_default()
        .join("AI Studio")
    }
}

pub fn output_dir() -> PathBuf {
    dirs::picture_dir().unwrap_or_default().join("AI Studio")
}

pub fn video_dir() -> PathBuf {
    dirs::video_dir().unwrap_or_default().join("AI Studio")
}

pub fn audio_dir() -> PathBuf {
    Media::Audio.dir()
}

fn dir_for(ext: &str) -> PathBuf {
    Media::of_ext(ext).dir()
}

pub fn save_picture(ext: &str, bytes: &[u8], info: &Info) -> std::io::Result<PathBuf> {
    let dir = dir_for(ext);
    fs::create_dir_all(&dir)?;
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let path = dir.join(format!("{stamp}.{ext}"));
    fs::write(&path, bytes)?;
    fs::write(path.with_extension("json"), serde_json::to_string_pretty(info)?)?;
    Ok(path)
}

pub fn info(path: &std::path::Path) -> Info {
    fs::read_to_string(path.with_extension("json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// A still frame for a video, made by macOS Quick Look. Stored beside the videos.
pub fn thumb_path(video: &std::path::Path) -> PathBuf {
    let name = video.file_name().unwrap_or_default().to_string_lossy().into_owned();
    video.parent().unwrap_or(std::path::Path::new(".")).join(".thumbs").join(format!("{name}.png"))
}

pub fn make_thumb(video: &std::path::Path) {
    let thumb = thumb_path(video);
    let Some(dir) = thumb.parent() else { return };
    if fs::create_dir_all(dir).is_err() {
        return;
    }
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("qlmanage")
        .args(["-t", "-s", "1024", "-o"])
        .arg(dir)
        .arg(video)
        .output();
}

/// What to draw for a file: the file itself, or a video's still frame if it has one.
pub fn preview(path: &std::path::Path) -> Option<PathBuf> {
    match Media::of(path) {
        Media::Image => Some(path.to_path_buf()),
        Media::Video => Some(thumb_path(path)).filter(|t| t.exists()),
        Media::Audio => None,
    }
}

pub fn remove(path: &std::path::Path) {
    let _ = fs::remove_file(path.with_extension("json"));
    let _ = fs::remove_file(thumb_path(path));
}

/// Newest first. File names are timestamps, so name order is age order.
pub fn history(media: Media) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(media.dir())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            Media::of(p) == media
                && matches!(p.extension().and_then(|e| e.to_str()), Some("svg" | "png" | "jpg" | "webp" | "mp4" | "wav" | "mp3" | "ogg"))
        })
        .collect();
    files.sort_by(|a, b| b.file_name().cmp(&a.file_name()));
    files
}
