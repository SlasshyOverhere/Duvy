//! Settings with grouped navigation: the shell plus local sections.

pub mod integrations;

use std::time::Duration;

use duvy_core::Job;
use duvy_core::settings::Settings;
use rune::{Cx, El, Key, KeyEvent, TextEdit, TextStyle, Tx, col, el, row, text, text_input};

use crate::components::ui::{ButtonKind, IconName, button, icon, switch};
use crate::route::{Route, SettingsSection};
use crate::state::{App, ToastTone};
use crate::theme::{Accent, PILL, RADIUS, RADIUS_SM, Theme};

const GROUPS: [(&str, &[SettingsSection]); 4] = [
    (
        "App",
        &[SettingsSection::General, SettingsSection::Appearance],
    ),
    ("Playback", &[SettingsSection::Playback]),
    (
        "Connections",
        &[
            SettingsSection::Addons,
            SettingsSection::Debrid,
            SettingsSection::Servers,
            SettingsSection::Trakt,
            SettingsSection::Sync,
        ],
    ),
    (
        "System",
        &[
            SettingsSection::Updates,
            SettingsSection::Privacy,
            SettingsSection::About,
        ],
    ),
];

const ACCENTS: [(Accent, &str); 5] = [
    (Accent::Mono, "Mono"),
    (Accent::Ember, "Ember"),
    (Accent::Violet, "Violet"),
    (Accent::Mint, "Mint"),
    (Accent::Rose, "Rose"),
];

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum AudioLanguage {
    #[default]
    English,
    Original,
}

const AUDIO_OPTIONS: [(AudioLanguage, &str); 2] = [
    (AudioLanguage::English, "English"),
    (AudioLanguage::Original, "Original"),
];

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum SubtitleLanguage {
    #[default]
    English,
    Off,
}

const SUBTITLE_OPTIONS: [(SubtitleLanguage, &str); 2] = [
    (SubtitleLanguage::English, "English"),
    (SubtitleLanguage::Off, "Off"),
];

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum ResumeBehaviour {
    #[default]
    Resume,
    Ask,
    Restart,
}

const RESUME_OPTIONS: [(ResumeBehaviour, &str); 3] = [
    (ResumeBehaviour::Resume, "Resume"),
    (ResumeBehaviour::Ask, "Ask"),
    (ResumeBehaviour::Restart, "Restart"),
];

/// Everything the local settings sections edit.
pub struct SettingsState {
    search: TextEdit,
    reduce_motion: bool,
    continue_watching: bool,
    home_rows: i32,
    audio_language: AudioLanguage,
    subtitle_language: SubtitleLanguage,
    hardware_decoding: bool,
    autoplay_next: bool,
    resume: ResumeBehaviour,
    volume: i32,
    telemetry: bool,
    crash_reports: bool,
    clear_confirm: bool,
    loaded: bool,
    job: Option<Job<Settings>>,
    pending: Option<serde_json::Value>,
}

impl Default for SettingsState {
    fn default() -> Self {
        SettingsState {
            search: TextEdit::default(),
            reduce_motion: false,
            continue_watching: true,
            home_rows: 8,
            audio_language: AudioLanguage::English,
            subtitle_language: SubtitleLanguage::English,
            hardware_decoding: true,
            autoplay_next: true,
            resume: ResumeBehaviour::Resume,
            volume: 80,
            telemetry: true,
            crash_reports: true,
            clear_confirm: false,
            loaded: false,
            job: None,
            pending: None,
        }
    }
}

fn audio_of(code: &str) -> AudioLanguage {
    match code {
        "eng" | "en" | "" => AudioLanguage::English,
        _ => AudioLanguage::Original,
    }
}

fn audio_code(value: AudioLanguage) -> &'static str {
    match value {
        AudioLanguage::English => "eng",
        AudioLanguage::Original => "original",
    }
}

fn subtitle_of(code: &str) -> SubtitleLanguage {
    match code {
        "off" | "" => SubtitleLanguage::Off,
        _ => SubtitleLanguage::English,
    }
}

fn subtitle_code(value: SubtitleLanguage) -> &'static str {
    match value {
        SubtitleLanguage::English => "eng",
        SubtitleLanguage::Off => "off",
    }
}

/// Fills the controls from the stored row once.
fn adopt(s: &mut App, stored: &Settings) {
    s.set_accent(Accent::from_name(&stored.accent));
    let settings = &mut s.settings;
    settings.reduce_motion = stored.reduce_motion;
    settings.continue_watching = stored.track_progress;
    settings.home_rows = (stored.home_rows_limit as i32).clamp(2, 16);
    settings.audio_language = audio_of(&stored.audio_language);
    settings.subtitle_language = subtitle_of(&stored.subtitle_language);
    settings.hardware_decoding = stored.hardware_decoding;
    settings.resume = if stored.auto_resume {
        ResumeBehaviour::Resume
    } else {
        ResumeBehaviour::Ask
    };
    // The app's switch names do not match the stored keys one to one.
    settings.telemetry = stored.analytics;
    settings.crash_reports = stored.telemetry.unwrap_or(true);
}

fn merge_pending(pending: &mut Option<serde_json::Value>, patch: serde_json::Value) {
    match pending {
        Some(existing) => {
            if let (Some(existing), Some(patch)) = (existing.as_object_mut(), patch.as_object()) {
                for (key, value) in patch {
                    existing.insert(key.clone(), value.clone());
                }
            }
        }
        None => *pending = Some(patch),
    }
}

/// Starts a settings write, or folds it into the one still running.
fn save(s: &mut App, patch: serde_json::Value) {
    if s.core.is_none() {
        return;
    }
    if s.settings.job.is_some() {
        merge_pending(&mut s.settings.pending, patch);
    } else {
        s.settings.job = s.core.as_ref().map(|core| core.settings_set(patch));
    }
}

/// Adopts the stored settings once and settles a pending save.
pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let mut changed = false;
    if let Some(mut job) = s.settings.job.take() {
        match job.poll() {
            Some(Ok(_)) => changed = true,
            Some(Err(error)) => {
                s.toast(ToastTone::Error, format!("Settings not saved: {error}"));
                changed = true;
            }
            None => {
                s.settings.job = Some(job);
                tx.wake_after(Duration::from_millis(100));
            }
        }
    }
    if s.settings.job.is_none()
        && s.core.is_some()
        && let Some(patch) = s.settings.pending.take()
    {
        s.settings.job = s.core.as_ref().map(|core| core.settings_set(patch));
        changed = true;
    }
    if !s.settings.loaded {
        let stored = s.core.as_ref().map(|core| core.settings_get());
        if let Some(stored) = stored {
            adopt(s, &stored);
            s.settings.loaded = true;
            changed = true;
        }
    }
    changed
}

fn section_icon(section: SettingsSection) -> IconName {
    match section {
        SettingsSection::General => IconName::Sliders,
        SettingsSection::Appearance => IconName::Monitor,
        SettingsSection::Playback => IconName::Play,
        SettingsSection::Addons => IconName::Puzzle,
        SettingsSection::Debrid => IconName::Key,
        SettingsSection::Servers => IconName::Tv,
        SettingsSection::Trakt => IconName::Star,
        SettingsSection::Sync => IconName::Cloud,
        SettingsSection::Updates => IconName::Download,
        SettingsSection::Privacy => IconName::Lock,
        SettingsSection::About => IconName::Info,
    }
}

fn section_blurb(section: SettingsSection) -> &'static str {
    match section {
        SettingsSection::General => "Home layout and the language your media plays in.",
        SettingsSection::Appearance => "Accent colour and motion.",
        SettingsSection::Playback => {
            "How playback remembers your place and moves between episodes."
        }
        SettingsSection::Addons => {
            "Catalogs, metadata and streams come from the addons you install."
        }
        SettingsSection::Debrid => "A debrid account turns a cached torrent into a direct link.",
        SettingsSection::Servers => "Jellyfin and Emby libraries on your own network.",
        SettingsSection::Trakt => "Watched flags and episode history through your Trakt account.",
        SettingsSection::Sync => "Keep progress and library in step across your devices.",
        SettingsSection::Updates => "Check for a new release and install it.",
        SettingsSection::Privacy => "Telemetry, crash reports and the data stored on this machine.",
        SettingsSection::About => "Version, links and license.",
    }
}

fn section_keywords(section: SettingsSection) -> &'static str {
    match section {
        SettingsSection::General => "home rows continue watching language audio subtitle",
        SettingsSection::Appearance => "accent colour color theme motion animation reduce",
        SettingsSection::Playback => "player autoplay next resume volume hardware decoding",
        SettingsSection::Addons => "addon install url stremio extension",
        SettingsSection::Debrid => "debrid real-debrid alldebrid premiumize torrent",
        SettingsSection::Servers => "jellyfin emby server media library",
        SettingsSection::Trakt => "trakt scrobble history watched",
        SettingsSection::Sync => "sync nuvio stremio cloud backup account",
        SettingsSection::Updates => "update release download install version",
        SettingsSection::Privacy => "telemetry crash report analytics data clear",
        SettingsSection::About => "version license links github about",
    }
}

fn section_matches(section: SettingsSection, needle: &str) -> bool {
    section.label().to_lowercase().contains(needle) || section_keywords(section).contains(needle)
}

fn first_match(needle: &str) -> Option<SettingsSection> {
    SettingsSection::ALL
        .into_iter()
        .find(|section| section_matches(*section, needle))
}

fn search_needle(s: &App) -> String {
    s.settings.search.text.trim().to_lowercase()
}

fn jump_to_first_match(s: &mut App) {
    let needle = search_needle(s);
    if needle.is_empty() {
        return;
    }
    if let Some(hit) = first_match(&needle) {
        s.route = Route::Settings { section: hit };
    }
}

fn on_search_change(s: &mut App, _tx: &mut Tx) {
    jump_to_first_match(s);
}

fn on_search_key(s: &mut App, key: &KeyEvent, tx: &mut Tx) -> bool {
    match key.key {
        Key::Escape => {
            s.settings.search.clear();
            true
        }
        Key::Enter => {
            jump_to_first_match(s);
            tx.blur();
            true
        }
        _ => false,
    }
}

fn nav_item(s: &App, section: SettingsSection) -> El {
    let t = s.theme;
    let active = matches!(&s.route, Route::Settings { section: current } if *current == section);
    row()
        .key(format!("nav-{}", section.label()))
        .w_full()
        .h(38.0)
        .items_center()
        .gap(11.0)
        .px(10.0)
        .radius(10.0)
        .fill(if active {
            t.text.alpha(0.08)
        } else {
            rune::Color::TRANSPARENT
        })
        .hover_fill(t.text.alpha(0.04))
        .role("button")
        .label(section.label())
        .on_press(move |s: &mut App| s.route = Route::Settings { section })
        .child(icon(section_icon(section), 16.0).color(if active { t.text } else { t.faint }))
        .child(
            text(section.label())
                .font(TextStyle::new(13.5, if active { 600.0 } else { 500.0 }))
                .color(if active { t.text } else { t.muted }),
        )
}

fn search_field(s: &App) -> El {
    let t = s.theme;
    let empty = s.settings.search.text.is_empty();
    let mut field = row()
        .w_full()
        .h(40.0)
        .items_center()
        .gap(9.0)
        .px(12.0)
        .radius(12.0)
        .fill(t.surface)
        .border(1.0, t.text.alpha(0.07))
        .on_press_tx(|_: &mut App, tx: &mut Tx| tx.focus("settings-search", false))
        .child(icon(IconName::Search, 15.0).color(t.faint))
        .child(
            text_input(&s.settings.search, TextStyle::new(12.5, 400.0))
                .key("settings-search")
                .single_line()
                .placeholder("Search settings", t.faint)
                .color(t.text)
                .caret(t.accent, t.accent.alpha(0.3))
                .grow(1.0)
                .min_w(0.0)
                .on_edit(|s: &mut App| &mut s.settings.search)
                .on_input_change(on_search_change)
                .on_input_key(on_search_key),
        );
    if !empty {
        field = field.child(
            el().key("settings-search-clear")
                .size(20.0, 20.0)
                .radius(4.0)
                .center()
                .hover_fill(t.text.alpha(0.08))
                .role("button")
                .label("Clear search")
                .on_press(|s: &mut App| s.settings.search.clear())
                .child(icon(IconName::X, 12.0).color(t.faint)),
        );
    }
    field
}

fn nav(s: &App) -> El {
    let t = s.theme;
    let needle = search_needle(s);
    let visible: Vec<SettingsSection> = SettingsSection::ALL
        .into_iter()
        .filter(|section| needle.is_empty() || section_matches(*section, &needle))
        .collect();
    let mut rail = col()
        .key("settings-nav")
        .w(240.0)
        .gap(2.0)
        .child(search_field(s));
    for (group, sections) in GROUPS {
        let items: Vec<SettingsSection> = visible
            .iter()
            .copied()
            .filter(|section| sections.contains(section))
            .collect();
        if items.is_empty() {
            continue;
        }
        if needle.is_empty() {
            rail = rail.child(
                text(group)
                    .font(TextStyle::new(11.0, 600.0))
                    .color(t.text.alpha(0.62))
                    .pt(14.0)
                    .px(10.0)
                    .pb(6.0),
            );
        }
        for section in items {
            rail = rail.child(nav_item(s, section));
        }
    }
    if visible.is_empty() {
        rail = rail.child(
            text(format!(
                "Nothing matches \"{}\".",
                s.settings.search.text.trim()
            ))
            .font(TextStyle::new(12.0, 400.0))
            .color(t.faint)
            .wrap()
            .padding(12.0)
            .px(10.0),
        );
    }
    rail
}

fn section_head(s: &App, section: SettingsSection) -> El {
    let t = s.theme;
    row()
        .w_full()
        .items_start()
        .gap(14.0)
        .child(icon(section_icon(section), 22.0).color(t.text.alpha(0.55)))
        .child(
            col()
                .grow(1.0)
                .gap(5.0)
                .child(
                    text(section.label())
                        .font(TextStyle::new(21.5, 650.0))
                        .color(t.text),
                )
                .child(
                    text(section_blurb(section))
                        .font(TextStyle::new(13.0, 400.0))
                        .color(t.muted)
                        .w_full()
                        .wrap(),
                ),
        )
}

pub fn view(s: &App, cx: &mut Cx<App>, section: SettingsSection) -> El {
    cx.reduced_motion(s.settings.reduce_motion);
    let t = s.theme;
    col()
        .w_full()
        .padding(48.0)
        .max_w(1180.0)
        .gap(28.0)
        .child(
            col().gap(7.0)
                .child(text("Settings").font(TextStyle::new(32.0, 700.0)).color(t.text))
                .child(
                    text("Changes apply as you make them. Everything is stored locally on this machine.")
                        .font(TextStyle::new(13.0, 400.0))
                        .color(t.muted)
                        .wrap(),
                ),
        )
        .child(
            row()
                .w_full()
                .gap(40.0)
                .items_start()
                .child(nav(s))
                .child(
                    col()
                        .key("settings-body")
                        .grow(1.0)
                        .min_w(0.0)
                        .max_w(760.0)
                        .gap(20.0)
                        .child(section_head(s, section))
                        .child(content(s, cx, section)),
                ),
        )
}

fn content(s: &App, cx: &mut Cx<App>, section: SettingsSection) -> El {
    match section {
        SettingsSection::General => general(s),
        SettingsSection::Appearance => appearance(s),
        SettingsSection::Playback => playback(s),
        SettingsSection::Privacy => privacy(s),
        SettingsSection::About => about(s),
        other => integrations::view(s, cx, other),
    }
}

fn card(t: Theme) -> El {
    col()
        .w_full()
        .padding(22.0)
        .px(24.0)
        .radius(16.0)
        .fill(t.surface)
        .border(1.0, t.line)
}

fn card_title(t: Theme, title: &str) -> El {
    text(title).font(TextStyle::new(15.0, 650.0)).color(t.text)
}

fn card_hint(t: Theme, hint: &str) -> El {
    text(hint)
        .font(TextStyle::new(12.5, 400.0))
        .color(t.text.alpha(0.58))
        .w_full()
        .wrap()
        .pt(5.0)
        .pb(8.0)
}

fn setting_row(t: Theme, title: &str, description: &str, control: El) -> El {
    row()
        .w_full()
        .items_center()
        .gap(24.0)
        .py(14.0)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(text(title).font(TextStyle::new(13.5, 600.0)).color(t.text))
                .children((!description.is_empty()).then(|| {
                    text(description)
                        .font(TextStyle::new(12.5, 400.0))
                        .color(t.text.alpha(0.58))
                        .w_full()
                        .wrap()
                })),
        )
        .child(control)
}

fn toggle_row(
    t: Theme,
    key: &str,
    title: &str,
    description: &str,
    on: bool,
    on_toggle: impl Fn(&mut App) + 'static,
) -> El {
    col()
        .w_full()
        .gap(3.0)
        .child(switch(t, key, title, on, on_toggle))
        .children((!description.is_empty()).then(|| {
            text(description)
                .font(TextStyle::new(12.5, 400.0))
                .color(t.text.alpha(0.58))
                .pl(8.0)
                .w_full()
                .wrap()
        }))
}

fn segmented<T: Copy + PartialEq + 'static>(
    t: Theme,
    id: &str,
    value: T,
    options: &[(T, &'static str)],
    pick: fn(&mut App, T),
) -> El {
    let mut bar = row()
        .gap(2.0)
        .padding(3.0)
        .radius(PILL)
        .fill(t.text.alpha(0.04))
        .border(1.0, t.text.alpha(0.06));
    for (option, label) in options.iter().copied() {
        let active = option == value;
        bar = bar.child(
            el().key(format!("seg-{id}-{label}"))
                .padding(7.0)
                .px(15.0)
                .radius(PILL)
                .fill(if active {
                    t.text.alpha(0.09)
                } else {
                    rune::Color::TRANSPARENT
                })
                .hover_fill(t.text.alpha(0.06))
                .role("button")
                .label(label)
                .checked(active)
                .on_press(move |s: &mut App| pick(s, option))
                .child(
                    text(label)
                        .font(TextStyle::new(12.5, 600.0))
                        .color(if active { t.text } else { t.text.alpha(0.62) }),
                ),
        );
    }
    bar
}

fn segmented_row<T: Copy + PartialEq + 'static>(
    t: Theme,
    id: &str,
    title: &str,
    description: &str,
    value: T,
    options: &[(T, &'static str)],
    pick: fn(&mut App, T),
) -> El {
    setting_row(
        t,
        title,
        description,
        segmented(t, id, value, options, pick),
    )
}

fn step_button(
    t: Theme,
    id: &str,
    name: IconName,
    label: &str,
    enabled: bool,
    on_press: impl Fn(&mut App) + 'static,
) -> El {
    el().key(format!("{id}-{label}"))
        .size(28.0, 28.0)
        .radius(RADIUS_SM)
        .center()
        .fill(t.text.alpha(0.06))
        .hover_fill(if enabled {
            t.text.alpha(0.12)
        } else {
            t.text.alpha(0.06)
        })
        .disabled(!enabled)
        .role("button")
        .label(label)
        .on_press(move |s: &mut App| {
            if enabled {
                on_press(s);
            }
        })
        .child(icon(name, 14.0).color(if enabled { t.text } else { t.faint }))
}

fn stepper(
    t: Theme,
    id: &str,
    value: i32,
    min: i32,
    max: i32,
    step: i32,
    suffix: &'static str,
    on_change: fn(&mut App, i32),
) -> El {
    let down = (value - step).max(min);
    let up = (value + step).min(max);
    row()
        .items_center()
        .gap(8.0)
        .child(step_button(
            t,
            id,
            IconName::Minus,
            "Decrease",
            value > min,
            move |s: &mut App| on_change(s, down),
        ))
        .child(
            el().w(48.0).center().child(
                text(format!("{value}{suffix}"))
                    .font(TextStyle::new(13.0, 600.0))
                    .color(t.text),
            ),
        )
        .child(step_button(
            t,
            id,
            IconName::Plus,
            "Increase",
            value < max,
            move |s: &mut App| on_change(s, up),
        ))
}

fn volume_control(t: Theme, volume: i32) -> El {
    let fill = 132.0 * (volume as f32 / 100.0);
    col()
        .items_end()
        .gap(7.0)
        .child(stepper(t, "volume", volume, 0, 100, 5, "%", |s, value| {
            s.settings.volume = value
        }))
        .child(
            row()
                .w(132.0)
                .h(4.0)
                .radius(2.0)
                .fill(t.text.alpha(0.14))
                .child(el().h(4.0).radius(2.0).w(fill).fill(t.accent)),
        )
}

fn note(t: Theme, body: &str) -> El {
    row()
        .w_full()
        .items_start()
        .gap(9.0)
        .padding(11.0)
        .px(13.0)
        .radius(10.0)
        .fill(t.text.alpha(0.03))
        .border(1.0, t.text.alpha(0.05))
        .child(icon(IconName::Info, 14.0).color(t.faint))
        .child(
            text(body)
                .font(TextStyle::new(11.5, 400.0))
                .color(t.muted)
                .grow(1.0)
                .min_w(0.0)
                .wrap(),
        )
}

fn accent_option(t: Theme, accent: Accent, active: bool, label: &str) -> El {
    let swatch = Theme::new(accent);
    col()
        .key(format!("accent-{}", accent.name()))
        .items_center()
        .gap(8.0)
        .padding(4.0)
        .px(6.0)
        .radius(RADIUS)
        .hover_fill(t.text.alpha(0.04))
        .role("button")
        .label(format!("{label} accent"))
        .checked(active)
        .on_press(move |s: &mut App| {
            let changed = s.accent != accent;
            s.set_accent(accent);
            if changed {
                save(s, serde_json::json!({ "accent": accent.name() }));
            }
        })
        .child(
            el().size(36.0, 36.0)
                .radius(18.0)
                .fill(swatch.accent)
                .center()
                .border(2.0, if active { t.text } else { t.text.alpha(0.10) })
                .children(active.then(|| icon(IconName::Check, 14.0).color(swatch.accent_ink))),
        )
        .child(
            text(label)
                .font(TextStyle::new(11.5, if active { 650.0 } else { 550.0 }))
                .color(if active { t.text } else { t.muted }),
        )
}

fn accent_picker(t: Theme, current: Accent) -> El {
    row()
        .flex_wrap()
        .gap(14.0)
        .pt(16.0)
        .children(ACCENTS.map(|(accent, label)| accent_option(t, accent, accent == current, label)))
}

fn general(s: &App) -> El {
    let t = s.theme;
    col()
        .w_full()
        .gap(16.0)
        .child(
            card(t)
                .child(card_title(t, "Home"))
                .child(setting_row(
                    t,
                    "Home rows",
                    "How many catalog rows appear on Home.",
                    stepper(
                        t,
                        "home-rows",
                        s.settings.home_rows,
                        2,
                        16,
                        1,
                        "",
                        |s, value| {
                            s.settings.home_rows = value;
                            save(s, serde_json::json!({ "homeRowsLimit": value }));
                        },
                    ),
                ))
                .child(toggle_row(
                    t,
                    "continue-watching",
                    "Continue Watching",
                    "Keep a Continue Watching row on Home.",
                    s.settings.continue_watching,
                    |s| {
                        let on = !s.settings.continue_watching;
                        s.settings.continue_watching = on;
                        save(s, serde_json::json!({ "trackProgress": on }));
                    },
                )),
        )
        .child(
            card(t)
                .child(card_title(t, "Language"))
                .child(card_hint(
                    t,
                    "The preferred track when a title offers more than one.",
                ))
                .child(segmented_row(
                    t,
                    "audio",
                    "Audio language",
                    "",
                    s.settings.audio_language,
                    &AUDIO_OPTIONS,
                    |s, value| {
                        s.settings.audio_language = value;
                        save(s, serde_json::json!({ "audioLanguage": audio_code(value) }));
                    },
                ))
                .child(segmented_row(
                    t,
                    "subtitle",
                    "Subtitle language",
                    "",
                    s.settings.subtitle_language,
                    &SUBTITLE_OPTIONS,
                    |s, value| {
                        s.settings.subtitle_language = value;
                        save(
                            s,
                            serde_json::json!({ "subtitleLanguage": subtitle_code(value) }),
                        );
                    },
                )),
        )
}

fn appearance(s: &App) -> El {
    let t = s.theme;
    card(t)
        .child(card_title(t, "Theme"))
        .child(
            col()
                .w_full()
                .pb(10.0)
                .child(
                    text("Accent colour")
                        .font(TextStyle::new(13.5, 600.0))
                        .color(t.text),
                )
                .child(
                    text("Carries through buttons, focus rings and progress bars.")
                        .font(TextStyle::new(12.5, 400.0))
                        .color(t.text.alpha(0.58))
                        .w_full()
                        .wrap()
                        .pt(3.0),
                )
                .child(accent_picker(t, s.accent)),
        )
        .child(toggle_row(
            t,
            "reduce-motion",
            "Reduce motion",
            "Skip hover scaling and row animation.",
            s.settings.reduce_motion,
            |s| {
                let on = !s.settings.reduce_motion;
                s.settings.reduce_motion = on;
                save(s, serde_json::json!({ "reduceMotion": on }));
            },
        ))
}

fn playback(s: &App) -> El {
    let t = s.theme;
    col().w_full().gap(16.0)
        .child(
            card(t)
                .child(card_title(t, "Player"))
                .child(toggle_row(
                    t,
                    "hardware-decoding",
                    "Hardware decoding",
                    "Let the player pick the fastest safe decoder.",
                    s.settings.hardware_decoding,
                    |s| {
                        let on = !s.settings.hardware_decoding;
                        s.settings.hardware_decoding = on;
                        save(s, serde_json::json!({ "hardwareDecoding": on }));
                    },
                ))
                .child(toggle_row(
                    t,
                    "autoplay-next",
                    "Autoplay next",
                    "Start the next episode when one finishes.",
                    s.settings.autoplay_next,
                    |s| s.settings.autoplay_next = !s.settings.autoplay_next,
                ))
                .child(segmented_row(
                    t,
                    "resume",
                    "Resume behaviour",
                    "What to do when a title has a saved position.",
                    s.settings.resume,
                    &RESUME_OPTIONS,
                    |s, value| {
                        s.settings.resume = value;
                        save(s, serde_json::json!({ "autoResume": value == ResumeBehaviour::Resume }));
                    },
                ))
                .child(setting_row(
                    t,
                    "Default volume",
                    "The volume playback starts at.",
                    volume_control(t, s.settings.volume),
                ))
                .child(note(
                    t,
                    "The native playback engine is not connected in this build; these preferences are kept for when it is.",
                )),
        )
}

fn privacy(s: &App) -> El {
    let t = s.theme;
    let telemetry = card(t)
        .child(card_title(t, "Telemetry"))
        .child(toggle_row(
            t,
            "telemetry",
            "Usage telemetry",
            "Anonymous usage counts. No titles or accounts are sent.",
            s.settings.telemetry,
            |s| {
                let on = !s.settings.telemetry;
                s.settings.telemetry = on;
                save(s, serde_json::json!({ "analytics": on }));
            },
        ))
        .child(toggle_row(
            t,
            "crash-reports",
            "Crash reports",
            "Send a report when the app closes unexpectedly.",
            s.settings.crash_reports,
            |s| {
                let on = !s.settings.crash_reports;
                s.settings.crash_reports = on;
                save(s, serde_json::json!({ "telemetry": on }));
            },
        ));
    let data = if s.settings.clear_confirm {
        card(t)
            .child(card_title(t, "Local data"))
            .child(
                text("Clear local data?")
                    .font(TextStyle::new(13.5, 600.0))
                    .color(t.text)
                    .pt(16.0),
            )
            .child(
                text("Every preference on this page resets to its default. This cannot be undone.")
                    .font(TextStyle::new(12.5, 400.0))
                    .color(t.text.alpha(0.58))
                    .w_full()
                    .wrap()
                    .pt(4.0),
            )
            .child(
                row()
                    .w_full()
                    .gap(10.0)
                    .pt(14.0)
                    .justify_end()
                    .child(button(
                        t,
                        "Cancel",
                        ButtonKind::Ghost,
                        None,
                        |s: &mut App| s.settings.clear_confirm = false,
                    ))
                    .child(button(
                        t,
                        "Clear data",
                        ButtonKind::Danger,
                        None,
                        |s: &mut App| {
                            s.settings = SettingsState::default();
                            // Keep the reset on screen instead of re-adopting the stored row.
                            s.settings.loaded = s.core.is_some();
                            s.set_accent(Accent::Mono);
                            s.toast(ToastTone::Success, "Local settings cleared");
                        },
                    )),
            )
    } else {
        card(t)
            .child(card_title(t, "Local data"))
            .child(setting_row(
                t,
                "Clear local data",
                "Reset every preference on this page.",
                button(
                    t,
                    "Clear",
                    ButtonKind::Danger,
                    Some(IconName::Trash),
                    |s: &mut App| s.settings.clear_confirm = true,
                ),
            ))
    };
    col().w_full().gap(16.0).child(telemetry).child(data)
}

fn value_row(t: Theme, label: &str, value: &str) -> El {
    setting_row(
        t,
        label,
        "",
        text(value).font(TextStyle::new(13.0, 500.0)).color(t.muted),
    )
}

fn link_button(t: Theme, label: &str, url: &'static str) -> El {
    el().padding(10.0)
        .px(14.0)
        .radius(RADIUS_SM)
        .items_center()
        .gap(7.0)
        .fill(t.text.alpha(0.10))
        .hover_fill(t.text.alpha(0.16))
        .role("button")
        .label(label)
        .on_press_tx(move |_s: &mut App, tx: &mut Tx| {
            let _ = tx.open_url(url);
        })
        .child(icon(IconName::External, 16.0))
        .child(text(label).font(TextStyle::new(13.5, 500.0)).color(t.text))
}

fn about(s: &App) -> El {
    let t = s.theme;
    col().w_full().gap(16.0)
        .child(
            card(t)
                .child(card_title(t, "Duvy"))
                .child(value_row(t, "Version", env!("CARGO_PKG_VERSION")))
                .child(value_row(t, "Build", "Native - Rust + Rune"))
                .child(value_row(t, "License", "MIT")),
        )
        .child(
            card(t)
                .child(card_title(t, "Links"))
                .child(setting_row(
                    t,
                    "Source code",
                    "Browse the repository on GitHub.",
                    link_button(t, "Open", "https://github.com/SlasshyOverhere/Duvy"),
                ))
                .child(setting_row(
                    t,
                    "Report an issue",
                    "Bugs and feature requests live in the issue tracker.",
                    link_button(t, "Open", "https://github.com/SlasshyOverhere/Duvy/issues"),
                ))
                .child(setting_row(
                    t,
                    "License",
                    "Duvy is released under the MIT license.",
                    link_button(t, "Open", "https://github.com/SlasshyOverhere/Duvy/blob/main/LICENSE"),
                ))
                .child(note(
                    t,
                    "Duvy is an independent project and is not affiliated with any provider, addon author or account service.",
                )),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    type ViewFn = fn(&App, &mut Cx<App>) -> El;

    fn view_general(s: &App, cx: &mut Cx<App>) -> El {
        view(s, cx, SettingsSection::General)
    }
    fn view_appearance(s: &App, cx: &mut Cx<App>) -> El {
        view(s, cx, SettingsSection::Appearance)
    }
    fn view_playback(s: &App, cx: &mut Cx<App>) -> El {
        view(s, cx, SettingsSection::Playback)
    }
    fn view_addons(s: &App, cx: &mut Cx<App>) -> El {
        view(s, cx, SettingsSection::Addons)
    }
    fn view_debrid(s: &App, cx: &mut Cx<App>) -> El {
        view(s, cx, SettingsSection::Debrid)
    }
    fn view_servers(s: &App, cx: &mut Cx<App>) -> El {
        view(s, cx, SettingsSection::Servers)
    }
    fn view_trakt(s: &App, cx: &mut Cx<App>) -> El {
        view(s, cx, SettingsSection::Trakt)
    }
    fn view_sync(s: &App, cx: &mut Cx<App>) -> El {
        view(s, cx, SettingsSection::Sync)
    }
    fn view_updates(s: &App, cx: &mut Cx<App>) -> El {
        view(s, cx, SettingsSection::Updates)
    }
    fn view_privacy(s: &App, cx: &mut Cx<App>) -> El {
        view(s, cx, SettingsSection::Privacy)
    }
    fn view_about(s: &App, cx: &mut Cx<App>) -> El {
        view(s, cx, SettingsSection::About)
    }

    const VIEWS: [ViewFn; 11] = [
        view_general,
        view_appearance,
        view_playback,
        view_addons,
        view_debrid,
        view_servers,
        view_trakt,
        view_sync,
        view_updates,
        view_privacy,
        view_about,
    ];

    #[test]
    fn every_section_renders() {
        for view_fn in VIEWS {
            let mut rt = rune::Runtime::new(
                App::placeholder(),
                view_fn,
                (1440.0, 900.0),
                rune::Env::new(true, 1.0),
            );
            rt.frame(0.0);
        }
    }

    #[test]
    fn search_filters_the_nav_and_jumps_to_a_match() {
        let mut rt = rune::Runtime::new(
            App::placeholder(),
            view_general,
            (1440.0, 900.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        let (x, y) = rt.find("settings-search").expect("search field");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        rt.key(rune::KeyEvent {
            key: Key::Text("privacy".into()),
            mods: Default::default(),
        });
        rt.frame(0.0);
        assert_eq!(rt.state.settings.search.text, "privacy");
        assert!(rt.find("nav-Privacy").is_some());
        assert!(rt.find("nav-Playback").is_none());
        assert!(matches!(
            rt.state.route,
            Route::Settings {
                section: SettingsSection::Privacy
            }
        ));
    }

    #[test]
    fn toggle_and_stepper_update_state() {
        let mut rt = rune::Runtime::new(
            App::placeholder(),
            view_appearance,
            (1440.0, 900.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        let (x, y) = rt.find("switch").expect("reduce motion switch");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert!(rt.state.settings.reduce_motion);

        let mut rt = rune::Runtime::new(
            App::placeholder(),
            view_playback,
            (1440.0, 900.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        let (x, y) = rt.find("volume-Increase").expect("volume increase");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert_eq!(rt.state.settings.volume, 85);
    }

    #[test]
    fn accent_swatch_changes_the_live_theme() {
        let mut rt = rune::Runtime::new(
            App::placeholder(),
            view_appearance,
            (1440.0, 900.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        let (x, y) = rt.find("accent-ember").expect("ember swatch");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert!(rt.state.accent == Accent::Ember);
    }
}
