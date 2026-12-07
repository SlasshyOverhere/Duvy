//! Watched view.

use std::time::Duration;

use duvy_core::Job;
use duvy_core::db::{ProgressItem, WatchedItem};
use rune::tok::motion;
use rune::{Cx, El, TextStyle, Tx, col, el, row, text};

use crate::components::art;
use crate::components::ui::{ButtonKind, IconName, button, empty, icon};
use crate::route::Route;
use crate::state::{App, ToastTone};
use crate::theme::{NAV_H, PILL, RADIUS, RADIUS_SM, Theme};

struct Entry {
    key: String,
    meta_id: String,
    name: String,
    episode: Option<String>,
    day: String,
    time: String,
    poster: Option<String>,
    background: Option<String>,
    position: u32,
    duration: u32,
}

pub struct WatchedState {
    entries: Vec<Entry>,
    loaded: bool,
    mark_job: Option<Job<()>>,
    /// The row being unmarked and the toast to show once the write lands.
    pending: Option<(String, String)>,
}

impl Default for WatchedState {
    fn default() -> Self {
        WatchedState {
            entries: seed(),
            loaded: false,
            mark_job: None,
            pending: None,
        }
    }
}

fn seed_entry(
    id: &str,
    name: &str,
    episode: Option<&str>,
    day: &str,
    time: &str,
    position: u32,
    duration: u32,
) -> Entry {
    Entry {
        key: id.into(),
        meta_id: id.into(),
        name: name.into(),
        episode: episode.map(Into::into),
        day: day.into(),
        time: time.into(),
        poster: None,
        background: None,
        position,
        duration,
    }
}

fn seed() -> Vec<Entry> {
    vec![
        seed_entry(
            "severance-s2e5",
            "Severance",
            Some("S2 · E5 · Trojan's Horse"),
            "Today",
            "9:12 PM",
            2760,
            3180,
        ),
        seed_entry(
            "the-bear-s3e2",
            "The Bear",
            Some("S3 · E2 · Next"),
            "Today",
            "7:44 PM",
            1440,
            1800,
        ),
        seed_entry(
            "dune-two",
            "Dune: Part Two",
            None,
            "Yesterday",
            "10:05 PM",
            9960,
            9960,
        ),
        seed_entry(
            "andor-s1e10",
            "Andor",
            Some("S1 · E10 · One Way Out"),
            "Yesterday",
            "6:18 PM",
            2820,
            3060,
        ),
        seed_entry(
            "past-lives",
            "Past Lives",
            None,
            "Dec 3",
            "8:30 PM",
            5160,
            6360,
        ),
        seed_entry(
            "the-last-of-us-s1e6",
            "The Last of Us",
            Some("S1 · E6 · Kin"),
            "Dec 3",
            "5:02 PM",
            720,
            3600,
        ),
        seed_entry(
            "perfect-days",
            "Perfect Days",
            None,
            "Nov 30",
            "9:40 PM",
            7500,
            7500,
        ),
        seed_entry(
            "shogun-s1e3",
            "Shōgun",
            Some("S1 · E3 · Tomorrow Is Tomorrow"),
            "Nov 30",
            "4:27 PM",
            1740,
            3540,
        ),
    ]
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

/// Epoch seconds to a calendar day, UTC.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        if month <= 2 { year + 1 } else { year },
        month as u32,
        day as u32,
    )
}

fn day_label(at: i64, now: i64) -> String {
    let days = |seconds: i64| seconds.div_euclid(86_400);
    match days(now) - days(at) {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        _ => {
            let (_, month, day) = civil_from_days(days(at));
            format!("{} {day}", MONTHS[(month - 1) as usize])
        }
    }
}

fn from_core(item: &WatchedItem, progress: Option<&ProgressItem>, now: i64) -> Entry {
    let at = item.watched_at / 1000;
    let episode = match (item.season, item.episode) {
        (Some(season), Some(episode)) => {
            let code = format!("S{season} · E{episode}");
            match progress
                .and_then(|entry| entry.episode_title.clone())
                .filter(|title| !title.is_empty())
            {
                Some(title) => Some(format!("{code} · {title}")),
                None => Some(code),
            }
        }
        (Some(season), None) => Some(format!("S{season}")),
        _ => None,
    };
    Entry {
        key: item.key.clone(),
        meta_id: item.meta_id.clone(),
        name: item.name.clone(),
        episode,
        day: day_label(at, now),
        time: String::new(),
        poster: item.poster.clone(),
        background: item.background.clone(),
        position: progress
            .map(|entry| entry.position.max(0.0).round() as u32)
            .unwrap_or(0),
        duration: progress
            .map(|entry| entry.duration.max(0.0).round() as u32)
            .unwrap_or(0),
    }
}

/// Loads history once, then settles a pending mark.
pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let mut changed = false;
    if let Some(mut job) = s.watched.mark_job.take() {
        match job.poll() {
            Some(Ok(())) => {
                if let Some((key, message)) = s.watched.pending.take() {
                    s.watched.entries.retain(|entry| entry.key != key);
                    s.toast(ToastTone::Info, message);
                }
                changed = true;
            }
            Some(Err(error)) => {
                s.watched.pending = None;
                s.toast(ToastTone::Error, format!("History not updated: {error}"));
                changed = true;
            }
            None => {
                s.watched.mark_job = Some(job);
                tx.wake_after(Duration::from_millis(100));
            }
        }
    }
    if !s.watched.loaded && s.core.is_some() {
        let listed = s
            .core
            .as_ref()
            .map(|core| (core.watched_list(), core.progress_list()));
        match listed {
            Some((Ok(items), progress)) => {
                let progress = progress.unwrap_or_default();
                let now = now_secs();
                s.watched.entries = items
                    .iter()
                    .map(|item| {
                        // The exact episode first, then the title's newest row.
                        let entry =
                            progress
                                .iter()
                                .find(|entry| entry.key == item.key)
                                .or_else(|| {
                                    progress.iter().find(|entry| entry.meta_id == item.meta_id)
                                });
                        from_core(item, entry, now)
                    })
                    .collect();
            }
            Some((Err(error), _)) => {
                s.toast(ToastTone::Error, format!("History could not load: {error}"))
            }
            None => {}
        }
        s.watched.loaded = true;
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
            t.text.alpha(0.12)
        } else {
            rune::Color::TRANSPARENT
        })
        .hover_fill(t.text.alpha(0.06))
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
        .fill(t.text.alpha(0.04))
        .border(1.0, t.text.alpha(0.08))
        .child(tab(t, "Library", false, Route::Library))
        .child(tab(t, "Watched", true, Route::Watched))
}

fn header(s: &App) -> El {
    let t = s.theme;
    let count = s.watched.entries.len();
    let status = match count {
        0 => "No history yet".to_string(),
        1 => "1 title finished".to_string(),
        n => format!("{n} titles finished"),
    };
    row()
        .w_full()
        .items_end()
        .justify_between()
        .flex_wrap()
        .gap(24.0)
        .child(
            col()
                .items_start()
                .child(tabs(t).mb(16.0))
                .child(
                    text("Finished, not forgotten")
                        .font(TextStyle::new(48.0, 700.0))
                        .color(t.text),
                )
                .child(
                    text(status)
                        .mt(8.0)
                        .font(TextStyle::new(13.0, 400.0))
                        .color(t.faint),
                ),
        )
}

fn length(seconds: u32) -> String {
    let minutes = seconds / 60;
    if minutes >= 60 {
        format!("{}h {}m", minutes / 60, minutes % 60)
    } else {
        format!("{minutes} min")
    }
}

fn still(t: Theme, seed: &str, url: Option<&str>) -> El {
    let (w, h) = (112.0, 63.0);
    let lift = 0.045 + (seed.len() % 4) as f32 * 0.012;
    el().w(w)
        .h(h)
        .radius(RADIUS_SM)
        .clip_rounded(RADIUS_SM)
        .linear_gradient(
            145.0,
            &[(0.0, t.text.alpha(lift + 0.015)), (1.0, t.text.alpha(lift))],
        )
        .center()
        .child(
            text(
                seed.chars()
                    .next()
                    .unwrap_or('?')
                    .to_uppercase()
                    .to_string(),
            )
            .font(TextStyle::new(18.0, 600.0))
            .color(t.faint),
        )
        .child(art::img(t, url, w, h, RADIUS_SM).absolute(0.0, 0.0))
}

fn action(
    t: Theme,
    name: IconName,
    label: &'static str,
    on_press: impl Fn(&mut App) + 'static,
) -> El {
    el().key(label)
        .size(34.0, 34.0)
        .radius(RADIUS_SM)
        .center()
        .hover_fill(t.text.alpha(0.08))
        .motion(motion::SNAPPY)
        .role("button")
        .label(label)
        .on_press(move |s: &mut App| on_press(s))
        .child(icon(name, 16.0).color(t.muted))
}

fn resume(s: &mut App) {
    s.navigate(Route::Player);
}

fn mark_unwatched(s: &mut App, key: &str) {
    unmark(s, key, false)
}

fn forget(s: &mut App, key: &str) {
    unmark(s, key, true)
}

fn unmark(s: &mut App, key: &str, forget: bool) {
    let found = s
        .watched
        .entries
        .iter()
        .find(|entry| entry.key == key)
        .map(|entry| (entry.meta_id.clone(), entry.name.clone()));
    let Some((meta_id, name)) = found else { return };
    let message = if forget {
        format!("Removed {name} from your history")
    } else {
        format!("Marked {name} as unwatched")
    };
    if s.core.is_some() {
        if s.watched.mark_job.is_some() {
            return;
        }
        let job = s
            .core
            .as_ref()
            .map(|core| core.watched_set(key.to_string(), meta_id, false));
        s.watched.mark_job = job;
        s.watched.pending = Some((key.to_string(), message));
    } else {
        s.watched.entries.retain(|entry| entry.key != key);
        s.toast(ToastTone::Info, message);
    }
}

fn entry_row(s: &App, entry: &Entry) -> El {
    let t = s.theme;
    let name = entry.name.clone();
    let percent = if entry.duration > 0 {
        ((entry.position as f32 / entry.duration as f32) * 100.0)
            .round()
            .clamp(0.0, 100.0)
    } else {
        100.0
    };
    let left = entry.duration.saturating_sub(entry.position) / 60;
    let progress_label = if percent >= 100.0 {
        format!("{percent:.0}% · finished")
    } else {
        format!("{percent:.0}% · {left} min left")
    };
    let mut meta = match &entry.episode {
        Some(episode) => episode.clone(),
        None => "Movie".to_string(),
    };
    if entry.duration > 0 {
        meta.push_str(" · ");
        meta.push_str(&length(entry.duration));
    }

    let unmark_key = entry.key.clone();
    let forget_key = entry.key.clone();
    row()
        .key(format!("watched-{}", entry.key))
        .w_full()
        .items_center()
        .gap(16.0)
        .padding(10.0)
        .radius(RADIUS)
        .hover_fill(t.text.alpha(0.04))
        .motion(motion::SNAPPY)
        .role("button")
        .label(format!("Resume {name}"))
        .on_press(|s: &mut App| resume(s))
        .child(still(
            t,
            &name,
            entry.background.as_deref().or(entry.poster.as_deref()),
        ))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(5.0)
                .child({
                    let mut line = row().gap(10.0).items_center().child(
                        text(name)
                            .font(TextStyle::new(15.0, 600.0))
                            .color(t.text)
                            .max_lines(1)
                            .truncate(),
                    );
                    if !entry.time.is_empty() {
                        line = line.child(
                            text(entry.time.clone())
                                .font(TextStyle::new(12.0, 400.0))
                                .color(t.faint),
                        );
                    }
                    line
                })
                .child(
                    text(meta)
                        .font(TextStyle::new(13.0, 400.0))
                        .color(t.muted)
                        .max_lines(1)
                        .truncate(),
                )
                .child(
                    row()
                        .gap(10.0)
                        .items_center()
                        .child(
                            row()
                                .w(180.0)
                                .h(3.0)
                                .radius(2.0)
                                .fill(t.text.alpha(0.12))
                                .child(
                                    el().h(3.0)
                                        .w_frac(percent / 100.0)
                                        .radius(2.0)
                                        .fill(t.text.alpha(0.85)),
                                ),
                        )
                        .child(
                            text(progress_label)
                                .font(TextStyle::new(12.0, 400.0))
                                .color(t.faint),
                        ),
                ),
        )
        .child(
            row()
                .gap(2.0)
                .items_center()
                .child(action(t, IconName::Play, "Resume", |s: &mut App| resume(s)))
                .child(action(
                    t,
                    IconName::X,
                    "Mark unwatched",
                    move |s: &mut App| mark_unwatched(s, &unmark_key),
                ))
                .child(action(
                    t,
                    IconName::Trash,
                    "Remove from history",
                    move |s: &mut App| forget(s, &forget_key),
                )),
        )
}

fn group(s: &App, day: &str, entries: &[&Entry]) -> El {
    let t = s.theme;
    col()
        .w_full()
        .gap(2.0)
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .padding(10.0)
                .pt(18.0)
                .pb(6.0)
                .child(
                    text(day.to_string())
                        .font(TextStyle::new(13.0, 600.0))
                        .color(t.text),
                )
                .child(
                    text(format!(
                        "{} title{}",
                        entries.len(),
                        if entries.len() == 1 { "" } else { "s" }
                    ))
                    .font(TextStyle::new(12.0, 400.0))
                    .color(t.faint),
                ),
        )
        .children(entries.iter().map(|entry| entry_row(s, entry)))
}

fn empty_state(s: &App) -> El {
    let t = s.theme;
    col().w_full().items_center().gap(8.0)
        .child(empty(t, "Nothing finished yet",
            "Titles land here when you finish them, or when you mark an episode watched on another device."))
        .child(button(t, "Back to home", ButtonKind::Primary, Some(IconName::Home), |s: &mut App| s.navigate(Route::Home)))
}

pub fn view(s: &App, _cx: &mut Cx<App>) -> El {
    let mut groups: Vec<(&str, Vec<&Entry>)> = Vec::new();
    for entry in &s.watched.entries {
        match groups.last_mut() {
            Some((day, list)) if *day == entry.day.as_str() => list.push(entry),
            _ => groups.push((entry.day.as_str(), vec![entry])),
        }
    }

    let mut page = col()
        .key("watched-page")
        .w_full()
        .pt(NAV_H + 40.0)
        .px(48.0)
        .pb(96.0)
        .gap(12.0)
        .child(header(s));

    if s.watched.entries.is_empty() {
        page = page.child(empty_state(s));
    } else {
        for (day, entries) in groups {
            page = page.child(group(s, day, &entries));
        }
    }

    page
}
