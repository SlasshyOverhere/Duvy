//! Settings with grouped navigation: the shell plus local sections.

pub mod integrations;

use std::time::Duration;

use duvy_core::Job;
use duvy_core::settings::Settings;
use rune::tok::motion;
use rune::{
    Cx, El, FileDialogOptions, GridTrack, Key, KeyEvent, ScrollSpec, TextEdit, TextStyle, Tx, col,
    el, row, text, text_input,
};

use crate::components::ui::{IconName, icon};
use crate::route::{Route, SettingsSection};
use crate::state::{App, ToastTone};
use crate::theme::{Accent, NAV_H, PILL, RADIUS, RADIUS_LG, RADIUS_SM, Theme};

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

const ACCENTS: [(Accent, &str); 4] = [
    (Accent::Ember, "Ember"),
    (Accent::Violet, "Violet"),
    (Accent::Mint, "Mint"),
    (Accent::Rose, "Rose"),
];

const QUALITY: [(&str, &str); 4] = [
    ("auto", "Auto"),
    ("4k", "4K"),
    ("1080p", "1080p"),
    ("720p", "720p"),
];

const SOURCE_SORT: [(&str, &str); 2] = [("size", "Biggest first"), ("addon", "Addon order")];

const BUFFER_UNITS: [(&str, &str); 4] = [("sec", "s"), ("min", "min"), ("mb", "MB"), ("gb", "GB")];

const LANGUAGES: [(&str, &str); 30] = [
    ("eng", "English"),
    ("spa", "Spanish"),
    ("fra", "French"),
    ("deu", "German"),
    ("ita", "Italian"),
    ("por", "Portuguese"),
    ("nld", "Dutch"),
    ("swe", "Swedish"),
    ("nor", "Norwegian"),
    ("dan", "Danish"),
    ("fin", "Finnish"),
    ("pol", "Polish"),
    ("ces", "Czech"),
    ("hun", "Hungarian"),
    ("ron", "Romanian"),
    ("ell", "Greek"),
    ("tur", "Turkish"),
    ("rus", "Russian"),
    ("ukr", "Ukrainian"),
    ("heb", "Hebrew"),
    ("ara", "Arabic"),
    ("hin", "Hindi"),
    ("zho", "Chinese"),
    ("jpn", "Japanese"),
    ("kor", "Korean"),
    ("tha", "Thai"),
    ("vie", "Vietnamese"),
    ("ind", "Indonesian"),
    ("msa", "Malay"),
    ("tgl", "Tagalog"),
];

fn index_of(options: &[(&str, &str)], value: &str) -> usize {
    options.iter().position(|(id, _)| *id == value).unwrap_or(0)
}

/// Everything the local settings sections edit.
pub struct SettingsState {
    search: TextEdit,
    reduce_motion: bool,
    home_rows: i32,
    audio_language: String,
    subtitle_language: String,
    hardware_decoding: bool,
    auto_resume: bool,
    track_progress: bool,
    preferred_quality: usize,
    source_sort: usize,
    seek_step: i32,
    buffer_forward: i32,
    buffer_forward_unit: usize,
    buffer_backward: i32,
    buffer_backward_unit: usize,
    forward_draft: TextEdit,
    backward_draft: TextEdit,
    telemetry: bool,
    log_lines: Option<Vec<String>>,
    open_select: Option<u8>,
    loaded: bool,
    job: Option<Job<Settings>>,
    pending: Option<serde_json::Value>,
}

impl Default for SettingsState {
    fn default() -> Self {
        SettingsState {
            search: TextEdit::default(),
            reduce_motion: false,
            home_rows: 8,
            audio_language: "eng".into(),
            subtitle_language: "eng".into(),
            hardware_decoding: true,
            auto_resume: true,
            track_progress: true,
            preferred_quality: 0,
            source_sort: 0,
            seek_step: 10,
            buffer_forward: 256,
            buffer_forward_unit: 2,
            buffer_backward: 75,
            buffer_backward_unit: 2,
            forward_draft: TextEdit::new("256"),
            backward_draft: TextEdit::new("75"),
            telemetry: true,
            log_lines: None,
            open_select: None,
            loaded: false,
            job: None,
            pending: None,
        }
    }
}

/// Fills the controls from the stored row once.
fn adopt(s: &mut App, stored: &Settings) {
    s.set_accent(Accent::from_name(&stored.accent));
    let settings = &mut s.settings;
    settings.reduce_motion = stored.reduce_motion;
    settings.home_rows = (stored.home_rows_limit as i32).clamp(2, 16);
    settings.audio_language = stored.audio_language.clone();
    settings.subtitle_language = stored.subtitle_language.clone();
    settings.hardware_decoding = stored.hardware_decoding;
    settings.auto_resume = stored.auto_resume;
    settings.track_progress = stored.track_progress;
    settings.preferred_quality = index_of(&QUALITY, &stored.preferred_quality);
    settings.source_sort = index_of(&SOURCE_SORT, &stored.source_sort);
    settings.seek_step = (stored.seek_step as i32).clamp(5, 60);
    settings.buffer_forward = stored.buffer_forward_value as i32;
    settings.buffer_forward_unit = index_of(&BUFFER_UNITS, &stored.buffer_forward_unit);
    settings.buffer_backward = stored.buffer_backward_value as i32;
    settings.buffer_backward_unit = index_of(&BUFFER_UNITS, &stored.buffer_backward_unit);
    // The two stored switches are shown as the original's one telemetry toggle.
    settings.telemetry = stored.analytics && stored.telemetry.unwrap_or(true);
    let forward = settings.buffer_forward;
    let backward = settings.buffer_backward;
    settings.forward_draft.replace_text(forward.to_string());
    settings.backward_draft.replace_text(backward.to_string());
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
        SettingsSection::Privacy => "Telemetry and crash reporting.",
        SettingsSection::About => "Version, links and license.",
    }
}

fn section_keywords(section: SettingsSection) -> &'static str {
    match section {
        SettingsSection::General => "home rows language audio subtitle",
        SettingsSection::Appearance => "accent colour color theme motion animation reduce",
        SettingsSection::Playback => {
            "player quality 4k 1080p 720p source order sort biggest addon hardware decoding resume next episode skip seek buffer memory ram forward backward track progress"
        }
        SettingsSection::Addons => "addon install url stremio extension catalog stream manifest",
        SettingsSection::Debrid => "debrid real-debrid alldebrid premiumize torbox torrent",
        SettingsSection::Servers => "jellyfin emby server media library login address",
        SettingsSection::Trakt => "trakt scrobble history watched",
        SettingsSection::Sync => "sync nuvio stremio cloud backup account profile",
        SettingsSection::Updates => "update release download install version changelog",
        SettingsSection::Privacy => "privacy telemetry crash report analytics log diagnostics data",
        SettingsSection::About => "about version build license links github",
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
            t.text.alpha(0.06)
        } else {
            rune::Color::TRANSPARENT
        })
        .border(
            if active { 1.0 } else { 0.0 },
            if active {
                t.text.alpha(0.06)
            } else {
                rune::Color::TRANSPARENT
            },
        )
        .hover_fill(if active {
            t.text.alpha(0.06)
        } else {
            t.text.alpha(0.04)
        })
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
    row()
        .key("settings-search-field")
        .w_full()
        .h(40.0)
        .mb(12.0)
        .items_center()
        .gap(9.0)
        .px(12.0)
        .radius(12.0)
        .fill(t.surface)
        .border(1.0, t.text.alpha(0.07))
        .focus_within_ring(2.0, 0.0, t.accent.alpha(0.30))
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
        )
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
        .w_full()
        .gap(2.0)
        .sticky_top(NAV_H + 8.0)
        .child(search_field(s));
    for (index, (group, sections)) in GROUPS.iter().enumerate() {
        let items: Vec<SettingsSection> = visible
            .iter()
            .copied()
            .filter(|section| sections.contains(section))
            .collect();
        if items.is_empty() {
            continue;
        }
        let mut block = col().gap(2.0).min_w(0.0);
        if needle.is_empty() {
            block = block.child(
                text(*group)
                    .font(TextStyle::new(11.0, 600.0))
                    .color(t.text.alpha(0.62))
                    .pt(if index == 0 { 2.0 } else { 14.0 })
                    .px(10.0)
                    .pb(6.0),
            );
        }
        for section in items {
            block = block.child(nav_item(s, section));
        }
        rail = rail.child(block);
    }
    if visible.is_empty() {
        rail = rail.child(
            text(format!(
                "Nothing matches “{}”.",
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
        .mb(22.0)
        .child(
            icon(section_icon(section), 22.0)
                .color(t.text.alpha(0.55))
                .mt(3.0),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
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
                        .max_w(520.0)
                        .wrap(),
                ),
        )
}

pub fn view(s: &App, cx: &mut Cx<App>, section: SettingsSection) -> El {
    cx.reduced_motion(s.settings.reduce_motion);
    let t = s.theme;
    col()
        .key("settings-page")
        .w_full()
        .pt(NAV_H + 40.0)
        .px(48.0)
        .pb(96.0)
        .items_center()
        .child(
            col()
                .w_full()
                .max_w(1180.0)
                .child(
                    col()
                        .gap(7.0)
                        .mb(28.0)
                        .child(
                            text("Settings")
                                .font(TextStyle::new(33.6, 650.0))
                                .color(t.text),
                        )
                        .child(
                            text(
                                "Changes apply as you make them. Everything is stored locally on this machine.",
                            )
                            .font(TextStyle::new(13.0, 400.0))
                            .color(t.muted)
                            .max_w(560.0)
                            .wrap(),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .items_start()
                        .gap(48.0)
                        .grid_columns(&[GridTrack::fixed(240.0), GridTrack::new(0.0, 1.0)])
                        .child(nav(s))
                        .child(
                            col()
                                .key("settings-body")
                                .w_full()
                                .min_w(0.0)
                                .max_w(760.0)
                                .child(section_head(s, section))
                                .child(content(s, cx, section)),
                        ),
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

// ---------------------------------------------------------------------------
// Shared pieces
// ---------------------------------------------------------------------------

fn card(t: Theme) -> El {
    col()
        .w_full()
        .padding(22.0)
        .px(24.0)
        .radius(RADIUS_LG)
        .fill(t.surface)
        .border(1.0, t.text.alpha(0.06))
}

fn card_title(t: Theme, title: &str) -> El {
    text(title).font(TextStyle::new(15.0, 650.0)).color(t.text)
}

fn card_hint(t: Theme, hint: &str) -> El {
    text(hint)
        .font(TextStyle::new(12.5, 400.0))
        .color(t.text.alpha(0.58))
        .max_w(540.0)
        .wrap()
        .pt(5.0)
        .pb(8.0)
}

fn setting_row(t: Theme, title: &str, description: &str, control: El) -> El {
    row()
        .w_full()
        .items_center()
        .gaps(20.0, 28.0)
        .py(16.0)
        .grid_columns(&[GridTrack::new(0.0, 1.0), GridTrack::fixed(280.0)])
        .child(
            col()
                .min_w(0.0)
                .child(text(title).font(TextStyle::new(13.5, 600.0)).color(t.text))
                .children((!description.is_empty()).then(|| {
                    text(description)
                        .font(TextStyle::new(12.5, 400.0))
                        .color(t.text.alpha(0.58))
                        .max_w(420.0)
                        .wrap()
                        .pt(3.0)
                })),
        )
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .items_center()
                .justify_end()
                .gap(10.0)
                .child(control),
        )
}

fn toggle(
    t: Theme,
    key: &str,
    label: &str,
    on: bool,
    on_toggle: impl Fn(&mut App) + 'static,
) -> El {
    el().key(key.to_string())
        .role("switch")
        .label(label)
        .checked(on)
        .focusable(true)
        .size(42.0, 24.0)
        .radius(PILL)
        .fill(if on { t.accent } else { t.text.alpha(0.06) })
        .border(
            1.0,
            if on {
                rune::Color::TRANSPARENT
            } else {
                t.text.alpha(0.08)
            },
        )
        .motion(motion::SNAPPY)
        .on_press(move |s: &mut App| on_toggle(s))
        .child(
            el().size(16.0, 16.0)
                .radius(8.0)
                .fill(if on { t.accent_ink } else { t.muted })
                .absolute(if on { 22.0 } else { 4.0 }, 4.0),
        )
}

fn toggle_row(
    t: Theme,
    key: &str,
    title: &str,
    description: &str,
    on: bool,
    on_toggle: impl Fn(&mut App) + 'static,
) -> El {
    setting_row(t, title, description, toggle(t, key, title, on, on_toggle))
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
                .px(13.0)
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
                        .font(TextStyle::new(12.0, 600.0))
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
        .size(30.0, 28.0)
        .radius(6.0)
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
        .gap(2.0)
        .padding(2.0)
        .radius(RADIUS_SM)
        .fill(t.text.alpha(0.03))
        .border(1.0, t.text.alpha(0.06))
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

fn note(t: Theme, body: &str) -> El {
    row()
        .w_full()
        .items_start()
        .gap(9.0)
        .mt(16.0)
        .padding(11.0)
        .px(13.0)
        .radius(10.0)
        .fill(t.text.alpha(0.03))
        .border(1.0, t.text.alpha(0.05))
        .child(icon(IconName::Info, 14.0).color(t.faint).mt(2.0))
        .child(
            text(body)
                .font(TextStyle::new(11.5, 400.0))
                .color(t.muted)
                .grow(1.0)
                .min_w(0.0)
                .wrap(),
        )
}

fn action_button(
    t: Theme,
    label: &str,
    name: Option<IconName>,
    soft: bool,
    on_press: impl Fn(&mut App, &mut Tx) + 'static,
) -> El {
    el().key(format!("action-{label}"))
        .padding(12.0)
        .px(24.0)
        .radius(PILL)
        .items_center()
        .gap(9.0)
        .fill(if soft {
            t.text.alpha(0.08)
        } else {
            t.text.alpha(0.03)
        })
        .border(
            if soft { 0.0 } else { 1.0 },
            if soft {
                rune::Color::TRANSPARENT
            } else {
                t.text.alpha(0.14)
            },
        )
        .hover_fill(t.text.alpha(if soft { 0.12 } else { 0.08 }))
        .motion(motion::SNAPPY)
        .role("button")
        .label(label)
        .on_press_tx(move |s: &mut App, tx: &mut Tx| on_press(s, tx))
        .children(name.map(|name| icon(name, 17.0)))
        .child(text(label).font(TextStyle::new(14.0, 600.0)).color(t.text))
}

fn labelled_select(
    s: &App,
    id: u8,
    label: &str,
    value: &str,
    options: &'static [(&'static str, &'static str)],
    pick: fn(&mut App, &str),
) -> El {
    let t = s.theme;
    let open = s.settings.open_select == Some(id);
    let shown = options
        .iter()
        .find(|(code, _)| *code == value)
        .map(|(_, name)| *name)
        .unwrap_or(value);
    let mut field = col()
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .child(text(label).font(TextStyle::new(11.5, 600.0)).color(t.faint))
        .child(
            el().key(format!("select-{id}"))
                .w_full()
                .h(38.0)
                .items_center()
                .justify_between()
                .gap(8.0)
                .px(12.0)
                .radius(10.0)
                .fill(t.text.alpha(0.04))
                .border(1.0, t.text.alpha(0.08))
                .hover_fill(t.text.alpha(0.06))
                .role("button")
                .label(format!("{label}: {shown}"))
                .on_press(move |s: &mut App| {
                    s.settings.open_select = if open { None } else { Some(id) };
                })
                .child(
                    text(shown)
                        .font(TextStyle::new(13.5, 400.0))
                        .color(t.text)
                        .max_lines(1),
                )
                .child(
                    icon(IconName::Chevron, 12.0)
                        .color(t.faint)
                        .rotate(std::f32::consts::FRAC_PI_2),
                ),
        );
    if open {
        let mut menu = col()
            .key(format!("select-menu-{id}"))
            .w_full()
            .max_h(240.0)
            .scroll(ScrollSpec::default())
            .padding(4.0)
            .radius(10.0)
            .fill(t.surface_2)
            .border(1.0, t.line_strong);
        for (code, name) in options.iter().copied() {
            let selected = code == value;
            menu = menu.child(
                row()
                    .key(format!("select-{id}-{code}"))
                    .w_full()
                    .h(30.0)
                    .items_center()
                    .gap(8.0)
                    .px(8.0)
                    .radius(6.0)
                    .hover_fill(t.text.alpha(0.06))
                    .role("button")
                    .label(name)
                    .checked(selected)
                    .on_press(move |s: &mut App| {
                        pick(s, code);
                        s.settings.open_select = None;
                    })
                    .child(
                        text(name)
                            .font(TextStyle::new(13.0, if selected { 600.0 } else { 400.0 }))
                            .color(if selected { t.text } else { t.muted })
                            .grow(1.0),
                    )
                    .children(selected.then(|| icon(IconName::Check, 13.0).color(t.accent))),
            );
        }
        field = field.child(menu);
    }
    field
}

fn unit_button(t: Theme, key: &str, unit: usize, on_pick: fn(&mut App, usize)) -> El {
    let next = (unit + 1) % BUFFER_UNITS.len();
    el().key(key.to_string())
        .items_center()
        .gap(2.0)
        .role("button")
        .label(format!("Buffer unit, {}", BUFFER_UNITS[unit].1))
        .on_press(move |s: &mut App| on_pick(s, next))
        .child(
            text(BUFFER_UNITS[unit].1)
                .font(TextStyle::new(12.5, 600.0))
                .color(t.muted),
        )
        .child(
            icon(IconName::Chevron, 10.0)
                .color(t.faint)
                .rotate(std::f32::consts::FRAC_PI_2),
        )
}

fn buffer_field(
    s: &App,
    label: &str,
    draft_key: &'static str,
    draft: &TextEdit,
    unit: usize,
    on_value: fn(&mut App),
    on_unit: fn(&mut App, usize),
) -> El {
    let t = s.theme;
    row()
        .w(132.0)
        .items_center()
        .gap(5.0)
        .padding(5.0)
        .px(10.0)
        .radius(10.0)
        .fill(t.text.alpha(0.04))
        .border(1.0, t.text.alpha(0.08))
        .child(
            text_input(draft, TextStyle::new(12.5, 600.0))
                .key(draft_key)
                .single_line()
                .grow(1.0)
                .min_w(0.0)
                .padding(4.0)
                .py(4.0)
                .label(label.to_string())
                .color(t.text)
                .caret(t.accent, t.accent.alpha(0.3))
                .on_edit(move |s: &mut App| match draft_key {
                    "buffer-forward" => &mut s.settings.forward_draft,
                    _ => &mut s.settings.backward_draft,
                })
                .on_input_change(move |s: &mut App, _tx: &mut Tx| on_value(s)),
        )
        .child(text("/").font(TextStyle::new(12.0, 400.0)).color(t.faint))
        .child(unit_button(t, &format!("{draft_key}-unit"), unit, on_unit))
}

// ---------------------------------------------------------------------------
// General
// ---------------------------------------------------------------------------

fn general(s: &App) -> El {
    let t = s.theme;
    col()
        .w_full()
        .gap(16.0)
        .child(
            card(t).child(card_title(t, "Home")).child(
                setting_row(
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
                )
                .pt(6.0),
            ),
        )
        .child(
            card(t)
                .child(card_title(t, "Language"))
                .child(card_hint(
                    t,
                    "The preferred track when a title offers more than one.",
                ))
                .child(
                    row()
                        .w_full()
                        .gaps(16.0, 16.0)
                        .pt(6.0)
                        .grid_columns(&[GridTrack::new(190.0, 1.0), GridTrack::new(190.0, 1.0)])
                        .child(labelled_select(
                            s,
                            0,
                            "Audio language",
                            &s.settings.audio_language,
                            &LANGUAGES,
                            |s, code| {
                                s.settings.audio_language = code.to_string();
                                save(s, serde_json::json!({ "audioLanguage": code }));
                            },
                        ))
                        .child(labelled_select(
                            s,
                            1,
                            "Subtitle language",
                            &s.settings.subtitle_language,
                            &LANGUAGES,
                            |s, code| {
                                s.settings.subtitle_language = code.to_string();
                                save(s, serde_json::json!({ "subtitleLanguage": code }));
                            },
                        )),
                ),
        )
}

// ---------------------------------------------------------------------------
// Appearance
// ---------------------------------------------------------------------------

fn accent_swatch(t: Theme, accent: Accent, active: bool) -> El {
    let swatch = Theme::new(accent);
    let dot = el()
        .size(36.0, 36.0)
        .radius(18.0)
        .center()
        .fill(swatch.accent)
        .children(active.then(|| icon(IconName::Check, 14.0).color(swatch.accent_ink)));
    if active {
        el().size(44.0, 44.0)
            .radius(22.0)
            .center()
            .border(2.0, swatch.accent)
            .child(
                el().size(40.0, 40.0)
                    .radius(20.0)
                    .center()
                    .border(2.0, t.surface)
                    .child(dot),
            )
    } else {
        el().size(44.0, 44.0).center().child(dot)
    }
}

fn accent_option(t: Theme, accent: Accent, active: bool, label: &str) -> El {
    el().key(format!("accent-{}", accent.name()))
        .items_center()
        .gap(8.0)
        .padding(4.0)
        .px(6.0)
        .radius(RADIUS)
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
        .child(accent_swatch(t, accent, active))
        .child(
            text(label)
                .font(TextStyle::new(11.5, if active { 650.0 } else { 550.0 }))
                .color(if active { t.text } else { t.muted }),
        )
}

fn accent_picker(t: Theme, current: Accent) -> El {
    row()
        .flex_wrap()
        .gap(18.0)
        .pt(16.0)
        .children(ACCENTS.map(|(accent, label)| accent_option(t, accent, accent == current, label)))
}

fn appearance(s: &App) -> El {
    let t = s.theme;
    card(t)
        .child(card_title(t, "Appearance"))
        .child(
            col()
                .w_full()
                .pt(18.0)
                .pb(20.0)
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
        .child(
            toggle_row(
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
            )
            .pb(4.0),
        )
}

// ---------------------------------------------------------------------------
// Playback
// ---------------------------------------------------------------------------

fn playback(s: &App) -> El {
    let t = s.theme;
    col()
        .w_full()
        .gap(16.0)
        .child(
            card(t)
                .child(card_title(t, "Behaviour"))
                .child(
                    toggle_row(
                        t,
                        "hardware-decoding",
                        "Hardware decoding",
                        "Let mpv pick the fastest safe decoder.",
                        s.settings.hardware_decoding,
                        |s| {
                            let on = !s.settings.hardware_decoding;
                            s.settings.hardware_decoding = on;
                            save(s, serde_json::json!({ "hardwareDecoding": on }));
                        },
                    )
                    .pt(6.0),
                )
                .child(toggle_row(
                    t,
                    "resume-playback",
                    "Resume playback",
                    "Continue from where you stopped, per episode.",
                    s.settings.auto_resume,
                    |s| {
                        let on = !s.settings.auto_resume;
                        s.settings.auto_resume = on;
                        save(s, serde_json::json!({ "autoResume": on }));
                    },
                ))
                .child(toggle_row(
                    t,
                    "track-progress",
                    "Track progress",
                    "Keep a Continue Watching row and mark finished titles.",
                    s.settings.track_progress,
                    |s| {
                        let on = !s.settings.track_progress;
                        s.settings.track_progress = on;
                        save(s, serde_json::json!({ "trackProgress": on }));
                    },
                ))
                .child(segmented_row(
                    t,
                    "quality",
                    "Preferred quality",
                    "Try this quality first. Auto takes the best-ranked source.",
                    s.settings.preferred_quality,
                    &QUALITY
                        .iter()
                        .enumerate()
                        .map(|(index, (_, label))| (index, *label))
                        .collect::<Vec<_>>(),
                    |s, value| {
                        s.settings.preferred_quality = value;
                        save(s, serde_json::json!({ "preferredQuality": QUALITY[value].0 }));
                    },
                ))
                .child(segmented_row(
                    t,
                    "source-order",
                    "Source order",
                    "Biggest first puts the largest file from every addon at the top of the source list.",
                    s.settings.source_sort,
                    &SOURCE_SORT
                        .iter()
                        .enumerate()
                        .map(|(index, (_, label))| (index, *label))
                        .collect::<Vec<_>>(),
                    |s, value| {
                        s.settings.source_sort = value;
                        save(s, serde_json::json!({ "sourceSort": SOURCE_SORT[value].0 }));
                    },
                ))
                .child(
                    setting_row(
                        t,
                        "Skip step",
                        "Seconds moved by the skip buttons and arrow keys.",
                        stepper(t, "skip-step", s.settings.seek_step, 5, 60, 5, "s", |s, value| {
                            s.settings.seek_step = value;
                            save(s, serde_json::json!({ "seekStep": value }));
                        }),
                    )
                    .pb(4.0),
                ),
        )
        .child(
            card(t)
                .child(card_title(t, "Memory buffer"))
                .child(card_hint(
                    t,
                    "How much of the stream stays in RAM ahead of and behind the playhead. Nothing is written to disk.",
                ))
                .child(
                    setting_row(
                        t,
                        "Forward buffer",
                        "Read ahead so a slow source does not stall playback.",
                        buffer_field(
                            s,
                            "Forward buffer",
                            "buffer-forward",
                            &s.settings.forward_draft,
                            s.settings.buffer_forward_unit,
                            |s| {
                                if let Ok(value) =
                                    s.settings.forward_draft.text.trim().parse::<i32>()
                                {
                                    let value = value.clamp(1, 65536);
                                    if value != s.settings.buffer_forward {
                                        s.settings.buffer_forward = value;
                                        save(
                                            s,
                                            serde_json::json!({ "bufferForwardValue": value }),
                                        );
                                    }
                                }
                            },
                            |s, unit| {
                                s.settings.buffer_forward_unit = unit;
                                save(
                                    s,
                                    serde_json::json!({ "bufferForwardUnit": BUFFER_UNITS[unit].0 }),
                                );
                            },
                        ),
                    )
                    .pt(6.0),
                )
                .child(setting_row(
                    t,
                    "Backward buffer",
                    "Keep recent data in memory so stepping back is instant.",
                    buffer_field(
                        s,
                        "Backward buffer",
                        "buffer-backward",
                        &s.settings.backward_draft,
                        s.settings.buffer_backward_unit,
                        |s| {
                            if let Ok(value) = s.settings.backward_draft.text.trim().parse::<i32>() {
                                let value = value.clamp(1, 65536);
                                if value != s.settings.buffer_backward {
                                    s.settings.buffer_backward = value;
                                    save(s, serde_json::json!({ "bufferBackwardValue": value }));
                                }
                            }
                        },
                        |s, unit| {
                            s.settings.buffer_backward_unit = unit;
                            save(s, serde_json::json!({ "bufferBackwardUnit": BUFFER_UNITS[unit].0 }));
                        },
                    ),
                ))
                .child(note(
                    t,
                    "mpv only caps the back buffer in bytes, so a time value there is read as 1 MB per second.",
                ))
                .pb(4.0),
        )
        .child(
            card(t)
                .child(card_title(t, "Try the player"))
                .child(card_hint(
                    t,
                    "Play a local video to confirm mpv, hardware decoding and progress tracking work.",
                ))
                .child(action_button(
                    t,
                    "Open a video file",
                    Some(IconName::Film),
                    false,
                    |_s: &mut App, tx: &mut Tx| {
                        let options = FileDialogOptions {
                            title: "Open a video".into(),
                            filters: vec![(
                                "Video".into(),
                                ["mp4", "mkv", "webm", "mov", "avi", "m4v", "wmv"]
                                    .iter()
                                    .map(|ext| ext.to_string())
                                    .collect(),
                            )],
                            ..Default::default()
                        };
                        tx.open_files(options, |s: &mut App, result, _| match result {
                            Ok(Some(files)) => {
                                if let Some(path) = files.into_iter().next() {
                                    s.player.open_path(path);
                                    s.navigate(Route::Player);
                                }
                            }
                            Ok(None) => {}
                            Err(error) => s.toast(
                                ToastTone::Error,
                                format!("Dialog error: {error}"),
                            ),
                        });
                    },
                ))
                .pb(4.0),
        )
}

// ---------------------------------------------------------------------------
// Privacy
// ---------------------------------------------------------------------------

fn privacy(s: &App) -> El {
    let t = s.theme;
    col()
        .w_full()
        .gap(16.0)
        .child(
            card(t).child(
                setting_row(
                    t,
                    "Telemetry and crash report",
                    "",
                    toggle(
                        t,
                        "telemetry",
                        "Telemetry and crash report",
                        s.settings.telemetry,
                        |s| {
                            let on = !s.settings.telemetry;
                            s.settings.telemetry = on;
                            save(s, serde_json::json!({ "analytics": on, "telemetry": on }));
                        },
                    ),
                )
                .pt(2.0)
                .pb(4.0),
            ),
        )
        .child(
            card(t)
                .child(card_title(t, "Local log"))
                .child(
                    setting_row(
                        t,
                        "Recent entries",
                        "",
                        action_button(
                            t,
                            if s.settings.log_lines.is_some() {
                                "Refresh"
                            } else {
                                "Show"
                            },
                            None,
                            true,
                            |s: &mut App, _tx: &mut Tx| {
                                let lines = s
                                    .core
                                    .as_ref()
                                    .map(|core| core.playback_log(Some(60)))
                                    .unwrap_or_default();
                                s.settings.log_lines = Some(lines);
                            },
                        ),
                    )
                    .pt(6.0),
                )
                .children(s.settings.log_lines.as_ref().map(|lines| {
                    el().w_full()
                        .max_h(320.0)
                        .mt(12.0)
                        .scroll(ScrollSpec::default())
                        .padding(12.0)
                        .px(14.0)
                        .radius(RADIUS)
                        .border(1.0, t.line)
                        .fill(t.bg_2)
                        .child(
                            text(if lines.is_empty() {
                                "Nothing logged yet.".to_string()
                            } else {
                                lines.join("\n")
                            })
                            .font(TextStyle::new(11.5, 400.0))
                            .color(t.muted)
                            .wrap_anywhere(),
                        )
                }))
                .pb(4.0),
        )
}

// ---------------------------------------------------------------------------
// About
// ---------------------------------------------------------------------------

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
    col()
        .w_full()
        .gap(16.0)
        .child(
            card(t)
                .child(card_title(t, "Duvy"))
                .child(value_row(t, "Version", env!("CARGO_PKG_VERSION")).pt(6.0))
                .child(value_row(t, "Build", "Native - Rust + Rune"))
                .child(value_row(t, "License", "MIT").pb(4.0)),
        )
        .child(
            card(t)
                .child(card_title(t, "Links"))
                .child(
                    setting_row(
                        t,
                        "Source code",
                        "Browse the repository on GitHub.",
                        link_button(t, "Open", "https://github.com/SlasshyOverhere/Duvy"),
                    )
                    .pt(6.0),
                )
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
                    link_button(
                        t,
                        "Open",
                        "https://github.com/SlasshyOverhere/Duvy/blob/main/LICENSE",
                    ),
                ))
                .child(note(
                    t,
                    "Duvy is an independent project and is not affiliated with any provider, addon author or account service.",
                ))
                .pb(4.0),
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
        let (x, y) = rt.find("reduce-motion").expect("reduce motion switch");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert!(rt.state.settings.reduce_motion);

        let mut rt = rune::Runtime::new(
            App::placeholder(),
            view_general,
            (1440.0, 900.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        let (x, y) = rt.find("home-rows-Increase").expect("home rows increase");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert_eq!(rt.state.settings.home_rows, 9);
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
