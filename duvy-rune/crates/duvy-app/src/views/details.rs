//! Details view: hero, actions, cast, episodes and similar titles.
//!
//! `duvy_core` fills `DetailsState`; the built-in sample keeps the page alive
//! while a lookup runs or when no core is available.

use std::time::Duration;

use duvy_core::Job;
use duvy_core::addons::Video;
use duvy_core::models::{MetaDetails, PlaybackSession};
use duvy_core::streams::StreamOption;
use rune::tok::motion;
use rune::{Color, Cx, El, TextStyle, Tx, col, el, row, text};

use crate::components::art;
use crate::components::media::rail;
use crate::components::stream_drawer;
use crate::components::ui::{ButtonKind, IconName, button, icon};
use crate::route::Route;
use crate::state::{App, ToastTone};
use crate::theme::{PAGE_MAX, PILL, RADIUS, RADIUS_SM, Theme};

const PAD: f32 = 48.0;
const HERO_H: f32 = 640.0;
const EPISODE_W: f32 = 360.0;
const EPISODE_H: f32 = EPISODE_W * 256.0 / 420.0;

/// A face in the cast rail; `person` is a `Route::Person` id.
pub struct CastMember {
    pub name: String,
    pub role: String,
    pub person: String,
    pub photo: Option<String>,
}

pub struct Episode {
    pub season: u32,
    pub number: u32,
    pub title: String,
    pub overview: String,
    /// Playback position, 0.0..=1.0.
    pub progress: f32,
    pub still: Option<String>,
}

pub struct Season {
    pub number: u32,
    pub episodes: Vec<Episode>,
    pub poster: Option<String>,
}

pub struct SimilarTitle {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub year: String,
    pub poster: Option<String>,
}

/// What the next source lookup is for: a movie, or one episode.
#[derive(Clone, Default)]
pub struct EpisodePick {
    pub season: Option<i64>,
    pub episode: Option<i64>,
    pub title: Option<String>,
}

pub struct DetailsState {
    pub name: String,
    pub year: String,
    pub runtime: String,
    pub rating: String,
    pub status: String,
    pub genres: Vec<String>,
    pub synopsis: String,
    pub in_library: bool,
    pub watched: bool,
    pub actions_open: bool,
    pub season: u32,
    pub marked: Vec<(u32, u32)>,
    pub cast: Vec<CastMember>,
    pub seasons: Vec<Season>,
    pub similar: Vec<SimilarTitle>,
    /// The backend identity behind the page.
    pub meta_id: String,
    pub media_type: String,
    pub imdb_id: Option<String>,
    pub poster: Option<String>,
    pub background: Option<String>,
    pub logo: Option<String>,
    /// The episode the next source lookup is for.
    pub pending: Option<EpisodePick>,
    pub job: Option<Job<MetaDetails>>,
    pub streams_job: Option<Job<Vec<StreamOption>>>,
    /// Route key the current lookup belongs to.
    pub loaded_key: Option<String>,
}

impl DetailsState {
    pub fn is_marked(&self, season: u32, number: u32) -> bool {
        self.marked.contains(&(season, number))
    }

    /// The first unfinished episode in air order, for the Resume label.
    pub fn resume(&self) -> Option<(u32, u32)> {
        self.seasons
            .iter()
            .flat_map(|season| season.episodes.iter())
            .find(|episode| {
                episode.progress > 0.0
                    && episode.progress < 0.9
                    && !self.is_marked(episode.season, episode.number)
            })
            .map(|episode| (episode.season, episode.number))
    }

    pub fn season_episodes(&self) -> &[Episode] {
        self.seasons
            .iter()
            .find(|season| season.number == self.season)
            .map(|season| season.episodes.as_slice())
            .unwrap_or(&[])
    }

    pub fn episode_title(&self, season: u32, number: u32) -> Option<String> {
        self.seasons
            .iter()
            .flat_map(|season| season.episodes.iter())
            .find(|episode| episode.season == season && episode.number == number)
            .map(|episode| episode.title.clone())
    }

    /// Folds one backend answer into the visible page.
    fn apply_meta(&mut self, meta: &MetaDetails) {
        self.name = meta.name.clone();
        self.year = meta.year.clone().unwrap_or_default();
        self.runtime = meta.runtime.clone().unwrap_or_default();
        self.rating = meta.rating.clone().unwrap_or_default();
        self.status = meta.status.clone().unwrap_or_default();
        self.genres = meta.genres.clone();
        self.synopsis = meta.description.clone().unwrap_or_default();
        self.meta_id = meta.id.clone();
        self.media_type = meta.media_type.clone();
        self.imdb_id = meta.imdb_id.clone();
        self.poster = meta.poster.clone();
        self.background = meta.background.clone();
        self.logo = meta.logo.clone();
        self.cast = meta
            .cast
            .iter()
            .map(|member| CastMember {
                name: member.name.clone(),
                role: if member.character.is_empty() {
                    "Cast".into()
                } else {
                    member.character.clone()
                },
                person: member
                    .person_id
                    .map(|id| id.to_string())
                    .unwrap_or_default(),
                photo: member.photo.clone(),
            })
            .collect();
        self.seasons = seasons_from(&meta.videos);
        if self.seasons.is_empty() {
            self.seasons = meta
                .seasons
                .iter()
                .map(|season| Season {
                    number: season.number.max(0) as u32,
                    episodes: Vec::new(),
                    poster: season.poster.clone(),
                })
                .collect();
        }
        // Season art lands on the season it was fetched for.
        for season in &mut self.seasons {
            if let Some(summary) = meta
                .seasons
                .iter()
                .find(|summary| summary.number.max(0) as u32 == season.number)
            {
                season.poster = summary.poster.clone();
            }
        }
        if !self
            .seasons
            .iter()
            .any(|season| season.number == self.season)
        {
            self.season = self
                .seasons
                .first()
                .map(|season| season.number)
                .unwrap_or(1);
        }
        // Watched marks and sample rows belong to the sample title, not this one.
        self.marked.clear();
        self.similar = meta
            .collection_items
            .iter()
            .map(|item| SimilarTitle {
                id: item.id.clone(),
                name: item.name.clone(),
                kind: item.media_type.clone(),
                year: item
                    .release_info
                    .as_deref()
                    .filter(|info| info.chars().count() >= 4)
                    .map(|info| info.chars().take(4).collect())
                    .unwrap_or_default(),
                poster: item.poster.clone(),
            })
            .collect();
    }
}

/// Groups an addon's episode list into seasons in air order.
fn seasons_from(videos: &[Video]) -> Vec<Season> {
    let mut seasons: Vec<Season> = Vec::new();
    for video in videos {
        let (Some(season), Some(number)) = (video.season, video.episode.or(video.number)) else {
            continue;
        };
        let (season, number) = (season.max(0) as u32, number.max(0) as u32);
        if !seasons.iter().any(|entry| entry.number == season) {
            seasons.push(Season {
                number: season,
                episodes: Vec::new(),
                poster: None,
            });
        }
        let entry = seasons
            .iter_mut()
            .find(|entry| entry.number == season)
            .expect("season was just pushed");
        entry.episodes.push(Episode {
            season,
            number,
            title: video
                .title
                .clone()
                .unwrap_or_else(|| format!("Episode {number}")),
            overview: video.overview.clone().unwrap_or_default(),
            progress: 0.0,
            still: video.thumbnail.clone(),
        });
    }
    seasons.sort_by_key(|season| season.number);
    for season in &mut seasons {
        season.episodes.sort_by_key(|episode| episode.number);
    }
    seasons
}

impl Default for DetailsState {
    fn default() -> Self {
        DetailsState {
            name: "Glass Harbor".into(),
            year: "2024".into(),
            runtime: "48 min".into(),
            rating: "8.1".into(),
            status: "Returning Series".into(),
            genres: vec!["Mystery".into(), "Drama".into(), "Sci-Fi".into()],
            synopsis: "A shipping container washes ashore on the quiet coast of Glass Harbor, carrying a decade-old recording of a voice its residents thought they had buried. Detective Mara Voss follows the tape inland, where every clue points at the people who hired her.".into(),
            in_library: false,
            watched: false,
            actions_open: false,
            season: 1,
            marked: vec![(1, 1), (1, 2)],
            cast: vec![
                cast_member("Mara Voss", "Det. Mara Voss", "mara-voss"),
                cast_member("Elias Chen", "Mayor Chen", "elias-chen"),
                cast_member("Nadia Okonkwo", "Dr. Imani Reed", "nadia-okonkwo"),
                cast_member("Tomas Reyes", "Capt. Luis Reyes", "tomas-reyes"),
                cast_member("June Park", "Ada Park", "june-park"),
                cast_member("Arthur Bell", "Old Man Mercer", "arthur-bell"),
            ],
            seasons: vec![
                Season {
                    number: 1,
                    poster: None,
                    episodes: vec![
                        sample_episode(1, 1, "Low Tide", "A container with no manifest opens a case everyone in town wants closed.", 0.0),
                        sample_episode(1, 2, "The Long Pier", "Mara traces the recording to a shuttered cannery on the north pier.", 0.0),
                        sample_episode(1, 3, "Salt in the Wire", "A witness changes her story the moment the harbor bell rings.", 0.42),
                        sample_episode(1, 4, "Undertow", "The mayor offers help that looks a lot like a warning.", 0.0),
                        sample_episode(1, 5, "The Lighthouse Keeper", "A ledger names half the town, including Mara's father.", 0.0),
                        sample_episode(1, 6, "High Water", "The tape's last minute finally plays.", 0.0),
                    ],
                },
                Season {
                    number: 2,
                    poster: None,
                    episodes: vec![
                        sample_episode(2, 1, "Driftwood", "Six months later, a second container arrives with Mara's name on it.", 0.18),
                        sample_episode(2, 2, "Dead Reckoning", "The coast guard finds a boat that has been circling for weeks.", 0.0),
                        sample_episode(2, 3, "The Dry Dock", "Elias Chen's alibi comes apart in a single evening.", 0.0),
                        sample_episode(2, 4, "Ballast", "Mara goes undercover on the night ferry.", 0.0),
                        sample_episode(2, 5, "Breakwater", "Every thread converges on the harbor wall.", 0.0),
                    ],
                },
            ],
            similar: vec![
                similar_title("the-long-pier", "The Long Pier", "movie", "2022"),
                similar_title("salt-in-the-wire", "Salt in the Wire", "movie", "2021"),
                similar_title("low-tide", "Low Tide", "series", "2019"),
                similar_title("breakwater", "Breakwater", "movie", "2018"),
                similar_title("dead-reckoning", "Dead Reckoning", "series", "2024"),
            ],
            meta_id: "glass-harbor".into(),
            media_type: "series".into(),
            imdb_id: None,
            poster: None,
            background: None,
            logo: None,
            pending: None,
            job: None,
            streams_job: None,
            loaded_key: None,
        }
    }
}

fn cast_member(name: &str, role: &str, person: &str) -> CastMember {
    CastMember {
        name: name.into(),
        role: role.into(),
        person: person.into(),
        photo: None,
    }
}

fn sample_episode(season: u32, number: u32, title: &str, overview: &str, progress: f32) -> Episode {
    Episode {
        season,
        number,
        title: title.into(),
        overview: overview.into(),
        progress,
        still: None,
    }
}

fn similar_title(id: &str, name: &str, kind: &str, year: &str) -> SimilarTitle {
    SimilarTitle {
        id: id.into(),
        name: name.into(),
        kind: kind.into(),
        year: year.into(),
        poster: None,
    }
}

pub fn view(s: &App, _cx: &mut Cx<App>, id: &str, kind: &str) -> El {
    let is_series = kind != "movie";
    let mut page = col()
        .key("details-page")
        .w_full()
        .pb(64.0)
        .child(hero(s, is_series, id, kind));
    if is_series && !s.details.seasons.is_empty() {
        page = page.child(episodes_section(s, id, kind));
    }
    if !s.details.cast.is_empty() {
        page = page.child(cast_section(s));
    }
    if !s.details.similar.is_empty() {
        page = page.child(similar_section(s));
    }
    let drawer = stream_drawer::state();
    if drawer.open {
        page = page.child(stream_drawer::drawer(
            &drawer,
            s.theme,
            |s: &mut App, url: &str| {
                play_picked(s, url);
            },
        ));
    }
    page
}

/// Opens the source drawer for a title, or the player when there is no core.
fn start_streams(s: &mut App, id: &str, kind: &str, pick: Option<EpisodePick>) {
    let Some(core) = s.core.clone() else {
        s.navigate(Route::Player);
        return;
    };
    let (season, episode) = match &pick {
        Some(pick) => (pick.season, pick.episode),
        None => (None, None),
    };
    s.details.pending = pick;
    s.details.streams_job = Some(core.streams(
        id.to_string(),
        kind.to_string(),
        season,
        episode,
        s.details.imdb_id.clone(),
        None,
    ));
}

fn start_hero(s: &mut App, id: &str, kind: &str, is_series: bool) {
    let pick = if is_series {
        s.details.resume().map(|(season, number)| EpisodePick {
            season: Some(i64::from(season)),
            episode: Some(i64::from(number)),
            title: s.details.episode_title(season, number),
        })
    } else {
        None
    };
    start_streams(s, id, kind, pick);
}

/// Plays the chosen source and starts its duvy-core session.
fn play_picked(s: &mut App, url: &str) {
    stream_drawer::close();
    if url.is_empty() {
        s.toast(ToastTone::Error, "That source has no playable link");
        return;
    }
    let season = s.details.pending.as_ref().and_then(|pick| pick.season);
    let episode = s.details.pending.as_ref().and_then(|pick| pick.episode);
    let episode_title = s
        .details
        .pending
        .as_ref()
        .and_then(|pick| pick.title.clone());
    let key = match (season, episode) {
        (Some(season), Some(episode)) => {
            format!(
                "{}:{}:{season}:{episode}",
                s.details.media_type, s.details.meta_id
            )
        }
        _ => format!("{}:{}", s.details.media_type, s.details.meta_id),
    };
    let session = PlaybackSession {
        key,
        meta_id: s.details.meta_id.clone(),
        media_type: s.details.media_type.clone(),
        name: s.details.name.clone(),
        poster: s.details.poster.clone(),
        background: s.details.background.clone(),
        season,
        episode,
        episode_title: episode_title.clone(),
    };
    let title = match &episode_title {
        Some(episode_title) => format!("{} · {episode_title}", s.details.name),
        None => s.details.name.clone(),
    };
    let line = match (season, episode) {
        (Some(season), Some(episode)) => format!("S{season} E{episode}"),
        _ => "Stream".to_string(),
    };
    match s.core.clone() {
        Some(core) => s
            .player
            .open_stream(&core, url.to_string(), title, line, session),
        None => s.player.open_url(url.to_string(), title, line),
    }
    s.navigate(Route::Player);
}

/// Polls the metadata and source jobs; true only when visible state changed.
pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let (id, kind) = match &s.route {
        Route::Details { id, kind, .. } => (id.clone(), kind.clone()),
        _ => {
            // Leaving the page drops its in-flight work.
            if let Some(job) = s.details.job.take() {
                job.abort();
            }
            if let Some(job) = s.details.streams_job.take() {
                job.abort();
            }
            return false;
        }
    };
    let Some(core) = s.core.clone() else {
        return false;
    };

    let key = format!("{id}|{kind}");
    if s.details.loaded_key.as_deref() != Some(key.as_str()) {
        s.details.loaded_key = Some(key);
        if let Some(job) = s.details.job.take() {
            job.abort();
        }
        s.details.streams_job = None;
        s.details.job = Some(core.meta_details(id, kind));
    }

    let mut changed = false;
    if let Some(mut job) = s.details.job.take() {
        match job.poll() {
            Some(Ok(meta)) => {
                s.details.apply_meta(&meta);
                changed = true;
            }
            Some(Err(error)) => {
                s.toast(ToastTone::Error, format!("Could not load details: {error}"));
                changed = true;
            }
            None => {
                s.details.job = Some(job);
                tx.wake_after(Duration::from_millis(100));
            }
        }
    }
    if let Some(mut job) = s.details.streams_job.take() {
        match job.poll() {
            Some(Ok(options)) => {
                stream_drawer::set_rows(stream_drawer::from_options(&options));
                changed = true;
            }
            Some(Err(error)) => {
                s.toast(ToastTone::Error, error);
                changed = true;
            }
            None => {
                s.details.streams_job = Some(job);
                tx.wake_after(Duration::from_millis(100));
            }
        }
    }
    changed
}

fn band(inner: El) -> El {
    row().w_full().justify_center().child(inner)
}

fn page_column() -> El {
    col().w_full().max_w(PAGE_MAX).padding(PAD)
}

fn hero(s: &App, is_series: bool, id: &str, kind: &str) -> El {
    let t = s.theme;
    let d = &s.details;
    let play_label = match d.resume() {
        Some((season, episode)) => format!("Resume S{season} E{episode}"),
        None => "Play".to_string(),
    };
    let watched = d.watched;
    let in_library = d.in_library;
    let play_id = id.to_string();
    let play_kind = kind.to_string();

    let mut actions = row().gap(8.0).items_center().child(button(
        t,
        &play_label,
        ButtonKind::Primary,
        Some(IconName::Play),
        move |s: &mut App| {
            start_hero(s, &play_id, &play_kind, is_series);
        },
    ));
    if d.actions_open {
        actions = actions
            .child(round_action(
                t,
                IconName::Check,
                watched,
                if watched {
                    "Mark as unwatched"
                } else {
                    "Mark as watched"
                },
                |s: &mut App| {
                    s.details.watched = !s.details.watched;
                    let on = s.details.watched;
                    s.toast(
                        if on {
                            ToastTone::Success
                        } else {
                            ToastTone::Info
                        },
                        if on {
                            "Marked as watched"
                        } else {
                            "Marked as unwatched"
                        },
                    );
                },
            ))
            .child(round_action(
                t,
                IconName::Library,
                in_library,
                if in_library {
                    "Remove from library"
                } else {
                    "Add to library"
                },
                |s: &mut App| {
                    s.details.in_library = !s.details.in_library;
                    let on = s.details.in_library;
                    s.toast(
                        if on {
                            ToastTone::Success
                        } else {
                            ToastTone::Info
                        },
                        if on {
                            "Added to library"
                        } else {
                            "Removed from library"
                        },
                    );
                },
            ));
    }
    actions = actions.child(round_action(
        t,
        IconName::More,
        d.actions_open,
        if d.actions_open {
            "Hide actions"
        } else {
            "Show actions"
        },
        |s: &mut App| {
            s.details.actions_open = !s.details.actions_open;
        },
    ));

    let title = match d.logo.as_deref() {
        Some(logo) => art::img(t, Some(logo), 280.0, 84.0, 0.0),
        None => text(d.name.as_str())
            .font(TextStyle::new(52.0, 700.0).tracking(-1.4))
            .color(t.text)
            .max_w(760.0)
            .max_lines(2),
    };

    let mut meta_items: Vec<El> = vec![
        text(if is_series { "Series" } else { "Movie" })
            .font(TextStyle::new(13.5, 600.0))
            .color(t.text),
    ];
    if !d.year.is_empty() {
        meta_items.push(plain_meta(t, &d.year));
    }
    if !d.runtime.is_empty() {
        meta_items.push(plain_meta(t, &d.runtime));
    }
    if !d.rating.is_empty() {
        meta_items.push(
            row()
                .items_center()
                .gap(6.0)
                .child(
                    text(d.rating.as_str())
                        .font(TextStyle::new(13.5, 400.0))
                        .color(t.accent),
                )
                .child(imdb_mark(t)),
        );
    }
    if !d.status.is_empty() {
        meta_items.push(plain_meta(t, &d.status));
    }
    for genre in d.genres.iter().take(3) {
        meta_items.push(plain_meta(t, genre));
    }

    col()
        .key("detail-hero")
        .w_full()
        .h(HERO_H)
        .justify_end()
        .fill(t.bg)
        .child(
            el().absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .child(art::backdrop(t, d.background.as_deref())),
        )
        .child(el().absolute(0.0, 0.0).w_full().h_full().linear_gradient(
            0.0,
            [
                (0.0, t.bg),
                (0.14, Color::BLACK.alpha(0.97)),
                (0.30, Color::BLACK.alpha(0.90)),
                (0.46, Color::BLACK.alpha(0.72)),
                (0.62, Color::BLACK.alpha(0.42)),
                (0.80, Color::BLACK.alpha(0.14)),
                (1.0, Color::TRANSPARENT),
            ],
        ))
        .child(el().absolute(0.0, 0.0).w_full().h_full().linear_gradient(
            90.0,
            [
                (0.0, Color::BLACK.alpha(0.52)),
                (0.42, Color::BLACK.alpha(0.22)),
                (0.72, Color::TRANSPARENT),
                (1.0, Color::TRANSPARENT),
            ],
        ))
        .child(band(
            row()
                .w_full()
                .max_w(PAGE_MAX)
                .padding(PAD)
                .gap(36.0)
                .items_end()
                .child(poster_tile(t, &d.name, d.poster.as_deref(), 200.0, 300.0))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(14.0)
                        .child(meta_line(t, meta_items))
                        .child(title)
                        .child(
                            text(d.synopsis.as_str())
                                .font(TextStyle::new(14.5, 400.0).lh(24.0))
                                .color(t.muted)
                                .max_w(640.0)
                                .max_lines(4),
                        )
                        .child(actions),
                ),
        ))
}

fn plain_meta(t: Theme, value: &str) -> El {
    text(value).font(TextStyle::new(13.5, 400.0)).color(t.muted)
}

fn meta_line(t: Theme, items: Vec<El>) -> El {
    let mut line = row().flex_wrap().items_center();
    for (index, item) in items.into_iter().enumerate() {
        if index > 0 {
            line = line.child(
                text("·")
                    .font(TextStyle::new(13.5, 400.0))
                    .color(t.text.alpha(0.30))
                    .mx(10.0),
            );
        }
        line = line.child(item);
    }
    line
}

fn imdb_mark(t: Theme) -> El {
    el().h(12.0)
        .padding(2.0)
        .px(4.0)
        .radius(3.0)
        .center()
        .fill(t.warn)
        .child(
            text("IMDb")
                .font(TextStyle::new(9.0, 800.0))
                .color(Color::BLACK),
        )
}

fn round_action(
    t: Theme,
    name: IconName,
    active: bool,
    label: &str,
    on_press: impl Fn(&mut App) + 'static,
) -> El {
    let ink = if active {
        t.accent_ink
    } else {
        t.text.alpha(0.9)
    };
    el().key(label.to_string())
        .size(44.0, 44.0)
        .radius(22.0)
        .center()
        .fill(if active { t.text } else { t.text.alpha(0.10) })
        .border(1.0, if active { Color::TRANSPARENT } else { t.line })
        .hover_fill(if active {
            t.text.alpha(0.82)
        } else {
            t.text.alpha(0.16)
        })
        .motion(motion::SNAPPY)
        .role("button")
        .label(label)
        .on_press(move |s: &mut App| on_press(s))
        .child(icon(name, 19.0).color(ink))
}

fn episodes_section(s: &App, id: &str, kind: &str) -> El {
    let t = s.theme;
    let episodes = s.details.season_episodes();
    let has_art = s
        .details
        .seasons
        .iter()
        .any(|season| season.poster.is_some());
    band(
        page_column()
            .gap(14.0)
            .child(
                row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap(12.0)
                    .child(
                        text("Episodes")
                            .font(TextStyle::new(22.0, 700.0).tracking(-0.4))
                            .color(t.text),
                    )
                    .child(if has_art { el().w(0.0) } else { season_tabs(s) }),
            )
            .child(if has_art { season_rail(s) } else { el().h(0.0) })
            .child(
                row().w_full().gap(16.0).padding(4.0).scroll_x().children(
                    episodes
                        .iter()
                        .map(|episode| episode_card(s, episode, id, kind)),
                ),
            ),
    )
}

fn season_tabs(s: &App) -> El {
    let t = s.theme;
    row()
        .gap(8.0)
        .flex_wrap()
        .children(s.details.seasons.iter().map(|season| {
            let active = s.details.season == season.number;
            let number = season.number;
            el().key(format!("season-{number}"))
                .padding(6.0)
                .px(12.0)
                .radius(PILL)
                .fill(if active {
                    t.text.alpha(0.12)
                } else {
                    t.text.alpha(0.04)
                })
                .border(1.0, if active { t.line_strong } else { t.line })
                .hover_fill(t.text.alpha(0.10))
                .motion(motion::SNAPPY)
                .role("button")
                .label(format!("Season {number}"))
                .on_press(move |s: &mut App| s.details.season = number)
                .child(
                    text(format!("Season {number}"))
                        .font(TextStyle::new(12.5, 600.0))
                        .color(if active { t.text } else { t.muted }),
                )
        }))
}

fn season_rail(s: &App) -> El {
    let t = s.theme;
    row()
        .w_full()
        .gap(12.0)
        .mb(18.0)
        .scroll_x()
        .children(s.details.seasons.iter().map(|season| {
            let active = s.details.season == season.number;
            let number = season.number;
            col()
                .key(format!("season-art-{number}"))
                .w(118.0)
                .gap(7.0)
                .role("button")
                .label(format!("Season {number}"))
                .on_press(move |s: &mut App| s.details.season = number)
                .child(
                    el().w(118.0)
                        .h(177.0)
                        .radius(RADIUS_SM)
                        .clip_rounded(RADIUS_SM)
                        .fill(t.surface_2)
                        .outline(
                            if active { 2.0 } else { 1.0 },
                            -1.0,
                            if active { t.accent } else { t.line },
                        )
                        .center()
                        .child(
                            text(if number == 0 {
                                "S".to_string()
                            } else {
                                number.to_string()
                            })
                            .font(TextStyle::new(26.0, 600.0))
                            .color(t.faint),
                        )
                        .child(
                            art::img(t, season.poster.as_deref(), 118.0, 177.0, RADIUS_SM)
                                .absolute(0.0, 0.0),
                        ),
                )
                .child(
                    text(if number == 0 {
                        "Specials".to_string()
                    } else {
                        format!("Season {number}")
                    })
                    .font(TextStyle::new(12.0, if active { 600.0 } else { 400.0 }))
                    .color(if active { t.text } else { t.faint }),
                )
        }))
}

fn episode_card(s: &App, episode: &Episode, id: &str, kind: &str) -> El {
    let t = s.theme;
    let season = episode.season;
    let number = episode.number;
    let play_id = id.to_string();
    let play_kind = kind.to_string();
    let play_title = episode.title.clone();
    let marked = s.details.is_marked(season, number);
    let progress = if marked { 1.0 } else { episode.progress };
    let code = format!("S{season} E{number}");
    let status = if marked {
        "Watched"
    } else if progress > 0.0 {
        "In progress"
    } else {
        ""
    };

    el().key(format!("episode-{season}-{number}"))
        .w(EPISODE_W)
        .h(EPISODE_H)
        .radius(RADIUS_SM)
        .clip_rounded(RADIUS_SM)
        .fill(t.surface_2)
        .child(
            el().absolute(0.0, 0.0).w_full().h_full().center().child(
                text(format!("{number:02}"))
                    .font(TextStyle::new(42.0, 300.0))
                    .color(t.text.alpha(0.16)),
            ),
        )
        .child(
            art::img(t, episode.still.as_deref(), EPISODE_W, EPISODE_H, RADIUS_SM)
                .absolute(0.0, 0.0),
        )
        .child(
            el().absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .gradient(Color::TRANSPARENT, Color::BLACK.alpha(0.88)),
        )
        .child(
            col()
                .w_full()
                .h_full()
                .justify_end()
                .padding(16.0)
                .gap(6.0)
                .role("button")
                .label(format!("Play {code}, {}", episode.title))
                .on_press(move |s: &mut App| {
                    let pick = EpisodePick {
                        season: Some(i64::from(season)),
                        episode: Some(i64::from(number)),
                        title: Some(play_title.clone()),
                    };
                    start_streams(s, &play_id, &play_kind, Some(pick));
                })
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(
                            text(code.clone())
                                .font(TextStyle::new(11.0, 600.0))
                                .color(t.text.alpha(0.72)),
                        )
                        .child(
                            text(status)
                                .font(TextStyle::new(11.0, 400.0))
                                .color(t.text.alpha(0.76)),
                        ),
                )
                .child(
                    text(episode.title.as_str())
                        .font(TextStyle::new(16.0, 700.0))
                        .color(t.text)
                        .max_lines(2),
                )
                .child(
                    text(episode.overview.as_str())
                        .font(TextStyle::new(12.5, 400.0).lh(18.5))
                        .color(t.text.alpha(0.84))
                        .max_lines(2),
                )
                .child(if progress > 0.0 && !marked {
                    el().w_full()
                        .h(3.0)
                        .radius(2.0)
                        .fill(t.text.alpha(0.24))
                        .child(el().h(3.0).w_frac(progress).radius(2.0).fill(t.accent))
                } else {
                    el().h(3.0)
                }),
        )
        .child(
            el().pin(None, Some(10.0), Some(10.0), None)
                .size(30.0, 30.0)
                .radius(15.0)
                .center()
                .fill(if marked {
                    t.accent
                } else {
                    Color::BLACK.alpha(0.46)
                })
                .border(
                    1.0,
                    if marked {
                        Color::TRANSPARENT
                    } else {
                        t.text.alpha(0.26)
                    },
                )
                .hover_fill(if marked {
                    t.accent.alpha(0.9)
                } else {
                    Color::BLACK.alpha(0.7)
                })
                .motion(motion::SNAPPY)
                .role("button")
                .label(format!(
                    "Mark {code} as {}",
                    if marked { "unwatched" } else { "watched" }
                ))
                .on_press(move |s: &mut App| toggle_episode(s, season, number))
                .child(icon(IconName::Check, 15.0).color(if marked {
                    t.accent_ink
                } else {
                    t.text
                })),
        )
}

fn toggle_episode(s: &mut App, season: u32, number: u32) {
    let key = (season, number);
    let marked = s.details.marked.contains(&key);
    if marked {
        s.details.marked.retain(|entry| *entry != key);
    } else {
        s.details.marked.push(key);
    }
    s.toast(
        if marked {
            ToastTone::Info
        } else {
            ToastTone::Success
        },
        if marked {
            "Marked as unwatched"
        } else {
            "Marked as watched"
        },
    );
}

fn cast_section(s: &App) -> El {
    let t = s.theme;
    band(
        page_column()
            .gap(16.0)
            .child(
                text("Cast")
                    .font(TextStyle::new(21.0, 700.0).tracking(-0.4))
                    .color(t.text),
            )
            .child(
                row()
                    .w_full()
                    .gap(18.0)
                    .scroll_x()
                    .children(s.details.cast.iter().map(|member| cast_card(s, member))),
            ),
    )
}

fn cast_card(s: &App, member: &CastMember) -> El {
    let t = s.theme;
    let name = member.name.as_str();
    let role = member.role.as_str();
    let face = col()
        .w(112.0)
        .items_center()
        .gap(8.0)
        .child(
            el().size(100.0, 100.0)
                .radius(50.0)
                .clip_rounded(50.0)
                .fill(t.surface_2)
                .outline(1.0, -1.0, t.line)
                .center()
                .child(
                    text(letter(name))
                        .font(TextStyle::new(28.0, 600.0))
                        .color(t.faint),
                )
                .child(art::img(t, member.photo.as_deref(), 100.0, 100.0, 50.0).absolute(0.0, 0.0)),
        )
        .child(
            text(name)
                .font(TextStyle::new(14.0, 500.0))
                .color(t.text)
                .max_lines(1)
                .truncate(),
        )
        .child(
            text(role)
                .font(TextStyle::new(12.5, 400.0))
                .color(t.faint)
                .max_lines(1)
                .truncate(),
        );
    // A face without a person id has nowhere to go.
    if member.person.is_empty() {
        face
    } else {
        let person = member.person.clone();
        let label = format!("{name}, {role}");
        face.key(name.to_string())
            .role("button")
            .label(label)
            .on_press(move |s: &mut App| s.navigate(Route::Person { id: person.clone() }))
    }
}

fn similar_section(s: &App) -> El {
    let t = s.theme;
    let detail = s.details.genres.first().map(String::as_str);
    band(page_column().child(rail(
        t,
        "More like this",
        detail,
        s.details.similar.iter().map(|item| {
            let id = item.id.clone();
            let kind = item.kind.clone();
            let sub = format!(
                "{} · {}",
                item.year,
                if item.kind == "series" {
                    "Show"
                } else {
                    "Movie"
                }
            );
            poster_art_card(
                t,
                &item.name,
                &sub,
                item.poster.as_deref(),
                move |s: &mut App| {
                    s.navigate(Route::Details {
                        id: id.clone(),
                        kind: kind.clone(),
                        preview: None,
                    });
                },
            )
        }),
    )))
}

/// A 2:3 poster with real artwork and a caption, matching `.poster-card`.
fn poster_art_card(
    t: Theme,
    name: &str,
    sub: &str,
    poster: Option<&str>,
    on_press: impl Fn(&mut App) + 'static,
) -> El {
    let (w, h) = (200.0, 300.0);
    col()
        .w(w)
        .gap(9.0)
        .child(
            el().key(name.to_string())
                .w(w)
                .h(h)
                .radius(RADIUS)
                .clip_rounded(RADIUS)
                .fill(t.text.alpha(0.05))
                .hover_fill(t.text.alpha(0.09))
                .motion(motion::SNAPPY)
                .role("button")
                .label(name)
                .on_press(move |s: &mut App| on_press(s))
                .center()
                .child(
                    text(initials(name))
                        .font(TextStyle::new(34.0, 600.0))
                        .color(t.muted),
                )
                .child(art::img(t, poster, w, h, RADIUS).absolute(0.0, 0.0)),
        )
        .child(
            text(name.to_string())
                .font(TextStyle::new(15.0, 600.0))
                .color(t.text)
                .max_lines(1)
                .truncate(),
        )
        .child(
            text(sub.to_string())
                .font(TextStyle::new(13.0, 400.0))
                .color(t.faint)
                .max_lines(1)
                .truncate(),
        )
}

fn poster_tile(t: Theme, name: &str, poster: Option<&str>, w: f32, h: f32) -> El {
    el().w(w)
        .h(h)
        .radius(RADIUS)
        .clip_rounded(RADIUS)
        .fill(t.surface_2)
        .border(1.0, t.line)
        .center()
        .child(
            text(initials(name))
                .font(TextStyle::new(w * 0.18, 600.0))
                .color(t.muted),
        )
        .child(art::img(t, poster, w, h, RADIUS).absolute(0.0, 0.0))
}

fn initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|word| word.chars().next())
        .take(2)
        .collect::<String>()
        .to_uppercase()
}

fn letter(name: &str) -> String {
    name.chars()
        .next()
        .unwrap_or('?')
        .to_uppercase()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::route::Route;
    use rune::{Env, Runtime};

    fn details_frame(s: &App, cx: &mut Cx<App>) -> El {
        view(s, cx, "glass-harbor", "series")
    }

    fn press(rt: &mut Runtime<App>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
    }

    #[test]
    fn details_controls_act_on_mock_state() {
        let mut rt = Runtime::new(
            App::placeholder(),
            details_frame,
            (1440.0, 3000.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        assert_eq!(rt.state.details.season, 1);
        press(&mut rt, "season-2");
        assert_eq!(rt.state.details.season, 2);
        press(&mut rt, "Show actions");
        assert!(rt.state.details.actions_open);
        press(&mut rt, "Add to library");
        assert!(rt.state.details.in_library);
        assert!(!rt.state.toasts.is_empty());
        press(&mut rt, "Mark as watched");
        assert!(rt.state.details.watched);
        press(&mut rt, "Mara Voss");
        assert_eq!(
            rt.state.route,
            Route::Person {
                id: "mara-voss".into()
            }
        );
    }
}
