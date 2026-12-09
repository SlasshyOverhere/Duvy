//! Filename parsing for Cloud entries: title, year, season and episode.
//!
//! Ported in spirit from SlasshyVault's `media_manager.rs`, without its regex
//! dependency: markers are found by scanning ASCII runs, then the title is
//! cleaned of release tags with a token list.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MediaKind {
    Movie,
    Episode,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedMedia {
    pub kind: MediaKind,
    pub title: String,
    pub year: Option<i64>,
    pub season: Option<i64>,
    pub episode: Option<i64>,
    pub episode_end: Option<i64>,
}

impl ParsedMedia {
    fn movie(title: String, year: Option<i64>) -> Self {
        Self {
            kind: MediaKind::Movie,
            title,
            year,
            season: None,
            episode: None,
            episode_end: None,
        }
    }

    /// Whether this is a TV episode with enough numbers to index it.
    pub(crate) fn is_indexable_episode(&self) -> bool {
        self.kind == MediaKind::Episode && self.season.is_some() && self.episode.is_some()
    }

    /// The display label `S01E02` (or `S01E02-E04`).
    pub(crate) fn episode_label(&self) -> String {
        let season = self.season.unwrap_or(1);
        let episode = self.episode.unwrap_or(0);
        match self.episode_end {
            Some(end) => format!("S{season:02}E{episode:02}-E{end:02}"),
            None => format!("S{season:02}E{episode:02}"),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Marker {
    start: usize,
    end: usize,
    season: Option<i64>,
    episode: i64,
    episode_end: Option<i64>,
}

/// Folder names above the file, from the tracked root down to its parent.
#[derive(Debug, Default, Clone)]
struct FolderContext {
    show: Option<String>,
    year: Option<i64>,
    season: Option<i64>,
}

// ---------------------------------------------------------------------------
// Entry points
// ---------------------------------------------------------------------------

/// Plain file name, no folder context. Archive entries (P2) parse with this.
#[allow(dead_code)]
pub(crate) fn parse_file_name(name: &str) -> Option<ParsedMedia> {
    parse_with_folders(name, &[])
}

pub(crate) fn parse_with_folders(name: &str, folders: &[String]) -> Option<ParsedMedia> {
    let stem = strip_extension(name);
    // Dots and underscores are separators in release names, never title text;
    // bracket groups are tags ("[1080p]", "(2019)"), so the year inside one
    // has to become a plain token before anything is read.
    let text = stem
        .replace(['.', '_'], " ")
        .replace(['[', ']', '(', ')', '{', '}'], " ");
    let context = folder_context(folders);
    let folder_is_tv = context.season.is_some() || context.show.is_some();

    let marker = find_se_marker(&text)
        .or_else(|| find_x_marker(&text))
        .or_else(|| find_word_marker(&text))
        .or_else(|| find_loose_marker(&text, folder_is_tv));

    match marker {
        Some(marker) => {
            let (title_part, mut year) = take_year(&clean_title(&text[..marker.start]));
            if year.is_none() {
                year = take_year(&clean_title(&text[marker.end..])).1;
            }
            let title = if title_part.is_empty() || is_generic_title(&title_part) {
                context.show.clone().unwrap_or(title_part)
            } else {
                title_part
            };
            if title.is_empty() {
                return None;
            }
            let season = marker.season.or(context.season).or(Some(1));
            Some(ParsedMedia {
                kind: MediaKind::Episode,
                title,
                year: year.or(context.year),
                season,
                episode: Some(marker.episode),
                episode_end: marker.episode_end,
            })
        }
        None => {
            if let Some(season) = context.season
                && let Some(episode) = find_standalone_episode(&text)
            {
                let title = context
                    .show
                    .clone()
                    .unwrap_or_else(|| clean_title(&text));
                return Some(ParsedMedia {
                    kind: MediaKind::Episode,
                    title,
                    year: context.year,
                    season: Some(season),
                    episode: Some(episode),
                    episode_end: None,
                });
            }
            let (title, year) = take_year(&text);
            let title = clean_title(&title);
            if title.is_empty() {
                // "1917.1080p": the year was the only title there was.
                return year.map(|year| ParsedMedia::movie(year.to_string(), None));
            }
            Some(ParsedMedia::movie(title, year))
        }
    }
}

/// The grouping key for a show: lowercase, punctuation folded away, leading
/// "the" dropped so "The Bear" and "Bear" land together.
pub(crate) fn normalize_title(title: &str) -> String {
    let mut normalized = title.to_lowercase().replace('&', " and ");
    normalized = normalized.replace(['\'', '\u{2019}'], "");
    for ch in [':', ',', '-', '_', '.', '/', '\\', '+', '!', '?'] {
        normalized = normalized.replace(ch, " ");
    }
    let normalized = normalized.split_whitespace().collect::<Vec<_>>().join(" ");
    normalized
        .strip_prefix("the ")
        .unwrap_or(&normalized)
        .to_string()
}

// ---------------------------------------------------------------------------
// Episode markers
// ---------------------------------------------------------------------------

fn boundary_before(bytes: &[u8], index: usize) -> bool {
    index == 0 || !bytes[index - 1].is_ascii_alphanumeric()
}

fn read_digits(bytes: &[u8], mut index: usize, min: usize, max: usize) -> Option<(i64, usize)> {
    let start = index;
    let mut value = 0i64;
    while index < bytes.len() && bytes[index].is_ascii_digit() && index - start < max {
        value = value * 10 + i64::from(bytes[index] - b'0');
        index += 1;
    }
    (index - start >= min).then_some((value, index))
}

/// `S01E02`, `S01.E02`, `S01EP02`, `S01E02-E04`.
fn find_se_marker(text: &str) -> Option<Marker> {
    let bytes = text.as_bytes();
    for i in 0..bytes.len() {
        if !matches!(bytes[i], b's' | b'S') || !boundary_before(bytes, i) {
            continue;
        }
        let Some((season, after_season)) = read_digits(bytes, i + 1, 1, 2) else {
            continue;
        };
        let mut j = after_season;
        while j < bytes.len() && !bytes[j].is_ascii_alphanumeric() {
            j += 1;
        }
        if j >= bytes.len() || !matches!(bytes[j], b'e' | b'E') {
            continue;
        }
        let mut j = j + 1;
        if j < bytes.len() && matches!(bytes[j], b'p' | b'P') {
            j += 1;
        }
        let Some((episode, end)) = read_digits(bytes, j, 1, 3) else {
            continue;
        };
        if !(1..=100).contains(&episode) {
            continue;
        }
        let mut marker = Marker {
            start: i,
            end,
            season: Some(season),
            episode,
            episode_end: None,
        };
        // A second episode right after: `S01E02E03` or `S01E02-E03`.
        let mut tail = end;
        while tail < bytes.len() && matches!(bytes[tail], b'-' | b' ' | b'_' | b'.') {
            tail += 1;
        }
        if tail < bytes.len()
            && matches!(bytes[tail], b'e' | b'E')
            && let Some((extra, after)) = read_digits(bytes, tail + 1, 1, 3)
            && extra > episode
            && extra <= 100
        {
            marker.episode_end = Some(extra);
            marker.end = after;
        }
        return Some(marker);
    }
    None
}

/// `1x02` / `01x02`, never `1920x1080`: the season is at most two digits and
/// has to start at a word boundary.
fn find_x_marker(text: &str) -> Option<Marker> {
    let bytes = text.as_bytes();
    for i in 0..bytes.len() {
        if !bytes[i].is_ascii_digit() || !boundary_before(bytes, i) {
            continue;
        }
        let Some((season, after_season)) = read_digits(bytes, i, 1, 2) else {
            continue;
        };
        if season < 1 || !bytes.get(after_season).is_some_and(|b| matches!(b, b'x' | b'X')) {
            continue;
        }
        let Some((episode, end)) = read_digits(bytes, after_season + 1, 1, 3) else {
            continue;
        };
        if !(1..=100).contains(&episode) {
            continue;
        }
        if bytes.get(end).is_some_and(|b| b.is_ascii_alphanumeric()) {
            continue;
        }
        return Some(Marker {
            start: i,
            end,
            season: Some(season),
            episode,
            episode_end: None,
        });
    }
    None
}

fn words(text: &str) -> Vec<(usize, usize, &str)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if !bytes[i].is_ascii_alphanumeric() {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_alphanumeric() {
            i += 1;
        }
        out.push((start, i, &text[start..i]));
    }
    out
}

/// `Season 1 Episode 2`, `Season 1 Ep 2`.
fn find_word_marker(text: &str) -> Option<Marker> {
    let tokens = words(text);
    for (index, (start, _, word)) in tokens.iter().enumerate() {
        if !word.eq_ignore_ascii_case("season") {
            continue;
        }
        let Some(season) = tokens.get(index + 1).and_then(|(_, _, digits)| digits.parse().ok())
        else {
            continue;
        };
        let mut cursor = index + 2;
        while cursor < tokens.len() && cursor <= index + 4 {
            let (_, _, word) = tokens[cursor];
            if word.eq_ignore_ascii_case("episode")
                || word.eq_ignore_ascii_case("ep")
                || word.eq_ignore_ascii_case("e")
            {
                if let Some((_, ep_end, digits)) = tokens.get(cursor + 1)
                    && let Ok(episode) = digits.parse::<i64>()
                    && (1..=100).contains(&episode)
                {
                    return Some(Marker {
                        start: *start,
                        end: *ep_end,
                        season: Some(season),
                        episode,
                        episode_end: None,
                    });
                }
                break;
            }
            cursor += 1;
        }
    }
    None
}

/// A bare `E02` only when the folder already says this is TV.
fn find_loose_marker(text: &str, folder_is_tv: bool) -> Option<Marker> {
    if !folder_is_tv {
        return None;
    }
    let tokens = words(text);
    for (index, (start, end, word)) in tokens.iter().enumerate() {
        if word.eq_ignore_ascii_case("e") || word.eq_ignore_ascii_case("ep") {
            if let Some((_, ep_end, digits)) = tokens.get(index + 1)
                && let Ok(episode) = digits.parse::<i64>()
                && (1..=50).contains(&episode)
            {
                return Some(Marker {
                    start: *start,
                    end: *ep_end,
                    season: None,
                    episode,
                    episode_end: None,
                });
            }
        }
        if word.len() > 2
            && (word[..1].eq_ignore_ascii_case("e"))
            && word[1..].bytes().all(|b| b.is_ascii_digit())
            && let Ok(episode) = word[1..].parse::<i64>()
            && (1..=50).contains(&episode)
        {
            return Some(Marker {
                start: *start,
                end: *end,
                season: None,
                episode,
                episode_end: None,
            });
        }
    }
    None
}

fn find_standalone_episode(text: &str) -> Option<i64> {
    for (_, _, word) in words(text) {
        if word.len() > 3 || !word.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(number) = word.parse::<i64>() else {
            continue;
        };
        if (1..=200).contains(&number) && !looks_like_year(number) {
            return Some(number);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Titles
// ---------------------------------------------------------------------------

fn strip_extension(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => name,
    }
}

fn folder_context(folders: &[String]) -> FolderContext {
    let mut context = FolderContext::default();
    for (index, folder) in folders.iter().enumerate().rev() {
        if context.season.is_none()
            && let Some(season) = season_of_folder(folder)
        {
            context.season = Some(season);
            if let Some(show) = folders.get(index.wrapping_sub(1)) {
                let cleaned = clean_title(show);
                let (title, year) = take_year(&cleaned);
                context.show = Some(title);
                context.year = year;
            }
            continue;
        }
        if context.show.is_none() && index == folders.len().saturating_sub(1) {
            let cleaned = clean_title(folder);
            let (title, year) = take_year(&cleaned);
            if !title.is_empty() {
                context.show = Some(title);
                context.year = year;
            }
        }
    }
    context
}

fn season_of_folder(folder: &str) -> Option<i64> {
    let tokens: Vec<&str> = folder.split_whitespace().collect();
    for (index, word) in tokens.iter().enumerate() {
        let word = word.trim_matches(|c: char| !c.is_alphanumeric());
        if word.eq_ignore_ascii_case("season")
            || word.eq_ignore_ascii_case("series")
            || word.eq_ignore_ascii_case("staffel")
            || word.eq_ignore_ascii_case("saison")
        {
            if let Some(number) = tokens.get(index + 1).and_then(|n| n.parse().ok()) {
                return Some(number);
            }
        }
        // `S01`, `S01E01` (a season folder holding episodes is still a season).
        let lower = word.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix('s')
            && !rest.is_empty()
            && rest.bytes().all(|b| b.is_ascii_digit())
            && let Ok(number) = rest.parse()
        {
            return Some(number);
        }
    }
    None
}

fn looks_like_year(value: i64) -> bool {
    (1900..=2099).contains(&value)
}

/// Removes the last year-looking token and returns it. Later releases repeat
/// the year ("1917 2019"), and the last one is the release year.
fn take_year(text: &str) -> (String, Option<i64>) {
    let tokens: Vec<&str> = text.split_whitespace().collect();
    if tokens.len() == 1
        && tokens[0].len() == 4
        && tokens[0].bytes().all(|b| b.is_ascii_digit())
        && tokens[0].parse().is_ok_and(looks_like_year)
    {
        // "1917" is a film, not a year.
        return (tokens[0].to_string(), None);
    }
    let year_at = tokens.iter().rposition(|token| {
        token.len() == 4 && token.bytes().all(|b| b.is_ascii_digit()) && token.parse().is_ok_and(looks_like_year)
    });
    let year = year_at.and_then(|index| tokens[index].parse().ok());
    let kept: Vec<&str> = tokens
        .into_iter()
        .enumerate()
        .filter(|(index, _)| Some(*index) != year_at)
        .map(|(_, token)| token)
        .collect();
    (kept.join(" "), year)
}

fn is_audio_token(token: &str) -> bool {
    let token = token.to_ascii_lowercase();
    ["ddp", "dd", "dts", "aac", "ac3", "eac3", "truehd", "atmos", "flac", "mp3", "lpcm"]
        .iter()
        .any(|prefix| {
            token.strip_prefix(prefix).is_some_and(|rest| {
                rest.is_empty()
                    || rest.chars().all(|c| c.is_ascii_digit() || c == '.')
                    // Typo'd tags like "DDPA5": short alphanumeric tail with a digit.
                    || (rest.len() <= 2
                        && rest.bytes().any(|b| b.is_ascii_digit())
                        && rest.bytes().all(|b| b.is_ascii_alphanumeric()))
            })
        })
}

fn is_junk_token(token: &str) -> bool {
    const JUNK: &[&str] = &[
        // quality
        "480p", "576p", "720p", "1080p", "2160p", "4k", "8k", "uhd", "fhd", "hd", "sd", "hdr",
        "hdr10", "hdr10plus", "sdr", "dv", "dolby", "vision", "imax", "10bit", "8bit", "hi10p",
        // source
        "bluray", "bdrip", "brrip", "web", "webdl", "webrip", "hdtv", "hdcam", "cam", "pdtv",
        "dsr", "dvdrip", "dvdscr", "remux", "amzn", "nf", "netflix", "atvp", "dsnp", "hmax",
        "hulu", "hdrip", "rip",
        // codec
        "avc", "hevc", "x264", "x265", "h264", "h265", "xvid", "divx", "vc1", "av1", "mpeg",
        "mpeg2", "mpeg4", "264", "265",
        // audio
        "dts", "truehd", "atmos", "flac", "aac", "ac3", "eac3", "mp3", "lpcm", "opus", "stereo",
        "mono", "surround",
        // subtitles
        "esub", "esubs", "sub", "subs", "srt", "forced", "cc", "sdh",
        // language
        "multi", "hindi", "english", "tamil", "telugu", "spanish", "french", "german", "italian",
        "japanese", "korean", "chinese", "russian", "arabic", "portuguese", "dual", "eng",
        "hin", "jpn", "kor",
        // release
        "repack", "proper", "real", "extended", "unrated", "dc", "directors", "cut", "theatrical",
        "uncut", "edition", "special", "complete", "final", "criterion", "remastered", "restored",
        "anniversary", "ultimate",
        // groups
        "yify", "yts", "rarbg", "ettv", "eztv", "tigole", "qxr", "sparks", "pahe", "psa",
        "megusta", "fgt", "lol", "axxo",
    ];
    JUNK.contains(&token)
}

fn is_resolution(token: &str) -> bool {
    let Some((width, height)) = token.split_once('x').or_else(|| token.split_once('X')) else {
        return false;
    };
    let (Ok(width), Ok(height)) = (width.parse::<i64>(), height.parse::<i64>()) else {
        return false;
    };
    width >= 240 && height >= 240
}

fn clean_title(text: &str) -> String {
    // A trailing `-GROUP` is a release tag; cut it before the token pass so the
    // audio tail it follows ("7.1-GROUP") is cleaned as one unit.
    let mut text = text.to_string();
    if let Some((head, tail)) = text.rsplit_once('-')
        && !tail.is_empty()
        && tail.len() <= 24
        && !tail.contains(' ')
        && (tail.bytes().any(|b| b.is_ascii_digit())
            || tail.chars().all(|c| c.is_uppercase() || c.is_ascii_digit()))
    {
        text = head.to_string();
    }
    let spaced: String = text
        .chars()
        .map(|c| match c {
            '[' | ']' | '(' | ')' | '{' | '}' => ' ',
            other => other,
        })
        .collect();
    // Hyphenated release tags ("WEB-DL", "DTS-HD", "HIN-ENG-TAM") arrive as one
    // whitespace token: judge each hyphen part, drop all-junk tokens, and cut
    // the title once a junk run follows real title words (the release tail).
    let mut kept: Vec<String> = Vec::new();
    let mut junk_run = 0usize;
    let mut in_tag_tail = false;
    for token in spaced.split_whitespace() {
        let parts: Vec<&str> = token.split('-').collect();
        let compound = parts.len() > 1;
        let mut kept_parts: Vec<&str> = Vec::new();
        for part in &parts {
            let core = part.trim_matches(|c: char| !c.is_alphanumeric());
            if core.is_empty() {
                continue;
            }
            let lower = core.to_ascii_lowercase();
            let numeric = core.bytes().all(|b| b.is_ascii_digit());
            let quality = lower.len() >= 3
                && lower.ends_with('p')
                && lower[..lower.len() - 1].bytes().all(|b| b.is_ascii_digit());
            let lang_extra = matches!(
                lower.as_str(),
                "dl" | "ma" | "tam" | "tel" | "mal" | "kan" | "ben" | "mar" | "guj" | "pan"
                    | "nep" | "asm" | "ori"
            ) && (compound || in_tag_tail);
            let mixed_alnum = core.bytes().any(|b| b.is_ascii_digit())
                && core.bytes().any(|b| b.is_ascii_alphabetic());
            let site_suffix =
                in_tag_tail && matches!(lower.as_str(), "com" | "net" | "org" | "io" | "ms");
            let junk = is_junk_token(&lower)
                || quality
                || lang_extra
                || site_suffix
                || (mixed_alnum && in_tag_tail)
                || is_resolution(core)
                || is_audio_token(core)
                || (numeric && in_tag_tail)
                || (core.len() == 1 && in_tag_tail);
            if junk {
                in_tag_tail = true;
            } else {
                kept_parts.push(part);
            }
        }
        if kept_parts.is_empty() {
            if token.bytes().any(|b| b.is_ascii_alphanumeric()) {
                junk_run += 1;
                if !kept.is_empty() && junk_run >= 2 {
                    break;
                }
            }
            continue;
        }
        junk_run = 0;
        kept.push(kept_parts.join("-"));
    }
    let joined = kept.join(" ");
    let trimmed = joined
        .trim_matches(|c: char| c == '-' || c == '.' || c == '_' || c.is_whitespace())
        .to_string();
    // A trailing `-GROUP` survives the token list; drop it when it looks like one.
    if let Some((head, tail)) = trimmed.rsplit_once('-')
        && !head.trim().is_empty()
        && tail.len() <= 24
        && !tail.contains(' ')
        && (tail.bytes().any(|b| b.is_ascii_digit())
            || tail.chars().all(|c| c.is_uppercase() || c.is_ascii_digit()))
    {
        return head.trim().to_string();
    }
    trimmed
}

fn is_generic_title(title: &str) -> bool {
    let lower = title.to_ascii_lowercase();
    ["episode", "ep", "part", "chapter", "vol", "volume"]
        .iter()
        .any(|generic| lower == *generic || lower.starts_with(&format!("{generic} ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folders(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn a_movie_name_with_a_year() {
        let parsed = parse_file_name("Inception.2010.1080p.BluRay.x264.mkv").unwrap();
        assert_eq!(parsed.kind, MediaKind::Movie);
        assert_eq!(parsed.title, "Inception");
        assert_eq!(parsed.year, Some(2010));
    }

    #[test]
    fn a_year_inside_brackets_still_counts() {
        let parsed = parse_file_name("Jeepers Creepers (2001).mkv").unwrap();
        assert_eq!(parsed.title, "Jeepers Creepers");
        assert_eq!(parsed.year, Some(2001));
    }

    #[test]
    fn a_title_that_is_only_a_year_stays_a_title() {
        let parsed = parse_file_name("1917.1080p.mkv").unwrap();
        assert_eq!(parsed.title, "1917");
        assert_eq!(parsed.year, None);
        let parsed = parse_file_name("1917.2019.1080p.mkv").unwrap();
        assert_eq!(parsed.title, "1917");
        assert_eq!(parsed.year, Some(2019));
    }

    #[test]
    fn sxxexx_marks_an_episode() {
        let parsed = parse_file_name("Breaking.Bad.S01E02.720p.WEB-DL.mkv").unwrap();
        assert_eq!(parsed.kind, MediaKind::Episode);
        assert_eq!(parsed.title, "Breaking Bad");
        assert_eq!(parsed.season, Some(1));
        assert_eq!(parsed.episode, Some(2));
        assert!(parsed.is_indexable_episode());
        assert_eq!(parsed.episode_label(), "S01E02");
    }

    #[test]
    fn separated_and_multi_episode_markers() {
        let parsed = parse_file_name("Some Show S02.E03.mkv").unwrap();
        assert_eq!((parsed.season, parsed.episode), (Some(2), Some(3)));

        let parsed = parse_file_name("Some.Show.S02E03-E04.1080p.mkv").unwrap();
        assert_eq!(parsed.episode, Some(3));
        assert_eq!(parsed.episode_end, Some(4));
        assert_eq!(parsed.episode_label(), "S02E03-E04");
    }

    #[test]
    fn one_x_oh_two_marks_an_episode() {
        let parsed = parse_file_name("The Wire 1x02 The Detail.mkv").unwrap();
        assert_eq!(parsed.kind, MediaKind::Episode);
        assert_eq!(parsed.title, "The Wire");
        assert_eq!(parsed.season, Some(1));
        assert_eq!(parsed.episode, Some(2));
    }

    #[test]
    fn a_resolution_is_not_an_episode_or_a_year() {
        let parsed = parse_file_name("Some Clip 1920x1080 test.mkv").unwrap();
        assert_eq!(parsed.kind, MediaKind::Movie);
        assert_eq!(parsed.year, None);
        assert_eq!(parsed.title, "Some Clip test");
    }

    #[test]
    fn spoken_markers_work() {
        let parsed = parse_file_name("Show Season 2 Episode 5.mkv").unwrap();
        assert_eq!(parsed.season, Some(2));
        assert_eq!(parsed.episode, Some(5));
    }

    #[test]
    fn junk_tags_leave_the_title_alone() {
        let parsed =
            parse_file_name("The.Matrix.1999.2160p.UHD.BluRay.REMUX.HDR.HEVC.TrueHD.Atmos.7.1-GROUP.mkv")
                .unwrap();
        assert_eq!(parsed.title, "The Matrix");
        assert_eq!(parsed.year, Some(1999));

        let parsed = parse_file_name("Movie.Name.2021.DDP5.1.x265.mkv").unwrap();
        assert_eq!(parsed.title, "Movie Name");
        assert_eq!(parsed.year, Some(2021));
    }

    #[test]
    fn hyphenated_release_tags_leave_the_title() {
        let parsed = parse_file_name("Ghost.Mansion.2021.WEB-DL.1080p.HIN-ENG.mkv").unwrap();
        assert_eq!(parsed.title, "Ghost Mansion");
        assert_eq!(parsed.year, Some(2021));

        let parsed = parse_file_name("Apocalypto.2006.DTS-HD.MA.1080p.BluRay.mkv").unwrap();
        assert_eq!(parsed.title, "Apocalypto");

        let parsed =
            parse_file_name("Vishwanath.and.Sons.2026.WEB-DL.DDP5.1.Atmos.H.265.mkv").unwrap();
        assert_eq!(parsed.title, "Vishwanath and Sons");

        let parsed = parse_file_name("Pati.Patni.Aur.Woh.Do.2026.2160p.WEB-DL.mkv").unwrap();
        assert_eq!(parsed.title, "Pati Patni Aur Woh Do");

        // A hyphenated title keeps both halves.
        let parsed = parse_file_name("Spider-Man.No.Way.Home.2021.1080p.WEB-DL.mkv").unwrap();
        assert_eq!(parsed.title, "Spider-Man No Way Home");
    }

    #[test]
    fn real_world_release_names_clean_up() {
        let parsed = parse_file_name("Ghost.Mansion.WEB-DL.0-Korean.H.264-4kHdHub.Com.2021.mkv")
            .unwrap();
        assert_eq!(parsed.title, "Ghost Mansion");

        let parsed = parse_file_name("Apocalypto.DTS-HD.MA.5.1.HYBRID.REMUX-FraMeSToR.2006.mkv")
            .unwrap();
        assert_eq!(parsed.title, "Apocalypto");

        let parsed =
            parse_file_name("Vishwanath.and.Sons.WEB-DL.Hindi-Multi.x264-HDHub4u.Ms.2026.mkv")
                .unwrap();
        assert_eq!(parsed.title, "Vishwanath and Sons");

        let parsed =
            parse_file_name("Ghost.in.the.Cell.WEB-DL.H.265-4kHdHub.Com.2026.mkv").unwrap();
        assert_eq!(parsed.title, "Ghost in the Cell");

        let parsed = parse_file_name("Pati.Patni.Aur.Woh.Do.4K-2160p.WEB-DL.x265-HDHub4u.Ms.2026.mkv")
            .unwrap();
        assert_eq!(parsed.title, "Pati Patni Aur Woh Do");
    }

    #[test]
    fn a_junk_name_still_yields_a_title() {
        let parsed = parse_file_name("random_video_file.mkv").unwrap();
        assert_eq!(parsed.kind, MediaKind::Movie);
        assert_eq!(parsed.title, "random video file");
    }

    #[test]
    fn folder_context_names_the_show_and_season() {
        let parsed = parse_with_folders(
            "S01E02.mkv",
            &folders(&["Some Show", "Season 1"]),
        )
        .unwrap();
        assert_eq!(parsed.title, "Some Show");
        assert_eq!(parsed.season, Some(1));
        assert_eq!(parsed.episode, Some(2));

        let parsed = parse_with_folders("Show - 05.mkv", &folders(&["Show", "Season 2"]))
            .unwrap();
        assert_eq!(parsed.kind, MediaKind::Episode);
        assert_eq!(parsed.title, "Show");
        assert_eq!(parsed.season, Some(2));
        assert_eq!(parsed.episode, Some(5));
    }

    #[test]
    fn a_lone_episode_marker_needs_the_tv_folder() {
        assert_eq!(
            parse_file_name("Movie E02.mkv").unwrap().kind,
            MediaKind::Movie
        );
        let parsed = parse_with_folders("Show E02.mkv", &folders(&["Show", "Season 1"])).unwrap();
        assert_eq!(parsed.kind, MediaKind::Episode);
        assert_eq!(parsed.episode, Some(2));
    }

    #[test]
    fn titles_normalize_for_grouping() {
        assert_eq!(normalize_title("The Bear"), "bear");
        assert_eq!(normalize_title("Marvel's Agents of S.H.I.E.L.D."), "marvels agents of s h i e l d");
        assert_eq!(normalize_title("Law & Order: SVU"), "law and order svu");
        assert_eq!(normalize_title("  The   Office "), "office");
    }
}
