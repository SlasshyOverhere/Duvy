//! The stream picker drawer: addon filters, sort controls and ranked source rows.
//!
//! `state.rs` is shared, so the live drawer state for the demo (and for an
//! embedded drawer) lives in a thread-local here. `drawer` adopts a caller's
//! snapshot when it changes and otherwise keeps the live copy, so its controls
//! stay interactive without a field in `App`.

use std::cell::RefCell;
use std::rc::Rc;

use duvy_core::streams::StreamOption;
use rune::tok::motion;
use rune::{Color, Cx, El, ScrollSpec, TextStyle, col, el, row, text};

use crate::components::icons::{IconName, icon};
use crate::route::Route;
use crate::state::{App, ToastTone};
use crate::theme::{PILL, RADIUS, RADIUS_SM, Theme};

/// One ranked source row.
#[derive(Clone, Debug, PartialEq)]
pub struct StreamRow {
    pub title: String,
    pub addon: String,
    pub quality: String,
    pub size: String,
    pub cached: bool,
    pub seeds: Option<u32>,
    pub hdr: bool,
    pub languages: String,
    pub url: String,
}

/// How the rows are ordered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortMode {
    #[default]
    Size,
    Addon,
}

/// The drawer's whole view state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StreamDrawerState {
    pub open: bool,
    pub filter: Option<String>,
    pub sort: SortMode,
    pub rows: Vec<StreamRow>,
    pub loading: bool,
    pub error: Option<String>,
}

fn sample(
    title: &str,
    addon: &str,
    quality: &str,
    size: &str,
    cached: bool,
    seeds: Option<u32>,
    hdr: bool,
    languages: &str,
    url: &str,
) -> StreamRow {
    StreamRow {
        title: title.into(),
        addon: addon.into(),
        quality: quality.into(),
        size: size.into(),
        cached,
        seeds,
        hdr,
        languages: languages.into(),
        url: url.into(),
    }
}

fn demo_rows() -> Vec<StreamRow> {
    vec![
        sample(
            "Dune: Part Two",
            "Torrentio",
            "4K",
            "18.4 GB",
            true,
            Some(842),
            true,
            "English, Spanish",
            "https://example.com/streams/dune",
        ),
        sample(
            "Severance S02E07",
            "MediaFusion",
            "1080p",
            "2.1 GB",
            false,
            Some(120),
            false,
            "English",
            "https://example.com/streams/severance",
        ),
        sample(
            "The Bear S03E10",
            "Peerflix",
            "720p",
            "860 MB",
            true,
            Some(0),
            false,
            "English, French",
            "https://example.com/streams/the-bear",
        ),
        sample(
            "Oppenheimer",
            "Torrentio",
            "4K",
            "24.7 GB",
            false,
            Some(1530),
            true,
            "English",
            "https://example.com/streams/oppenheimer",
        ),
        sample(
            "Past Lives",
            "MediaFusion",
            "1080p",
            "1.6 GB",
            true,
            None,
            false,
            "Korean, English",
            "https://example.com/streams/past-lives",
        ),
        sample(
            "The Zone of Interest",
            "Peerflix",
            "720p",
            "980 MB",
            false,
            Some(46),
            false,
            "German, Polish, English",
            "https://example.com/streams/zone",
        ),
    ]
}

/// A ready-to-render drawer state with realistic placeholder rows.
pub fn demo_state() -> StreamDrawerState {
    StreamDrawerState {
        open: true,
        rows: demo_rows(),
        ..StreamDrawerState::default()
    }
}

/// Maps ranked backend stream options into drawer rows.
pub fn from_options(options: &[StreamOption]) -> Vec<StreamRow> {
    options
        .iter()
        .map(|option| {
            let magnet = option
                .info_hash
                .as_ref()
                .map(|hash| format!("magnet:?xt=urn:btih:{hash}"));
            StreamRow {
                title: option
                    .title
                    .clone()
                    .or_else(|| option.name.clone())
                    .or_else(|| option.description.clone())
                    .unwrap_or_else(|| "Stream".into()),
                addon: option.addon.clone(),
                quality: option.quality.clone(),
                size: option.size.clone().unwrap_or_default(),
                cached: option.cached,
                seeds: option.seeders.and_then(|seeds| u32::try_from(seeds).ok()),
                hdr: option
                    .badges
                    .iter()
                    .any(|badge| badge == "HDR" || badge == "DV"),
                languages: option.languages.join(", "),
                url: option.url.clone().or(magnet).unwrap_or_default(),
            }
        })
        .collect()
}

thread_local! {
    // Closed by default: the details page opens it when real rows land.
    static DEMO: RefCell<StreamDrawerState> = RefCell::new(StreamDrawerState {
        rows: demo_rows(),
        ..StreamDrawerState::default()
    });
    static LAST: RefCell<Option<StreamDrawerState>> = RefCell::new(None);
}

fn update(f: impl FnOnce(&mut StreamDrawerState)) {
    DEMO.with(|state| f(&mut state.borrow_mut()));
}

fn sync(state: &StreamDrawerState) {
    if LAST.with(|last| last.borrow().as_ref() == Some(state)) {
        return;
    }
    DEMO.with(|demo| *demo.borrow_mut() = state.clone());
    LAST.with(|last| *last.borrow_mut() = Some(state.clone()));
}

fn live() -> StreamDrawerState {
    DEMO.with(|state| state.borrow().clone())
}

/// A snapshot of the live drawer, for pages that embed it.
pub fn state() -> StreamDrawerState {
    live()
}

/// Feeds real ranked rows in and opens the drawer on them.
pub fn set_rows(rows: Vec<StreamRow>) {
    update(|state| {
        state.rows = rows;
        state.open = true;
        state.loading = false;
        state.error = None;
        state.filter = None;
    });
}

/// Closes the drawer.
pub fn close() {
    update(|state| state.open = false);
}

fn size_bytes(size: &str) -> u64 {
    let mut parts = size.split_whitespace();
    let value: f64 = parts
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(0.0);
    let unit = parts.next().unwrap_or("B").to_uppercase();
    let scale = match unit.as_str() {
        "TB" => 1e12,
        "GB" => 1e9,
        "MB" => 1e6,
        "KB" => 1e3,
        _ => 1.0,
    };
    (value * scale) as u64
}

fn ordered(state: &StreamDrawerState) -> Vec<StreamRow> {
    let mut rows: Vec<StreamRow> = state
        .rows
        .iter()
        .filter(|row| {
            state
                .filter
                .as_ref()
                .is_none_or(|filter| &row.addon == filter)
        })
        .cloned()
        .collect();
    match state.sort {
        SortMode::Size => rows.sort_by(|a, b| size_bytes(&b.size).cmp(&size_bytes(&a.size))),
        SortMode::Addon => rows.sort_by(|a, b| a.addon.to_lowercase().cmp(&b.addon.to_lowercase())),
    }
    rows
}

fn addons(state: &StreamDrawerState) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for row in &state.rows {
        if !names.iter().any(|name| name == &row.addon) {
            names.push(row.addon.clone());
        }
    }
    names
}

fn browsable(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

fn chip(t: Theme, label: &str, active: bool, press: impl Fn(&mut App) + 'static) -> El {
    el().key(format!("filter-{label}"))
        .radius(PILL)
        .padding(4.0)
        .px(10.0)
        .fill(if active {
            t.text.alpha(0.14)
        } else {
            t.text.alpha(0.05)
        })
        .hover_fill(t.text.alpha(0.10))
        .motion(motion::SNAPPY)
        .role("button")
        .label(format!("Filter by {label}"))
        .on_press(move |s: &mut App| press(s))
        .child(
            text(label.to_string())
                .font(TextStyle::new(11.5, if active { 600.0 } else { 500.0 }))
                .color(if active { t.text } else { t.muted }),
        )
}

fn sort_chip(t: Theme, label: &str, active: bool, mode: SortMode) -> El {
    el().key(format!("sort-{label}"))
        .radius(PILL)
        .padding(4.0)
        .px(10.0)
        .fill(if active {
            t.text.alpha(0.12)
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(t.text.alpha(0.08))
        .motion(motion::SNAPPY)
        .role("button")
        .label(format!("Sort by {label}"))
        .on_press(move |_s: &mut App| update(move |state| state.sort = mode))
        .child(
            text(label.to_string())
                .font(TextStyle::new(11.0, if active { 600.0 } else { 500.0 }))
                .color(if active { t.text } else { t.muted }),
        )
}

fn header_button(t: Theme, name: IconName, label: &str, press: impl Fn(&mut App) + 'static) -> El {
    el().key(label.to_string())
        .size(34.0, 34.0)
        .radius(17.0)
        .center()
        .fill(t.text.alpha(0.07))
        .hover_fill(t.text.alpha(0.12))
        .motion(motion::SNAPPY)
        .role("button")
        .label(label)
        .on_press(move |s: &mut App| press(s))
        .child(icon(name, 16.0).color(if name == IconName::X { t.muted } else { t.text }))
}

fn header(t: Theme, state: &StreamDrawerState) -> El {
    row()
        .w_full()
        .items_center()
        .gap(8.0)
        .padding(14.0)
        .pb(10.0)
        .child(
            col()
                .grow(1.0)
                .gap(2.0)
                .child(
                    text("Sources")
                        .font(TextStyle::new(15.0, 650.0))
                        .color(t.text),
                )
                .child(
                    text(format!("{} streams from your addons", state.rows.len()))
                        .font(TextStyle::new(11.0, 400.0))
                        .color(t.faint),
                ),
        )
        .child(header_button(
            t,
            IconName::Refresh,
            "Refresh sources",
            |_s: &mut App| {
                update(|state| {
                    state.error = None;
                    state.loading = false;
                    if state.rows.is_empty() {
                        state.rows = demo_rows();
                    }
                });
            },
        ))
        .child(header_button(
            t,
            IconName::X,
            "Close sources",
            |_s: &mut App| {
                update(|state| state.open = false);
            },
        ))
}

fn filters(t: Theme, state: &StreamDrawerState) -> El {
    let mut bar = row().w_full().gap(6.0).wrap().px(16.0).pb(8.0).child(chip(
        t,
        "All",
        state.filter.is_none(),
        |_s: &mut App| {
            update(|state| state.filter = None);
        },
    ));
    for name in addons(state) {
        let active = state.filter.as_deref() == Some(name.as_str());
        let value = name.clone();
        bar = bar.child(chip(t, &name, active, move |_s: &mut App| {
            let value = value.clone();
            update(move |state| state.filter = Some(value));
        }));
    }
    bar
}

fn sorts(t: Theme, state: &StreamDrawerState) -> El {
    row()
        .w_full()
        .items_center()
        .gap(6.0)
        .px(16.0)
        .pb(10.0)
        .child(
            text("Sort")
                .font(TextStyle::new(10.5, 600.0))
                .color(t.faint),
        )
        .child(sort_chip(
            t,
            "Size",
            state.sort == SortMode::Size,
            SortMode::Size,
        ))
        .child(sort_chip(
            t,
            "Addon order",
            state.sort == SortMode::Addon,
            SortMode::Addon,
        ))
}

fn badge(t: Theme, label: &str, color: Color) -> El {
    el().padding(2.0)
        .px(5.0)
        .radius(4.0)
        .fill(t.text.alpha(0.08))
        .child(
            text(label.to_uppercase())
                .font(TextStyle::new(9.0, 700.0))
                .color(color),
        )
}

fn quality_mark(t: Theme, stream: &StreamRow) -> El {
    if stream.quality.is_empty() {
        return el().w(0.0);
    }
    let short = stream.quality.chars().count() <= 3;
    el().size(46.0, 46.0)
        .radius(RADIUS)
        .center()
        .linear_gradient(
            150.0,
            [(0.0, t.text.alpha(0.10)), (1.0, t.text.alpha(0.04))],
        )
        .border(
            1.0,
            if stream.cached {
                t.good.alpha(0.25)
            } else {
                t.text.alpha(0.07)
            },
        )
        .child(
            text(stream.quality.clone())
                .font(TextStyle::new(if short { 11.0 } else { 9.0 }, 750.0))
                .color(if stream.cached {
                    t.good
                } else {
                    t.text.alpha(0.82)
                })
                .max_lines(1),
        )
}

fn meta(t: Theme, stream: &StreamRow) -> El {
    let mut line = row().w_full().items_center().gap(8.0).wrap().child(
        text(stream.size.clone())
            .font(TextStyle::new(10.5, 600.0))
            .color(t.text.alpha(0.82)),
    );
    if let Some(seeds) = stream.seeds {
        line = line.child(
            row()
                .items_center()
                .gap(5.0)
                .child(el().size(5.0, 5.0).radius(3.0).fill(if seeds == 0 {
                    t.faint
                } else {
                    t.good
                }))
                .child(
                    text(seeds.to_string())
                        .font(TextStyle::new(10.5, 600.0))
                        .color(t.text.alpha(0.82)),
                ),
        );
    }
    if stream.cached {
        line = line.child(badge(t, "Cached", t.good));
    }
    if stream.hdr {
        line = line.child(badge(t, "HDR", t.text.alpha(0.66)));
    }
    if !stream.languages.is_empty() {
        line = line.child(
            row()
                .items_center()
                .gap(4.0)
                .child(icon(IconName::Languages, 11.0).color(t.text.alpha(0.5)))
                .child(
                    text(stream.languages.clone())
                        .font(TextStyle::new(10.5, 400.0))
                        .color(t.text.alpha(0.5))
                        .max_lines(1)
                        .truncate(),
                ),
        );
    }
    line.child(
        text(stream.addon.clone())
            .font(TextStyle::new(10.5, 500.0))
            .color(t.muted),
    )
}

fn copy_block(t: Theme, stream: &StreamRow) -> El {
    col()
        .grow(1.0)
        .min_h(0.0)
        .gap(3.0)
        .child(
            text(stream.title.clone())
                .font(TextStyle::new(13.5, 650.0))
                .color(t.text)
                .max_lines(2)
                .truncate(),
        )
        .child(meta(t, stream))
}

fn copy_glyph(t: Theme) -> El {
    el().size(13.0, 13.0)
        .child(
            el().absolute(0.0, 3.0)
                .size(8.0, 8.0)
                .radius(2.0)
                .border(1.0, t.text.alpha(0.65)),
        )
        .child(
            el().absolute(3.0, 0.0)
                .size(8.0, 8.0)
                .radius(2.0)
                .fill(t.surface)
                .border(1.0, t.text.alpha(0.65)),
        )
}

fn action_button(
    t: Theme,
    label: &str,
    glyph: El,
    press: impl Fn(&mut App, &mut rune::Tx) + 'static,
) -> El {
    el().key(label.to_string())
        .size(28.0, 28.0)
        .radius(RADIUS_SM)
        .center()
        .hover_fill(t.text.alpha(0.10))
        .motion(motion::SNAPPY)
        .role("button")
        .label(label)
        .on_press_tx(move |s: &mut App, tx: &mut rune::Tx| press(s, tx))
        .child(glyph)
}

fn stream_row(t: Theme, stream: &StreamRow, pick: Rc<dyn Fn(&mut App, &str)>) -> El {
    let url = stream.url.clone();
    let play_pick = pick.clone();
    let play_url = url.clone();
    let mut main = row()
        .grow(1.0)
        .items_start()
        .gap(12.0)
        .padding(10.0)
        .radius(RADIUS)
        .child(quality_mark(t, stream))
        .child(copy_block(t, stream));
    if !url.is_empty() {
        main = main.on_press(move |s: &mut App| play_pick(s, &play_url));
    }

    let mut actions = row().items_center().gap(2.0);
    let copy_url = url.clone();
    actions = actions.child(action_button(
        t,
        "Copy stream link",
        copy_glyph(t),
        move |s, tx| {
            tx.copy(copy_url.clone());
            s.toast(ToastTone::Success, "Stream link copied");
        },
    ));
    if browsable(&url) {
        let open_url = url.clone();
        actions = actions.child(action_button(
            t,
            "Open in browser",
            icon(IconName::External, 14.0),
            move |s, tx| {
                if tx.open_url(&open_url).is_err() {
                    s.toast(ToastTone::Error, "Could not open that link");
                }
            },
        ));
    }
    let play_pick = pick;
    let play_url = url.clone();
    actions = actions.child(
        el().key("play")
            .size(32.0, 32.0)
            .radius(16.0)
            .center()
            .border(1.0, t.line)
            .fill(t.text.alpha(0.06))
            .hover_fill(t.text.alpha(0.12))
            .motion(motion::SNAPPY)
            .role("button")
            .label("Play source")
            .on_press(move |s: &mut App| play_pick(s, &play_url))
            .child(icon(IconName::Play, 14.0).color(t.text.alpha(0.8))),
    );

    row()
        .key(format!("stream-{}", stream.url))
        .w_full()
        .items_center()
        .radius(RADIUS)
        .hover_fill(t.text.alpha(0.035))
        .border_sides([0.0, 0.0, 0.5, 0.0], t.line)
        .child(main)
        .child(actions)
}

fn skeleton(t: Theme, width: f32) -> El {
    col()
        .w_full()
        .gap(9.0)
        .padding(14.0)
        .radius(RADIUS)
        .fill(t.text.alpha(0.03))
        .child(
            el().h(11.0)
                .w_frac(width)
                .radius(3.0)
                .fill(t.text.alpha(0.07)),
        )
        .child(
            el().h(8.0)
                .w_frac((width + 0.20).min(0.94))
                .radius(3.0)
                .fill(t.text.alpha(0.07)),
        )
}

fn error_note(t: Theme, error: &str) -> El {
    row()
        .w_full()
        .gap(8.0)
        .padding(8.0)
        .px(10.0)
        .radius(RADIUS_SM)
        .fill(t.danger.alpha(0.10))
        .child(icon(IconName::Alert, 13.0).color(t.danger))
        .child(
            text(error.to_string())
                .font(TextStyle::new(11.5, 400.0))
                .color(t.danger)
                .max_lines(3),
        )
}

fn empty_state(t: Theme) -> El {
    col()
        .w_full()
        .padding(32.0)
        .gap(8.0)
        .items_center()
        .child(icon(IconName::Puzzle, 28.0).color(t.faint))
        .child(
            text("No sources yet")
                .font(TextStyle::new(16.0, 600.0))
                .color(t.text),
        )
        .child(
            text("No stream addon returned a source for this title. Refresh to ask them again.")
                .font(TextStyle::new(12.5, 400.0))
                .color(t.muted)
                .wrap(),
        )
        .child(
            el().padding(8.0)
                .px(14.0)
                .radius(RADIUS_SM)
                .fill(t.text.alpha(0.10))
                .hover_fill(t.text.alpha(0.16))
                .motion(motion::SNAPPY)
                .role("button")
                .label("Close sources")
                .on_press(|_s: &mut App| update(|state| state.open = false))
                .child(
                    text("Close")
                        .font(TextStyle::new(12.5, 500.0))
                        .color(t.text),
                ),
        )
}

fn body(t: Theme, state: &StreamDrawerState, pick: Rc<dyn Fn(&mut App, &str)>) -> El {
    let mut list = col().w_full().gap(2.0);
    if state.loading {
        for width in [0.64, 0.48, 0.72] {
            list = list.child(skeleton(t, width));
        }
    } else {
        if let Some(error) = &state.error {
            list = list.child(error_note(t, error));
        }
        let rows = ordered(state);
        if rows.is_empty() {
            if state.error.is_none() {
                list = list.child(empty_state(t));
            }
        } else {
            for stream in rows {
                list = list.child(stream_row(t, &stream, pick.clone()));
            }
        }
    }
    col()
        .key("drawer-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .px(16.0)
        .pb(16.0)
        .child(list)
}

fn footer(t: Theme, state: &StreamDrawerState) -> El {
    row()
        .w_full()
        .items_center()
        .gap(8.0)
        .padding(12.0)
        .px(18.0)
        .border_sides([0.5, 0.0, 0.0, 0.0], t.line)
        .fill(t.surface.alpha(0.5))
        .child(if state.loading {
            icon(IconName::Refresh, 12.0).color(t.faint)
        } else {
            el().w(0.0)
        })
        .child(
            text(if state.loading {
                "Loading sources".to_string()
            } else {
                "Streams are provided by your own addons. Duvy ships no content.".to_string()
            })
            .font(TextStyle::new(11.0, 400.0))
            .color(t.faint)
            .max_lines(2),
        )
}

/// The drawer itself: a right-side glass panel over a dim scrim.
///
/// `state` is the caller's snapshot. The controls write to the module's live
/// copy, which is adopted from `state` whenever the snapshot changes.
pub fn drawer(
    state: &StreamDrawerState,
    theme: Theme,
    on_pick: impl Fn(&mut App, &str) + 'static,
) -> El {
    sync(state);
    let state = live();
    if !state.open {
        return el().w(0.0);
    }
    let t = theme;
    let pick: Rc<dyn Fn(&mut App, &str)> = Rc::new(on_pick);

    el().key("stream-drawer")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .justify_end()
        // Top-anchored so the panel stays on screen inside a tall page.
        .items_start()
        .padding(22.0)
        .pt(120.0)
        .child(
            el().key("drawer-scrim")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .fill(Color::BLACK.alpha(0.56))
                .on_press(|_s: &mut App| update(|state| state.open = false)),
        )
        .child(
            col()
                .key("drawer-panel")
                .w_full()
                .max_w(440.0)
                .h(480.0)
                .radius(18.0)
                .clip_rounded(18.0)
                .fill(t.surface.alpha(0.97))
                .border(1.0, t.line)
                .backdrop_blur(20.0)
                .shadow(24.0, 60.0, Color::BLACK.alpha(0.5))
                .child(header(t, &state))
                .child(filters(t, &state))
                .child(sorts(t, &state))
                .child(body(t, &state, pick))
                .child(footer(t, &state)),
        )
}

/// Renders the drawer standalone, with toasts and a reopen control.
pub fn demo(s: &App, _cx: &mut Cx<App>) -> El {
    let t = s.theme;
    let state = live();
    let base = col()
        .key("drawer-demo")
        .w_full()
        .h_full()
        .fill(t.bg_2)
        .center();
    if state.open {
        base.child(drawer(&state, t, |s: &mut App, _url: &str| {
            s.navigate(Route::Player)
        }))
        .child(crate::components::ui::toasts(s))
    } else {
        base.child(
            el().key("open-sources")
                .padding(10.0)
                .px(16.0)
                .radius(PILL)
                .fill(t.accent)
                .hover_fill(t.accent.alpha(0.9))
                .motion(motion::SNAPPY)
                .role("button")
                .label("Open sources")
                .on_press(|_s: &mut App| update(|state| state.open = true))
                .child(
                    text("Open sources")
                        .font(TextStyle::new(13.0, 600.0))
                        .color(t.accent_ink),
                ),
        )
    }
}
