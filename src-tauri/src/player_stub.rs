//! Android placeholder until the libmpv surface lands: playback refuses
//! cleanly (the UI toasts and stays put) instead of stranding on a spinner.

use crate::models::PlaybackSession;
use crate::settings::Settings;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
use tauri::AppHandle;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: i64,
    pub label: String,
    pub lang: Option<String>,
    pub selected: bool,
    pub external: bool,
    pub forced: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Chapter {
    pub start: f64,
    pub title: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct MediaInfo {
    pub width: i64,
    pub height: i64,
    #[serde(default)]
    pub aspect: Option<f64>,
    #[serde(default)]
    pub fps: Option<f64>,
    #[serde(default)]
    pub bitrate: Option<f64>,
    #[serde(default)]
    pub video_codec: Option<String>,
    #[serde(default)]
    pub hdr: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub playing: bool,
    pub paused: bool,
    pub started: bool,
    pub position: f64,
    pub duration: f64,
    pub buffered: f64,
    #[serde(default)]
    pub buffering: bool,
    pub title: String,
    pub volume: f64,
    pub muted: bool,
    pub speed: f64,
    pub ended: bool,
    #[serde(default)]
    pub cut_short: bool,
    pub error: Option<String>,
    pub audio_tracks: Vec<Track>,
    pub sub_tracks: Vec<Track>,
    pub active_audio: Option<i64>,
    pub active_sub: Option<i64>,
    pub chapters: Vec<Chapter>,
    #[serde(default)]
    pub media: Option<MediaInfo>,
    pub session: Option<PlaybackSession>,
    #[serde(default)]
    pub generation: u64,
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            playing: false,
            paused: false,
            started: false,
            position: 0.0,
            duration: 0.0,
            buffered: 0.0,
            buffering: false,
            title: String::new(),
            volume: 100.0,
            muted: false,
            speed: 1.0,
            ended: false,
            cut_short: false,
            error: None,
            audio_tracks: Vec::new(),
            sub_tracks: Vec::new(),
            active_audio: None,
            active_sub: None,
            chapters: Vec::new(),
            media: None,
            session: None,
            generation: 0,
        }
    }
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PlayRequest {
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub start_at: Option<f64>,
    #[serde(default)]
    pub session: Option<PlaybackSession>,
}

pub fn version() -> Option<String> {
    None
}

const PLAYABLE_EXT: &[&str] = &[
    "mkv", "mp4", "webm", "avi", "mov", "m4v", "ts", "srt", "ass", "ssa", "vtt", "sub",
];

pub fn validate_media_url(url: &str) -> Result<(), String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("No media URL supplied".into());
    }
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Ok(());
    }
    let path = if lower.starts_with("file:") {
        url::Url::parse(url)
            .ok()
            .and_then(|parsed| parsed.to_file_path().ok())
            .ok_or("Only http, https and local media files can be played")?
    } else {
        std::path::PathBuf::from(url)
    };
    validate_local_path(&path)
}

fn validate_local_path(path: &std::path::Path) -> Result<(), String> {
    let text = path.to_string_lossy();
    if text.starts_with(r"\\") || text.starts_with("//") {
        return Err("Network and device paths cannot be played".into());
    }
    if !path.is_absolute() {
        return Err("Only http, https and local media files can be played".into());
    }
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !PLAYABLE_EXT.contains(&ext.as_str()) {
        return Err("Only media files can be played".into());
    }
    if !path.is_file() {
        return Err("That file cannot be read".into());
    }
    Ok(())
}

pub struct Player {
    source: String,
    generation: u64,
}

impl Player {
    pub fn spawn(
        _app: AppHandle,
        _settings: &Settings,
        request: &PlayRequest,
        _host: Option<isize>,
    ) -> Result<Self, String> {
        validate_media_url(&request.url)?;
        Err("Playback isn't available on Android yet".into())
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            generation: self.generation,
            ..Snapshot::default()
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn handle(&self) -> Arc<()> {
        Arc::new(())
    }

    pub fn failed(&self) -> bool {
        true
    }

    pub fn kill(&mut self) {}

    pub fn send_action(
        _handle: &Arc<()>,
        _generation: u64,
        action: &str,
        _value: Option<Value>,
    ) -> Result<(), String> {
        Err(format!("{action} has no player to drive"))
    }
}
