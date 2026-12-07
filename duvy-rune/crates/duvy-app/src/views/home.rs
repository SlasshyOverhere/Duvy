//! Home view: the featured hero, then the catalog rails.

use std::time::Duration;

use duvy_core::Job;
use duvy_core::addons::MetaPreview;
use duvy_core::models::HomeFeed;
use rune::{Cx, El, Tx, col, el, row};

use crate::components::media::{continue_card, hero, poster_card, rail};
use crate::route::{Preview, Route};
use crate::state::App;
use crate::theme::Theme;

/// One catalog entry a rail can draw.
#[derive(Clone)]
pub struct HomeItem {
    pub id: String,
    pub kind: &'static str,
    pub name: String,
    pub year: String,
    pub rating: String,
    pub runtime: String,
    pub genres: String,
    pub synopsis: String,
    pub poster: Option<String>,
    pub background: Option<String>,
}

/// A titled set of catalog entries.
pub struct HomeRow {
    pub title: String,
    pub items: Vec<HomeItem>,
}

/// A resume card in the continue rail.
pub struct ContinueItem {
    pub id: String,
    pub name: String,
    pub sub: String,
    pub progress: f32,
}

/// Home's own state: the featured title and the rails under it.
pub struct HomeState {
    pub hero: HomeItem,
    pub rows: Vec<HomeRow>,
    pub continue_items: Vec<ContinueItem>,
    /// The running backend feed request.
    pub job: Option<Job<HomeFeed>>,
    pub loading: bool,
    /// Set when the feed failed; the mock rows stay on screen.
    pub error: Option<String>,
    /// A real feed has been applied, so the job is not restarted.
    pub loaded: bool,
}

impl Default for HomeState {
    fn default() -> Self {
        // Placeholder catalog until the backend feed is wired.
        let rows = vec![
            HomeRow {
                title: "Trending".into(),
                items: vec![
                    title("tt11280740", "Severance", "series", "2022", "8.7"),
                    title("tt2788316", "Shogun", "series", "2024", "8.6"),
                    title("tt14452776", "The Bear", "series", "2022", "8.4"),
                    title("tt15239678", "Dune: Part Two", "movie", "2024", "8.5"),
                    title("tt15398776", "Oppenheimer", "movie", "2023", "8.3"),
                    title("tt14230458", "Poor Things", "movie", "2023", "7.8"),
                    title("tt13238346", "Past Lives", "movie", "2023", "7.8"),
                    title("tt14849194", "The Holdovers", "movie", "2023", "7.9"),
                    title("tt17009710", "Anatomy of a Fall", "movie", "2023", "7.7"),
                    title(
                        "tt5537002",
                        "Killers of the Flower Moon",
                        "movie",
                        "2023",
                        "7.6",
                    ),
                ],
            },
            HomeRow {
                title: "Popular movies".into(),
                items: vec![
                    title("tt0068646", "The Godfather", "movie", "1972", "9.2"),
                    title("tt6751668", "Parasite", "movie", "2019", "8.5"),
                    title("tt2582802", "Whiplash", "movie", "2014", "8.5"),
                    title(
                        "tt6710474",
                        "Everything Everywhere All at Once",
                        "movie",
                        "2022",
                        "7.8",
                    ),
                    title("tt1392190", "Mad Max: Fury Road", "movie", "2015", "8.1"),
                    title(
                        "tt2278388",
                        "The Grand Budapest Hotel",
                        "movie",
                        "2014",
                        "8.1",
                    ),
                    title(
                        "tt0477348",
                        "No Country for Old Men",
                        "movie",
                        "2007",
                        "8.2",
                    ),
                    title("tt0245429", "Spirited Away", "movie", "2001", "8.6"),
                    title("tt0113277", "Heat", "movie", "1995", "8.3"),
                    title("tt3783958", "La La Land", "movie", "2016", "8.0"),
                ],
            },
            HomeRow {
                title: "Sci-Fi picks".into(),
                items: vec![
                    title("tt2543164", "Arrival", "movie", "2016", "7.9"),
                    title("tt1856101", "Blade Runner 2049", "movie", "2017", "8.0"),
                    title("tt0470752", "Ex Machina", "movie", "2014", "7.7"),
                    title("tt2798920", "Annihilation", "movie", "2018", "6.8"),
                    title("tt0206634", "Children of Men", "movie", "2006", "7.9"),
                    title("tt1182345", "Moon", "movie", "2009", "7.8"),
                    title("tt0448134", "Sunshine", "movie", "2007", "7.2"),
                    title("tt1441395", "Under the Skin", "movie", "2013", "6.3"),
                    title("tt0390384", "Primer", "movie", "2004", "6.9"),
                    title("tt2866360", "Coherence", "movie", "2013", "7.2"),
                ],
            },
        ];
        HomeState {
            hero: hero_item(),
            rows,
            continue_items: vec![
                ContinueItem {
                    id: "tt11280740".into(),
                    name: "Severance".into(),
                    sub: "S2 E3 · 12 min left".into(),
                    progress: 0.42,
                },
                ContinueItem {
                    id: "tt15239678".into(),
                    name: "Dune: Part Two".into(),
                    sub: "Movie · 1h 6m left".into(),
                    progress: 0.61,
                },
                ContinueItem {
                    id: "tt2788316".into(),
                    name: "Shogun".into(),
                    sub: "S1 E5 · 23 min left".into(),
                    progress: 0.28,
                },
                ContinueItem {
                    id: "tt14452776".into(),
                    name: "The Bear".into(),
                    sub: "S3 E2 · 6 min left".into(),
                    progress: 0.81,
                },
            ],
            job: None,
            loading: false,
            error: None,
            loaded: false,
        }
    }
}

/// Starts the home feed once, then folds its result into the view state.
pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let mut changed = false;
    if s.home.job.is_none()
        && !s.home.loaded
        && s.home.error.is_none()
        && let Some(core) = &s.core
    {
        s.home.job = Some(core.home_feed());
        s.home.loading = true;
        changed = true;
    }
    if let Some(mut job) = s.home.job.take() {
        match job.poll() {
            Some(Ok(feed)) => {
                s.home.loaded = true;
                s.home.loading = false;
                s.home.error = None;
                apply_feed(&mut s.home, feed);
                changed = true;
            }
            Some(Err(error)) => {
                s.home.loading = false;
                s.home.error = Some(error);
                changed = true;
            }
            None => {
                s.home.job = Some(job);
                tx.wake_after(Duration::from_millis(100));
            }
        }
    }
    changed
}

fn apply_feed(state: &mut HomeState, feed: HomeFeed) {
    let rows: Vec<HomeRow> = feed
        .rows
        .into_iter()
        .filter_map(|row| {
            let items: Vec<HomeItem> = row
                .items
                .into_iter()
                .filter_map(item_from_preview)
                .collect();
            (!items.is_empty()).then(|| HomeRow {
                title: row.title,
                items,
            })
        })
        .collect();
    // The first item of the first row leads the page.
    if let Some(featured) = rows.first().and_then(|row| row.items.first()) {
        state.hero = featured.clone();
    }
    state.rows = rows;
    state.continue_items = feed
        .continue_watching
        .into_iter()
        .map(continue_item)
        .collect();
}

fn item_from_preview(meta: MetaPreview) -> Option<HomeItem> {
    if meta.name.trim().is_empty() {
        return None;
    }
    let kind = media_kind(&meta.media_type);
    let year = meta
        .release_info
        .as_deref()
        .map(|info| info.chars().take(4).collect())
        .unwrap_or_default();
    Some(HomeItem {
        id: meta.id,
        kind,
        name: meta.name,
        year,
        rating: meta.imdb_rating.unwrap_or_default(),
        runtime: meta.runtime.unwrap_or_default(),
        genres: meta.genres.unwrap_or_default().join(" · "),
        synopsis: meta.description.unwrap_or_default(),
        poster: meta.poster,
        background: meta.background,
    })
}

fn media_kind(media_type: &str) -> &'static str {
    if media_type == "series" || media_type == "tv" {
        "series"
    } else {
        "movie"
    }
}

fn continue_item(progress: duvy_core::db::ProgressItem) -> ContinueItem {
    let fraction = if progress.duration > 0.0 {
        (progress.position / progress.duration) as f32
    } else {
        0.0
    };
    let episode = match (progress.season, progress.episode) {
        (Some(season), Some(episode)) => format!("S{season} E{episode}"),
        _ if progress.media_type == "series" => "Show".to_string(),
        _ => "Movie".to_string(),
    };
    let sub = if progress.duration > 0.0 {
        let minutes = ((progress.duration - progress.position).max(0.0) / 60.0).round() as i64;
        format!("{episode} · {}", left_label(minutes))
    } else {
        episode
    };
    ContinueItem {
        id: progress.meta_id,
        name: progress.name,
        sub,
        progress: fraction.clamp(0.0, 1.0),
    }
}

fn left_label(minutes: i64) -> String {
    if minutes >= 60 {
        format!("{}h {}m left", minutes / 60, minutes % 60)
    } else {
        format!("{minutes} min left")
    }
}

fn title(id: &str, name: &str, kind: &'static str, year: &str, rating: &str) -> HomeItem {
    HomeItem {
        id: id.into(),
        kind,
        name: name.into(),
        year: year.into(),
        rating: rating.into(),
        runtime: String::new(),
        genres: String::new(),
        synopsis: String::new(),
        poster: None,
        background: None,
    }
}

fn hero_item() -> HomeItem {
    HomeItem {
        runtime: "2h 46m".into(),
        genres: "Sci-Fi · Adventure".into(),
        synopsis: "Paul Atreides unites with Chani and the Fremen while seeking revenge against the conspirators who destroyed his family - and must prevent a terrible future only he can foresee.".into(),
        ..title("tt15239678", "Dune: Part Two", "movie", "2024", "8.5")
    }
}

/// The hero's meta strip: rating, year, runtime, genres.
fn meta_line(item: &HomeItem) -> String {
    let mut parts = Vec::new();
    if !item.rating.is_empty() {
        parts.push(format!("{} IMDb", item.rating));
    }
    if !item.year.is_empty() {
        parts.push(item.year.clone());
    }
    for extra in [&item.runtime, &item.genres] {
        if !extra.is_empty() {
            parts.push(extra.clone());
        }
    }
    parts.join(" · ")
}

fn subtitle(item: &HomeItem) -> String {
    let kind = if item.kind == "series" {
        "Show"
    } else {
        "Movie"
    };
    if item.year.is_empty() {
        kind.to_string()
    } else {
        format!("{} · {}", item.year, kind)
    }
}

fn preview_of(item: &HomeItem) -> Preview {
    Preview {
        name: Some(item.name.clone()),
        poster: item.poster.clone(),
        background: item.background.clone(),
        description: (!item.synopsis.is_empty()).then(|| item.synopsis.clone()),
        year: (!item.year.is_empty()).then(|| item.year.clone()),
    }
}

fn open_details(item: &HomeItem) -> impl Fn(&mut App) + use<> {
    let route = Route::Details {
        id: item.id.clone(),
        kind: item.kind.to_string(),
        preview: Some(preview_of(item)),
    };
    move |s: &mut App| s.navigate(route.clone())
}

fn play() -> impl Fn(&mut App) {
    |s: &mut App| s.navigate(Route::Player)
}

/// A poster card with its resume bar drawn over the bottom of the frame.
fn poster(t: Theme, item: &HomeItem, progress: Option<f32>) -> El {
    let card = poster_card(
        t,
        &item.name,
        &subtitle(item),
        None,
        false,
        open_details(item),
    );
    match progress {
        Some(progress) => {
            let frame_h = 200.0 * 3.0 / 2.0;
            el().child(card).child(
                row()
                    .absolute(0.0, frame_h - 3.0)
                    .w(200.0)
                    .h(3.0)
                    .fill(rune::Color::BLACK.alpha(0.55))
                    .child(el().h(3.0).w_frac(progress.clamp(0.0, 1.0)).fill(t.text)),
            )
        }
        None => card,
    }
}

pub fn view(s: &App, _cx: &mut Cx<App>) -> El {
    let t = s.theme;
    let featured = &s.home.hero;

    let mut body = col().key("home-body").w_full().padding(48.0).pt(32.0);

    if !s.home.continue_items.is_empty() {
        body = body.child(rail(
            t,
            "Continue watching",
            None,
            s.home
                .continue_items
                .iter()
                .map(|entry| continue_card(t, &entry.name, &entry.sub, entry.progress, play())),
        ));
    }

    for row in &s.home.rows {
        body = body.child(rail(
            t,
            &row.title,
            None,
            row.items.iter().map(|item| {
                let progress = s
                    .home
                    .continue_items
                    .iter()
                    .find(|entry| entry.id == item.id)
                    .map(|entry| entry.progress);
                poster(t, item, progress)
            }),
        ));
    }

    col()
        .key("home")
        .w_full()
        .child(hero(
            t,
            &featured.name,
            &meta_line(featured),
            &featured.synopsis,
            play(),
            open_details(featured),
        ))
        .child(body)
}
