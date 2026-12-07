//! Library view.

use std::time::Duration;

use duvy_core::Job;
use duvy_core::db::{LibraryItem as CoreItem, ProgressItem};
use rune::tok::motion;
use rune::{Cx, El, TextStyle, Tx, col, el, row, text};

use crate::components::media::{continue_card, poster_card, rail};
use crate::components::ui::{ButtonKind, IconName, button, empty, icon};
use crate::route::{Preview, Route};
use crate::state::{App, ToastTone};
use crate::theme::{PILL, Theme};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Movie,
    Series,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Kind::Movie => "Movie",
            Kind::Series => "Show",
        }
    }

    fn route(self) -> &'static str {
        match self {
            Kind::Movie => "movie",
            Kind::Series => "series",
        }
    }

    fn of(media_type: &str) -> Kind {
        if media_type == "movie" {
            Kind::Movie
        } else {
            Kind::Series
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    Movie,
    Series,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Recent,
    Title,
}

struct Progress {
    episode: String,
    fraction: f32,
}

struct LibraryItem {
    id: String,
    name: String,
    kind: Kind,
    year: String,
    synopsis: String,
    added: u64,
    progress: Option<Progress>,
    /// The stored row, kept so Remove can toggle the exact record.
    stored: Option<CoreItem>,
}

pub struct LibraryState {
    items: Vec<LibraryItem>,
    filter: Filter,
    sort: Sort,
    confirming: Option<String>,
    hovered: Option<String>,
    loaded: bool,
    remove_job: Option<Job<bool>>,
    pending_remove: Option<(String, String)>,
}

impl Default for LibraryState {
    fn default() -> Self {
        LibraryState {
            items: seed(),
            filter: Filter::All,
            sort: Sort::Recent,
            confirming: None,
            hovered: None,
            loaded: false,
            remove_job: None,
            pending_remove: None,
        }
    }
}

fn seed_item(
    id: &str,
    name: &str,
    kind: Kind,
    year: &str,
    synopsis: &str,
    added: u64,
    progress: Option<(&str, f32)>,
) -> LibraryItem {
    LibraryItem {
        id: id.into(),
        name: name.into(),
        kind,
        year: year.into(),
        synopsis: synopsis.into(),
        added,
        progress: progress.map(|(episode, fraction)| Progress {
            episode: episode.into(),
            fraction,
        }),
        stored: None,
    }
}

fn seed() -> Vec<LibraryItem> {
    vec![
        seed_item(
            "severance",
            "Severance",
            Kind::Series,
            "2022",
            "Mark leads a team whose memories are surgically split between work and home.",
            12,
            Some(("S2 · E5", 0.66)),
        ),
        seed_item(
            "dune-two",
            "Dune: Part Two",
            Kind::Movie,
            "2024",
            "Paul Atreides unites with the Fremen to wage war against the House Harkonnen.",
            11,
            None,
        ),
        seed_item(
            "the-bear",
            "The Bear",
            Kind::Series,
            "2022",
            "A young chef returns home to run his family's sandwich shop.",
            10,
            Some(("S3 · E2", 0.42)),
        ),
        seed_item(
            "past-lives",
            "Past Lives",
            Kind::Movie,
            "2023",
            "Two childhood friends reunite in New York decades after Nora moved away.",
            9,
            None,
        ),
        seed_item(
            "shogun",
            "Shōgun",
            Kind::Series,
            "2024",
            "An English sailor arrives in feudal Japan on the eve of a civil war.",
            8,
            None,
        ),
        seed_item(
            "anatomy-of-a-fall",
            "Anatomy of a Fall",
            Kind::Movie,
            "2023",
            "A writer is tried for her husband's death while their son testifies.",
            7,
            None,
        ),
        seed_item(
            "the-last-of-us",
            "The Last of Us",
            Kind::Series,
            "2023",
            "A smuggler escorts a teenager across a ruined United States.",
            6,
            Some(("S1 · E6", 0.18)),
        ),
        seed_item(
            "oppenheimer",
            "Oppenheimer",
            Kind::Movie,
            "2023",
            "The physicist who led the Manhattan Project faces the cost of his work.",
            5,
            None,
        ),
        seed_item(
            "dark",
            "Dark",
            Kind::Series,
            "2017",
            "Four families search for a missing child in a town with a time-worn secret.",
            4,
            None,
        ),
        seed_item(
            "everything-everywhere",
            "Everything Everywhere All at Once",
            Kind::Movie,
            "2022",
            "A laundromat owner is swept into a fight across the multiverse.",
            3,
            None,
        ),
        seed_item(
            "andor",
            "Andor",
            Kind::Series,
            "2022",
            "A thief becomes a rebel in the years before the Galactic Empire tightens its grip.",
            2,
            Some(("S1 · E10", 0.8)),
        ),
        seed_item(
            "perfect-days",
            "Perfect Days",
            Kind::Movie,
            "2023",
            "A Tokyo toilet cleaner finds quiet beauty in his daily routine.",
            1,
            None,
        ),
    ]
}

/// One stored library row, carrying its newest progress entry.
fn from_core(item: &CoreItem, progress: Option<&ProgressItem>) -> LibraryItem {
    LibraryItem {
        id: item.id.clone(),
        name: item.name.clone(),
        kind: Kind::of(&item.media_type),
        year: String::new(),
        synopsis: String::new(),
        added: item.added_at.max(0) as u64,
        progress: progress.map(|entry| Progress {
            episode: episode_label(entry),
            fraction: if entry.duration > 0.0 {
                (entry.position / entry.duration).clamp(0.0, 1.0) as f32
            } else {
                0.0
            },
        }),
        stored: Some(item.clone()),
    }
}

fn episode_label(progress: &ProgressItem) -> String {
    match (progress.season, progress.episode) {
        (Some(season), Some(episode)) => format!("S{season} · E{episode}"),
        (Some(season), None) => format!("S{season}"),
        _ => progress
            .episode_title
            .clone()
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| "Resume".into()),
    }
}

/// The progress list is newest first, so the first hit is the one to resume.
fn newest_progress<'a>(progress: &'a [ProgressItem], meta_id: &str) -> Option<&'a ProgressItem> {
    progress.iter().find(|item| item.meta_id == meta_id)
}

fn load_core(s: &mut App) {
    let (library, progress) = match s.core.as_ref() {
        Some(core) => (core.library_list(), core.progress_list()),
        None => return,
    };
    let progress = match progress {
        Ok(progress) => progress,
        Err(error) => {
            s.toast(
                ToastTone::Error,
                format!("Progress could not load: {error}"),
            );
            Vec::new()
        }
    };
    match library {
        Ok(items) => {
            s.library.items = items
                .iter()
                .map(|item| from_core(item, newest_progress(&progress, &item.id)))
                .collect();
        }
        Err(error) => s.toast(ToastTone::Error, format!("Library could not load: {error}")),
    }
    s.library.loaded = true;
}

/// Loads the saved library once, then settles a pending Remove.
pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let mut changed = false;
    if let Some(mut job) = s.library.remove_job.take() {
        match job.poll() {
            Some(Ok(added)) => {
                if let Some((id, name)) = s.library.pending_remove.take() {
                    s.library.items.retain(|item| item.id != id);
                    if added {
                        // It was already gone from the store, so the toggle re-added it.
                        s.toast(
                            ToastTone::Error,
                            format!("{name} was not stored; refreshing your library"),
                        );
                        s.library.loaded = false;
                    } else {
                        s.toast(ToastTone::Info, format!("Removed {name} from your library"));
                    }
                }
                changed = true;
            }
            Some(Err(error)) => {
                s.library.pending_remove = None;
                s.toast(
                    ToastTone::Error,
                    format!("Could not remove from your library: {error}"),
                );
                changed = true;
            }
            None => {
                s.library.remove_job = Some(job);
                tx.wake_after(Duration::from_millis(100));
            }
        }
    }
    if !s.library.loaded && s.core.is_some() {
        load_core(s);
        changed = true;
    }
    changed
}

fn tab(t: Theme, label: &str, active: bool, target: Route) -> El {
    let mut item = el()
        .key(format!("tab-{label}"))
        .padding(9.0)
        .px(22.0)
        .radius(PILL)
        .fill(if active {
            t.text.alpha(0.10)
        } else {
            rune::Color::TRANSPARENT
        })
        .hover_fill(t.text.alpha(0.07))
        .motion(motion::SNAPPY)
        .role("tab")
        .label(label.to_string())
        .on_press(move |s: &mut App| s.navigate(target.clone()))
        .child(
            text(label)
                .font(TextStyle::new(15.0, 600.0))
                .color(if active { t.text } else { t.muted }),
        );
    if active {
        item = item.current(rune::Current::Page);
    }
    item
}

fn tabs(t: Theme) -> El {
    row()
        .radius(PILL)
        .padding(4.0)
        .gap(4.0)
        .fill(t.surface)
        .border(1.0, t.line)
        .child(tab(t, "Library", true, Route::Library))
        .child(tab(t, "Watched", false, Route::Watched))
}

fn segmented(t: Theme, children: Vec<El>) -> El {
    row()
        .radius(PILL)
        .padding(3.0)
        .gap(2.0)
        .fill(t.text.alpha(0.04))
        .border(1.0, t.line)
        .children(children)
}

fn chip(
    t: Theme,
    key: &str,
    label: String,
    active: bool,
    on_press: impl Fn(&mut App) + 'static,
) -> El {
    el().key(key.to_string())
        .padding(7.0)
        .px(15.0)
        .radius(PILL)
        .fill(if active {
            t.text.alpha(0.09)
        } else {
            rune::Color::TRANSPARENT
        })
        .hover_fill(t.text.alpha(0.06))
        .motion(motion::SNAPPY)
        .role("button")
        .label(label.clone())
        .on_press(move |s: &mut App| on_press(s))
        .child(
            text(label)
                .font(TextStyle::new(12.5, 600.0))
                .color(if active { t.text } else { t.muted }),
        )
}

fn header(s: &App, total: usize, movies: usize, shows: usize, shown: usize) -> El {
    let t = s.theme;
    let summary = if shown == total {
        format!(
            "{total} title{} in your collection",
            if total == 1 { "" } else { "s" }
        )
    } else {
        format!("{shown} of {total} titles")
    };
    let filters = segmented(
        t,
        vec![
            chip(
                t,
                "filter-all",
                format!("All {total}"),
                s.library.filter == Filter::All,
                |s: &mut App| s.library.filter = Filter::All,
            ),
            chip(
                t,
                "filter-movie",
                format!("Movies {movies}"),
                s.library.filter == Filter::Movie,
                |s: &mut App| s.library.filter = Filter::Movie,
            ),
            chip(
                t,
                "filter-series",
                format!("Shows {shows}"),
                s.library.filter == Filter::Series,
                |s: &mut App| s.library.filter = Filter::Series,
            ),
        ],
    );
    let sorts = segmented(
        t,
        vec![
            chip(
                t,
                "sort-recent",
                "Recently added".to_string(),
                s.library.sort == Sort::Recent,
                |s: &mut App| s.library.sort = Sort::Recent,
            ),
            chip(
                t,
                "sort-title",
                "Title A-Z".to_string(),
                s.library.sort == Sort::Title,
                |s: &mut App| s.library.sort = Sort::Title,
            ),
        ],
    );
    row()
        .w_full()
        .items_end()
        .justify_between()
        .flex_wrap()
        .gap(24.0)
        .child(
            col()
                .gap(8.0)
                .items_start()
                .child(tabs(t))
                .child(
                    text("Saved for later")
                        .font(TextStyle::new(30.0, 700.0))
                        .color(t.text),
                )
                .child(
                    text(summary)
                        .font(TextStyle::new(13.0, 400.0))
                        .color(t.faint),
                ),
        )
        .child(
            row()
                .gap(12.0)
                .flex_wrap()
                .items_center()
                .child(filters)
                .child(sorts),
        )
}

fn open(s: &mut App, id: &str) {
    let found = s.library.items.iter().find(|item| item.id == id);
    let Some(item) = found else { return };
    let route = Route::Details {
        id: item.id.clone(),
        kind: item.kind.route().to_string(),
        preview: Some(Preview {
            name: (!item.name.is_empty()).then(|| item.name.clone()),
            poster: None,
            background: None,
            description: (!item.synopsis.is_empty()).then(|| item.synopsis.clone()),
            year: (!item.year.is_empty()).then(|| item.year.clone()),
        }),
    };
    s.navigate(route);
}

fn remove(s: &mut App, id: &str) {
    let found = s.library.items.iter().find(|item| item.id == id);
    let Some(item) = found else { return };
    let name = item.name.clone();
    if s.core.is_some() {
        if s.library.remove_job.is_some() {
            s.library.confirming = None;
            s.library.hovered = None;
            return;
        }
        let stored = item.stored.clone().unwrap_or_else(|| CoreItem {
            id: item.id.clone(),
            media_type: match item.kind {
                Kind::Movie => "movie".into(),
                Kind::Series => "series".into(),
            },
            name: name.clone(),
            poster: None,
            background: None,
            added_at: item.added as i64,
            meta: None,
        });
        let job = s.core.as_ref().map(|core| core.library_toggle(stored));
        s.library.remove_job = job;
        s.library.pending_remove = Some((id.to_string(), name));
    } else {
        s.library.items.retain(|item| item.id != id);
        s.toast(ToastTone::Info, format!("Removed {name} from your library"));
    }
    s.library.confirming = None;
    s.library.hovered = None;
}

fn card(s: &App, item: &LibraryItem) -> El {
    let t = s.theme;
    let id = item.id.clone();
    let name = item.name.clone();
    let confirming = s.library.confirming.as_deref() == Some(item.id.as_str());
    let hovered = s.library.hovered.as_deref() == Some(item.id.as_str());
    let mut sub_parts = Vec::new();
    if !item.year.is_empty() {
        sub_parts.push(item.year.clone());
    }
    sub_parts.push(item.kind.label().to_string());
    if let Some(progress) = &item.progress {
        sub_parts.push(format!("{:.0}%", progress.fraction * 100.0));
    }
    let sub = sub_parts.join(" · ");

    let hover_id = id.clone();
    let press_id = id.clone();
    let mut cell = col()
        .key(format!("cell-{id}"))
        .w(200.0)
        .on_hover_change(move |s: &mut App, inside, _| {
            if inside {
                s.library.hovered = Some(hover_id.clone());
            } else if s.library.hovered.as_deref() == Some(hover_id.as_str()) {
                s.library.hovered = None;
            }
        })
        .child(poster_card(
            t,
            &name,
            &sub,
            item.progress.as_ref().map(|progress| progress.fraction),
            false,
            move |s: &mut App| open(s, &press_id),
        ));

    if confirming {
        let remove_id = id.clone();
        cell = cell.child(
            col()
                .w_full()
                .gap(8.0)
                .mt(10.0)
                .child(
                    button(t, "Remove", ButtonKind::Danger, None, move |s: &mut App| {
                        remove(s, &remove_id)
                    })
                    .key(format!("confirm-remove-{id}"))
                    .w_full(),
                )
                .child(
                    button(t, "Keep", ButtonKind::Ghost, None, |s: &mut App| {
                        s.library.confirming = None
                    })
                    .key(format!("confirm-keep-{id}"))
                    .w_full(),
                ),
        );
    } else if hovered {
        let confirm_id = id.clone();
        cell = cell.child(
            el().key(format!("remove-{id}"))
                .size(28.0, 28.0)
                .radius(PILL)
                .center()
                .pin(None, Some(8.0), Some(8.0), None)
                .fill(t.surface_2)
                .border(1.0, t.line)
                .hover_fill(t.danger.alpha(0.16))
                .motion(motion::SNAPPY)
                .role("button")
                .label(format!("Remove {name} from your library"))
                .on_press(move |s: &mut App| s.library.confirming = Some(confirm_id.clone()))
                .child(icon(IconName::X, 14.0).color(t.muted)),
        );
    }
    cell
}

fn continue_rail(s: &App) -> Option<El> {
    let t = s.theme;
    let cards: Vec<El> = s
        .library
        .items
        .iter()
        .filter_map(|item| item.progress.as_ref().map(|progress| (item, progress)))
        .take(5)
        .map(|(item, progress)| {
            continue_card(
                t,
                &item.name,
                &format!(
                    "{} · {:.0}% watched",
                    progress.episode,
                    progress.fraction * 100.0
                ),
                progress.fraction,
                |s: &mut App| s.navigate(Route::Player),
            )
        })
        .collect();
    if cards.is_empty() {
        None
    } else {
        Some(rail(
            t,
            "Continue watching",
            Some("Pick up where you left off"),
            cards,
        ))
    }
}

fn empty_state(s: &App) -> El {
    let t = s.theme;
    let (title, body) = match s.library.filter {
        Filter::All => (
            "Nothing saved yet",
            "Use the Library button on any title to keep it here. Your watch progress shows up automatically.",
        ),
        Filter::Movie => (
            "No movies saved",
            "Movies you add from any catalog land here.",
        ),
        Filter::Series => (
            "No shows saved",
            "Shows you add from any catalog land here.",
        ),
    };
    let action = match s.library.filter {
        Filter::All => button(
            t,
            "Back to home",
            ButtonKind::Primary,
            Some(IconName::Home),
            |s: &mut App| s.navigate(Route::Home),
        ),
        _ => button(
            t,
            "Show all titles",
            ButtonKind::Primary,
            Some(IconName::Library),
            |s: &mut App| s.library.filter = Filter::All,
        ),
    };
    col()
        .w_full()
        .items_center()
        .gap(8.0)
        .child(empty(t, title, body))
        .child(action)
}

pub fn view(s: &App, _cx: &mut Cx<App>) -> El {
    let total = s.library.items.len();
    let movies = s
        .library
        .items
        .iter()
        .filter(|item| item.kind == Kind::Movie)
        .count();
    let shows = total - movies;
    let mut list: Vec<&LibraryItem> = s
        .library
        .items
        .iter()
        .filter(|item| match s.library.filter {
            Filter::All => true,
            Filter::Movie => item.kind == Kind::Movie,
            Filter::Series => item.kind == Kind::Series,
        })
        .collect();
    match s.library.sort {
        Sort::Recent => list.sort_by(|a, b| b.added.cmp(&a.added)),
        Sort::Title => list.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
    }

    let mut page = col()
        .key("library-page")
        .w_full()
        .padding(48.0)
        .max_w(1200.0)
        .gap(24.0)
        .child(header(s, total, movies, shows, list.len()));

    if let Some(rail) = continue_rail(s) {
        page = page.child(rail);
    }

    if list.is_empty() {
        page = page.child(empty_state(s));
    } else {
        page = page.child(
            el().key("library-grid")
                .w_full()
                .auto_fill_columns(200.0)
                .gaps(28.0, 16.0)
                .children(list.into_iter().map(|item| card(s, item))),
        );
    }

    page
}
