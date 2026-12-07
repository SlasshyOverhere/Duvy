//! Home view: the featured hero, then the catalog rails.

use std::time::Duration;

use duvy_core::Job;
use duvy_core::addons::MetaPreview;
use duvy_core::models::HomeFeed;
use rune::{Cx, El, Tx, col, el};

use crate::components::art;
use crate::components::icons::IconName;
use crate::components::media::{
    HeroData, HeroMeta, continue_art, continue_feature, hero_feature, poster_art, rail,
};
use crate::route::{Preview, Route};
use crate::state::{App, ToastTone};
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
    pub logo: Option<String>,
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
    pub art: Option<String>,
    pub logo: Option<String>,
    pub badge: Option<String>,
}

/// Home's own state: the featured title and the rails under it.
pub struct HomeState {
    pub hero: HomeItem,
    pub rows: Vec<HomeRow>,
    pub continue_items: Vec<ContinueItem>,
    /// The featured title's library state, toggled from the hero.
    pub hero_in_library: bool,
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
                mock_continue("tt11280740", "Severance", "S2 · E3 · 12 min left", 0.42),
                mock_continue("tt15239678", "Dune: Part Two", "Movie · 1h 6m left", 0.61),
                mock_continue("tt2788316", "Shogun", "S1 · E5 · 23 min left", 0.28),
                mock_continue("tt14452776", "The Bear", "S3 · E2 · 6 min left", 0.81),
            ],
            hero_in_library: false,
            job: None,
            loading: false,
            error: None,
            loaded: false,
        }
    }
}

fn mock_continue(id: &str, name: &str, sub: &str, progress: f32) -> ContinueItem {
    ContinueItem {
        id: id.into(),
        name: name.into(),
        sub: sub.into(),
        progress,
        art: None,
        logo: None,
        badge: None,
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
    // A progress row carries no logo, so borrow the one the catalog has.
    let logo_for = |id: &str| {
        rows.iter()
            .flat_map(|row| row.items.iter())
            .find(|item| item.id == id)
            .and_then(|item| item.logo.clone())
    };
    let continue_items = feed
        .continue_watching
        .into_iter()
        .map(|progress| {
            let logo = logo_for(&progress.meta_id);
            continue_item(progress, logo)
        })
        .collect();
    state.rows = rows;
    state.continue_items = continue_items;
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
        logo: meta.logo,
    })
}

fn media_kind(media_type: &str) -> &'static str {
    if media_type == "series" || media_type == "tv" {
        "series"
    } else {
        "movie"
    }
}

fn continue_item(progress: duvy_core::db::ProgressItem, logo: Option<String>) -> ContinueItem {
    let fraction = if progress.duration > 0.0 {
        (progress.position / progress.duration) as f32
    } else {
        0.0
    };
    let mut parts = vec![match (progress.season, progress.episode) {
        (Some(season), Some(episode)) => format!("S{season} · E{episode}"),
        _ if progress.media_type == "series" => "Show".to_string(),
        _ => "Movie".to_string(),
    }];
    if let Some(title) = progress.episode_title.filter(|title| !title.is_empty()) {
        parts.push(title);
    }
    if progress.duration > 0.0 {
        let minutes = ((progress.duration - progress.position).max(0.0) / 60.0).round() as i64;
        parts.push(left_label(minutes));
    }
    ContinueItem {
        id: progress.meta_id,
        name: progress.name,
        sub: parts.join(" · "),
        progress: fraction.clamp(0.0, 1.0),
        art: progress.background.or(progress.poster),
        logo,
        badge: None,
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
        logo: None,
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

/// The hero's meta strip: rating, year, runtime, genres, each with its icon.
fn hero_meta(item: &HomeItem) -> Vec<HeroMeta> {
    let mut meta = Vec::new();
    if !item.rating.is_empty() {
        meta.push(HeroMeta {
            icon: IconName::Star,
            value: item.rating.clone(),
        });
    }
    if !item.year.is_empty() {
        meta.push(HeroMeta {
            icon: IconName::Calendar,
            value: item.year.clone(),
        });
    }
    if !item.runtime.is_empty() {
        meta.push(HeroMeta {
            icon: IconName::Clock,
            value: item.runtime.clone(),
        });
    }
    for genre in item
        .genres
        .split(" · ")
        .filter(|genre| !genre.is_empty())
        .take(3)
    {
        meta.push(HeroMeta {
            icon: IconName::Tag,
            value: genre.to_string(),
        });
    }
    meta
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

/// A poster card with its artwork and resume bar.
fn poster(t: Theme, item: &HomeItem, progress: Option<f32>) -> El {
    poster_art(
        t,
        &item.name,
        &subtitle(item),
        item.poster.as_deref(),
        progress,
        open_details(item),
    )
}

/// Toggles the featured title in the library and says so.
fn toggle_hero_library(name: String) -> impl Fn(&mut App) {
    move |s: &mut App| {
        let on = !s.home.hero_in_library;
        s.home.hero_in_library = on;
        s.toast(
            if on {
                ToastTone::Success
            } else {
                ToastTone::Info
            },
            if on {
                format!("Added {name} to your library")
            } else {
                format!("Removed {name} from your library")
            },
        );
    }
}

/// The featured art, blurred and faded, lighting the page under the fold.
fn ambient(t: Theme, background: &str) -> El {
    el().key("ambient")
        .absolute(0.0, 0.0)
        .w_full()
        .h(1100.0)
        .child(art::backdrop(t, Some(background)).blur(64.0).opacity(0.35))
        .child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .linear_gradient(
                    std::f32::consts::PI,
                    [(0.0, t.bg.alpha(0.2)), (0.55, t.bg.alpha(0.7)), (1.0, t.bg)],
                ),
        )
}

pub fn view(s: &App, _cx: &mut Cx<App>) -> El {
    let t = s.theme;
    let featured = &s.home.hero;
    // 85vh of the 920pt default window; Rune has no viewport unit.
    let hero_height = 782.0;

    let mut body = col()
        .key("home-body")
        .w_full()
        .padding(48.0)
        .pt(32.0)
        .pb(0.0);

    if !s.home.continue_items.is_empty() {
        body = body.child(rail(
            t,
            "Continue watching",
            None,
            s.home
                .continue_items
                .iter()
                .map(|entry| match entry.logo.as_deref() {
                    Some(logo) => continue_feature(
                        t,
                        &entry.name,
                        &entry.sub,
                        entry.art.as_deref(),
                        Some(logo),
                        entry.progress,
                        entry.badge.as_deref(),
                        play(),
                    ),
                    None => continue_art(
                        t,
                        &entry.name,
                        &entry.sub,
                        entry.art.as_deref(),
                        entry.progress,
                        entry.badge.as_deref(),
                        play(),
                    ),
                }),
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

    let mut page = col().key("home").w_full().pb(96.0);
    if let Some(background) = &featured.background {
        page = page.child(ambient(t, background));
    }
    page.child(hero_feature(
        t,
        HeroData {
            name: &featured.name,
            logo: featured.logo.as_deref(),
            backdrop: featured.background.as_deref(),
            meta: hero_meta(featured),
            synopsis: &featured.synopsis,
            in_library: s.home.hero_in_library,
        },
        hero_height,
        play(),
        toggle_hero_library(featured.name.clone()),
        open_details(featured),
    ))
    .child(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::route::Route;
    use rune::{Env, Runtime};

    fn home_frame(s: &App, cx: &mut Cx<App>) -> El {
        view(s, cx)
    }

    fn press(rt: &mut Runtime<App>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
    }

    #[test]
    fn home_renders_and_hero_actions_work() {
        let mut rt = Runtime::new(
            App::placeholder(),
            home_frame,
            (1440.0, 920.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        press(&mut rt, "Add to library");
        assert!(rt.state.home.hero_in_library);
        assert!(!rt.state.toasts.is_empty());
        press(&mut rt, "hero-info");
        assert!(matches!(rt.state.route, Route::Details { .. }));
        press(&mut rt, "hero-play");
        assert_eq!(rt.state.route, Route::Player);
    }
}
