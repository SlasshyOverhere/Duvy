//! Search view: the query field, recent searches and the results grid.
//!
//! With no core (headless scenes, tests) the mock catalogue answers locally;
//! with a core, a submitted query runs through `DuvyCore::search`.

use std::time::Duration;

use duvy_core::Job;
use duvy_core::addons::MetaPreview;
use rune::tok::motion;
use rune::{Cx, El, Key, KeyEvent, TextEdit, TextStyle, Tx, col, el, row, text, text_input};

use crate::components::media::poster_card;
use crate::components::ui::{ButtonKind, IconName, button, empty, icon, icon_button};
use crate::route::{Preview, Route};
use crate::state::App;
use crate::theme::{PAGE_MAX, PILL, RADIUS, RADIUS_SM, Theme};

const RECENT_MAX: usize = 8;
/// How long the placeholder search shows its skeleton before the grid.
const SEARCH_DELAY: Duration = Duration::from_millis(320);

/// One catalogue hit: mock rows and backend results share the same card.
#[derive(Clone)]
struct Hit {
    id: String,
    name: String,
    kind: String,
    year: String,
    rating: Option<String>,
    poster: Option<String>,
    background: Option<String>,
    description: Option<String>,
}

const MOCK_HITS: [(&str, &str, &str, &str); 14] = [
    ("tt1160419", "Dune", "movie", "2021"),
    ("tt15239678", "Dune: Part Two", "movie", "2024"),
    ("tt10466882", "Dune: Prophecy", "series", "2024"),
    ("tt11280740", "Severance", "series", "2022"),
    ("tt1856101", "Blade Runner 2049", "movie", "2017"),
    ("tt14452776", "The Bear", "series", "2022"),
    ("tt0816692", "Interstellar", "movie", "2014"),
    ("tt3581920", "The Last of Us", "series", "2023"),
    ("tt2543164", "Arrival", "movie", "2016"),
    ("tt14688458", "Silo", "series", "2023"),
    ("tt15398776", "Oppenheimer", "movie", "2023"),
    ("tt5753856", "Dark", "series", "2017"),
    ("tt3397884", "Sicario", "movie", "2015"),
    ("tt9253284", "Andor", "series", "2022"),
];

fn mock_hits() -> Vec<Hit> {
    MOCK_HITS
        .iter()
        .map(|(id, name, kind, year)| Hit {
            id: (*id).into(),
            name: (*name).into(),
            kind: (*kind).into(),
            year: (*year).into(),
            rating: None,
            poster: None,
            background: None,
            description: None,
        })
        .collect()
}

/// Search's own state: the editable field, the active query and its results.
pub struct SearchState {
    edit: TextEdit,
    query: String,
    recent: Vec<String>,
    catalogue: Vec<Hit>,
    /// The route query the field last synced from, so a remount doesn't clobber edits.
    route_query: Option<String>,
    busy: bool,
    /// Invalidates a placeholder round-trip when the query moves on.
    run: u64,
    /// The running backend search.
    job: Option<Job<Vec<MetaPreview>>>,
    /// The query the job was started for.
    job_query: String,
    /// The query whose results are in real.
    loaded_query: Option<String>,
    /// Backend hits; the mock catalogue is used until one lands.
    real: Vec<Hit>,
    error: Option<String>,
}

impl Default for SearchState {
    fn default() -> Self {
        SearchState {
            edit: TextEdit::default(),
            query: String::new(),
            recent: vec![
                "dune".into(),
                "severance".into(),
                "arrival".into(),
                "the bear".into(),
            ],
            catalogue: mock_hits(),
            route_query: None,
            busy: false,
            run: 0,
            job: None,
            job_query: String::new(),
            loaded_query: None,
            real: Vec::new(),
            error: None,
        }
    }
}

impl SearchState {
    /// Takes the query the route opened with, once per route value.
    fn adopt(&mut self, query: &str) {
        if self.route_query.as_deref() == Some(query) {
            return;
        }
        self.route_query = Some(query.to_string());
        self.query = query.to_string();
        self.edit.replace_text(query);
        self.busy = false;
        self.run += 1;
    }

    fn set_query(&mut self, term: &str) {
        self.edit.replace_text(term);
        self.query = term.to_string();
        self.route_query = Some(term.to_string());
        self.busy = false;
        self.run += 1;
    }

    fn clear(&mut self) {
        self.edit.clear();
        self.query.clear();
        self.route_query = Some(String::new());
        self.busy = false;
        self.run += 1;
    }

    fn remember(&mut self, term: &str) {
        let term = term.trim();
        if term.is_empty() {
            return;
        }
        self.recent
            .retain(|entry| !entry.eq_ignore_ascii_case(term));
        self.recent.insert(0, term.to_string());
        self.recent.truncate(RECENT_MAX);
    }

    fn forget(&mut self, term: &str) {
        self.recent.retain(|entry| entry != term);
    }

    fn backend_mode(&self) -> bool {
        self.job.is_some() || self.loaded_query.is_some()
    }

    fn results(&self) -> Vec<Hit> {
        let needle = self.query.to_lowercase();
        if self.backend_mode() {
            // A stale query still narrows the last backend answer locally.
            let current = self.loaded_query.as_deref() == Some(self.query.as_str());
            return self
                .real
                .iter()
                .filter(|hit| current || hit.name.to_lowercase().contains(&needle))
                .cloned()
                .collect();
        }
        self.catalogue
            .iter()
            .filter(|hit| hit.name.to_lowercase().contains(&needle))
            .cloned()
            .collect()
    }
}

fn on_input(s: &mut App, _tx: &mut Tx) {
    let typed = s.search.edit.text.trim().to_string();
    s.search.query = typed;
    s.search.busy = false;
    s.search.run += 1;
}

fn on_input_key(s: &mut App, key: &KeyEvent, tx: &mut Tx) -> bool {
    match &key.key {
        Key::Escape => {
            s.search.clear();
            tx.focus("search-field", false);
            true
        }
        _ => false,
    }
}

fn submit(s: &mut App, _tx: &mut Tx) {
    let term = s.search.edit.text.trim().to_string();
    if term.is_empty() {
        return;
    }
    s.search.remember(&term);
    s.search.query = term.clone();
    s.search.route_query = Some(term.clone());
    s.search.busy = true;
    s.search.run += 1;
    match &s.core {
        Some(core) => {
            s.search.error = None;
            s.search.loaded_query = None;
            s.search.job_query = term.clone();
            s.search.job = Some(core.search(term.clone()));
        }
        None => {
            let run = s.search.run;
            let spawned = match s.handle.clone() {
                Some(handle) => rune::task::spawn_after("duvy-search", SEARCH_DELAY, move || {
                    handle.update_urgent(move |s: &mut App, _tx: &mut Tx| {
                        if s.search.run == run {
                            s.search.busy = false;
                        }
                    });
                })
                .is_ok(),
                None => false,
            };
            if !spawned {
                s.search.busy = false;
            }
        }
    }
    s.navigate(Route::Search { query: term });
}

/// Polls a backend search, and starts one queued by a route change.
pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let mut changed = false;
    if s.search.job.is_none()
        && s.search.busy
        && !s.search.query.is_empty()
        && s.search.loaded_query.as_deref() != Some(s.search.query.as_str())
        && let Some(core) = &s.core
    {
        s.search.job_query = s.search.query.clone();
        s.search.job = Some(core.search(s.search.query.clone()));
        changed = true;
    }
    if let Some(mut job) = s.search.job.take() {
        match job.poll() {
            Some(Ok(items)) => {
                let was_busy = s.search.busy;
                let for_query = s.search.job_query.clone();
                s.search.loaded_query = Some(for_query.clone());
                s.search.real = items.into_iter().filter_map(hit_from_preview).collect();
                s.search.error = None;
                // A route change while this ran re-arms the new query.
                s.search.busy = was_busy && s.search.query != for_query;
                changed = true;
            }
            Some(Err(error)) => {
                let was_busy = s.search.busy;
                let for_query = s.search.job_query.clone();
                s.search.loaded_query = Some(for_query.clone());
                s.search.error = Some(error);
                s.search.busy = was_busy && s.search.query != for_query;
                changed = true;
            }
            None => {
                s.search.job = Some(job);
                tx.wake_after(Duration::from_millis(100));
            }
        }
    }
    changed
}

fn hit_from_preview(meta: MetaPreview) -> Option<Hit> {
    if meta.name.trim().is_empty() {
        return None;
    }
    let kind = if meta.media_type == "series" || meta.media_type == "tv" {
        "series"
    } else {
        "movie"
    };
    Some(Hit {
        id: meta.id,
        name: meta.name,
        kind: kind.into(),
        year: meta
            .release_info
            .map(|info| info.chars().take(4).collect())
            .unwrap_or_default(),
        rating: meta.imdb_rating,
        poster: meta.poster,
        background: meta.background,
        description: meta.description,
    })
}

/// "/" focuses the field, as the hint in the empty field promises.
fn focus_shortcut(_s: &mut App, key: &KeyEvent, tx: &mut Tx) -> bool {
    if tx.text_focused() {
        return false;
    }
    if matches!(&key.key, Key::Text(t) if t == "/") {
        tx.focus("search-field", false);
        true
    } else {
        false
    }
}

fn field(s: &App, query: &str) -> El {
    let t = s.theme;
    let initial = query.to_string();
    let has_text = !s.search.edit.text.is_empty();
    row()
        .key("search-field-row")
        .w_full()
        .h(48.0)
        .items_center()
        .gap(14.0)
        .px(20.0)
        .radius(PILL)
        .fill(t.text.alpha(0.05))
        .border(1.0, t.text.alpha(0.10))
        .child(icon(IconName::Search, 20.0).color(t.faint))
        .child(
            text_input(&s.search.edit, TextStyle::new(16.0, 400.0))
                .key("search-field")
                .label("Search movies and shows")
                .single_line()
                .placeholder("Search titles", t.faint)
                .color(t.text)
                .caret(t.accent, t.accent.alpha(0.30))
                .grow(1.0)
                .min_w(0.0)
                .on_edit(|s: &mut App| &mut s.search.edit)
                .on_input_change(on_input)
                .on_input_key(on_input_key)
                .on_submit(submit)
                .on_mount(move |s: &mut App, tx: &mut Tx| {
                    s.search.adopt(&initial);
                    // A route-opened query searches too; typing clears busy.
                    if s.core.is_some()
                        && !s.search.query.is_empty()
                        && s.search.route_query.as_deref() == Some(s.search.query.as_str())
                    {
                        s.search.busy = true;
                    }
                    tx.focus("search-field", false);
                }),
        )
        .child(if has_text {
            clear_button(t)
        } else {
            key_hint(t)
        })
}

fn clear_button(t: Theme) -> El {
    el().key("search-clear")
        .size(26.0, 26.0)
        .radius(13.0)
        .center()
        .fill(t.text.alpha(0.06))
        .border(1.0, t.text.alpha(0.08))
        .hover_fill(t.text.alpha(0.12))
        .motion(motion::SNAPPY)
        .role("button")
        .label("Clear search")
        .on_press_tx(|s: &mut App, tx: &mut Tx| {
            s.search.clear();
            s.navigate(Route::Search {
                query: String::new(),
            });
            tx.focus("search-field", false);
        })
        .child(icon(IconName::X, 15.0).color(t.muted))
}

fn key_hint(t: Theme) -> El {
    el().key("search-key")
        .size(22.0, 22.0)
        .radius(5.0)
        .center()
        .fill(t.text.alpha(0.05))
        .border(1.0, t.text.alpha(0.08))
        .child(text("/").font(TextStyle::new(11.0, 600.0)).color(t.faint))
}

fn group(t: Theme, title: &str, hits: &[Hit]) -> El {
    col()
        .key(format!("group-{title}"))
        .w_full()
        .gap(16.0)
        .child(
            row()
                .key(format!("group-head-{title}"))
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    text(title.to_string())
                        .font(TextStyle::new(20.0, 600.0))
                        .color(t.text),
                )
                .child(
                    text(hits.len().to_string())
                        .font(TextStyle::new(12.0, 400.0))
                        .color(t.faint),
                ),
        )
        .child(
            el().key(format!("group-grid-{title}"))
                .w_full()
                .auto_fill_columns(200.0)
                .gaps(28.0, 16.0)
                .children(hits.iter().map(|hit| hit_card(t, hit))),
        )
}

fn hit_card(t: Theme, hit: &Hit) -> El {
    let kind = if hit.kind == "series" {
        "Show"
    } else {
        "Movie"
    };
    let mut sub = if hit.year.is_empty() {
        kind.to_string()
    } else {
        format!("{} · {}", hit.year, kind)
    };
    if let Some(rating) = hit.rating.as_deref().filter(|rating| !rating.is_empty()) {
        sub = format!("{sub} · {rating}");
    }
    let route = Route::Details {
        id: hit.id.clone(),
        kind: hit.kind.clone(),
        preview: Some(Preview {
            name: Some(hit.name.clone()),
            poster: hit.poster.clone(),
            background: hit.background.clone(),
            description: hit.description.clone(),
            year: (!hit.year.is_empty()).then(|| hit.year.clone()),
        }),
    };
    poster_card(t, &hit.name, &sub, None, false, move |s: &mut App| {
        s.navigate(route.clone())
    })
}

fn results(s: &App) -> El {
    let t = s.theme;
    let hits = s.search.results();
    if hits.is_empty() {
        return col()
            .key("search-no-results")
            .w_full()
            .items_center()
            .gap(10.0)
            .child(empty(
                t,
                "Nothing matched",
                "Try a shorter title, or check that a catalog addon with search support is enabled.",
            ))
            .child(button(t, "Clear search", ButtonKind::Ghost, Some(IconName::X), |s: &mut App| {
                s.search.clear();
            }));
    }
    let movies: Vec<Hit> = hits
        .iter()
        .filter(|hit| hit.kind == "movie")
        .cloned()
        .collect();
    let series: Vec<Hit> = hits
        .iter()
        .filter(|hit| hit.kind == "series")
        .cloned()
        .collect();
    let mut grid = col().key("search-results").w_full().gap(36.0);
    if !movies.is_empty() {
        grid = grid.child(group(t, "Popular - Movie", &movies));
    }
    if !series.is_empty() {
        grid = grid.child(group(t, "Popular - Series", &series));
    }
    grid
}

fn skeleton(t: Theme, index: usize) -> El {
    col()
        .key(format!("search-skeleton-{index}"))
        .w(200.0)
        .gap(9.0)
        .child(
            el().w_full()
                .h(300.0)
                .radius(RADIUS)
                .fill(t.text.alpha(0.04)),
        )
        .child(el().h(14.0).w(140.0).radius(4.0).fill(t.text.alpha(0.05)))
        .child(el().h(11.0).w(90.0).radius(4.0).fill(t.text.alpha(0.04)))
}

fn loading(s: &App) -> El {
    let t = s.theme;
    col()
        .key("search-loading")
        .w_full()
        .gap(18.0)
        .child(
            text("Searching")
                .font(TextStyle::new(14.0, 500.0))
                .color(t.faint),
        )
        .child(
            el().key("search-loading-grid")
                .w_full()
                .auto_fill_columns(200.0)
                .gaps(28.0, 16.0)
                .children((0..8).map(move |index| skeleton(t, index))),
        )
}

fn recent_row(s: &App, entry: &str) -> El {
    let t = s.theme;
    let term = entry.to_string();
    let removed = entry.to_string();
    row()
        .key(format!("recent-{entry}"))
        .w_full()
        .items_center()
        .gap(8.0)
        .padding(4.0)
        .px(8.0)
        .radius(RADIUS_SM)
        .hover_fill(t.text.alpha(0.04))
        .motion(motion::SNAPPY)
        .child(
            row()
                .key(format!("recent-open-{entry}"))
                .grow(1.0)
                .min_w(0.0)
                .items_center()
                .gap(12.0)
                .padding(6.0)
                .radius(6.0)
                .role("button")
                .label(format!("Search for {entry}"))
                .on_press(move |s: &mut App| {
                    s.search.set_query(&term);
                    s.navigate(Route::Search {
                        query: term.clone(),
                    });
                })
                .child(icon(IconName::Clock, 15.0).color(t.faint))
                .child(
                    text(entry.to_string())
                        .font(TextStyle::new(14.0, 500.0))
                        .color(t.muted)
                        .grow(1.0)
                        .max_lines(1)
                        .truncate(),
                ),
        )
        .child(icon_button(
            IconName::X,
            &format!("Remove {entry}"),
            move |s: &mut App, _tx| {
                s.search.forget(&removed);
            },
        ))
}

fn recent(s: &App) -> El {
    let t = s.theme;
    col()
        .key("search-recent")
        .w_full()
        .gap(2.0)
        .child(
            row()
                .key("recent-head")
                .w_full()
                .items_center()
                .justify_between()
                .pb(10.0)
                .child(
                    text("Recent searches")
                        .font(TextStyle::new(20.0, 600.0))
                        .color(t.text),
                )
                .child(button(t, "Clear", ButtonKind::Text, None, |s: &mut App| {
                    s.search.recent.clear();
                })),
        )
        .children(s.search.recent.iter().map(|entry| recent_row(s, entry)))
}

fn landing_empty(s: &App) -> El {
    let t = s.theme;
    col()
        .key("search-landing")
        .w_full()
        .items_center()
        .gap(10.0)
        .child(empty(
            t,
            "Nothing to recommend yet",
            "Recommendations come from what you finish. Watch one movie or show and this page fills with titles picked from your taste.",
        ))
        .child(button(t, "Find something to watch", ButtonKind::Soft, None, |s: &mut App| {
            s.navigate(Route::Home)
        }))
}

fn body(s: &App) -> El {
    if s.search.busy {
        return loading(s);
    }
    if !s.search.query.is_empty() {
        return results(s);
    }
    if s.search.recent.is_empty() {
        landing_empty(s)
    } else {
        recent(s)
    }
}

pub fn view(s: &App, _cx: &mut Cx<App>, query: &str) -> El {
    let t = s.theme;
    col()
        .key("search-page")
        .w_full()
        .max_w(PAGE_MAX)
        .padding(48.0)
        .gap(20.0)
        .key_layer(focus_shortcut)
        .child(
            text("Search")
                .key("search-title")
                .font(TextStyle::new(36.0, 700.0))
                .color(t.text),
        )
        .child(field(s, query))
        .child(body(s))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::route::Route;
    use rune::{Env, Key, KeyEvent, Mods, Runtime};

    fn frame(s: &App, cx: &mut Cx<App>) -> El {
        view(s, cx, "")
    }

    fn press(rt: &mut Runtime<App>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
    }

    #[test]
    fn search_controls_work() {
        let mut rt = Runtime::new(
            App::placeholder(),
            frame,
            (1440.0, 900.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        press(&mut rt, "Remove arrival");
        assert!(
            !rt.state
                .search
                .recent
                .iter()
                .any(|entry| entry == "arrival")
        );
        press(&mut rt, "recent-open-dune");
        assert_eq!(rt.state.search.query, "dune");
        press(&mut rt, "search-clear");
        assert!(rt.state.search.query.is_empty());
        rt.update(|s, _| s.search.edit.replace_text("severance"));
        rt.frame(0.0);
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::default(),
        });
        rt.frame(0.0);
        assert_eq!(
            rt.state.search.recent.first().map(String::as_str),
            Some("severance")
        );
        assert!(matches!(rt.state.route, Route::Search { .. }));
        press(&mut rt, "Severance");
        assert!(matches!(rt.state.route, Route::Details { .. }));
    }
}
