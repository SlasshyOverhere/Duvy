//! Stream normalisation: turn loose addon strings into sorted, comparable rows.
//!
//! Addons report quality inside free-form titles, so this module does the
//! parsing once, in Rust, instead of re-parsing strings in the UI.

use crate::addons::Stream;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct StreamOption {
    pub addon: String,
    pub name: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub url: Option<String>,
    pub info_hash: Option<String>,
    pub file_idx: Option<i64>,
    pub external_url: Option<String>,
    pub quality: String,
    pub size: Option<String>,
    pub size_bytes: Option<u64>,
    pub seeders: Option<i64>,
    pub languages: Vec<String>,
    pub badges: Vec<String>,
    pub cached: bool,
    pub playable: bool,
    pub score: i64,
    /// Playback headers a local scraper attached (Referer, User-Agent, ...).
    /// Addon rows carry none.
    pub headers: Option<BTreeMap<String, String>>,
}

const LANG_TOKENS: &[(&str, &str)] = &[
    ("MULTI", "Multi"),
    ("ENG", "English"),
    ("EN", "English"),
    ("HIN", "Hindi"),
    ("TAM", "Tamil"),
    ("TEL", "Telugu"),
    ("MAL", "Malayalam"),
    ("KAN", "Kannada"),
    ("BEN", "Bengali"),
    ("MAR", "Marathi"),
    ("PUN", "Punjabi"),
    ("SPA", "Spanish"),
    ("ESP", "Spanish"),
    ("LAT", "Latino"),
    ("FRE", "French"),
    ("FRA", "French"),
    ("VF", "French"),
    ("VOSTFR", "VOSTFR"),
    ("GER", "German"),
    ("DEU", "German"),
    ("ITA", "Italian"),
    ("JPN", "Japanese"),
    ("KOR", "Korean"),
    ("CHI", "Chinese"),
    ("RUS", "Russian"),
    ("ARA", "Arabic"),
    ("TUR", "Turkish"),
    ("POL", "Polish"),
    ("DUT", "Dutch"),
    ("NLD", "Dutch"),
    ("POR", "Portuguese"),
    ("PTB", "Portuguese"),
    ("SWE", "Swedish"),
    ("NOR", "Norwegian"),
    ("DAN", "Danish"),
    ("FIN", "Finnish"),
    ("HUN", "Hungarian"),
    ("CZE", "Czech"),
    ("UKR", "Ukrainian"),
    ("HEB", "Hebrew"),
    ("THA", "Thai"),
    ("VIE", "Vietnamese"),
    ("IND", "Indonesian"),
];

const QUALITY_TOKENS: &[(&str, &str, i64)] = &[
    ("REMUX", "REMUX", 18),
    ("BLURAY", "BluRay", 10),
    ("BLU-RAY", "BluRay", 10),
    ("WEB-DL", "WEB-DL", 8),
    ("WEBDL", "WEB-DL", 8),
    ("WEBRIP", "WEBRip", 6),
    ("WEB", "WEB", 5),
    ("HDTV", "HDTV", 3),
    ("DVDRIP", "DVDRip", 1),
    ("HDR", "HDR", 0),
    ("DOLBYVISION", "DV", 0),
    (" DV ", "DV", 0),
    ("ATMOS", "Atmos", 0),
    ("DDP", "DDP", 0),
    ("DD+", "DDP", 0),
    ("TRUEHD", "TrueHD", 0),
    ("X265", "x265", 0),
    ("HEVC", "HEVC", 0),
    ("X264", "x264", 0),
    ("10BIT", "10-bit", 0),
];

/// Detect a display quality label from arbitrary addon text.
fn detect_quality(text: &str) -> (String, i64) {
    let upper = text.to_uppercase();
    // Rips are matched as whole words: "Scam 1992" is not a cam rip.
    let ripped = upper
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|token| {
            matches!(
                token,
                "CAM" | "CAMRIP" | "HQCAM" | "HDCAM" | "TELESYNC" | "TS" | "HDTS"
            )
        });
    // A cam rip stays a cam rip whatever resolution it claims.
    if ripped {
        return ("CAM".to_string(), -40);
    }
    let (label, weight) =
        if upper.contains("2160P") || upper.contains("4K") || upper.contains("UHD") {
            ("4K".to_string(), 50)
        } else if upper.contains("1080P") {
            ("1080p".to_string(), 40)
        } else if upper.contains("720P") {
            ("720p".to_string(), 26)
        } else if upper.contains("480P") || upper.contains("360P") {
            ("480p".to_string(), 12)
        } else if ripped {
            ("CAM".to_string(), -40)
        } else {
            ("Auto".to_string(), 20)
        };

    if label == "CAM" || label == "Auto" {
        return (label, weight);
    }
    let tokens: Vec<&str> = upper
        .split(|c: char| !c.is_ascii_alphanumeric())
        .collect();
    let bonus = QUALITY_TOKENS
        .iter()
        .filter(|(token, _, _)| {
            // " DV " misses dot-separated names like Movie.2160p.DV.WEB-DL.
            if *token == " DV " {
                tokens.contains(&"DV")
            } else {
                upper.contains(token)
            }
        })
        .map(|(_, _, w)| *w)
        .max()
        .unwrap_or(0);
    (label, weight + bonus)
}

/// Pull a human-readable size such as "1.4 GB" out of a description.
fn find_size(text: &str) -> Option<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    for (index, word) in words.iter().enumerate() {
        let cleaned = word.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.');
        let upper = cleaned.to_uppercase();
        for unit in ["TB", "GB", "MB"] {
            if let Some(number) = upper.strip_suffix(unit) {
                if !number.is_empty() && number.parse::<f64>().is_ok() {
                    return Some(format!("{} {}", number, unit));
                }
                // Handle "1.4 GB" where the unit is a separate word.
                if number.is_empty()
                    && let Some(prev) = index.checked_sub(1).and_then(|i| words.get(i))
                {
                    let prev = prev.trim_matches(|c: char| !c.is_ascii_digit() && c != '.');
                    if prev.parse::<f64>().is_ok() {
                        return Some(format!("{} {}", prev, unit));
                    }
                }
            }
        }
    }
    None
}

/// Pull a seeder count from common emoji / text forms.
fn find_seeders(text: &str) -> Option<i64> {
    let normalised = text.replace(['\u{1F464}', '\u{1F465}'], "seeders:");
    let lower = normalised.to_lowercase();
    for marker in ["seeders:", "seeds:", "seeders ", "👤"] {
        if let Some(pos) = lower.find(marker) {
            let rest = &lower[pos + marker.len()..];
            let digits: String = rest
                .trim_start_matches([' ', ':', '=', '\u{1F464}'])
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(value) = digits.parse::<i64>() {
                return Some(value);
            }
        }
    }
    None
}

fn detect_languages(text: &str) -> Vec<String> {
    let mut tokens: Vec<String> = text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| t.to_uppercase())
        .collect();
    // "MULTi" style spellings.
    tokens = tokens
        .into_iter()
        .map(|t| {
            if t.starts_with("MULTI") {
                "MULTI".to_string()
            } else {
                t
            }
        })
        .collect();

    let mut found: Vec<String> = Vec::new();
    for (token, label) in LANG_TOKENS {
        if tokens.iter().any(|t| t == token) && !found.iter().any(|f| f == label) {
            found.push((*label).to_string());
        }
    }
    found.truncate(4);
    found
}

fn detect_badges(text: &str) -> Vec<String> {
    let upper = text.to_uppercase();
    let mut badges: Vec<String> = Vec::new();
    for (token, label, _) in QUALITY_TOKENS {
        if matches!(
            *label,
            "HDR" | "DV" | "Atmos" | "DDP" | "TrueHD" | "x265" | "HEVC" | "10-bit"
        ) && upper.contains(token)
            && !badges.iter().any(|b| b == label)
        {
            badges.push((*label).to_string());
        }
    }
    if upper.contains("REMUX") && !badges.iter().any(|b| b == "REMUX") {
        badges.insert(0, "REMUX".into());
    }
    badges.truncate(4);
    badges
}

/// `behaviorHints.videoSize` is bytes. Addons print sizes in binary units, so
/// the badge uses the same base and matches the filename beside it.
fn format_bytes(bytes: u64) -> String {
    let gb = bytes as f64 / 1_073_741_824.0;
    if gb >= 1.0 {
        format!("{gb:.1} GB")
    } else {
        format!("{:.0} MB", bytes as f64 / 1_048_576.0)
    }
}

fn video_size(stream: &Stream) -> Option<u64> {
    stream
        .behavior_hints
        .as_ref()?
        .get("videoSize")?
        .as_u64()
        .filter(|value| *value > 0)
}

/// `xt=urn:btih:<hash>` from a magnet link.
fn magnet_hash(url: &str) -> Option<String> {
    let lower = url.to_ascii_lowercase();
    if !lower.starts_with("magnet:") {
        return None;
    }
    let start = lower.find("urn:btih:")? + "urn:btih:".len();
    let hash: String = url[start..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect();
    (!hash.is_empty()).then_some(hash)
}

/// Headers mpv must never be handed: they steer the request itself.
const FORBIDDEN_HEADERS: &[&str] = &["host", "content-length", "connection", "transfer-encoding"];

fn header_pair_ok(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 64
        && !key.chars().any(|c| c.is_control() || c == ':' || c == ' ')
        && !FORBIDDEN_HEADERS.contains(&key.to_ascii_lowercase().as_str())
}

fn sanitize_pairs<'a>(pairs: impl Iterator<Item = (&'a str, String)>) -> Option<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for (key, value) in pairs {
        if out.len() >= 20 {
            break;
        }
        if !header_pair_ok(key) || value.len() > 2048 || value.contains(['\r', '\n']) {
            continue;
        }
        out.insert(key.to_string(), value);
    }
    (!out.is_empty()).then_some(out)
}

/// Scraper playback headers from untrusted JSON: string values only.
pub fn sanitize_headers(value: Option<&Value>) -> Option<BTreeMap<String, String>> {
    let object = value?.as_object()?;
    sanitize_pairs(object.iter().filter_map(|(key, entry)| {
        entry.as_str().map(|text| (key.as_str(), text.to_string()))
    }))
}

/// The same caps applied to a header map the UI sends back for playback.
pub fn sanitize_header_map(
    value: Option<&BTreeMap<String, String>>,
) -> Option<BTreeMap<String, String>> {
    sanitize_pairs(value?.iter().map(|(key, entry)| (key.as_str(), entry.clone())))
}

/// mpv's `http-header-fields` value: comma-joined `Key: Value` pairs. A value
/// holding a comma cannot be told apart from the separator, so it is dropped.
pub fn http_header_fields(headers: &BTreeMap<String, String>) -> String {
    headers
        .iter()
        .filter(|(_, value)| !value.contains(','))
        .map(|(key, value)| format!("{key}: {value}"))
        .collect::<Vec<_>>()
        .join(",")
}

pub fn normalize(addon: &str, stream: Stream) -> StreamOption {
    normalize_inner(addon, stream, "", None, None)
}

fn normalize_inner(
    addon: &str,
    stream: Stream,
    extra_text: &str,
    size_bytes_override: Option<u64>,
    size_text_override: Option<String>,
) -> StreamOption {
    let combined = format!(
        "{} {} {} {}",
        stream.name.as_deref().unwrap_or_default(),
        stream.title.as_deref().unwrap_or_default(),
        stream.description.as_deref().unwrap_or_default(),
        extra_text
    );

    let (quality, mut score) = detect_quality(&combined);
    let size_bytes = size_bytes_override.or_else(|| video_size(&stream));
    let size = size_bytes
        .map(format_bytes)
        .or_else(|| find_size(&combined))
        .or(size_text_override);
    let seeders = find_seeders(&combined);
    let languages = detect_languages(&combined);
    let badges = detect_badges(&combined);
    let lower = combined.to_lowercase();
    // "Instant" only means cached next to a debrid provider name; a film
    // titled Instant Family is not a cache hit.
    let instant_cached = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|t| t == "instant")
        && ["premiumize", "real-debrid", "realdebrid", "alldebrid", "torbox", "debrid"]
            .iter()
            .any(|provider| lower.contains(provider));
    let cached = combined.contains('\u{26A1}')
        || lower.contains("cached")
        || instant_cached
        || combined.contains("[RD+]")
        || combined.contains("[AD+]");

    if cached {
        score += 24;
    }
    if let Some(seeders) = seeders {
        score += (seeders as f64).sqrt().min(12.0) as i64;
    }
    if quality == "4K" {
        score += 6;
    }

    let url = stream.url;
    // A magnet/hash row stays playable: debrid turns it into a direct link.
    let magnet = url.as_deref().is_some_and(|u| {
        u.get(..7)
            .is_some_and(|p| p.eq_ignore_ascii_case("magnet:"))
    });
    let info_hash = stream
        .info_hash
        .or_else(|| url.as_deref().and_then(magnet_hash));
    let playable = magnet
        || info_hash.is_some()
        || url.as_deref().is_some_and(|u| {
            (u.starts_with("http://") || u.starts_with("https://"))
                && !crate::addons::outbound_url_blocked(u)
        });

    StreamOption {
        addon: addon.to_string(),
        name: stream.name,
        title: stream.title,
        description: stream.description,
        url,
        info_hash,
        file_idx: stream.file_idx,
        external_url: stream.external_url,
        quality,
        size,
        size_bytes,
        seeders,
        languages,
        badges,
        cached,
        playable,
        score,
        headers: sanitize_headers(stream.headers.as_ref()),
    }
}

fn raw_text(raw: &Value, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|key| raw.get(*key))
        .and_then(|value| match value {
            Value::String(text) => {
                let text = text.trim();
                (!text.is_empty()).then(|| text.to_string())
            }
            Value::Number(number) => Some(number.to_string()),
            _ => None,
        })
}

/// One Nuvio scraper result (`{name, title, url, quality, size, headers}`),
/// mapped onto the same row an addon stream becomes. `None` when the record
/// carries nothing playable.
pub fn normalize_scraper(label: &str, raw: &Value) -> Option<StreamOption> {
    let mut url = raw_text(raw, &["url"])?;
    // Some providers glue their site URL in front of a magnet link; the magnet
    // itself is the playable part.
    if let Some(at) = url.find("magnet:")
        && at > 0
    {
        url = url[at..].to_string();
    }
    if url.len() > 8192 {
        return None;
    }
    let quality = raw_text(raw, &["quality"]).unwrap_or_default();
    let (size_bytes, size_text) = match raw.get("size") {
        Some(Value::Number(number)) => (
            number.as_u64().filter(|value| *value > 0),
            None,
        ),
        Some(Value::String(text)) => {
            let text = text.trim();
            let keep = !text.is_empty()
                && !text.eq_ignore_ascii_case("unknown")
                && text.len() <= 24;
            (None, keep.then(|| text.to_string()))
        }
        _ => (None, None),
    };
    let stream = Stream {
        name: raw_text(raw, &["name", "provider"]),
        title: raw_text(raw, &["title"]),
        description: raw_text(raw, &["description"]),
        url: Some(url),
        info_hash: raw_text(raw, &["infoHash", "info_hash"]),
        file_idx: raw.get("fileIdx").and_then(Value::as_i64),
        external_url: raw_text(raw, &["externalUrl", "external_url"]),
        headers: raw.get("headers").cloned(),
        ..Default::default()
    };
    Some(normalize_inner(label, stream, &quality, size_bytes, size_text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_quality_and_size() {
        let (quality, _) = detect_quality("[Torrentio] Movie 2160p HDR BluRay");
        assert_eq!(quality, "4K");
        assert_eq!(find_size("💾 12.4 GB ⚡"), Some("12.4 GB".into()));
        assert_eq!(find_size("Size: 900 MB"), Some("900 MB".into()));
    }

    #[test]
    fn detects_seeders() {
        assert_eq!(find_seeders("👤 124 💾 1.2 GB"), Some(124));
        assert_eq!(find_seeders("Seeders: 8"), Some(8));
        assert_eq!(find_seeders("nothing here"), None);
    }

    #[test]
    fn marks_direct_urls_playable() {
        let direct = Stream {
            url: Some("https://cdn.example/movie.mkv".into()),
            name: Some("Provider".into()),
            ..Default::default()
        };
        assert!(normalize("A", direct).playable);

        let torrent = Stream {
            info_hash: Some("abc123".into()),
            name: Some("Torrent".into()),
            ..Default::default()
        };
        let option = normalize("A", torrent);
        assert!(option.playable);
        assert!(option.info_hash.is_some());

        let magnet = Stream {
            url: Some(
                "magnet:?xt=urn:btih:cab507494d02ebb1178b38f2e9d7be299c86b862&dn=film".into(),
            ),
            ..Default::default()
        };
        let option = normalize("A", magnet);
        assert!(option.playable);
        assert_eq!(
            option.info_hash.as_deref(),
            Some("cab507494d02ebb1178b38f2e9d7be299c86b862")
        );

        let local = Stream {
            url: Some("file:///C:/movie.mkv".into()),
            ..Default::default()
        };
        assert!(!normalize("A", local).playable);

        // Internal literal addresses are not playable even though mpv would fetch them.
        let internal = Stream {
            url: Some("http://169.254.169.254/latest/meta-data".into()),
            ..Default::default()
        };
        assert!(!normalize("A", internal).playable);
    }

    #[test]
    fn ranks_cached_1080_above_cam() {
        let good = normalize(
            "A",
            Stream {
                url: Some("https://x/y.mp4".into()),
                name: Some("1080p WEB-DL ⚡ cached".into()),
                ..Default::default()
            },
        );
        let bad = normalize(
            "A",
            Stream {
                url: Some("https://x/z.mp4".into()),
                name: Some("CAM".into()),
                ..Default::default()
            },
        );
        assert!(good.score > bad.score);
    }

    #[test]
    fn prefers_behavior_hint_size() {
        let stream = Stream {
            url: Some("https://x/y.mp4".into()),
            title: Some("Movie 1080p\n👤 12 💾 1.2 GB".into()),
            behavior_hints: Some(serde_json::json!({ "videoSize": 19_170_000_000u64 })),
            ..Default::default()
        };
        let option = normalize("A", stream);
        assert_eq!(option.size.as_deref(), Some("17.9 GB"));
        assert_eq!(option.size_bytes, Some(19_170_000_000));
        assert_eq!(
            option.title.as_deref(),
            Some("Movie 1080p\n\u{1F464} 12 \u{1F4BE} 1.2 GB")
        );
    }

    #[test]
    fn scraper_rows_keep_headers_and_quality() {
        let raw = serde_json::json!({
            "name": "HDHub4u HubCloud",
            "title": "Fight Club (1999)",
            "url": "https://cdn.example/fight.mkv",
            "quality": "1080p",
            "size": "1.4 GB",
            "headers": { "Referer": "https://hdhub4u.example/", "User-Agent": "UA/1.0", "Host": "evil.example" },
            "provider": "hdhub4u"
        });
        let option = normalize_scraper("HDHub4u", &raw).expect("row");
        assert_eq!(option.addon, "HDHub4u");
        assert_eq!(option.quality, "1080p");
        assert_eq!(option.size.as_deref(), Some("1.4 GB"));
        assert!(option.playable);
        let headers = option.headers.expect("headers");
        assert_eq!(headers.get("Referer").map(String::as_str), Some("https://hdhub4u.example/"));
        // Host steering never reaches playback.
        assert!(!headers.contains_key("Host"));
        assert_eq!(http_header_fields(&headers), "Referer: https://hdhub4u.example/,User-Agent: UA/1.0");

        let numeric = normalize_scraper(
            "X",
            &serde_json::json!({ "url": "https://x/y.mp4", "quality": "4K", "size": 2_147_483_648u64 }),
        )
        .expect("row");
        assert_eq!(numeric.size_bytes, Some(2_147_483_648));
        assert_eq!(numeric.quality, "4K");

        assert!(normalize_scraper("X", &serde_json::json!({ "name": "no url" })).is_none());
        assert!(normalize_scraper("X", &serde_json::json!({ "url": "file:///etc/passwd" })).is_some());
        let local = normalize_scraper("X", &serde_json::json!({ "url": "file:///etc/passwd" })).unwrap();
        assert!(!local.playable);
    }

    // Titles from addons are arbitrary Unicode; parsing one must never slice a
    // string mid-character.
    #[test]
    fn seeders_handles_unicode_titles() {
        assert_eq!(super::find_seeders("👤 1234"), Some(1234));
        assert_eq!(super::find_seeders("★★★★ 720p seeders: 88"), Some(88));
        assert_eq!(super::find_seeders("日本語のタイトル"), None);
    }

    // A title that merely contains "cam" is not a cam rip.
    #[test]
    fn cam_detection_needs_the_whole_word() {
        assert_eq!(detect_quality("Scam 1992 WEB-DL").0, "Auto");
        assert_eq!(detect_quality("Camelot 2011").0, "Auto");
        assert_eq!(detect_quality("Movie.2024.CAM.x264").0, "CAM");
        assert_eq!(detect_quality("Movie.2024.HDCAM").0, "CAM");
        assert_eq!(detect_quality("Movie 2024 TS").0, "CAM");
    }
}
