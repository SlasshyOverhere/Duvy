//! Native playback through libmpv, in this process.
//!
//! Video is decoded by mpv (hardware accelerated, with its own render surface)
//! and painted into the app window itself; the web layer above it stays
//! transparent, so playback never leaves the window and the WebView stays
//! completely out of the decode path.

use crate::AppState;
use crate::db;
use crate::models::PlaybackSession;
use crate::settings::Settings;
use libmpv2::events::{Event, PropertyData};
use libmpv2::{Format, Mpv};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: i64,
    pub label: String,
    pub lang: Option<String>,
    pub selected: bool,
    pub external: bool,
    /// Signs and songs only, not the dialogue.
    pub forced: bool,
    /// Source path for external tracks, when mpv reports one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_filename: Option<String>,
    /// Channels and codec, e.g. "5.1 · Dolby Digital".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Chapter {
    pub start: f64,
    pub title: Option<String>,
}

/// What the stream itself is, as opposed to how the player is behaving.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct MediaInfo {
    pub width: i64,
    pub height: i64,
    /// Display aspect ratio, anamorphic pixels already accounted for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aspect: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fps: Option<f64>,
    /// Bits per second.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bitrate: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_codec: Option<String>,
    /// HDR10 or HLG; absent for SDR.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hdr: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub playing: bool,
    pub paused: bool,
    /// True once mpv reported a position, so the picture exists.
    pub started: bool,
    pub position: f64,
    pub duration: f64,
    /// Seconds of media buffered ahead of the playhead.
    pub buffered: f64,
    /// mpv ran the cache dry and is waiting for the network again.
    #[serde(default)]
    pub buffering: bool,
    pub title: String,
    pub volume: f64,
    pub muted: bool,
    pub speed: f64,
    pub ended: bool,
    /// True when an eof landed well before the duration: a dropped stream.
    #[serde(default)]
    pub cut_short: bool,
    /// Set when mpv cannot open or continue the source.
    pub error: Option<String>,
    pub audio_tracks: Vec<Track>,
    pub sub_tracks: Vec<Track>,
    pub active_audio: Option<i64>,
    pub active_sub: Option<i64>,
    pub chapters: Vec<Chapter>,
    /// Resolution, shape and codec of the video stream, once it is initialised.
    #[serde(default)]
    pub media: Option<MediaInfo>,
    pub session: Option<PlaybackSession>,
    /// Which player produced this snapshot, so a dead player's late events can
    /// be ignored by the UI.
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
    /// Per-source playback headers from a local scraper (Referer, cookie...).
    #[serde(default)]
    pub headers: Option<std::collections::BTreeMap<String, String>>,
}

/// Everything one open needs that the long-lived loops must see fresh:
/// the snapshot, the session it saves under, the reopen budget, the URL and
/// the viewer's track choices. Replaced wholesale on every open.
struct PlayState {
    generation: u64,
    url: String,
    snapshot: Arc<Mutex<Snapshot>>,
    session: Arc<Mutex<Option<PlaybackSession>>>,
    recovery: Arc<Mutex<Recovery>>,
    chosen: Arc<Mutex<ChosenTracks>>,
    final_saved: Arc<AtomicBool>,
}

/// The mpv core plus its event and ticker loops, created once and reused
/// across plays: source/episode switches become `loadfile` on a warm core
/// instead of a cold spawn with a fresh shader compile every time.
pub struct Core {
    mpv: Arc<Mpv>,
    state: Arc<Mutex<Option<Arc<PlayState>>>>,
    app: AppHandle,
}

/// One open's handle into the core. Cheap: clones share the same core and
/// the same current play state until the next open replaces it.
pub struct Player {
    core: Arc<Core>,
    play: Arc<PlayState>,
    /// The final save must run once, whichever of kill and drop comes first.
    final_saved: Arc<AtomicBool>,
    app: AppHandle,
}

/// One id per player, so stale events can never be mistaken for the new one.
static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

/// Track choices the viewer made this playback: audio id, subtitle id
/// (-1 = off, None = never chosen) and any added external subtitle.
#[derive(Default, Clone)]
pub(crate) struct ChosenTracks {
    audio: Option<i64>,
    sub: Option<i64>,
    external_sub: Option<(String, String)>,
}

fn number_value(value: Option<&Value>, what: &str) -> Result<f64, String> {
    value
        .and_then(Value::as_f64)
        .filter(|number| number.is_finite())
        .ok_or_else(|| format!("{what} must be a number"))
}

fn bool_value(value: Option<&Value>, what: &str) -> Result<bool, String> {
    value
        .and_then(Value::as_bool)
        .ok_or_else(|| format!("{what} must be true or false"))
}

/// mpv colours are `#RRGGBB` or `#AARRGGBB`.
fn color_value<'a>(value: Option<&'a Value>, what: &str) -> Result<&'a str, String> {
    let text = value
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    let digits = text.strip_prefix('#').unwrap_or_default();
    if matches!(digits.len(), 6 | 8) && digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return Ok(text);
    }
    Err(format!("{what} must be a #RRGGBB or #AARRGGBB colour"))
}

fn parse_tracks(value: &Value) -> (Vec<Track>, Vec<Track>, Option<i64>, Option<i64>) {
    let mut audio = Vec::new();
    let mut subs = Vec::new();
    let mut active_audio = None;
    let mut active_sub = None;
    if let Some(list) = value.as_array() {
        for track in list {
            let kind = track.get("type").and_then(|v| v.as_str()).unwrap_or("");
            if kind != "audio" && kind != "sub" {
                continue;
            }
            let id = track.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
            let lang = track
                .get("lang")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("und"))
                .map(|s| s.to_string());
            let title = track
                .get("title")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string());
            let selected = track
                .get("selected")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let external = track
                .get("external")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let forced = track
                .get("forced")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let label = track_label(
                kind,
                if kind == "audio" {
                    audio.len()
                } else {
                    subs.len()
                },
                title.as_deref(),
                lang.as_deref(),
            );
            let details = track_details(
                kind,
                &label,
                track.get("codec").and_then(|v| v.as_str()),
                track.get("demux-channels").and_then(|v| v.as_str()),
                track
                    .get("demux-channel-count")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0),
            );
            let external_filename = track
                .get("external-filename")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string());
            let entry = Track {
                id,
                label,
                lang,
                selected,
                external,
                forced,
                external_filename,
                details,
            };
            if kind == "audio" {
                if selected {
                    active_audio = Some(id);
                }
                audio.push(entry);
            } else {
                if selected {
                    active_sub = Some(id);
                }
                subs.push(entry);
            }
        }
    }
    (audio, subs, active_audio, active_sub)
}

/// The track list and the selected ids, read from mpv outside any lock.
fn read_track_state(mpv: &Mpv) -> (Vec<Track>, Vec<Track>, Option<i64>, Option<i64>) {
    parse_tracks(&read_tracks(mpv))
}

/// External tracks that no longer belong to the live subtitle choice.
fn stale_external_subs(tracks: &[Track], keep: Option<i64>) -> Vec<i64> {
    tracks
        .iter()
        .filter(|track| track.external && Some(track.id) != keep)
        .map(|track| track.id)
        .collect()
}

fn remove_sub_tracks(mpv: &Mpv, ids: &[i64]) {
    for id in ids {
        let id = id.to_string();
        // The track can vanish between reading the list and removing it.
        let _ = mpv.command("sub-remove", &[id.as_str()]);
    }
}

/// The embedded subtitle to turn on at load: the first preferred language
/// that has a real (non-forced, non-external) track, SDH last among equals.
// "eng", "en-GB" and "en" all mean the same track, but truncation to two
// letters would conflate "est" (Estonian) with "es" (Spanish). Compare
// full primary subtags and their canonical names instead.
fn preferred_sub(subs: &[Track], slang: &str) -> Option<i64> {
    let primary = |code: &str| -> String {
        code.split(['-', '_'])
            .next()
            .unwrap_or(code)
            .trim()
            .to_lowercase()
    };
    let wanted: Vec<String> = slang
        .split(',')
        .map(primary)
        .filter(|code| !code.is_empty())
        .collect();
    let matches_lang = |track: &Track, code: &str| -> bool {
        let lang = track.lang.as_deref().map(primary).unwrap_or_default();
        if lang == code {
            return true;
        }
        let name = language_name(code).map(str::to_lowercase);
        track.label.to_lowercase().contains(name.as_deref().unwrap_or("\0"))
            || language_name(&lang).map(str::to_lowercase) == name
    };
    let is_sdh = |track: &Track| {
        let label = track.label.to_lowercase();
        label.contains("sdh") || label.contains("cc") || label.contains("closed caption")
    };
    for code in &wanted {
        let mut plain = None;
        let mut sdh = None;
        for track in subs {
            if track.external || track.forced || !matches_lang(track, code) {
                continue;
            }
            if is_sdh(track) {
                sdh.get_or_insert(track.id);
            } else {
                plain.get_or_insert(track.id);
            }
        }
        if let Some(id) = plain.or(sdh) {
            return Some(id);
        }
    }
    None
}

/// A forced track in the audio's own language, for when the viewer wants
/// subtitles in a different language than the audio: signs-only beats none.
fn forced_sub_for_audio(subs: &[Track], audio_lang: Option<&str>) -> Option<i64> {
    let audio = audio_lang?.split(['-', '_']).next()?.trim().to_lowercase();
    if audio.is_empty() {
        return None;
    }
    subs.iter()
        .find(|track| {
            track.forced
                && !track.external
                && track
                    .lang
                    .as_deref()
                    .is_some_and(|lang| lang.split(['-', '_']).next().unwrap_or("").eq_ignore_ascii_case(&audio))
        })
        .map(|track| track.id)
}

/// Describe the video stream. Read on load and on a reconfig, never per tick.
fn read_media(mpv: &Mpv) -> Option<MediaInfo> {
    let int = |name: &str| mpv.get_property::<i64>(name).ok().unwrap_or(0);
    let num = |name: &str| mpv.get_property::<f64>(name).ok().filter(|v| *v > 0.0);
    let text = |name: &str| {
        mpv.get_property::<String>(name)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };
    let (width, height) = (int("video-params/w"), int("video-params/h"));
    // Audio-only, or the video has not been initialised yet.
    if width <= 0 || height <= 0 {
        return None;
    }
    let gamma = text("video-params/gamma").unwrap_or_default();
    let hdr = match gamma.as_str() {
        "pq" => Some("HDR10".to_string()),
        "hlg" => Some("HLG".to_string()),
        _ if text("video-params/primaries").as_deref() == Some("bt.2020") => {
            Some("HDR".to_string())
        }
        _ => None,
    };
    // A network stream often has no video bitrate; size over runtime is a fair
    // overall figure, and a zero is better than a wrong one.
    let bitrate = num("video-bitrate").or_else(|| {
        let size = num("file-size")?;
        let runtime = num("duration").filter(|d| *d > 1.0)?;
        Some(size * 8.0 / runtime)
    });
    Some(MediaInfo {
        width,
        height,
        aspect: num("video-params/aspect"),
        fps: num("container-fps"),
        bitrate,
        video_codec: text("video-codec"),
        hdr,
    })
}

/// mpv reports tracks as `eng`, `en`, `English` or `und`; all become a name.
fn language_name(code: &str) -> Option<&'static str> {
    let raw = code.trim().to_lowercase();
    let primary = raw.split(['-', '_', '.', '/']).next().unwrap_or("");
    Some(match primary {
        "en" | "eng" | "english" => "English",
        "hi" | "hin" | "hindi" => "Hindi",
        "ta" | "tam" | "tamil" => "Tamil",
        "te" | "tel" | "telugu" => "Telugu",
        "ml" | "mal" | "malayalam" => "Malayalam",
        "kn" | "kan" | "kannada" => "Kannada",
        "bn" | "ben" | "bengali" => "Bengali",
        "mr" | "mar" | "marathi" => "Marathi",
        "pa" | "pan" | "pun" | "punjabi" => "Punjabi",
        "ur" | "urd" | "urdu" => "Urdu",
        "ar" | "ara" | "arabic" => "Arabic",
        "fa" | "fas" | "per" | "persian" => "Persian",
        "es" | "spa" | "spanish" => "Spanish",
        "fr" | "fra" | "fre" | "french" => "French",
        "de" | "deu" | "ger" | "german" => "German",
        "it" | "ita" | "italian" => "Italian",
        "pt" | "por" | "portuguese" => "Portuguese",
        "ru" | "rus" | "russian" => "Russian",
        "ja" | "jpn" | "japanese" => "Japanese",
        "ko" | "kor" | "korean" => "Korean",
        "zh" | "zho" | "chi" | "chinese" => "Chinese",
        "tr" | "tur" | "turkish" => "Turkish",
        "pl" | "pol" | "polish" => "Polish",
        "nl" | "nld" | "dut" | "dutch" => "Dutch",
        "sv" | "swe" | "swedish" => "Swedish",
        "no" | "nor" | "norwegian" => "Norwegian",
        "da" | "dan" | "danish" => "Danish",
        "fi" | "fin" | "finnish" => "Finnish",
        "cs" | "ces" | "cze" | "czech" => "Czech",
        "sk" | "slk" | "slo" | "slovak" => "Slovak",
        "hu" | "hun" | "hungarian" => "Hungarian",
        "uk" | "ukr" | "ukrainian" => "Ukrainian",
        "he" | "heb" | "hebrew" => "Hebrew",
        "el" | "ell" | "gre" | "greek" => "Greek",
        "ro" | "ron" | "rum" | "romanian" => "Romanian",
        "th" | "tha" | "thai" => "Thai",
        "vi" | "vie" | "vietnamese" => "Vietnamese",
        "id" | "ind" | "indonesian" => "Indonesian",
        "ms" | "msa" | "may" | "malay" => "Malay",
        "fil" | "tgl" | "filipino" => "Filipino",
        "is" | "isl" | "ice" | "icelandic" => "Icelandic",
        "hr" | "hrv" | "croatian" => "Croatian",
        "sr" | "srp" | "serbian" => "Serbian",
        "bg" | "bul" | "bulgarian" => "Bulgarian",
        "sl" | "slv" | "slovenian" => "Slovenian",
        "et" | "est" | "estonian" => "Estonian",
        "lv" | "lav" | "latvian" => "Latvian",
        "lt" | "lit" | "lithuanian" => "Lithuanian",
        "ca" | "cat" | "catalan" => "Catalan",
        "eu" | "eus" | "baq" | "basque" => "Basque",
        "gl" | "glg" | "galician" => "Galician",
        "af" | "afr" | "afrikaans" => "Afrikaans",
        "sw" | "swa" | "swahili" => "Swahili",
        "zu" | "zul" | "zulu" => "Zulu",
        "am" | "amh" | "amharic" => "Amharic",
        "ne" | "nep" | "nepali" => "Nepali",
        "si" | "sin" | "sinhala" => "Sinhala",
        "km" | "khm" | "khmer" => "Khmer",
        "lo" | "lao" => "Lao",
        "my" | "mya" | "bur" | "burmese" => "Burmese",
        "ka" | "kat" | "geo" | "georgian" => "Georgian",
        "hy" | "hye" | "arm" | "armenian" => "Armenian",
        "az" | "aze" | "azerbaijani" => "Azerbaijani",
        "kk" | "kaz" | "kazakh" => "Kazakh",
        "uz" | "uzb" | "uzbek" => "Uzbek",
        _ => return None,
    })
}

/// Falls back to the raw code so an unmapped language is never hidden.
fn language_display(code: &str) -> String {
    if let Some(name) = language_name(code) {
        return name.to_string();
    }
    let raw = code.trim();
    if raw.len() <= 3 {
        raw.to_uppercase()
    } else {
        raw.to_string()
    }
}

fn codec_name(codec: &str) -> Option<String> {
    let raw = codec.trim();
    if raw.is_empty() {
        return None;
    }
    let lower = raw.to_lowercase();
    let name = if lower.contains("eac3") || lower.contains("e-ac-3") || lower.contains("e ac-3") {
        if lower.contains("joc") || lower.contains("atmos") {
            "Dolby Atmos"
        } else {
            "Dolby Digital Plus"
        }
    } else if lower.contains("truehd") || lower.contains("true hd") {
        "Dolby TrueHD"
    } else if lower.contains("ac3") || lower.contains("ac-3") {
        "Dolby Digital"
    } else if lower.contains("dts-hd") || lower.contains("dtshd") || lower.contains("dts hd") {
        "DTS-HD"
    } else if lower.contains("dts") || lower == "dca" {
        "DTS"
    } else if lower.contains("aac") {
        "AAC"
    } else if lower.contains("opus") {
        "Opus"
    } else if lower.contains("vorbis") {
        "Vorbis"
    } else if lower.contains("flac") {
        "FLAC"
    } else if lower.contains("alac") {
        "ALAC"
    } else if lower.contains("mp3") || lower.contains("mpeg audio") {
        "MP3"
    } else if lower.contains("mp2") {
        "MP2"
    } else if lower.contains("pcm") || lower.contains("wav") {
        "PCM"
    } else if lower.contains("subrip") || lower == "srt" {
        "SRT"
    } else if lower.contains("ass") || lower.contains("ssa") {
        "SSA"
    } else if lower.contains("webvtt") || lower == "vtt" {
        "VTT"
    } else if lower.contains("pgs") || lower.contains("hdmv") {
        "PGS"
    } else {
        raw
    };
    Some(name.to_string())
}

fn channel_layout(name: Option<&str>, count: i64) -> Option<String> {
    if let Some(raw) = name.map(str::trim).filter(|s| !s.is_empty())
        && !raw.eq_ignore_ascii_case("unknown")
    {
        return Some(match raw.to_lowercase().as_str() {
            "mono" => "Mono".to_string(),
            "stereo" => "Stereo".to_string(),
            _ => raw.to_string(),
        });
    }
    match count {
        1 => Some("Mono".into()),
        2 => Some("Stereo".into()),
        6 => Some("5.1".into()),
        8 => Some("7.1".into()),
        count if count > 0 => Some(format!("{count} channels")),
        _ => None,
    }
}

/// Language first, then the file's own title: "Hindi (Dubbed)".
fn track_label(kind: &str, ordinal: usize, title: Option<&str>, lang: Option<&str>) -> String {
    let language = lang.map(language_display).filter(|name| !name.is_empty());
    let title = title.map(str::trim).filter(|text| !text.is_empty());
    match (language, title) {
        (Some(language), Some(title)) => {
            let haystack = title.to_lowercase();
            if haystack.contains(&language.to_lowercase()) {
                title.to_string()
            } else {
                format!("{language} ({title})")
            }
        }
        (Some(language), None) => language,
        (None, Some(title)) => title.to_string(),
        (None, None) => {
            let fallback = if kind == "audio" { "Audio" } else { "Subtitle" };
            format!("{fallback} {}", ordinal + 1)
        }
    }
}

fn track_details(
    kind: &str,
    label: &str,
    codec: Option<&str>,
    channels: Option<&str>,
    channel_count: i64,
) -> Option<String> {
    if kind != "audio" {
        return None;
    }
    let haystack = label.to_lowercase();
    let mut parts = Vec::new();
    if let Some(layout) = channel_layout(channels, channel_count)
        && !haystack.contains(&layout.to_lowercase())
    {
        parts.push(layout);
    }
    if let Some(codec) = codec.and_then(codec_name)
        && !haystack.contains(&codec.to_lowercase())
    {
        parts.push(codec);
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

fn parse_chapters(value: &Value) -> Vec<Chapter> {
    value
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|chapter| {
                    let start = chapter.get("time").and_then(|v| v.as_f64())?;
                    let title = chapter
                        .get("title")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(|s| s.to_string());
                    Some(Chapter { start, title })
                })
                .collect()
        })
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Player
// ---------------------------------------------------------------------------

/// The libmpv that is actually loaded, probed once at boot: a broken bundle
/// then shows up in the log instead of as a failed first play.
pub fn version() -> Option<String> {
    let mpv = Mpv::with_initializer(|init| {
        let _ = init.set_option("vo", "null");
        let _ = init.set_option("audio", "no");
        let _ = init.set_option("config", "no");
        Ok(())
    })
    .ok()?;
    mpv.get_property::<String>("mpv-version").ok()
}

/// The extensions the two file pickers offer. Local playback goes no wider.
const PLAYABLE_EXT: &[&str] = &[
    "mkv", "mp4", "webm", "avi", "mov", "m4v", "ts", "srt", "ass", "ssa", "vtt", "sub",
];

/// Only remote HTTP(S) and local media files may reach mpv.
pub fn validate_media_url(url: &str) -> Result<(), String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("No media URL supplied".into());
    }
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        // mpv resolves and follows redirects itself, outside the guarded
        // client, so literal internal addresses are refused here. Loopback
        // and LAN stay allowed: user-configured servers and local addons
        // legitimately live there.
        if crate::addons::outbound_url_blocked(url) {
            return Err("refusing to play from an internal address".into());
        }
        return Ok(());
    }
    // The pickers return a bare path; a file URL is decoded to the same thing.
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

/// Rejects network shares, device namespaces and anything that is not media.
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

/// English is the fallback only when the user configured no language.
fn language_arg(configured: &str) -> &str {
    match configured.trim() {
        "" => "en,english",
        value => value,
    }
}

/// Primary + secondary subtitle languages as one ordered `slang` value. An
/// empty primary means subtitles start off: the list then holds a code that
/// matches nothing, so mpv's own auto-selection cannot resurrect them.
fn subtitle_lang_arg(settings: &Settings) -> String {
    let primary = settings.subtitle_language.trim();
    let secondary = settings.subtitle_language_2.trim();
    if primary.is_empty() && secondary.is_empty() {
        return "xx".into();
    }
    let mut parts = Vec::new();
    if primary.is_empty() {
        parts.push("xx".to_string());
    } else {
        parts.push(language_arg(primary).to_string());
    }
    if !secondary.is_empty() {
        parts.push(secondary.to_string());
    }
    parts.join(",")
}

/// The forward cache as (megabytes, seconds). A time setting wins: `--cache-secs`
/// is the real limit, and the byte cap is a generous 8 MB/s ceiling so 4K fits.
fn forward_cache(value: i64, unit: &str) -> (u64, Option<u64>) {
    let value = value.max(1) as u64;
    match unit {
        "sec" | "min" => {
            let secs = value
                .saturating_mul(if unit == "min" { 60 } else { 1 })
                .min(86_400);
            (cap_mb(secs.saturating_mul(8)), Some(secs))
        }
        "gb" => (cap_mb(value.saturating_mul(1024)), None),
        _ => (cap_mb(value), None),
    }
}

/// mpv has no time limit for the back buffer, so seconds are read as 1 MB each.
fn back_cache(value: i64, unit: &str) -> u64 {
    let value = value.max(1) as u64;
    match unit {
        "sec" | "min" => cap_mb(value.saturating_mul(if unit == "min" { 60 } else { 1 })),
        "gb" => cap_mb(value.saturating_mul(1024)),
        _ => cap_mb(value),
    }
}

fn cap_mb(megabytes: u64) -> u64 {
    megabytes.clamp(1, 65_536)
}

impl Core {
    /// Create the core once: mpv init, property observers, event and ticker
    /// loops. The loops read the current play state fresh, so every later
    /// open is just a `loadfile` on the warm core.
    pub fn create(
        app: AppHandle,
        settings: &Settings,
        host: Option<isize>,
    ) -> Result<Arc<Self>, String> {

        let (forward_mb, forward_secs) =
            forward_cache(settings.buffer_forward_value, &settings.buffer_forward_unit);
        let backward_mb = back_cache(
            settings.buffer_backward_value,
            &settings.buffer_backward_unit,
        );
        let start = 0.0;

        // Keep a log next to the database: when a stream refuses to play on a
        // user's machine this is the only window into mpv's decision making.
        let log_file = app.path().app_data_dir().ok().map(|dir| {
            let _ = std::fs::create_dir_all(&dir);
            dir.join("mpv.log").to_string_lossy().to_string()
        });
        // Compiled gpu-next shaders persist between plays: without this every
        // open pays libplacebo's compile cost again (Nuvio/Stremio both cache).
        let shader_dir = app.path().app_data_dir().ok().map(|dir| {
            let shaders = dir.join("mpv-shaders");
            let _ = std::fs::create_dir_all(&shaders);
            shaders.to_string_lossy().to_string()
        });

        let mpv = Mpv::with_initializer(|init| {
            // Only `wid` and `vo` can fail the open. Everything else is
            // cosmetic, and one unknown option must not cost a playback.
            if let Some(log) = log_file.as_deref() {
                let _ = init.set_option("log-file", log);
            }
            if let Some(shaders) = shader_dir.as_deref() {
                let _ = init.set_option("gpu-shader-cache-dir", shaders);
            }
            let _ = init.set_option("config", "no");
            let _ = init.set_option("keep-open", "no");
            let _ = init.set_option("save-position-on-quit", "no");
            let _ = init.set_option("idle", "yes");
            let _ = init.set_option("osd-level", "1");
            let _ = init.set_option("osd-font-size", "34");
            let _ = init.set_option("osd-duration", "2500");
            let _ = init.set_option("sub-font-size", "46");
            let _ = init.set_option("sub-auto", "fuzzy");
            let _ = init.set_option("sub-visibility", "yes");
            let _ = init.set_option("volume", "100");
            let _ = init.set_option("volume-max", "200");
            let _ = init.set_option("cache", "yes");
            let _ = init.set_option("cache-on-disk", "no");
            let _ = init.set_option("demuxer-max-bytes", format!("{forward_mb}MiB"));
            let _ = init.set_option("demuxer-max-back-bytes", format!("{backward_mb}MiB"));
            // A time-based forward buffer is capped by seconds; the byte
            // ceiling above only stops a runaway read on a broken stream.
            if let Some(secs) = forward_secs {
                let _ = init.set_option("cache-secs", secs.to_string());
            }
            // A socket that stops sending must not wait forever: ffmpeg only
            // notices a stall when nothing arrives for this long.
            let _ = init.set_option("network-timeout", "10");
            // mpv's curl client does not retry HTTP errors yet, and a debrid CDN
            // answers 5xx while a new connection comes up.
            let _ = init.set_option("curl-enabled", "no");
            // A dropped socket is not the end of the film: reconnect on a drop,
            // on an early close and on the errors a CDN hands out while it
            // swaps a connection.
            let _ = init.set_option(
                "stream-lavf-o",
                "reconnect=1,reconnect_streamed=1,reconnect_at_eof=1,reconnect_on_network_error=1,reconnect_on_http_error=#@408,429,500,502,503,504,reconnect_delay_max=15",
            );
            // Refill the cache before resuming, so an underrun does not become
            // a play-pause loop at the edge of the buffer. 2s, not 5: at high
            // bitrates 5s of media is tens of megabytes of dead air per seek.
            let _ = init.set_option("cache-pause-wait", "2");
            // Backward seeks replay from the demuxer cache instead of a fresh
            // ranged fetch when the range is still resident.
            let _ = init.set_option("demuxer-seekable-cache", "yes");
            let _ = init.set_option("alang", language_arg(&settings.audio_language));
            let _ = init.set_option("slang", subtitle_lang_arg(settings).as_str());
            // A forced or foreign track is worse than none: only subtitles that
            // match the audio being played, and never a fallback.
            let _ = init.set_option("subs-with-matching-audio", "yes");
            let _ = init.set_option("subs-fallback", "no");
            let _ = init.set_option("subs-fallback-forced", "no");
            let _ = init.set_option(
                "hwdec",
                if settings.hardware_decoding {
                    "auto-safe"
                } else {
                    "no"
                },
            );
            // Pin the picture pipeline instead of relying on whatever the mpv
            // build picks as defaults: libplacebo renders, maps HDR and Dolby
            // Vision to the panel's real range (SDR included) and dithers the
            // result, and every codec the GPU can decode is offloaded. The
            // trailing-comma chain falls back to vo=gpu when gpu-next cannot
            // initialise (some AMD drivers) instead of failing the whole open.
            init.set_option("vo", "gpu-next,gpu,")?;
            #[cfg(windows)]
            let _ = init.set_option("gpu-context", "d3d11");
            let _ = init.set_option("hwdec-codecs", "all");
            let _ = init.set_option("tone-mapping", "bt.2390");
            let _ = init.set_option("hdr-compute-peak", "yes");
            let _ = init.set_option("dither-depth", "auto");
            // Spline36 chroma/luma scaling and debanding: mpv defaults soften
            // chroma (bicubic_fast) and band visibly in dark gradients.
            let _ = init.set_option("scale", "spline36");
            let _ = init.set_option("cscale", "spline36");
            let _ = init.set_option("deband", "yes");
            let _ = init.set_option("correct-downscaling", "yes");
            let _ = init.set_option("user-agent", "Mozilla/5.0 Duvy/0.1");
            match host {
                Some(wid) => {
                    // Set before initialization, so the picture has a surface
                    // the moment the core starts. Everything mpv would draw
                    // around it is off: the web layer is the only UI.
                    init.set_property("wid", wid as i64)?;
                    let _ = init.set_option("border", "no");
                    let _ = init.set_option("osc", "no");
                    let _ = init.set_option("osd-bar", "no");
                    let _ = init.set_option("input-vo-keyboard", "no");
                    let _ = init.set_option("input-default-bindings", "no");
                    let _ = init.set_option("stop-screensaver", "yes");
                }
                None => {
                    // Fallback: mpv's own window, still driven by us.
                    let _ = init.set_option("force-window", "yes");
                    let _ = init.set_option("osc", "yes");
                    let _ = init.set_option("autofit-larger", "90%x90%");
                    let _ = init.set_option("title", "Duvy");
                }
            }
            Ok(())
        })
        .map_err(|error| format!("Could not start the player: {error}"))?;
        crate::playback_log::mark("libmpv initialised");

        let mpv = Arc::new(mpv);
        // A second handle for the event loop; commands and property reads come
        // in on the shared one. No client name: libmpv2 leaks the `CString`.
        let events = mpv
            .create_client(None)
            .map_err(|error| format!("Could not attach the player's events: {error}"))?;

        for (id, name, format) in [
            (1, "time-pos", Format::Double),
            (2, "duration", Format::Double),
            (3, "pause", Format::Flag),
            (4, "volume", Format::Double),
            (5, "mute", Format::Flag),
            (6, "speed", Format::Double),
            (7, "track-list/count", Format::Int64),
            (8, "eof-reached", Format::Flag),
            (9, "media-title", Format::String),
            (10, "demuxer-cache-time", Format::Double),
            (11, "chapter-list/count", Format::Int64),
            // A track switch keeps the count, so it needs its own signal.
            (12, "aid", Format::String),
            (13, "sid", Format::String),
            // Set while mpv waits for the network after draining the cache.
            (14, "paused-for-cache", Format::Flag),
        ] {
            if let Err(error) = events.observe_property(name, format, id) {
                crate::playback_log::mark(format!("playback failed: {error}"));
                return Err(format!("Could not watch {name}: {error}"));
            }
        }

        let state: Arc<Mutex<Option<Arc<PlayState>>>> = Arc::new(Mutex::new(None));
        let core = Arc::new(Self {
            mpv: Arc::clone(&mpv),
            state: Arc::clone(&state),
            app: app.clone(),
        });
        spawn_events(
            app.clone(),
            events,
            Arc::clone(&mpv),
            Arc::clone(&state),
        );
        spawn_ticker(TickerArgs {
            app,
            state,
            host,
            mpv,
        });
        let _ = start;
        Ok(core)
    }

    /// Open one play on this core: publish fresh play state first, so a late
    /// event from the previous play lands on the new snapshot only through
    /// the generation guard, then hand mpv the URL with its open options
    /// applied as runtime properties (they are read at load time).
    pub fn open(self: &Arc<Self>, request: &PlayRequest) -> Result<Player, String> {
        validate_media_url(&request.url)?;
        let start = request.start_at.unwrap_or(0.0);
        let generation = NEXT_GENERATION.fetch_add(1, Ordering::Relaxed);
        let snapshot = Arc::new(Mutex::new(Snapshot {
            playing: true,
            title: request.title.clone(),
            session: request.session.clone(),
            generation,
            ..Default::default()
        }));
        let play = Arc::new(PlayState {
            generation,
            url: request.url.clone(),
            snapshot: Arc::clone(&snapshot),
            session: Arc::new(Mutex::new(request.session.clone())),
            recovery: Arc::new(Mutex::new(Recovery::default())),
            chosen: Arc::new(Mutex::new(ChosenTracks::default())),
            final_saved: Arc::new(AtomicBool::new(false)),
        });
        if let Ok(mut guard) = self.state.lock() {
            *guard = Some(Arc::clone(&play));
        }
        let mpv = &self.mpv;
        let _ = mpv.set_property("force-media-title", request.title.as_str());
        let _ = mpv.set_property("user-agent", "Mozilla/5.0 Duvy/0.1");
        // A scraper's own headers ride along as mpv open options, so they
        // apply to the first load and every reconnect of this source.
        // Every open re-decides these: a warm core would otherwise leak the
        // previous play's headers and resume offset into the next source.
        let headers = crate::streams::sanitize_header_map(request.headers.as_ref());
        if let Some(headers) = &headers {
            if let Some((_, agent)) = headers
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case("user-agent"))
            {
                let _ = mpv.set_property("user-agent", agent.as_str());
            }
        }
        let fields = headers
            .as_ref()
            .map(|headers| crate::streams::http_header_fields(headers))
            .unwrap_or_default();
        let _ = mpv.set_property("http-header-fields", fields.as_str());
        let _ = mpv.set_property("start", if start > 5.0 { start } else { 0.0 });
        crate::playback_log::mark(format!("handing the URL to mpv (start at {start:.1}s)"));
        mpv.command("loadfile", &[request.url.as_str(), "replace"])
            .map_err(|error| format!("mpv refused the source: {error}"))?;
        mpv.set_property("pause", false)
            .map_err(|error| format!("mpv would not start playback: {error}"))?;
        crate::playback_log::mark("waiting for the first frame");
        Ok(Player {
            core: Arc::clone(self),
            play: Arc::clone(&play),
            final_saved: Arc::clone(&play.final_saved),
            app: self.app.clone(),
        })
    }

    /// End this core for good: clear the current play and quit mpv so its
    /// surface is freed before any replacement core is created. Without the
    /// quit, the instance outlives its handles in the event/ticker threads
    /// and keeps its last frame painted over the new core's picture.
    pub fn retire(self: &Arc<Self>) {
        if let Ok(mut guard) = self.state.lock() {
            *guard = None;
        }
        let _ = self.mpv.command("quit", &[]);
    }
}

impl Player {
    pub fn snapshot(&self) -> Snapshot {
        self.play
            .snapshot
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default()
    }

    pub fn generation(&self) -> u64 {
        self.play.generation
    }

    pub fn source(&self) -> &str {
        &self.play.url
    }

    pub fn handle(&self) -> Arc<Mpv> {
        Arc::clone(&self.core.mpv)
    }

    pub fn core_handle(&self) -> Arc<Core> {
        Arc::clone(&self.core)
    }

    pub fn chosen(&self) -> Arc<Mutex<ChosenTracks>> {
        Arc::clone(&self.play.chosen)
    }

    /// mpv reported a dead source, so further actions have nothing to drive.
    pub fn failed(&self) -> bool {
        self.play
            .snapshot
            .lock()
            .map(|snap| snap.error.is_some())
            .unwrap_or(true)
    }

    /// The ticker saves every 5s; quitting in between must not lose that gap.
    fn save_final(&self) {
        if self.final_saved.swap(true, Ordering::Relaxed) {
            return;
        }
        let snap = self.snapshot();
        let session = self
            .play
            .session
            .lock()
            .ok()
            .and_then(|guard| guard.clone());
        persist(&self.app, &snap, session.as_ref());
    }

    /// Stop the current play without ending the core: the next open reuses
    /// it. The core itself ends when its last handle drops.
    pub fn kill(&mut self) {
        self.save_final();
        let _ = self.core.mpv.command("stop", &[]);
    }

    /// Commands are thread-safe on the handle, so no lock stands between the UI
    /// and a player that is already stopping.
    pub fn send_action(
        mpv: &Mpv,
        generation: u64,
        chosen: &Arc<Mutex<ChosenTracks>>,
        action: &str,
        value: Option<Value>,
    ) -> Result<(), String> {
        let apply = |result: libmpv2::Result<()>| {
            result.map_err(|error| format!("mpv rejected {action} (player {generation}): {error}"))
        };
        match action {
            "toggle-pause" => apply(mpv.command("cycle", &["pause"])),
            "pause" => {
                let paused = bool_value(value.as_ref(), "Pause")?;
                apply(mpv.set_property("pause", paused))
            }
            "seek" => {
                let position = number_value(value.as_ref(), "Seek position")?.max(0.0);
                apply(mpv.set_property("time-pos", position))
            }
            "seek-rel" => {
                let delta = number_value(value.as_ref(), "Seek delta")?.clamp(-3600.0, 3600.0);
                let delta = format!("{delta}");
                apply(mpv.command("seek", &[delta.as_str(), "relative+exact"]))
            }
            "volume" => {
                let volume = number_value(value.as_ref(), "Volume")?.clamp(0.0, 200.0);
                apply(mpv.set_property("volume", volume))
            }
            "mute" => {
                let muted = value
                    .as_ref()
                    .and_then(Value::as_bool)
                    .ok_or("mute needs a boolean")?;
                apply(mpv.set_property("mute", muted))
            }
            "speed" => {
                let speed = number_value(value.as_ref(), "Speed")?.clamp(0.05, 16.0);
                apply(mpv.set_property("speed", speed))
            }
            "audio" => {
                let id = match &value {
                    None | Some(Value::Null) => None,
                    Some(v) => Some(v.as_i64().ok_or("audio track id must be a number")?),
                };
                apply(mpv.set_property(
                    "aid",
                    id.map(|n| n.to_string()).unwrap_or_else(|| "no".into()),
                ))?;
                if let Ok(mut picked) = chosen.lock() {
                    picked.audio = Some(id.unwrap_or(-1));
                }
                Ok(())
            }
            "sub" => {
                let id = match &value {
                    None | Some(Value::Null) => None,
                    Some(v) => Some(v.as_i64().ok_or("subtitle track id must be a number")?),
                };
                let (_, subs, _, _) = read_track_state(mpv);
                if let Some(id) = id
                    && !subs.iter().any(|track| track.id == id)
                {
                    return Err(format!("no subtitle track {id}"));
                }
                let keep =
                    id.filter(|id| subs.iter().any(|track| track.id == *id && track.external));
                // Switch first: a failed set must not lose the current track.
                apply(mpv.set_property(
                    "sid",
                    id.map(|n| n.to_string()).unwrap_or_else(|| "no".into()),
                ))?;
                remove_sub_tracks(mpv, &stale_external_subs(&subs, keep));
                if let Ok(mut picked) = chosen.lock() {
                    picked.sub = Some(id.unwrap_or(-1));
                    let picked_track =
                        id.and_then(|id| subs.iter().find(|track| track.id == id));
                    match picked_track {
                        Some(track) if track.external => {
                            // The picked external is the source to restore on
                            // reload, not whatever was sub-added earlier.
                            if let Some(source) = track.external_filename.clone() {
                                let label = if track.label.is_empty() {
                                    "Subtitle".to_string()
                                } else {
                                    track.label.clone()
                                };
                                picked.external_sub = Some((source, label));
                            }
                        }
                        Some(_) => picked.external_sub = None,
                        None => picked.external_sub = None,
                    }
                }
                Ok(())
            }
            "sub-ass-override" => {
                // ASS tracks keep their own styling until a control is moved.
                let custom = bool_value(value.as_ref(), "Subtitle style override")?;
                apply(mpv.set_property("sub-ass-override", if custom { "force" } else { "no" }))
            }
            "sub-font-size" => {
                let size = number_value(value.as_ref(), "Subtitle font size")?;
                if !(10.0..=200.0).contains(&size) {
                    return Err("Subtitle font size must be between 10 and 200".into());
                }
                apply(mpv.set_property("sub-font-size", size))
            }
            "sub-color" => {
                let color = color_value(value.as_ref(), "Subtitle colour")?;
                apply(mpv.set_property("sub-color", color))
            }
            "sub-back-color" => {
                let color = color_value(value.as_ref(), "Subtitle background")?;
                apply(mpv.set_property("sub-back-color", color))
            }
            "sub-delay" => {
                let delay = number_value(value.as_ref(), "Subtitle delay")?;
                apply(mpv.set_property("sub-delay", delay))
            }
            "sub-pos" => {
                // mpv measures sub-pos from the top: 0 is the top edge, 100 the bottom.
                let position =
                    number_value(value.as_ref(), "Subtitle position")?.clamp(25.0, 100.0);
                apply(mpv.set_property("sub-pos", position))
            }
            "sub-bold" => {
                let bold = bool_value(value.as_ref(), "Subtitle bold")?;
                apply(mpv.set_property("sub-bold", bold))
            }
            "sub-border-size" => {
                let size = number_value(value.as_ref(), "Subtitle outline")?;
                if !(0.0..=10.0).contains(&size) {
                    return Err("Subtitle outline must be between 0 and 10".into());
                }
                apply(mpv.set_property("sub-border-size", size))
            }
            "sub-border-color" => {
                let color = color_value(value.as_ref(), "Subtitle outline colour")?;
                apply(mpv.set_property("sub-border-color", color))
            }
            "sub-add" => {
                let url = value
                    .as_ref()
                    .and_then(|v| v.get("url"))
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                let label = value
                    .as_ref()
                    .and_then(|v| v.get("label"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("Subtitle")
                    .to_string();
                validate_media_url(&url)?;
                let old = read_track_state(mpv)
                    .1
                    .iter()
                    .filter(|track| track.external)
                    .map(|track| track.id)
                    .collect::<Vec<_>>();
                apply(mpv.command("sub-add", &[url.as_str(), "select", label.as_str()]))?;
                remove_sub_tracks(mpv, &old);
                if let Ok(mut picked) = chosen.lock() {
                    picked.external_sub = Some((url, label));
                    picked.sub = None;
                }
                Ok(())
            }
            "video-mode" => {
                // Two properties per mode: aspect first, then the pan/scan crop.
                let mode = value
                    .as_ref()
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or_default();
                let (aspect, panscan) = match mode {
                    "fit" => ("yes", 0.0),
                    "fill" => ("yes", 1.0),
                    "stretch" => ("no", 0.0),
                    other => {
                        return Err(format!(
                            "Video mode must be fit, fill or stretch, not {other:?}"
                        ));
                    }
                };
                apply(mpv.set_property("keepaspect", aspect))?;
                apply(mpv.set_property("panscan", panscan))
            }
            "stop" => {
                let _ = mpv.command("quit", &[]);
                Ok(())
            }
            other => Err(format!("Unknown player action: {other}")),
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.save_final();
        // A Cloud stream belongs to the player that opened it; a newer open may
        // already own the registry, so only this player's URL is stopped.
        if let Some(state) = self.app.try_state::<AppState>() {
            state.cloud.stream.stop_for(&self.play.url);
        }
        // Only the last handle ends the core: when the slot drops the final
        // Player, the core's loops end with it. A reused core survives a
        // replaced handle untouched.
        if Arc::strong_count(&self.core) == 1 {
            let _ = self.core.mpv.command("quit", &[]);
        }
    }
}

/// The event thread owns the handle it waits on, while commands and property
/// reads use the shared one. It runs for the core's whole life: each event is
/// applied to whichever play is current, so a warm core needs no respawn.
fn spawn_events(
    app: AppHandle,
    events: Mpv,
    mpv: Arc<Mpv>,
    state: Arc<Mutex<Option<Arc<PlayState>>>>,
) {
    thread::spawn(move || {
        // Read once: the language the app prefers for subtitles.
        let slang = mpv.get_property::<String>("slang").unwrap_or_default();
        loop {
            let play = match state.lock() {
                Ok(guard) => guard.clone(),
                Err(_) => break,
            };
            let Some(play) = play else {
                // No play yet (core created, nothing opened): wait briefly.
                thread::sleep(Duration::from_millis(50));
                continue;
            };
            let event = match events.wait_event(0.2) {
                None => continue,
                Some(Ok(event)) => event,
                // mpv reports a source that will not open as a bare error, not
                // as EndFile: this is the only signal a dead stream gives.
                Some(Err(error)) => {
                    let dead = matches!(
                        &error,
                        libmpv2::Error::Raw(code)
                            if *code == libmpv2::mpv_error::LoadingFailed
                    );
                    if dead {
                        if reopen(&play.recovery, &mpv, &play.snapshot, &play.url)
                            == Reopen::Reloading
                        {
                            continue;
                        }
                        end_stream(&app, &play, &mpv, "error");
                        // Keep looping: the core is warm for the next play.
                        continue;
                    }
                    // A failed property or command reply must not cost a playback.
                    crate::playback_log::mark(format!("mpv event error: {error}"));
                    continue;
                }
            };
            let snapshot = &play.snapshot;
            let recovery = &play.recovery;
            let chosen = &play.chosen;
            let url = &play.url;
            match event {
                Event::PropertyChange { name, change, .. } => {
                    // mpv is read before the lock: a wedged source must not pin it.
                    let tracks = matches!(name, "track-list/count" | "aid" | "sid")
                        .then(|| read_track_state(&mpv));
                    let chapters = (name == "chapter-list/count")
                        .then(|| parse_chapters(&read_chapters(&mpv)));
                    let mut snap = match snapshot.lock() {
                        Ok(snap) => snap,
                        Err(_) => break,
                    };
                    match name {
                        "time-pos" => {
                            if let Some(position) = as_double(&change) {
                                snap.position = position;
                            }
                        }
                        "duration" => {
                            if let Some(duration) = as_double(&change) {
                                snap.duration = duration;
                            }
                        }
                        "demuxer-cache-time" => {
                            // The property is an absolute timestamp, not a lead.
                            if let Some(time) = as_double(&change) {
                                snap.buffered = (time - snap.position).max(0.0);
                            }
                        }
                        "paused-for-cache" => snap.buffering = as_flag(&change),
                        "pause" => snap.paused = as_flag(&change),
                        "volume" => {
                            if let Some(volume) = as_double(&change) {
                                snap.volume = volume;
                            }
                        }
                        "mute" => snap.muted = as_flag(&change),
                        "speed" => {
                            if let Some(speed) = as_double(&change) {
                                snap.speed = speed;
                            }
                        }
                        "media-title" => {
                            if let Some(title) = as_text(&change).filter(|text| !text.is_empty()) {
                                snap.title = title.to_string();
                            }
                        }
                        "eof-reached" => {
                            if as_flag(&change) {
                                let cut_short = ended_early(&snap);
                                snap.cut_short = cut_short;
                                snap.ended = true;
                                snap.paused = true;
                            }
                        }
                        // mpv reports a switch as an aid/sid change, not as a
                        // new track list, so re-read it or the UI never moves.
                        "track-list/count" | "aid" | "sid" => {
                            if let Some((audio, subs, active_audio, active_sub)) = tracks {
                                snap.audio_tracks = audio;
                                snap.sub_tracks = subs;
                                snap.active_audio = active_audio;
                                snap.active_sub = active_sub;
                            }
                        }
                        "chapter-list/count" => {
                            if let Some(chapters) = chapters {
                                snap.chapters = chapters;
                            }
                        }
                        _ => {}
                    }
                    drop(snap);
                }
                Event::FileLoaded => {
                    let media = read_media(&mpv);
                    let (audio, subs, active_audio, active_sub) = read_track_state(&mpv);
                    // A reopened stream should come back the way the viewer
                    // left it, not with mpv's defaults.
                    let was_reload = recovery
                        .lock()
                        .map(|mut budget| std::mem::take(&mut budget.awaiting_reload))
                        .unwrap_or(false);
                    let chosen_now = chosen.lock().map(|c| c.clone()).unwrap_or_default();
                    let reapplied = if was_reload {
                        let mut done = false;
                        // An explicit OFF (chosen -1) is a choice too: keep it
                        // off instead of letting the preferred-track logic
                        // below turn subtitles back on.
                        match chosen_now.audio {
                            Some(id) if id >= 0 => {
                                if audio.iter().any(|track| track.id == id) {
                                    done |= mpv.set_property("aid", id).is_ok();
                                }
                            }
                            Some(_) => done |= mpv.set_property("aid", "no").is_ok(),
                            None => {}
                        }
                        if let Some((url, label)) = &chosen_now.external_sub {
                            // Drop an autoloaded copy of the same file first so
                            // the reload does not end up with duplicate tracks.
                            let stale: Vec<i64> = subs
                                .iter()
                                .filter(|track| {
                                    track.external
                                        && track.external_filename.as_deref() == Some(url.as_str())
                                })
                                .map(|track| track.id)
                                .collect();
                            remove_sub_tracks(&mpv, &stale);
                            done |= mpv.command("sub-add", &[url.as_str(), "select", label.as_str()]).is_ok();
                        } else {
                            match chosen_now.sub {
                                Some(id) if id >= 0 => {
                                    if subs.iter().any(|track| track.id == id && !track.external) {
                                        done |= mpv.set_property("sid", id).is_ok();
                                    }
                                }
                                Some(_) => done |= mpv.set_property("sid", "no").is_ok(),
                                None => {}
                            }
                        }
                        done
                    } else {
                        false
                    };
                    // A file that carries the preferred subtitles has them on
                    // already: nobody should have to go looking for the track.
                    // An addon track the page handed over early is never better
                    // synced than the file's own, so the file wins.
                    let borrowed = active_sub
                        .and_then(|id| subs.iter().find(|track| track.id == id))
                        .is_some_and(|track| track.external);
                    if !reapplied && (active_sub.is_none() || borrowed) {
                        // No preferred track in the file? A forced track in
                        // the audio's own language beats nothing — but only
                        // when the viewer actually wants a different language
                        // than the audio, or they would never see signs-only
                        // subs they did not ask for.
                        let picked = preferred_sub(&subs, &slang).or_else(|| {
                            let audio_lang = audio
                                .iter()
                                .find(|track| Some(track.id) == active_audio)
                                .or_else(|| audio.first())
                                .and_then(|track| track.lang.as_deref());
                            let want_different = slang
                                .split(',')
                                .map(|code| code.trim().to_lowercase())
                                .filter(|code| !code.is_empty())
                                .next()
                                .is_some_and(|want| {
                                    audio_lang.is_none_or(|audio| {
                                        !want.starts_with(
                                            audio.split(['-', '_']).next().unwrap_or(""),
                                        ) && !audio
                                            .split(['-', '_'])
                                            .next()
                                            .unwrap_or("")
                                            .starts_with(&want)
                                    })
                                });
                            if want_different {
                                forced_sub_for_audio(&subs, audio_lang)
                            } else {
                                None
                            }
                        });
                        if let Some(id) = picked {
                            let _ = mpv.set_property("sid", id);
                        }
                    }
                    if let Ok(mut snap) = snapshot.lock() {
                        snap.playing = true;
                        snap.paused = false;
                        snap.ended = false;
                        snap.cut_short = false;
                        snap.error = None;
                        snap.buffering = false;
                        if media.is_some() {
                            snap.media = media;
                        }
                    }
                    crate::playback_log::mark("demuxer opened the stream");
                }
                // The decoder settled on a size: this is the reliable moment for
                // video-params, and it fires again if the stream switches.
                Event::VideoReconfig => {
                    if let Some(media) = read_media(&mpv)
                        && let Ok(mut snap) = snapshot.lock()
                    {
                        snap.media = Some(media);
                    }
                }
                Event::EndFile(reason) => {
                    let reason = end_reason(reason);
                    // Our own reload's replace ends the old file with a stop:
                    // that is not a terminal end while a FileLoaded is due.
                    let awaiting = recovery
                        .lock()
                        .map(|budget| budget.awaiting_reload)
                        .unwrap_or(false);
                    if awaiting && reason != "error" {
                        continue;
                    }
                    if reason == "stop" {
                        // Deliberate stop (kill / next open): the core stays
                        // warm for the next play, so just keep looping.
                        snap_idle(&play.snapshot);
                        continue;
                    }
                    if reason == "error"
                        && reopen(&recovery, &mpv, &snapshot, &url) == Reopen::Reloading
                    {
                        continue;
                    }
                    end_stream(&app, &play, &mpv, reason);
                    // Keep looping: the core is warm for the next play.
                    continue;
                }
                Event::Shutdown => break,
                _ => {}
            }
        }
    });
}

/// libmpv's end reasons, as the strings the UI already listens for.
fn end_reason(reason: libmpv2::EndFileReason) -> &'static str {
    if reason == libmpv2::mpv_end_file_reason::Eof {
        "eof"
    } else if reason == libmpv2::mpv_end_file_reason::Error {
        "error"
    } else if reason == libmpv2::mpv_end_file_reason::Stop {
        "stop"
    } else if reason == libmpv2::mpv_end_file_reason::Redirect {
        "redirect"
    } else {
        "quit"
    }
}

/// An eof well short of the duration is a dropped stream, not the credits.
/// Same threshold as the playback watchdog.
fn ended_early(snap: &Snapshot) -> bool {
    snap.duration > 10.0 && snap.position / snap.duration < 0.85
}

/// A stall worth reopening from: anywhere but the opening seconds and the
/// credits, where reopening would only fail or loop.
fn reopen_position(snap: &Snapshot) -> Option<f64> {
    let past_the_start = snap.position > 5.0;
    let before_the_end = snap.duration <= 0.0 || snap.position / snap.duration < 0.98;
    (past_the_start && before_the_end).then_some(snap.position)
}

/// One reopen budget per playback, shared by the event loop and the ticker.
#[derive(Default)]
struct Recovery {
    last: Option<Instant>,
    attempts: u32,
    /// A reload is between the budget grant and its loadfile: the other
    /// thread must wait for it instead of declaring the stream dead.
    reopening: bool,
    /// Set when a reload was issued; consumed by the next FileLoaded so the
    /// viewer's track choices can be reapplied to the new file.
    awaiting_reload: bool,
}

#[derive(PartialEq)]
enum Reopen {
    /// A reload is in flight (ours, or the other thread's).
    Reloading,
    /// Not worth it, or out of budget.
    Denied,
}

/// A dead CDN connection deserves a retry; a source that keeps dying does not.
const RECOVER_GAP: Duration = Duration::from_secs(20);
const RECOVER_LIMIT: u32 = 3;
/// How long a frozen picture may sit before it counts as a stall.
const STALL: Duration = Duration::from_secs(20);
/// A play that has produced no frame in this long is dead, whatever mpv says.
const FIRST_FRAME_DEADLINE: Duration = Duration::from_secs(20);

impl Recovery {
    fn allow(&mut self) -> bool {
        if self.attempts >= RECOVER_LIMIT {
            return false;
        }
        let now = Instant::now();
        if self.last.is_some_and(|at| now.duration_since(at) < RECOVER_GAP) {
            return false;
        }
        self.last = Some(now);
        self.attempts += 1;
        true
    }
}

/// Reopen through the shared budget, so two threads cannot reload at once.
fn reopen(
    recovery: &Arc<Mutex<Recovery>>,
    mpv: &Mpv,
    snapshot: &Arc<Mutex<Snapshot>>,
    url: &str,
) -> Reopen {
    // Another thread is already reloading (or a reload is issued and its
    // FileLoaded is still due): that is in flight, not a denial. Treating
    // it as denial ended the stream underneath a successful reload. The
    // awaiting window ends at FileLoaded; one that outlives the recover gap
    // without it counts as a failed reload and falls through to a new try.
    {
        let Ok(mut budget) = recovery.lock() else {
            return Reopen::Denied;
        };
        if budget.awaiting_reload
            && budget
                .last
                .is_some_and(|at| at.elapsed() < RECOVER_GAP)
        {
            return Reopen::Reloading;
        }
        if budget.awaiting_reload {
            budget.awaiting_reload = false;
        }
        if budget.reopening {
            return Reopen::Reloading;
        }
    }
    // Checked before the budget is spent: a source that never started is not
    // worth one of the three attempts.
    let worth_it = snapshot.lock().is_ok_and(|snap| reopen_position(&snap).is_some());
    if !worth_it {
        return Reopen::Denied;
    }
    let granted = match recovery.lock() {
        Ok(mut budget) => {
            if budget.reopening {
                return Reopen::Reloading;
            }
            if budget.allow() {
                budget.reopening = true;
                true
            } else {
                false
            }
        }
        Err(_) => false,
    };
    if !granted {
        return Reopen::Denied;
    }
    let ok = reopen_stream(mpv, snapshot, url);
    if let Ok(mut budget) = recovery.lock() {
        budget.reopening = false;
        if ok {
            budget.awaiting_reload = true;
        }
    }
    if ok { Reopen::Reloading } else { Reopen::Denied }
}

/// Reload the same URL from the position the stream died at. Returns false when
/// this drop is not worth retrying (never started, already at the credits).
fn reopen_stream(mpv: &Mpv, snapshot: &Arc<Mutex<Snapshot>>, url: &str) -> bool {
    let Some(at) = snapshot.lock().ok().and_then(|snap| reopen_position(&snap)) else {
        return false;
    };
    crate::playback_log::mark(format!("stream dropped, reopening at {at:.1}s"));
    // `start` is applied by the next load, so the reopen costs one request, not
    // a read from the opening seconds followed by a seek.
    if let Err(error) = mpv.set_property("start", at) {
        crate::playback_log::mark(format!("reopen seek failed: {error}"));
        return false;
    }
    if let Ok(mut snap) = snapshot.lock() {
        // The picture is frozen until the new connection paints a frame.
        snap.buffering = true;
    }
    match mpv.command("loadfile", &[url, "replace"]) {
        Ok(()) => true,
        Err(error) => {
            crate::playback_log::mark(format!("reopen failed: {error}"));
            false
        }
    }
}

/// Mark the current play idle after a deliberate stop: the picture rests,
/// the core stays warm, and no end-of-stream is reported.
fn snap_idle(snapshot: &Arc<Mutex<Snapshot>>) {
    if let Ok(mut snap) = snapshot.lock() {
        snap.playing = false;
        snap.buffering = false;
        snap.paused = true;
    }
}

/// One end for every way a stream dies: record why and tell the UI. The core
/// and its loops keep running; the next open (or an explicit stop) decides
/// what happens next, so an ended play never takes the core down with it.
fn end_stream(app: &AppHandle, play: &PlayState, _mpv: &Mpv, reason: &str) {
    let failed = reason == "error";
    if let Ok(mut snap) = play.snapshot.lock() {
        snap.playing = false;
        snap.buffering = false;
        // An eof well short of the duration is a dropped stream, not the
        // credits: the UI retries it instead of showing the end card.
        let cut_short = reason == "eof" && ended_early(&snap);
        snap.cut_short = cut_short;
        if failed {
            snap.error = Some("The stream ended before it could play.".to_string());
        }
        snap.ended = reason == "eof" || snap.ended || failed;
    }
    crate::playback_log::mark(format!("stream ended ({reason})"));
    let _ = app.emit("player:ended", reason.to_string());
}

fn as_double(data: &PropertyData) -> Option<f64> {
    match data {
        PropertyData::Double(value) => Some(*value),
        _ => None,
    }
}

fn as_flag(data: &PropertyData) -> bool {
    matches!(data, PropertyData::Flag(true))
}

fn as_text<'a>(data: &PropertyData<'a>) -> Option<&'a str> {
    match data {
        PropertyData::Str(value) => Some(*value),
        _ => None,
    }
}

/// Rebuild the track list in the shape `parse_tracks` already reads.
fn read_tracks(mpv: &Mpv) -> Value {
    // A hostile file controls this count; never allocate or loop unbounded.
    let count = mpv
        .get_property::<i64>("track-list/count")
        .unwrap_or(0)
        .clamp(0, 4096);
    let mut list = Vec::with_capacity(count as usize);
    for index in 0..count {
        let text = |name: &str| {
            mpv.get_property::<String>(&format!("track-list/{index}/{name}"))
                .ok()
        };
        let number = |name: &str| {
            mpv.get_property::<i64>(&format!("track-list/{index}/{name}"))
                .unwrap_or(0)
        };
        let flag = |name: &str| {
            mpv.get_property::<bool>(&format!("track-list/{index}/{name}"))
                .unwrap_or(false)
        };
        list.push(json!({
            "type": text("type").unwrap_or_default(),
            "id": number("id"),
            "lang": text("lang"),
            "title": text("title"),
            "codec": text("codec"),
            "demux-channels": text("demux-channels"),
            "demux-channel-count": number("demux-channel-count"),
            "selected": flag("selected"),
            "external": flag("external"),
            "forced": flag("forced"),
            "external-filename": text("external-filename"),
        }));
    }
    Value::Array(list)
}

fn read_chapters(mpv: &Mpv) -> Value {
    let count = mpv
        .get_property::<i64>("chapter-list/count")
        .unwrap_or(0)
        .clamp(0, 10_000);
    let mut list = Vec::with_capacity(count as usize);
    for index in 0..count {
        let time = mpv
            .get_property::<f64>(&format!("chapter-list/{index}/time"))
            .unwrap_or(0.0);
        let title = mpv
            .get_property::<String>(&format!("chapter-list/{index}/title"))
            .ok();
        list.push(json!({ "time": time, "title": title }));
    }
    Value::Array(list)
}

/// The cheap subset of a snapshot: when two ticks match here, nothing moved.
#[derive(PartialEq)]
struct Tick {
    position: i64,
    paused: bool,
    duration: i64,
    volume: i64,
    muted: bool,
    speed: i64,
    ended: bool,
    buffered: i64,
    buffering: bool,
    active_audio: Option<i64>,
    active_sub: Option<i64>,
    tracks: usize,
    error: Option<String>,
}

impl Tick {
    fn of(snap: &Snapshot) -> Self {
        let quarter = |value: f64| (value * 4.0).round() as i64;
        Self {
            position: quarter(snap.position),
            paused: snap.paused,
            duration: quarter(snap.duration),
            volume: quarter(snap.volume),
            muted: snap.muted,
            speed: quarter(snap.speed),
            ended: snap.ended,
            buffered: quarter(snap.buffered),
            buffering: snap.buffering,
            active_audio: snap.active_audio,
            active_sub: snap.active_sub,
            tracks: snap.audio_tracks.len() + snap.sub_tracks.len(),
            error: snap.error.clone(),
        }
    }
}

struct TickerArgs {
    app: AppHandle,
    state: Arc<Mutex<Option<Arc<PlayState>>>>,
    host: Option<isize>,
    mpv: Arc<Mpv>,
}

fn spawn_ticker(args: TickerArgs) {
    let TickerArgs {
        app,
        state,
        host,
        mpv,
    } = args;
    thread::spawn(move || {
        let mut ticks: u64 = 0;
        let mut started = false;
        let mut last_emit: Option<Tick> = None;
        let mut last_saved: Option<(f64, bool, bool)> = None;
        // A socket that stays open but sends nothing leaves mpv waiting with no
        // error and no end, so the ticker is the only place that can notice.
        let mut frozen: Option<(f64, Instant)> = None;
        let mut waiting_since: Option<Instant> = None;
        // When this play started (ticker-local), for the first-frame deadline:
        // a source that never produces a frame must fail, not spin loading.
        let mut opened_at: Option<Instant> = None;
        let mut tracked_generation: u64 = 0;
        loop {
            thread::sleep(Duration::from_millis(500));
            let play = match state.lock() {
                Ok(guard) => guard.clone(),
                Err(_) => break,
            };
            let Some(play) = play else {
                continue;
            };
            // A new play resets the per-play tracking, like a fresh spawn did.
            if play.generation != tracked_generation {
                tracked_generation = play.generation;
                started = false;
                last_emit = None;
                last_saved = None;
                frozen = None;
                waiting_since = None;
                opened_at = Some(Instant::now());
            }
            let snapshot = &play.snapshot;
            let session = &play.session;
            let recovery = &play.recovery;
            let url = &play.url;
            let final_saved = &play.final_saved;
            ticks += 1;
            // mpv adds its render window a moment after start-up; keep the web
            // layer above it until the window tree settles.
            if let Some(host) = host
                && ticks <= 8
            {
                crate::raise_webview(host);
            }
            // The cheap tick is taken under the lock; the full snapshot is only
            // cloned on the ticks that will actually be emitted.
            let mut send: Option<Snapshot> = None;
            let state;
            let mut stalled = false;
            let mut first_frame: Option<f64> = None;
            let tick = match snapshot.lock() {
                Ok(mut snap) => {
                    // The first tick with a real position is the moment the
                    // picture exists; everything before it is the source being slow.
                    if !started && snap.position > 0.0 {
                        started = true;
                        snap.started = true;
                        first_frame = Some(snap.position);
                    }
                    let now = Instant::now();
                    if !snap.playing || snap.paused || snap.ended {
                        frozen = None;
                        waiting_since = None;
                    } else {
                        if snap.buffering {
                            waiting_since.get_or_insert(now);
                        } else {
                            waiting_since = None;
                        }
                        let moved = frozen.is_some_and(|(at, _)| (snap.position - at).abs() >= 0.5);
                        if frozen.is_none() || moved {
                            frozen = Some((snap.position, now));
                        }
                        stalled = waiting_since.is_some_and(|since| now.duration_since(since) >= STALL)
                            || frozen.is_some_and(|(_, since)| now.duration_since(since) >= STALL);
                    }
                    state = (snap.position, snap.paused, snap.ended);
                    let tick = Tick::of(&snap);
                    if last_emit.as_ref() != Some(&tick) {
                        send = Some(snap.clone());
                    }
                    tick
                }
                Err(_) => break,
            };
            // Logged after the snapshot guard drops: mark does file IO.
            if let Some(at) = first_frame {
                crate::playback_log::mark(format!("first frame at {at:.2}s"));
            }
            // No frame within the deadline: fail the play with a source
            // error instead of an endless loading screen. Applies even when
            // the reopen budget refuses (position still near zero).
            if !started
                && opened_at.is_some_and(|at| at.elapsed() >= FIRST_FRAME_DEADLINE)
                && let Ok(mut snap) = snapshot.lock()
                && snap.error.is_none()
                && snap.playing
            {
                snap.buffering = false;
                snap.error = Some("The stream stopped responding.".into());
                crate::playback_log::mark("first frame deadline passed, source declared dead");
                let _ = mpv.command("stop", &[]);
            }
            if stalled {
                if reopen(&recovery, &mpv, &snapshot, &url) == Reopen::Reloading {
                    crate::playback_log::mark("picture frozen, reopened the stream");
                    frozen = None;
                    waiting_since = None;
                } else if let Ok(mut snap) = snapshot.lock()
                    && snap.error.is_none()
                    && recovery.lock().is_ok_and(|budget| budget.attempts >= RECOVER_LIMIT)
                {
                    // Out of retries: say so, so the UI offers another source
                    // instead of spinning forever.
                    snap.buffering = false;
                    snap.error = Some("The stream stopped responding.".into());
                }
            }
            if let Some(snap) = &send {
                last_emit = Some(tick);
                let _ = app.emit("player:tick", snap);
            }
            // Save every 5s, but only when the picture moved: a paused player
            // was rewriting the same row ten times a minute.
            if ticks.is_multiple_of(10) {
                let due = match last_saved {
                    Some((position, paused, ended)) => {
                        (state.0 - position).abs() > 0.5 || state.1 != paused || state.2 != ended
                    }
                    None => true,
                };
                if due {
                    last_saved = Some(state);
                    let session = match session.lock() {
                        Ok(guard) => guard.clone(),
                        Err(_) => None,
                    };
                    let snap = match send {
                        Some(snap) => snap,
                        None => match snapshot.lock() {
                            Ok(snap) => snap.clone(),
                            Err(_) => continue,
                        },
                    };
                    persist(&app, &snap, session.as_ref());
                }
            }
        }
        // Runs for the core's whole life; the final save for a play happens
        // in kill/Drop, as before, so nothing is lost at the boundary.
    });
}

fn progress_item(session: &PlaybackSession, snap: &Snapshot) -> db::ProgressItem {
    db::ProgressItem {
        key: session.key.clone(),
        meta_id: session.meta_id.clone(),
        media_type: session.media_type.clone(),
        name: session.name.clone(),
        poster: session.poster.clone(),
        background: session.background.clone(),
        season: session.season,
        episode: session.episode,
        episode_title: session.episode_title.clone(),
        position: snap.position,
        duration: snap.duration,
        updated_at: db::now(),
    }
}

/// A Cloud-tab session keys rows by `cloud:<id>`; those never belong in
/// Duvy's tables. A main-app session playing a Drive copy (tt/tmdb meta id)
/// dual-writes so the main Home Continue Watching shows it like any source.
fn dual_write_progress(session: &PlaybackSession) -> bool {
    session.cloud_id.is_some() && !session.meta_id.starts_with("cloud:")
}

fn persist(app: &AppHandle, snap: &Snapshot, session: Option<&PlaybackSession>) {
    let Some(session) = session else { return };
    // Cloud sessions own their Cloud progress. Sessions started from the
    // main app (a real meta id) also feed Duvy's progress, so the title
    // shows up in the main Home Continue Watching like any other source.
    if let Some(cloud_id) = session.cloud_id {
        if snap.duration > 0.0 && snap.position > 5.0 {
            let state = app.state::<AppState>();
            let conn = state.db.conn();
            let _ = crate::cloud::playback::save_progress(
                &conn,
                cloud_id,
                snap.position,
                snap.duration,
            );
            if dual_write_progress(session) && crate::settings::load_cached(&state).track_progress
            {
                let item = progress_item(session, snap);
                let watched = snap.position / snap.duration >= db::FINISHED_AT;
                let _ = db::save_playback(&conn, &item, watched);
            }
        }
        return;
    }
    if session.key.is_empty() || snap.duration <= 0.0 || snap.position <= 5.0 {
        return;
    }
    let state = app.state::<AppState>();
    let settings = crate::settings::load_cached(&state);
    if !settings.track_progress {
        return;
    }
    let conn = state.db.conn();
    // Keep the row at completion: it carries the name, poster and episode the
    // Watched list shows. Continue watching excludes >=90% rows on its own.
    let item = progress_item(session, snap);
    let watched = snap.position / snap.duration >= db::FINISHED_AT;
    let _ = db::save_playback(&conn, &item, watched);
}

#[cfg(test)]
mod tests {
    use super::{
        RECOVER_GAP, Recovery, Snapshot, back_cache, bool_value, color_value, dual_write_progress,
        ended_early, forward_cache, number_value, parse_chapters, parse_tracks, preferred_sub,
        reopen_position, stale_external_subs, validate_media_url,
    };
    use crate::models::PlaybackSession;
    use serde_json::json;
    use std::time::Instant;

    #[test]
    fn cloud_sessions_dual_write_only_with_a_real_meta_id() {
        let mut session = PlaybackSession {
            key: "tt29929539:1:1".into(),
            meta_id: "tt29929539".into(),
            cloud_id: Some(42),
            ..PlaybackSession::default()
        };
        assert!(dual_write_progress(&session), "main-app Drive play feeds Duvy progress");
        session.meta_id = "cloud:42".into();
        assert!(!dual_write_progress(&session), "Cloud-tab sessions stay Cloud-only");
        session.meta_id = "tt29929539".into();
        session.cloud_id = None;
        assert!(!dual_write_progress(&session));
    }

    #[test]
    fn the_embedded_subtitle_in_our_language_is_the_one_turned_on() {
        let subs = parse_tracks(&json!([
            { "type": "sub", "id": 3, "lang": "fre", "external": false },
            { "type": "sub", "id": 4, "lang": "eng", "external": false },
            { "type": "sub", "id": 9, "lang": "eng", "external": true },
        ]))
        .1;
        // The English one, not the French one, and never an external file.
        assert_eq!(preferred_sub(&subs, "eng"), Some(4));
        assert_eq!(preferred_sub(&subs, "en-GB"), Some(4));
        // Untagged tracks are still found by the language in their title.
        let untagged = parse_tracks(&json!([
            { "type": "sub", "id": 5, "title": "English SDH", "external": false },
        ]))
        .1;
        assert_eq!(preferred_sub(&untagged, "eng"), Some(5));
        // Nothing to pick when the file carries no such track.
        assert_eq!(preferred_sub(&subs, "hin"), None);
        // A plain track beats an SDH one in the same language.
        let mixed = parse_tracks(&json!([
            { "type": "sub", "id": 6, "lang": "eng", "title": "English SDH", "external": false },
            { "type": "sub", "id": 7, "lang": "eng", "external": false },
        ]))
        .1;
        assert_eq!(preferred_sub(&mixed, "eng"), Some(7));
        // Language order wins over track order.
        assert_eq!(preferred_sub(&subs, "fre,eng"), Some(3));
    }

    #[test]
    fn switching_subtitles_drops_only_stale_external_tracks() {
        let (_, subs, _, _) = parse_tracks(&json!([
            { "type": "sub", "id": 1, "lang": "eng", "external": false },
            { "type": "sub", "id": 2, "lang": "eng", "title": "English", "external": true },
            { "type": "sub", "id": 3, "lang": "spa", "title": "Spanish", "external": true },
        ]));
        // Off and embedded picks clear every addon/file track.
        assert_eq!(stale_external_subs(&subs, None), vec![2, 3]);
        assert_eq!(stale_external_subs(&subs, Some(1)), vec![2, 3]);
        // The live external track stays; its siblings go.
        assert_eq!(stale_external_subs(&subs, Some(3)), vec![2]);
    }

    #[test]
    fn a_stall_is_reopened_a_few_times_then_left_alone() {
        let mut budget = Recovery::default();
        assert!(budget.allow());
        // A second reload in the same moment would be a reload loop.
        assert!(!budget.allow());
        // Once the gap has passed, the retries resume up to the limit.
        budget.last = Some(Instant::now() - RECOVER_GAP);
        assert!(budget.allow());
        budget.last = Some(Instant::now() - RECOVER_GAP);
        assert!(budget.allow());
        // Out of attempts: a source that keeps dying gets the failure card.
        budget.last = Some(Instant::now() - RECOVER_GAP);
        assert!(!budget.allow());
    }

    #[test]
    fn an_eof_short_of_the_duration_is_a_dropped_stream() {
        let at = |position: f64, duration: f64| Snapshot {
            position,
            duration,
            ..Default::default()
        };
        // The Covenant died at 2675s of 7383s.
        assert!(ended_early(&at(2675.0, 7383.0)));
        assert!(!ended_early(&at(7300.0, 7383.0)));
        // A live stream has no duration to compare against.
        assert!(!ended_early(&at(10.0, 0.0)));
    }

    #[test]
    fn a_stream_is_reopened_only_where_it_is_worth_it() {
        let at = |position: f64, duration: f64| Snapshot {
            position,
            duration,
            ..Default::default()
        };
        assert_eq!(reopen_position(&at(600.0, 3000.0)), Some(600.0));
        // A live stream has no duration: the playhead is all there is.
        assert_eq!(reopen_position(&at(600.0, 0.0)), Some(600.0));
        // Never started, or already in the credits: reopening would loop.
        assert_eq!(reopen_position(&at(2.0, 3000.0)), None);
        assert_eq!(reopen_position(&at(2990.0, 3000.0)), None);
    }

    #[test]
    fn cache_limits_accept_time_and_size_units() {
        assert_eq!(forward_cache(256, "mb"), (256, None));
        assert_eq!(forward_cache(2, "gb"), (2048, None));
        assert_eq!(forward_cache(2, "min"), (960, Some(120)));
        assert_eq!(forward_cache(0, "gb"), (1024, None));
        assert_eq!(back_cache(45, "sec"), 45);
        assert_eq!(back_cache(3, "min"), 180);
        assert_eq!(back_cache(1, "gb"), 1024);
        assert_eq!(back_cache(99_999, "gb"), 65_536);
    }

    #[test]
    fn media_urls_must_be_http_https_or_file() {
        assert!(validate_media_url("https://cdn.example/movie.mkv").is_ok());
        assert!(validate_media_url("http://cdn.example/movie.mkv").is_ok());
        assert!(validate_media_url("magnet:?xt=urn:btih:abc").is_err());
        assert!(validate_media_url("   ").is_err());
        assert!(validate_media_url("movie.mkv").is_err());
    }

    /// A real file with the extension a picker would return.
    fn temp_file(ext: &str) -> std::path::PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("duvy-media-{nanos}.{ext}"));
        std::fs::write(&path, b"x").unwrap();
        path
    }

    #[test]
    fn a_path_a_picker_returns_is_playable() {
        for ext in ["mkv", "mp4", "srt"] {
            let path = temp_file(ext);
            assert!(validate_media_url(&path.to_string_lossy()).is_ok(), "{ext}");
            let url = url::Url::from_file_path(&path).unwrap().to_string();
            assert!(validate_media_url(&url).is_ok(), "{ext} as file URL");
            let _ = std::fs::remove_file(path);
        }
    }

    #[test]
    fn paths_outside_the_picker_filters_are_rejected() {
        let path = temp_file("txt");
        assert!(validate_media_url(&path.to_string_lossy()).is_err());
        let _ = std::fs::remove_file(path);
        assert!(validate_media_url(r"C:\Windows\System32\drivers\etc\hosts").is_err());
        assert!(validate_media_url(r"C:\Movies\missing.mkv").is_err());
    }

    #[test]
    fn network_and_device_paths_are_rejected() {
        assert!(validate_media_url(r"\\server\share\movie.mkv").is_err());
        assert!(validate_media_url("//server/share/movie.mkv").is_err());
        assert!(validate_media_url(r"\\?\C:\movie.mkv").is_err());
        assert!(validate_media_url("file://server/share/movie.mkv").is_err());
    }

    #[test]
    fn subtitle_values_are_validated() {
        let color = json!("#a1b2c3");
        assert_eq!(color_value(Some(&color), "c").unwrap(), "#a1b2c3");
        let with_alpha = json!("#80000000");
        assert!(color_value(Some(&with_alpha), "c").is_ok());
        assert!(color_value(Some(&json!("red")), "c").is_err());
        assert!(color_value(None, "c").is_err());

        let delay = json!(-0.4);
        assert_eq!(number_value(Some(&delay), "d").unwrap(), -0.4);
        assert!(number_value(Some(&json!("0.4")), "d").is_err());
        assert!(number_value(None, "d").is_err());

        let bold = json!(true);
        assert!(bool_value(Some(&bold), "b").unwrap());
        assert!(bool_value(Some(&json!("true")), "b").is_err());
        assert!(bool_value(None, "b").is_err());
    }

    #[test]
    fn audio_tracks_get_language_titles_and_details() {
        let value = json!([
            {
                "type": "audio",
                "id": 1,
                "lang": "eng",
                "title": "Surround",
                "codec": "eac3",
                "demux-channels": "5.1",
                "demux-channel-count": 6,
                "selected": true
            },
            {
                "type": "audio",
                "id": 2,
                "lang": "hin",
                "title": "Dubbed",
                "codec": "ac3",
                "demux-channels": "stereo",
                "demux-channel-count": 2
            },
            { "type": "audio", "id": 3, "lang": "jpn", "codec": "aac" },
            { "type": "sub", "id": 4, "lang": "eng", "title": "English SDH" }
        ]);
        let (audio, subs, active_audio, active_sub) = parse_tracks(&value);
        assert_eq!(active_audio, Some(1));
        assert_eq!(active_sub, None);
        assert_eq!(audio.len(), 3);
        assert_eq!(audio[0].label, "English (Surround)");
        assert_eq!(
            audio[0].details.as_deref(),
            Some("5.1 · Dolby Digital Plus")
        );
        assert_eq!(audio[1].label, "Hindi (Dubbed)");
        assert_eq!(audio[1].details.as_deref(), Some("Stereo · Dolby Digital"));
        assert_eq!(audio[2].label, "Japanese");
        assert_eq!(audio[2].details.as_deref(), Some("AAC"));
        assert_eq!(subs.len(), 1);
        assert_eq!(subs[0].label, "English SDH");
        assert_eq!(subs[0].details, None);
    }

    #[test]
    fn unnamed_tracks_still_get_a_readable_label() {
        let value = json!([{ "type": "audio", "id": 7 }, { "type": "sub", "id": 9 }]);
        let (audio, subs, _, _) = parse_tracks(&value);
        assert_eq!(audio[0].label, "Audio 1");
        assert_eq!(subs[0].label, "Subtitle 1");
    }

    #[test]
    fn chapters_parse_time_and_title() {
        let value = json!([
            { "time": 0.0, "title": "Opening" },
            { "time": 632.5, "title": "" },
            { "time": "nope", "title": "Broken" }
        ]);
        let chapters = parse_chapters(&value);
        assert_eq!(chapters.len(), 2);
        assert_eq!(chapters[0].title.as_deref(), Some("Opening"));
        assert_eq!(chapters[1].start, 632.5);
        assert_eq!(chapters[1].title, None);
    }
}
