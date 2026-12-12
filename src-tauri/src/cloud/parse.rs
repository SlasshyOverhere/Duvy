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

/// Parses an archive entry path: the folders above the file are context, so
/// "Show/Season 02/07.mkv" inside an archive reads as S02E07, not a movie.
pub(crate) fn parse_entry_path(path: &str) -> Option<ParsedMedia> {
    let mut parts: Vec<&str> = path.split('/').collect();
    let file = parts.pop()?;
    let folders: Vec<String> = parts
        .iter()
        .filter(|part| !part.is_empty())
        .map(|part| part.to_string())
        .collect();
    parse_with_folders(file, &folders)
}

pub(crate) fn parse_with_folders(name: &str, folders: &[String]) -> Option<ParsedMedia> {
    let stem = strip_extension(name);
    // Provider tags, a leading fansub group and daily airdates are blanked
    // (length preserving, so bracket-episode offsets still line up).
    let cleaned_stem = preprocess_stem(stem);
    let bracket_marker = find_bracket_episode_marker(&cleaned_stem);
    // Dots and underscores are separators in release names, never title text;
    // bracket groups are tags ("[1080p]", "(2019)"), so the year inside one
    // has to become a plain token before anything is read.
    let text = cleaned_stem
        .replace(['.', '_'], " ")
        .replace(['[', ']', '(', ')', '{', '}'], " ");
    let text = blank_spaced_resolutions(&text);
    let context = folder_context(folders);

    // Extras are not library items (Jellyfin attaches them to a parent):
    // a trailing -sample/-trailer/etc. suffix, or a file under an extras
    // folder, never indexes.
    const EXTRA_SUFFIXES: &[&str] = &[
        "trailer", "sample", "scene", "clip", "interview", "featurette", "behindthescenes",
        "deleted", "deletedscene", "short", "extra", "other",
    ];
    const EXTRA_FOLDERS: &[&str] = &[
        "trailers", "trailer", "samples", "sample", "extras", "extra", "featurettes",
        "behind the scenes", "deleted scenes", "interviews", "clips", "shorts", "scenes",
        "other",
    ];
    if folders.iter().any(|folder| {
        let name = folder.trim().to_ascii_lowercase();
        EXTRA_FOLDERS.contains(&name.as_str())
    }) {
        return None;
    }
    let folded_words = words(&text);
    if folded_words.len() >= 2
        && let Some((_, _, last)) = folded_words.last()
        && EXTRA_SUFFIXES.contains(&last.to_ascii_lowercase().as_str())
    {
        return None;
    }

    let marker = find_se_marker(&text)
        .or_else(|| find_x_marker(&text))
        .or_else(|| find_word_marker(&text))
        .or(bracket_marker)
        .or_else(|| find_anime_dash_marker(&text))
        .or_else(|| find_loose_marker(&text));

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
            // A filename that already carries a full title and a year is a
            // movie, even inside a Season folder: its remaining numbers are
            // release tags (codecs, audio), not an episode index.
            let (movie_title, movie_year) = take_year(&text);
            let movie_title = clean_title(&movie_title);
            let movie_shaped = movie_year.is_some()
                && !movie_title.is_empty()
                && movie_title.split_whitespace().count() >= 2;
            if !movie_shaped
                && let Some((season, episode, number_start)) = find_standalone(&text, &context)
            {
                let title = context
                    .show
                    .clone()
                    .unwrap_or_else(|| clean_title(&text[..number_start]));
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

fn skip_separators(bytes: &[u8], mut index: usize, max: usize) -> usize {
    let mut skipped = 0;
    while index < bytes.len() && !bytes[index].is_ascii_alphanumeric() && skipped < max {
        index += 1;
        skipped += 1;
    }
    index
}

fn is_resolution_value(value: i64) -> bool {
    matches!(value, 240 | 360 | 480 | 576 | 720 | 1080 | 1440 | 2160 | 4320)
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
        let season_start = skip_separators(bytes, i + 1, 3);
        let Some((season, after_season)) = read_digits(bytes, season_start, 1, 4) else {
            continue;
        };
        // Daily shows number seasons by year (`S2017E368`); a 3-digit run is
        // neither a season nor a year, so it cannot be this marker.
        let season_len = after_season - season_start;
        if season_len == 3 || (season_len == 4 && !looks_like_year(season)) {
            continue;
        }
        let mut j = after_season;
        while j < bytes.len() && !bytes[j].is_ascii_alphanumeric() {
            j += 1;
        }
        // `S01x01` / `S01xE02`: x itself can separate season and episode,
        // with or without a following E.
        let mut x_sep = false;
        if j < bytes.len() && matches!(bytes[j], b'x' | b'X') {
            x_sep = true;
            j += 1;
            while j < bytes.len() && !bytes[j].is_ascii_alphanumeric() {
                j += 1;
            }
        }
        let j = if j < bytes.len() && matches!(bytes[j], b'e' | b'E') {
            let mut k = skip_separators(bytes, j + 1, 3);
            if k < bytes.len() && matches!(bytes[k], b'p' | b'P') {
                k = skip_separators(bytes, k + 1, 3);
            }
            k
        } else if x_sep {
            j
        } else {
            continue;
        };
        let Some((episode, end)) = read_digits(bytes, j, 1, 4) else {
            continue;
        };
        if !(1..=9999).contains(&episode) {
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
        while tail < bytes.len() && matches!(bytes[tail], b'-' | b' ' | b'_' | b'.' | b'~') {
            tail += 1;
        }
        if tail < bytes.len()
            && matches!(bytes[tail], b'e' | b'E')
            && let Some((extra, after)) = read_digits(bytes, tail + 1, 1, 4)
            && extra > episode
            && extra <= 9999
        {
            marker.episode_end = Some(extra);
            marker.end = after;
        } else if bytes[end..tail].contains(&b'-')
            && tail < bytes.len()
            && bytes[tail].is_ascii_digit()
            && let Some((extra, after)) = read_digits(bytes, tail, 1, 4)
            && extra > episode
            && extra <= 9999
            && !(after - tail == 4 && looks_like_year(extra))
            && !bytes.get(after).is_some_and(|b| b.is_ascii_alphanumeric())
        {
            // Bare range: `S01E02-04`.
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
        let after_season = skip_separators(bytes, after_season, 2);
        if season < 1 || !bytes.get(after_season).is_some_and(|b| matches!(b, b'x' | b'X')) {
            continue;
        }
        let episode_start = skip_separators(bytes, after_season + 1, 2);
        let Some((episode, end)) = read_digits(bytes, episode_start, 1, 3) else {
            continue;
        };
        if !(1..=999).contains(&episode) {
            continue;
        }
        // Range forms: `1x02x03` and `1x02-03`.
        let mut marker_end = end;
        let mut episode_end = None;
        let sep = bytes.get(end);
        if sep.is_some_and(|b| matches!(b, b'x' | b'X' | b'-'))
            && let Some((extra, after)) = read_digits(bytes, end + 1, 1, 3)
            && extra > episode
            && extra <= 999
            && !bytes.get(after).is_some_and(|b| b.is_ascii_alphanumeric())
        {
            episode_end = Some(extra);
            marker_end = after;
        } else if bytes.get(end).is_some_and(|b| b.is_ascii_alphanumeric()) {
            continue;
        }
        return Some(Marker {
            start: i,
            end: marker_end,
            season: Some(season),
            episode,
            episode_end,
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

fn episode_number(digits: &str, max_digits: usize) -> Option<i64> {
    if digits.is_empty() || digits.len() > max_digits || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let value: i64 = digits.parse().ok()?;
    if !(1..=9999).contains(&value) || (digits.len() == 4 && looks_like_year(value)) {
        return None;
    }
    Some(value)
}

fn strip_ep_prefix(word: &str) -> Option<&str> {
    let bytes = word.as_bytes();
    if bytes.len() > 2
        && matches!(bytes[0], b'e' | b'E')
        && matches!(bytes[1], b'p' | b'P')
    {
        word.get(2..)
    } else if bytes.len() > 1 && matches!(bytes[0], b'e' | b'E') {
        word.get(1..)
    } else {
        None
    }
}

/// Range end after an episode token: `2-3`, `EP01-EP03` (dash in the gap).
fn range_end_after(
    text: &str,
    tokens: &[(usize, usize, &str)],
    ep_index: usize,
    episode: i64,
) -> Option<(i64, usize)> {
    let (_, ep_end, _) = tokens.get(ep_index)?;
    let (next_start, next_end, next_word) = tokens.get(ep_index + 1)?;
    if !text.get(*ep_end..*next_start)?.contains('-') {
        return None;
    }
    let digits = if next_word.bytes().all(|b| b.is_ascii_digit()) {
        *next_word
    } else {
        strip_ep_prefix(next_word)?
    };
    let extra = episode_number(digits, 4)?;
    (extra > episode).then_some((extra, *next_end))
}

/// `Season 1 Episode 2`, `Season 1 Ep 2`.
fn find_word_marker(text: &str) -> Option<Marker> {
    let tokens = words(text);
    for (index, (start, _, word)) in tokens.iter().enumerate() {
        if !word.eq_ignore_ascii_case("season") {
            continue;
        }
        let Some(season) = tokens
            .get(index + 1)
            .and_then(|(_, _, digits)| digits.parse::<i64>().ok())
            .filter(|season| (0..=99).contains(season))
        else {
            continue;
        };
        let mut cursor = index + 2;
        while cursor < tokens.len() && cursor <= index + 4 {
            let (_, _, word) = tokens[cursor];
            if word.eq_ignore_ascii_case("episode")
                || word.eq_ignore_ascii_case("episodes")
                || word.eq_ignore_ascii_case("ep")
                || word.eq_ignore_ascii_case("e")
            {
                if let Some((_, ep_end, digits)) = tokens.get(cursor + 1)
                    && let Some(episode) = episode_number(digits, 4)
                {
                    let (episode_end, end) = match range_end_after(text, &tokens, cursor + 1, episode) {
                        Some((extra, after)) => (Some(extra), after),
                        None => (None, *ep_end),
                    };
                    return Some(Marker {
                        start: *start,
                        end,
                        season: Some(season),
                        episode,
                        episode_end,
                    });
                }
                break;
            }
            cursor += 1;
        }
    }
    None
}

/// Season-less episode forms: `EP01`, `E01`, `Ep 01`, `Episode 16`.
/// The prefix makes these unambiguous enough to accept without a TV folder;
/// the season defaults to 1 (or the folder season) in the caller.
fn find_loose_marker(text: &str) -> Option<Marker> {
    let tokens = words(text);
    for (index, (start, end, word)) in tokens.iter().enumerate() {
        if word.eq_ignore_ascii_case("episode")
            || word.eq_ignore_ascii_case("episodes")
            || word.eq_ignore_ascii_case("ep")
            || word.eq_ignore_ascii_case("e")
        {
            if let Some((_, ep_end, digits)) = tokens.get(index + 1)
                && let Some(episode) = episode_number(digits, 4)
            {
                // `E265 HEVC`: codec numbering after a stray "e", not an episode.
                if matches!(
                    tokens.get(index + 2).map(|(_, _, word)| word.to_ascii_lowercase()),
                    Some(ref next) if matches!(next.as_str(), "hevc" | "x265" | "h265" | "avc" | "x264" | "h264")
                ) {
                    continue;
                }
                let (episode_end, marker_end) =
                    match range_end_after(text, &tokens, index + 1, episode) {
                        Some((extra, after)) => (Some(extra), after),
                        None => (None, *ep_end),
                    };
                return Some(Marker {
                    start: *start,
                    end: marker_end,
                    season: None,
                    episode,
                    episode_end,
                });
            }
            continue;
        }
        if let Some(digits) = strip_ep_prefix(word)
            && let Some(episode) = episode_number(digits, 4)
        {
            if matches!(
                tokens.get(index + 1).map(|(_, _, word)| word.to_ascii_lowercase()),
                Some(ref next) if matches!(next.as_str(), "hevc" | "x265" | "h265" | "avc" | "x264" | "h264")
            ) {
                continue;
            }
            let (episode_end, marker_end) = match range_end_after(text, &tokens, index, episode) {
                Some((extra, after)) => (Some(extra), after),
                None => (None, *end),
            };
            return Some(Marker {
                start: *start,
                end: marker_end,
                season: None,
                episode,
                episode_end,
            });
        }
    }
    None
}

/// A bare number as the episode index, Jellyfin-style, in folder context:
/// `Part 2` wins, then a 3-digit optimistic split (`anything_102` in a
/// Season 1 folder is S01E02), then the first bare number in a season
/// folder, then a trailing number in a matching show folder (`Foo Bar 889`
/// inside `Foo Bar/`), then the optimistic split on its own. Returns
/// (season, episode, byte offset of the number token).
fn find_standalone(text: &str, context: &FolderContext) -> Option<(i64, i64, usize)> {
    let tokens = words(text);
    let mut numerics: Vec<(usize, usize, i64)> = Vec::new();
    for (index, (start, _, word)) in tokens.iter().enumerate() {
        if word.len() > 4 || !word.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        // `H.265` / `x 265`: a codec number, never an episode index.
        // Codec numbers are never episode indices: H.265, x 265, and the
        // tail of an audio tag like DDP5.1 (whose "1" follows the DDP5 token).
        if let Some((_, _, prev)) = index.checked_sub(1).and_then(|i| tokens.get(i))
            && (matches!(
                prev.to_ascii_lowercase().as_str(),
                "h" | "x" | "hevc" | "avc"
            ) || is_audio_token(prev))
        {
            continue;
        }
        let Ok(number) = word.parse::<i64>() else {
            continue;
        };
        if (1..=1899).contains(&number)
            && !looks_like_year(number)
            && !is_resolution_value(number)
        {
            numerics.push((index, *start, number));
        }
    }
    if numerics.is_empty() {
        return None;
    }
    let part = tokens
        .iter()
        .position(|(_, _, word)| {
            word.eq_ignore_ascii_case("part") || word.eq_ignore_ascii_case("pt")
        })
        .and_then(|idx| {
            numerics
                .iter()
                .find(|(token_index, _, _)| *token_index == idx + 1)
        });

    if let Some(season) = context.season {
        if let Some((_, start, value)) = part {
            return Some((season, *value, *start));
        }
        if let Some((_, start, value)) = numerics
            .iter()
            .find(|(_, _, value)| (100..=999).contains(value))
        {
            let (split_season, split_episode) = (value / 100, value % 100);
            if split_season == season && split_episode >= 1 {
                return Some((season, split_episode, *start));
            }
        }
        let (_, start, value) = numerics[0];
        return Some((season, value, start));
    }

    // Named form first (`Foo Bar 889` inside `Foo Bar/`): the whole number
    // is the episode. The optimistic 3-digit split is only a fallback.
    let named_ok = context.show.as_deref().is_some_and(|show| {
        let show_norm = normalize_title(show);
        let (_, first_start, _) = numerics[0];
        let before = normalize_title(&clean_title(&text[..first_start]));
        !show_norm.is_empty() && !before.is_empty() && before.starts_with(&show_norm)
    });
    if named_ok {
        if let Some((_, start, value)) = part {
            return Some((1, *value, *start));
        }
        let (_, start, value) = numerics[0];
        return Some((1, value, start));
    }
    // Optimistic split (`anything_102` -> S01E02), season 1 only: a split
    // claiming season 2+ from a bare trailing number is a codec/resolution
    // artefact far more often than an absolute episode.
    if let Some((_, start, value)) = numerics
        .iter()
        .find(|(_, _, value)| (100..=199).contains(value))
    {
        let split_episode = value % 100;
        if split_episode >= 1 {
            return Some((1, split_episode, *start));
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Pre-cleaning: provider tags, fansub groups, daily airdates
// ---------------------------------------------------------------------------

fn blank_range(bytes: &mut [u8], start: usize, end: usize) {
    let end = end.min(bytes.len());
    for byte in &mut bytes[start..end] {
        *byte = b' ';
    }
}

/// `[tmdbid-123]`, `[imdbid-tt0133093]`, `[tvdbid-123]`, bare `[tt0133093]`.
/// There are no provider-id fields on ParsedMedia (outside constructors list
/// every field), so tags are stripped instead of extracted.
fn is_provider_content(content: &str) -> bool {
    let lower = content.trim().to_ascii_lowercase();
    let compact: String = lower
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '_')
        .collect();
    if let Some(rest) = compact.strip_prefix("tt")
        && rest.len() >= 6
        && rest.bytes().all(|b| b.is_ascii_digit())
    {
        return true;
    }
    for prefix in ["tmdbid", "imdbid", "tvdbid", "tmdb", "imdb", "tvdb"] {
        if let Some(rest) = compact.strip_prefix(prefix) {
            let rest = rest.trim_start_matches(['-', '=']);
            if !rest.is_empty()
                && (rest.bytes().all(|b| b.is_ascii_digit())
                    || (prefix.contains("imdb")
                        && rest
                            .strip_prefix("tt")
                            .is_some_and(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_digit()))))
            {
                return true;
            }
        }
    }
    false
}

fn provider_tag_spans(bytes: &[u8]) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if matches!(bytes[i], b'[' | b'(' | b'{') {
            let close = match bytes[i] {
                b'[' => b']',
                b'(' => b')',
                _ => b'}',
            };
            if let Some(rel) = bytes[i + 1..].iter().position(|&b| b == close) {
                let end = i + 1 + rel;
                if let Ok(content) = std::str::from_utf8(&bytes[i + 1..end])
                    && is_provider_content(content)
                {
                    spans.push((i, end + 1));
                    i = end + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    spans
}

/// Leading `[Group]` fansub tag. Pure numbers stay (year/episode brackets).
fn leading_fansub_span(bytes: &[u8]) -> Option<(usize, usize)> {
    let start = bytes.iter().position(|b| !b.is_ascii_whitespace())?;
    if bytes[start] != b'[' {
        return None;
    }
    let rel = bytes[start + 1..].iter().position(|&b| b == b']')?;
    let end = start + 1 + rel;
    let content = std::str::from_utf8(&bytes[start + 1..end]).ok()?.trim();
    if content.is_empty()
        || content.len() > 40
        || content.bytes().all(|b| b.is_ascii_digit())
        || content.split_whitespace().count() > 3
        || !bytes[end + 1..]
            .iter()
            .any(|b| b.is_ascii_alphanumeric())
    {
        return None;
    }
    Some((start, end + 1))
}

/// `yyyy-MM-dd` (separators `-`, `.` or `_`). ParsedMedia has no airdate
/// field, so the date is blanked rather than misread as year/episode/title.
fn daily_date_spans(bytes: &[u8]) -> Vec<(usize, usize)> {
    fn digit_run(bytes: &[u8], mut i: usize) -> (usize, usize) {
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        (i - start, i)
    }
    let mut spans = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit()
            && (i == 0 || !bytes[i - 1].is_ascii_digit())
            && !(i >= 2 && bytes[i - 2].is_ascii_digit() && matches!(bytes[i - 1], b'-' | b'.' | b'_'))
        {
            let (year_len, after_year) = digit_run(bytes, i);
            let sep = |at: usize| {
                bytes
                    .get(at)
                    .is_some_and(|b| matches!(b, b'-' | b'.' | b'_'))
            };
            if year_len == 4 && sep(after_year) {
                let year: i64 = std::str::from_utf8(&bytes[i..after_year])
                    .ok()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
                let (month_len, after_month) = digit_run(bytes, after_year + 1);
                if (1900..=2099).contains(&year)
                    && (1..=2).contains(&month_len)
                    && sep(after_month)
                {
                    let month: i64 = std::str::from_utf8(&bytes[after_year + 1..after_month])
                        .ok()
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0);
                    let (day_len, after_day) = digit_run(bytes, after_month + 1);
                    let day: i64 = std::str::from_utf8(&bytes[after_month + 1..after_day])
                        .ok()
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0);
                    // A short extra component (`-02`) is not a plain date; a
                    // long one (`.1080p` after a dotted date) is a release tag.
                    let (extra_len, _) = digit_run(bytes, after_day + 1);
                    let clean_end = !bytes.get(after_day).is_some_and(|b| b.is_ascii_digit())
                        && !(sep(after_day) && (1..=2).contains(&extra_len));
                    if (1..=12).contains(&month)
                        && (1..=2).contains(&day_len)
                        && (1..=31).contains(&day)
                        && clean_end
                    {
                        spans.push((i, after_day));
                        i = after_day;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    spans
}

/// Codec tokens (`x265`, `H.264`, …). Blanked before marker search or the
/// `1` of an audio tag (`DDP 5.1`) plus `x265` reads as season 1 episode 265.
fn codec_spans(bytes: &[u8]) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut i = 0;
    while i + 3 < bytes.len() {
        let window = &bytes[i..i + 4];
        let lower: Vec<u8> = window.iter().map(|b| b.to_ascii_lowercase()).collect();
        let bounded_before = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        let bounded_after = bytes.get(i + 4).is_none_or(|b| !b.is_ascii_alphanumeric());
        if bounded_before
            && bounded_after
            && (lower == b"x264" || lower == b"x265" || lower == b"h264" || lower == b"h265")
        {
            spans.push((i, i + 4));
            i += 4;
            continue;
        }
        i += 1;
    }
    spans
}

/// Blanked output keeps the input byte length, so offsets computed on the
/// stem stay valid in the separator-folded text.
fn preprocess_stem(stem: &str) -> String {
    let mut bytes = stem.as_bytes().to_vec();
    for (start, end) in codec_spans(&bytes) {
        blank_range(&mut bytes, start, end);
    }
    for (start, end) in provider_tag_spans(&bytes) {
        blank_range(&mut bytes, start, end);
    }
    if let Some((start, end)) = leading_fansub_span(&bytes) {
        blank_range(&mut bytes, start, end);
    }
    for (start, end) in daily_date_spans(&bytes) {
        blank_range(&mut bytes, start, end);
    }
    String::from_utf8(bytes).unwrap_or_else(|_| stem.to_string())
}

fn is_release_tail_word(word: &str) -> bool {
    for part in word.split('-') {
        let core = part.trim_matches(|c: char| !c.is_alphanumeric());
        if core.is_empty() {
            continue;
        }
        let lower = core.to_ascii_lowercase();
        let numeric = core.bytes().all(|b| b.is_ascii_digit());
        let quality = lower.len() >= 3
            && lower.ends_with('p')
            && lower[..lower.len() - 1].bytes().all(|b| b.is_ascii_digit());
        if numeric && (core.parse().is_ok_and(looks_like_year) || core.len() <= 2)
            || is_junk_token(&lower)
            || quality
            || matches!(
                lower.as_str(),
                "dl" | "ma" | "tam" | "tel" | "mal" | "kan" | "ben" | "mar" | "guj" | "pan"
                    | "nep" | "asm" | "ori"
            )
            || is_resolution(core)
            || is_audio_token(core)
            || is_provider_content(core)
        {
            continue;
        }
        return false;
    }
    true
}

/// Anime absolute number in brackets: `Name [04]` (after a real title, with
/// only a release tail after the bracket). Guards years and resolutions.
fn find_bracket_episode_marker(stem: &str) -> Option<Marker> {
    let bytes = stem.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if matches!(bytes[i], b'[' | b'(' | b'{') {
            let close = match bytes[i] {
                b'[' => b']',
                b'(' => b')',
                _ => b'}',
            };
            if let Some(rel) = bytes[i + 1..].iter().position(|&b| b == close) {
                let end = i + 1 + rel;
                let content = stem.get(i + 1..end).unwrap_or("").trim();
                if !content.is_empty()
                    && content.bytes().all(|b| b.is_ascii_digit())
                    && let Ok(value) = content.parse::<i64>()
                {
                    let ok_value = (content.len() <= 3 && (1..=999).contains(&value))
                        || (content.len() == 4 && (1000..=1899).contains(&value));
                    if ok_value && !is_resolution_value(value) {
                        let fold = |s: &str| {
                            s.chars()
                                .map(|c| match c {
                                    '.' | '_' | '[' | ']' | '(' | ')' | '{' | '}' => ' ',
                                    other => other,
                                })
                                .collect::<String>()
                        };
                        let before = fold(&stem[..i]);
                        let after = fold(&stem[end + 1..]);
                        if !clean_title(&before).is_empty()
                            && after.split_whitespace().all(is_release_tail_word)
                        {
                            return Some(Marker {
                                start: i,
                                end: end + 1,
                                season: None,
                                episode: value,
                                episode_end: None,
                            });
                        }
                    }
                }
                i = end + 1;
                continue;
            }
        }
        i += 1;
    }
    None
}

/// Anime absolute number after a spaced dash: `Name - 101`.
/// The space beside the dash (real title hyphens have none) plus the
/// year/resolution guards keep hyphenated titles and years out.
fn find_anime_dash_marker(text: &str) -> Option<Marker> {
    let tokens = words(text);
    for (index, (_, end, word)) in tokens.iter().enumerate().skip(1) {
        if !word.bytes().all(|b| b.is_ascii_digit()) || word.len() > 4 {
            continue;
        }
        let gap_start = tokens[index - 1].1;
        let gap = &text[gap_start..tokens[index].0];
        if gap.matches('-').count() != 1
            || !gap.contains(' ')
            || !gap.chars().all(|c| c == ' ' || c == '-')
        {
            continue;
        }
        let Ok(value) = word.parse::<i64>() else {
            continue;
        };
        let ok_value = (word.len() <= 3 && (1..=999).contains(&value))
            || (word.len() == 4 && (1000..=1899).contains(&value));
        if !ok_value || is_resolution_value(value) || clean_title(&text[..gap_start]).is_empty() {
            continue;
        }
        let (episode_end, marker_end) = match range_end_after(text, &tokens, index, value) {
            Some((extra, after)) => (Some(extra), after),
            None => (None, *end),
        };
        return Some(Marker {
            start: gap_start,
            end: marker_end,
            season: None,
            episode: value,
            episode_end,
        });
    }
    None
}

/// `1920 x 1080` with spaces: blank it so neither the x-marker nor the
/// title cleaner sees the parts.
fn blank_spaced_resolutions(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = bytes.to_vec();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() && (i == 0 || !bytes[i - 1].is_ascii_digit()) {
            let mut j = i;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            let mut k = j;
            while k < bytes.len() && bytes[k] == b' ' {
                k += 1;
            }
            if bytes.get(k).is_some_and(|b| matches!(b, b'x' | b'X')) {
                let mut m = k + 1;
                while m < bytes.len() && bytes[m] == b' ' {
                    m += 1;
                }
                let mut n = m;
                while n < bytes.len() && bytes[n].is_ascii_digit() {
                    n += 1;
                }
                let parse = |from: usize, to: usize| -> i64 {
                    std::str::from_utf8(&bytes[from..to])
                        .ok()
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0)
                };
                if n > m && parse(i, j) >= 240 && parse(m, n) >= 240 {
                    blank_range(&mut out, i, n);
                    i = n;
                    continue;
                }
            }
        }
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_string())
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
        if (word.eq_ignore_ascii_case("season")
            || word.eq_ignore_ascii_case("series")
            || word.eq_ignore_ascii_case("staffel")
            || word.eq_ignore_ascii_case("saison"))
            && let Some(number) = tokens.get(index + 1).and_then(|n| n.parse().ok())
        {
            return Some(number);
        }
        let lower = word.to_ascii_lowercase();
        // `Season02`, `Series2` without a space.
        for prefix in ["season", "series", "staffel", "saison"] {
            if let Some(rest) = lower.strip_prefix(prefix)
                && !rest.is_empty()
                && rest.bytes().all(|b| b.is_ascii_digit())
                && let Ok(number) = rest.parse()
            {
                return Some(number);
            }
        }
        // `S01`, `S01E01` (a season folder holding episodes is still a season).
        if let Some(rest) = lower.strip_prefix('s') {
            let digit_len = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
            if (1..=2).contains(&digit_len)
                && let Ok(number) = rest[..digit_len].parse()
            {
                return Some(number);
            }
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
        "480p", "576p", "720p", "1080p", "2160p", "4k", "8k", "uhd", "fhd", "fullhd", "hd", "sd",
        "hdr", "hdr10", "hdr10plus", "sdr", "dv", "dolby", "vision", "imax", "10bit", "8bit",
        "hi10p", "3d",
        // source
        "bluray", "bdrip", "brrip", "web", "webdl", "webrip", "hdtv", "hdcam", "cam", "pdtv",
        "dsr", "dvdrip", "dvdscr", "remux", "amzn", "nf", "netflix", "atvp", "dsnp", "hmax",
        "hulu", "hdrip", "rip",
        // codec
        "avc", "hevc", "x264", "x265", "h264", "h265", "xvid", "divx", "vc1", "av1", "vp9", "mpeg",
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

fn is_provider_part(lower: &str) -> bool {
    if lower.starts_with("tt")
        && lower.len() > 7
        && lower[2..].bytes().all(|b| b.is_ascii_digit())
    {
        return true;
    }
    for prefix in ["tmdbid", "imdbid", "tvdbid"] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            return rest.is_empty()
                || rest.bytes().all(|b| b.is_ascii_digit())
                || rest.starts_with(['-', '=', '_']);
        }
    }
    false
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
    let tokens: Vec<&str> = spaced.split_whitespace().collect();
    let tail_all_junk = |from: usize| -> bool {
        tokens[from..].iter().all(|token| {
            token.split('-').all(|part| {
                let core = part.trim_matches(|c: char| !c.is_alphanumeric());
                if core.is_empty() {
                    return true;
                }
                let lower = core.to_ascii_lowercase();
                is_junk_token(&lower)
                    || is_resolution(core)
                    || is_audio_token(core)
                    || core.bytes().all(|b| b.is_ascii_digit())
                    || (lower.len() >= 3
                        && lower.ends_with('p')
                        && lower[..lower.len() - 1].bytes().all(|b| b.is_ascii_digit()))
            })
        })
    };
    for (token_index, token) in tokens.iter().enumerate() {
        let token = *token;
        let parts: Vec<&str> = token.split('-').collect();
        let compound = parts.len() > 1;
        // `Blu-Ray` as one tag; gating on the pair keeps "Ray" in titles safe.
        let blu_ray = parts.len() == 2
            && parts[0].eq_ignore_ascii_case("blu")
            && parts[1].eq_ignore_ascii_case("ray");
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
            // Unbracketed provider tags (`tmdbid-123`, `tt0133093`); bracketed
            // ones are already blanked in preprocess_stem.
            let provider_part = is_provider_part(&lower)
                || (compound && matches!(lower.as_str(), "tmdb" | "imdb" | "tvdb"));
            // SBS/OU 3D flags: real words elsewhere, junk only in a tag.
            let tag_extra = matches!(lower.as_str(), "sbs" | "hsbs" | "hou" | "ou")
                && (compound || in_tag_tail);
            // Soft junk words are also ordinary title words ("The Final
            // Girls"): they only count as release tags once a hard tag has
            // already started the tail.
            let soft_junk = matches!(
                lower.as_str(),
                "final" | "complete" | "special" | "real" | "cut" | "uncut" | "extended"
                    | "theatrical" | "directors" | "edition" | "criterion" | "remastered"
                    | "restored" | "anniversary" | "ultimate"
            );
            let junk = blu_ray
                || provider_part
                || tag_extra
                || (is_junk_token(&lower)
                    && (!soft_junk || in_tag_tail || tail_all_junk(token_index + 1)))
                || quality
                || lang_extra
                || site_suffix
                || (mixed_alnum && in_tag_tail)
                || is_resolution(core)
                || is_audio_token(core)
                || (numeric && in_tag_tail)
                // Bare resolution numbers (`[720]`); `720p` is quality above.
                || (numeric && core.parse::<i64>().is_ok_and(is_resolution_value))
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
    fn a_call_to_spy_is_a_movie_not_s01e265() {
        // Regression: `DDP 5.1 ... x265` matched the `1x02` rule (season 1
        // from the audio "1", episode 265 from the codec) at the Drive root.
        let parsed = parse_file_name(
            "A Call To Spy (2019) 1080p BluRay 10bit HEVC [Hindi DDP 5.1 + English DDP 5.1] x265 (WiKi-4kHDHub.com).mkv",
        )
        .unwrap();
        assert_eq!(parsed.kind, MediaKind::Movie);
        assert_eq!(parsed.title, "A Call To Spy");
        assert_eq!(parsed.year, Some(2019));
    }

    #[test]
    fn jellyfin_style_battery() {
        use MediaKind::{Episode, Movie};
        // (name, folders, kind, title, year, season, episode); None kind = not indexable.
        #[allow(clippy::type_complexity)]
        let cases: &[(
            &str,
            &[&str],
            Option<MediaKind>,
            &str,
            Option<i64>,
            Option<i64>,
            Option<i64>,
        )] = &[
            // Movies
            ("1917.2019.1080p.WEB-DL.H.264.mkv", &[], Some(Movie), "1917", Some(2019), None, None),
            ("2001.A.Space.Odyssey.1968.1080p.BluRay.x264.mkv", &[], Some(Movie), "2001 A Space Odyssey", Some(1968), None, None),
            ("Blade.Runner.2049.2017.2160p.UHD.BluRay.x265.mkv", &[], Some(Movie), "Blade Runner 2049", Some(2017), None, None),
            ("Movie.Title.2024.2160p.WEB.H.265.10bit.DV.HDR.mkv", &[], Some(Movie), "Movie Title", Some(2024), None, None),
            ("Spider-Man.No.Way.Home.2021.1080p.WEB-DL.H.264.mkv", &[], Some(Movie), "Spider-Man No Way Home", Some(2021), None, None),
            ("The.Matrix.1999.1080p.BluRay.x264-EVO.mkv", &[], Some(Movie), "The Matrix", Some(1999), None, None),
            ("Movie.2024.1920x1080.WEB.mkv", &[], Some(Movie), "Movie", Some(2024), None, None),
            ("Series.Special.1920x1080.mkv", &["Series Special"], Some(Movie), "Series", None, None, None),
            ("Movie.[tmdbid-589612].2020.1080p.mkv", &[], Some(Movie), "Movie", Some(2020), None, None),
            ("Movie.Title.2020.1080p.WEB-DL.DDP5.1.Atmos.H.265.mkv", &[], Some(Movie), "Movie Title", Some(2020), None, None),
            ("Movie.Title.2020.sample.mkv", &[], None, "", None, None, None),
            ("Movie.Title.2020.Trailer.mkv", &[], None, "", None, None, None),
            ("Movie-trailer.mkv", &["Movie (2020)"], None, "", None, None, None),
            ("Some Film 265.mkv", &["Movies"], Some(Movie), "Some Film", None, None, None),
            // Episodes
            ("Foo.S01E01.mkv", &[], Some(Episode), "Foo", None, Some(1), Some(1)),
            ("Foo - S04E011.mkv", &[], Some(Episode), "Foo", None, Some(4), Some(11)),
            ("Foo s01x01.mkv", &["Foo"], Some(Episode), "Foo", None, Some(1), Some(1)),
            ("Show.S01xE02.mkv", &[], Some(Episode), "Show", None, Some(1), Some(2)),
            ("Running Man S2017E368.mkv", &["Running Man"], Some(Episode), "Running Man", None, Some(2017), Some(368)),
            ("seriesname 01x02 blah.avi", &["Season 1"], Some(Episode), "seriesname", None, Some(1), Some(2)),
            ("The.Sopranos.S03E09.1080p.mkv", &[], Some(Episode), "The Sopranos", None, Some(3), Some(9)),
            ("The Sopranos Season 3 Episode 09 - The Telltale Moozadell.avi", &["The Sopranos", "Season 3"], Some(Episode), "The Sopranos", None, Some(3), Some(9)),
            ("Elementary - 02x03-04-15 - Ep Name.mp4", &["Season 2"], Some(Episode), "Elementary", None, Some(2), Some(3)),
            ("Elementary - S01E23-E24-E26 - The Woman.mp4", &[], Some(Episode), "Elementary", None, Some(1), Some(23)),
            ("Show.S01E01E02.mkv", &[], Some(Episode), "Show", None, Some(1), Some(1)),
            ("Show.S01E01-E02.mkv", &[], Some(Episode), "Show", None, Some(1), Some(1)),
            ("Show.EP01.1080p.mkv", &[], Some(Episode), "Show", None, Some(1), Some(1)),
            ("Show.E01.1080p.mkv", &[], Some(Episode), "Show", None, Some(1), Some(1)),
            ("Show.Episode.16.1080p.mkv", &[], Some(Episode), "Show", None, Some(1), Some(16)),
            ("[Group] Some Show - 01 [1080p].mkv", &[], Some(Episode), "Some Show", None, Some(1), Some(1)),
            ("[Group][Some Show][04][1080p].mkv", &[], Some(Episode), "Some Show", None, Some(1), Some(4)),
            ("Some Show.S01E05.The.Skilled.7.1080p.mkv", &[], Some(Episode), "Some Show", None, Some(1), Some(5)),
            ("anything_102.mkv", &["anything", "Season 1"], Some(Episode), "anything", None, Some(1), Some(2)),
            ("01.mkv", &["Some Show", "Season 02"], Some(Episode), "Some Show", None, Some(2), Some(1)),
            ("Show - 101.mkv", &[], Some(Episode), "Show", None, Some(1), Some(101)),
            ("Show.2024.S01E01.1080p.mkv", &[], Some(Episode), "Show", Some(2024), Some(1), Some(1)),
            ("Show.S01E01.sample.mkv", &[], None, "", None, None, None),
            ("Show.Part.2.1080p.mkv", &["Show", "Season 01"], Some(Episode), "Show", None, Some(1), Some(2)),
            ("Foo Bar 889.mkv", &["Foo Bar"], Some(Episode), "Foo Bar", None, Some(1), Some(889)),
            ("Show.1x02x03.mkv", &[], Some(Episode), "Show", None, Some(1), Some(2)),
            ("Show.02x03.mkv", &[], Some(Episode), "Show", None, Some(2), Some(3)),
            ("Show.S01E01.2160p.WEB-DL.DDP5.1.Atmos.H.265-GROUP.mkv", &[], Some(Episode), "Show", None, Some(1), Some(1)),
            ("Show.07.mkv", &["Show", "Season 03"], Some(Episode), "Show", None, Some(3), Some(7)),
        ];
        let mut failures = Vec::new();
        for (name, folder_list, kind, title, year, season, episode) in cases {
            let got = parse_with_folders(name, &folders(folder_list));
            match kind {
                None => {
                    if got.is_some() {
                        failures.push(format!("{name:?} {folder_list:?}: expected unindexable, got {got:?}"));
                    }
                }
                Some(want_kind) => match &got {
                    None => failures.push(format!("{name:?} {folder_list:?}: expected {want_kind:?}, got None")),
                    Some(parsed) => {
                        let want = (*title, *year, *season, *episode);
                        let have = (
                            parsed.title.as_str(),
                            parsed.year,
                            parsed.season,
                            parsed.episode,
                        );
                        if parsed.kind != *want_kind || have != want {
                            failures.push(format!(
                                "{name:?} {folder_list:?}: expected {want_kind:?} {want:?}, got {:?} {have:?}",
                                parsed.kind
                            ));
                        }
                    }
                },
            }
        }
        assert!(failures.is_empty(), "{} failures:\n{}", failures.len(), failures.join("\n"));
    }

    #[test]
    fn a_movie_in_a_season_folder_stays_a_movie() {
        // Regression: the standalone-number fallback grabbed the `265` from
        // `H.265` and filed the film as S01E265 under its folder's name.
        let parsed = parse_with_folders(
            "A.Call.to.Spy.2020.1080p.WEB-DL.H.265.mkv",
            &folders(&["A Call to Spy (2020)", "Season 01"]),
        )
        .unwrap();
        assert_eq!(parsed.kind, MediaKind::Movie);
        assert_eq!(parsed.title, "A Call to Spy");
        assert_eq!(parsed.year, Some(2020));

        // Without a year, the codec number still must not become an episode.
        let parsed = parse_with_folders(
            "Some.Film.H.265.1080p.mkv",
            &folders(&["Some Film", "Season 01"]),
        )
        .unwrap();
        assert_eq!(parsed.kind, MediaKind::Movie);

        // A bare number file in a season folder is still an episode.
        let parsed = parse_with_folders("07.mkv", &folders(&["Some Show", "Season 02"])).unwrap();
        assert_eq!(parsed.kind, MediaKind::Episode);
        assert_eq!(parsed.title, "Some Show");
        assert_eq!(parsed.season, Some(2));
        assert_eq!(parsed.episode, Some(7));

        // `E265` followed by a codec token is tag soup, not an episode.
        let parsed = parse_file_name("Some Film 2020 E265 HEVC.mkv").unwrap();
        assert_eq!(parsed.kind, MediaKind::Movie);
    }

    #[test]
    fn a_lone_episode_marker_marks_an_episode() {
        // Intentional change: Jellyfin-style season-less `E02` is an episode
        // even without a TV folder (season defaults to 1).
        let parsed = parse_file_name("Show E02.mkv").unwrap();
        assert_eq!(parsed.kind, MediaKind::Episode);
        assert_eq!(parsed.title, "Show");
        assert_eq!(parsed.season, Some(1));
        assert_eq!(parsed.episode, Some(2));

        let parsed = parse_with_folders("Show E02.mkv", &folders(&["Show", "Season 1"])).unwrap();
        assert_eq!(parsed.kind, MediaKind::Episode);
        assert_eq!(parsed.episode, Some(2));
    }

    #[test]
    fn soft_junk_words_stay_in_titles() {
        let parsed = parse_file_name("The Final Girls (2015).mkv").expect("parse");
        assert_eq!(parsed.title, "The Final Girls");
        let tagged = parse_file_name("Series.Special.1920x1080.mkv").expect("parse");
        assert_eq!(tagged.title, "Series");
    }

    #[test]
    fn titles_normalize_for_grouping() {
        assert_eq!(normalize_title("The Bear"), "bear");
        assert_eq!(normalize_title("Marvel's Agents of S.H.I.E.L.D."), "marvels agents of s h i e l d");
        assert_eq!(normalize_title("Law & Order: SVU"), "law and order svu");
        assert_eq!(normalize_title("  The   Office "), "office");
    }

    #[test]
    fn season_less_episode_spellings() {
        for (name, episode) in [
            ("Show EP01.mkv", 1),
            ("Show.Ep02.1080p.mkv", 2),
            ("Show Episode 16.mkv", 16),
            ("Show E01.mkv", 1),
            ("Show Ep 03.mkv", 3),
        ] {
            let parsed = parse_file_name(name).unwrap();
            assert_eq!(parsed.kind, MediaKind::Episode, "{name}");
            assert_eq!(parsed.title, "Show", "{name}");
            assert_eq!(parsed.season, Some(1), "{name}");
            assert_eq!(parsed.episode, Some(episode), "{name}");
        }
    }

    #[test]
    fn spaced_separators_and_episode_ranges() {
        let parsed = parse_file_name("Show S 02 E 03.mkv").unwrap();
        assert_eq!((parsed.season, parsed.episode), (Some(2), Some(3)));

        let parsed = parse_file_name("Show S01E02-04.mkv").unwrap();
        assert_eq!(parsed.episode, Some(2));
        assert_eq!(parsed.episode_end, Some(4));

        let parsed = parse_file_name("Show EP01-EP03.mkv").unwrap();
        assert_eq!(parsed.episode, Some(1));
        assert_eq!(parsed.episode_end, Some(3));
        assert_eq!(parsed.episode_label(), "S01E01-E03");

        let parsed = parse_file_name("Show 1 x 02.mkv").unwrap();
        assert_eq!((parsed.season, parsed.episode), (Some(1), Some(2)));
    }

    #[test]
    fn anime_absolute_numbers() {
        let parsed = parse_file_name("[SubsPlease] Naruto Shippuden [04] 720p.mkv").unwrap();
        assert_eq!(parsed.kind, MediaKind::Episode);
        assert_eq!(parsed.title, "Naruto Shippuden");
        assert_eq!(parsed.episode, Some(4));

        let parsed = parse_file_name("Naruto [110].mkv").unwrap();
        assert_eq!(parsed.title, "Naruto");
        assert_eq!(parsed.episode, Some(110));

        let parsed = parse_file_name("One Piece - 101.mkv").unwrap();
        assert_eq!(parsed.title, "One Piece");
        assert_eq!(parsed.episode, Some(101));

        let parsed = parse_file_name("One Piece - 1100.mkv").unwrap();
        assert_eq!(parsed.episode, Some(1100));
    }

    #[test]
    fn years_and_resolutions_are_not_episodes() {
        let parsed = parse_file_name("Movie - 2020.mkv").unwrap();
        assert_eq!(parsed.kind, MediaKind::Movie);
        assert_eq!(parsed.title, "Movie");
        assert_eq!(parsed.year, Some(2020));

        let parsed = parse_file_name("Movie - 1080p.mkv").unwrap();
        assert_eq!(parsed.kind, MediaKind::Movie);
        assert_eq!(parsed.title, "Movie");

        let parsed = parse_file_name("Movie [720].mkv").unwrap();
        assert_eq!(parsed.kind, MediaKind::Movie);
        assert_eq!(parsed.title, "Movie");

        let parsed = parse_file_name("(500) Days of Summer (2009).mkv").unwrap();
        assert_eq!(parsed.kind, MediaKind::Movie);
        assert_eq!(parsed.title, "500 Days of Summer");
        assert_eq!(parsed.year, Some(2009));

        let parsed = parse_file_name("Some Clip 1920 x 1080 test.mkv").unwrap();
        assert_eq!(parsed.kind, MediaKind::Movie);
        assert_eq!(parsed.title, "Some Clip test");

        let parsed = parse_with_folders("Show 2020.mkv", &folders(&["Show", "Season 1"])).unwrap();
        assert_eq!(parsed.kind, MediaKind::Movie);
    }

    #[test]
    fn daily_airdates_do_not_pollute_or_misfire() {
        // No airdate field exists, so the date is dropped, not an episode.
        let parsed = parse_file_name("Daily Show 2024-01-15.mkv").unwrap();
        assert_eq!(parsed.kind, MediaKind::Movie);
        assert_eq!(parsed.title, "Daily Show");
        assert_eq!(parsed.year, None);

        let parsed = parse_file_name("Daily.Show.2024.01.15.1080p.mkv").unwrap();
        assert_eq!(parsed.title, "Daily Show");
        assert_eq!(parsed.year, None);
    }

    #[test]
    fn provider_tags_are_stripped_from_titles() {
        let parsed = parse_file_name("Movie [tmdbid-12345] 2020.mkv").unwrap();
        assert_eq!(parsed.title, "Movie");
        assert_eq!(parsed.year, Some(2020));

        let parsed = parse_file_name("[imdbid-tt0133093] Movie 2020.mkv").unwrap();
        assert_eq!(parsed.title, "Movie");
        assert_eq!(parsed.year, Some(2020));

        let parsed = parse_file_name("Movie.Name.2020.[tvdbid-123].mkv").unwrap();
        assert_eq!(parsed.title, "Movie Name");
        assert_eq!(parsed.year, Some(2020));

        let parsed = parse_file_name("Movie tmdbid-12345 2020.mkv").unwrap();
        assert_eq!(parsed.title, "Movie");
    }

    #[test]
    fn more_release_junk_is_cleaned() {
        let parsed = parse_file_name("Movie.Name.2020.Blu-Ray.1080p.mkv").unwrap();
        assert_eq!(parsed.title, "Movie Name");

        let parsed = parse_file_name("Movie.Name.2020.3D.1080p.mkv").unwrap();
        assert_eq!(parsed.title, "Movie Name");

        // A title word that looks like a gated tag survives on its own.
        let parsed = parse_file_name("Ray.2020.1080p.mkv").unwrap();
        assert_eq!(parsed.title, "Ray");
    }

    #[test]
    fn compact_season_folders() {
        let parsed = parse_with_folders("E05.mkv", &folders(&["Show", "S02"])).unwrap();
        assert_eq!(parsed.title, "Show");
        assert_eq!(parsed.season, Some(2));
        assert_eq!(parsed.episode, Some(5));

        let parsed = parse_with_folders("E05.mkv", &folders(&["Show", "S02E01"])).unwrap();
        assert_eq!(parsed.season, Some(2));

        let parsed = parse_with_folders("E05.mkv", &folders(&["Show", "Season02"])).unwrap();
        assert_eq!(parsed.season, Some(2));
    }
}
