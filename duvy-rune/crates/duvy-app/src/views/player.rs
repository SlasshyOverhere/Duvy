//! Full-window native playback with the Duvy HUD.
//!
//! The video is a native surface painted behind this tree; everything here is
//! the chrome, the centre states and the panels over it.

use std::path::PathBuf;
use std::time::Duration;

use duvy_core::DuvyCore;
use duvy_core::models::PlaybackSession;
use rune::tok::motion;
use rune::{
    Color, Cx, Drag, El, FileDialogOptions, Key, KeyEvent, MediaSource, Phase, Player,
    PlayerState as ClipState, ScrollSpec, SurfaceFit, TextStyle, Tx, Waker, col, el, row, text,
};

use crate::components::art;
use crate::components::icons::{IconName, icon, logo_mark};
use crate::components::ui::icon_button;
use crate::route::Route;
use crate::state::App;
use crate::theme::{PILL, RADIUS, RADIUS_SM, Theme};

/// Seconds of pointer inactivity before the chrome leaves a playing frame.
const AUTO_HIDE: f64 = 3.0;
const SPEEDS: [f32; 6] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];
const SUB_COLORS: [(&str, &str); 8] = [
    ("#ffffff", "White"),
    ("#f1e2c6", "Warm white"),
    ("#ffd84d", "Yellow"),
    ("#8fd8ff", "Sky blue"),
    ("#7dffc4", "Mint"),
    ("#ff8d8d", "Red"),
    ("#c9a7ff", "Lavender"),
    ("#ffb066", "Orange"),
];
const OUTLINE_COLORS: [(&str, &str); 4] = [
    ("#000000", "Black"),
    ("#ffffff", "White"),
    ("#8fd8ff", "Sky blue"),
    ("#ff8d8d", "Red"),
];

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Panel {
    #[default]
    None,
    Subtitles,
    Audio,
    Speed,
    Aspect,
    Info,
    Keys,
    Sources,
    Episodes,
    Chapters,
    More,
}

impl Panel {
    fn title(self) -> &'static str {
        match self {
            Panel::None => "",
            Panel::Subtitles => "Subtitles",
            Panel::Audio => "Audio tracks",
            Panel::Speed => "Playback speed",
            Panel::Aspect => "Picture",
            Panel::Info => "Stream info",
            Panel::Keys => "Keyboard shortcuts",
            Panel::Sources => "Sources",
            Panel::Episodes => "Episodes",
            Panel::Chapters => "Chapters",
            Panel::More => "Playback options",
        }
    }
}

pub struct PlayerState {
    pub clip: Option<Player>,
    pub title: String,
    pub line: String,
    pub hud: bool,
    pub panel: Panel,
    pub locked: bool,
    pub scrub_target: Option<f64>,
    pub scrub_width: f32,
    pub volume_width: f32,
    pub last_time: f64,
    pub last_playing: bool,
    pub volume: f32,
    pub muted: bool,
    pub speed: f32,
    pub fit: usize,
    pub fullscreen: bool,
    pub waker: Option<Waker>,
    pub error: Option<String>,
    /// The duvy-core session behind a real stream, if one is open.
    pub generation: Option<u64>,
    /// Set by close(); poll() hands it to the core.
    pub pending_close: bool,
    /// The session's art and episode identity, for the centre cards.
    pub poster: Option<String>,
    pub background: Option<String>,
    pub meta_id: String,
    pub media_type: String,
    pub season: Option<i64>,
    pub episode: Option<i64>,
    pub episode_title: Option<String>,
    /// Frame clock in seconds, refreshed every poll.
    pub clock: f64,
    /// Last pointer or keyboard activity, on the frame clock.
    pub last_act: f64,
    pub over_chrome: bool,
    pub flash_label: String,
    pub flash_value: String,
    pub flash_until: f64,
    pub vol_until: f64,
    pub buffering_since: Option<f64>,
    pub stuck: bool,
    pub next_off: bool,
    pub sub_delay: f32,
    pub sub_size: f32,
    pub sub_color: usize,
    pub sub_outline_color: usize,
    pub sub_bg: f32,
    pub sub_outline: bool,
    pub sub_pos: f32,
    pub cue_log: Vec<(f64, Option<String>)>,
    pub last_cue: Option<String>,
}

impl Default for PlayerState {
    fn default() -> Self {
        PlayerState {
            clip: None,
            title: String::new(),
            line: String::new(),
            hud: true,
            panel: Panel::None,
            locked: false,
            scrub_target: None,
            scrub_width: 0.0,
            volume_width: 0.0,
            last_time: 0.0,
            last_playing: false,
            volume: 1.0,
            muted: false,
            speed: 1.0,
            fit: 0,
            fullscreen: false,
            waker: None,
            error: None,
            generation: None,
            pending_close: false,
            poster: None,
            background: None,
            meta_id: String::new(),
            media_type: String::new(),
            season: None,
            episode: None,
            episode_title: None,
            clock: 0.0,
            last_act: 0.0,
            over_chrome: false,
            flash_label: String::new(),
            flash_value: String::new(),
            flash_until: 0.0,
            vol_until: 0.0,
            buffering_since: None,
            stuck: false,
            next_off: false,
            sub_delay: 0.0,
            sub_size: 34.0,
            sub_color: 0,
            sub_outline_color: 0,
            sub_bg: 55.0,
            sub_outline: true,
            sub_pos: 96.0,
            cue_log: Vec::new(),
            last_cue: None,
        }
    }
}

impl PlayerState {
    pub fn open_path(&mut self, path: PathBuf) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Video".into());
        // A local file takes over from a stream: let poll() end that session.
        if self.generation.take().is_some() {
            self.pending_close = true;
        }
        self.clear_session();
        let clip = Player::file(path);
        self.apply(clip, name, "Local file".into());
    }

    pub fn open_url(&mut self, url: String, title: String, line: String) {
        let clip = Player::url(url);
        self.apply(clip, title, line);
    }

    /// Opens a real stream and starts its duvy-core playback session.
    pub fn open_stream(
        &mut self,
        core: &DuvyCore,
        url: String,
        title: String,
        line: String,
        session: PlaybackSession,
    ) {
        self.meta_id = session.meta_id.clone();
        self.media_type = session.media_type.clone();
        self.poster = session.poster.clone();
        self.background = session.background.clone();
        self.season = session.season;
        self.episode = session.episode;
        self.episode_title = session.episode_title.clone();
        self.open_url(url, title, line);
        self.generation = Some(core.player_open(session, self.title.clone()));
    }

    fn clear_session(&mut self) {
        self.poster = None;
        self.background = None;
        self.meta_id.clear();
        self.media_type.clear();
        self.season = None;
        self.episode = None;
        self.episode_title = None;
    }

    fn apply(&mut self, clip: Player, title: String, line: String) {
        if let Some(waker) = &self.waker {
            clip.set_waker(waker.clone());
        }
        clip.set_volume(self.volume);
        clip.set_muted(self.muted);
        clip.set_rate(self.speed);
        clip.play();
        self.title = title;
        self.line = line;
        self.error = None;
        self.hud = true;
        self.panel = Panel::None;
        self.locked = false;
        self.next_off = false;
        self.last_time = 0.0;
        self.last_act = self.clock;
        self.buffering_since = None;
        self.stuck = false;
        self.cue_log.clear();
        self.last_cue = None;
        self.clip = Some(clip);
    }

    pub fn close(&mut self) {
        if let Some(clip) = &self.clip {
            clip.pause();
        }
        if self.generation.take().is_some() {
            // poll() holds the core handle, so the session closes there.
            self.pending_close = true;
        }
        self.clip = None;
        self.hud = true;
        self.panel = Panel::None;
        self.locked = false;
        self.scrub_target = None;
        self.buffering_since = None;
        self.stuck = false;
        self.clear_session();
    }

    pub fn toggle(&self) {
        if let Some(clip) = &self.clip {
            if clip.is_playing() {
                clip.pause()
            } else {
                clip.play()
            }
        }
    }

    pub fn seek_by(&self, delta: f64) {
        if let Some(clip) = &self.clip {
            let duration = clip.duration().unwrap_or(0.0);
            clip.seek((clip.time() + delta).clamp(0.0, duration.max(0.0)));
        }
    }

    pub fn fit_mode(&self) -> SurfaceFit {
        if self.fit == 1 {
            SurfaceFit::Fill
        } else {
            SurfaceFit::Fit
        }
    }

    pub fn set_fit(&mut self, fit: usize) {
        self.fit = fit.min(1);
        self.show_flash(
            "Picture",
            if self.fit == 1 { "Fill" } else { "Fit" }.to_string(),
        );
    }

    pub fn cycle_fit(&mut self) {
        self.set_fit((self.fit + 1) % 2);
    }

    pub fn set_speed(&mut self, rate: f32) {
        self.speed = rate;
        if let Some(clip) = &self.clip {
            clip.set_rate(rate);
        }
        self.show_flash("Speed", format!("{}×", speed_label(rate)));
    }

    pub fn set_volume(&mut self, value: f32) {
        self.volume = value.clamp(0.0, 1.0);
        self.muted = false;
        if let Some(clip) = &self.clip {
            clip.set_volume(self.volume);
            clip.set_muted(false);
        }
        self.vol_until = self.clock + 1.5;
    }

    pub fn toggle_mute(&mut self) {
        if self.muted || self.volume <= 0.0 {
            self.muted = false;
            if self.volume <= 0.0 {
                self.volume = 0.25;
            }
            if let Some(clip) = &self.clip {
                clip.set_muted(false);
                clip.set_volume(self.volume);
            }
        } else {
            self.muted = true;
            if let Some(clip) = &self.clip {
                clip.set_muted(true);
            }
        }
        self.vol_until = self.clock + 1.5;
    }

    pub fn show_flash(&mut self, label: &str, value: String) {
        self.flash_label = label.to_string();
        self.flash_value = value;
        self.flash_until = self.clock + 1.5;
    }

    fn flash(&self) -> Option<(&str, &str)> {
        (self.clock < self.flash_until).then_some((&self.flash_label, &self.flash_value))
    }

    pub fn note_activity(&mut self, clock: f64) {
        self.last_act = clock;
        if !self.locked {
            self.hud = true;
        }
    }

    pub fn set_locked(&mut self, locked: bool) {
        self.locked = locked;
        if locked {
            self.panel = Panel::None;
        }
        self.hud = true;
    }

    pub fn open_panel(&mut self, panel: Panel) {
        self.panel = if self.panel == panel {
            Panel::None
        } else {
            panel
        };
        self.hud = true;
        self.over_chrome = false;
    }

    pub fn close_panel(&mut self) {
        self.panel = Panel::None;
        self.hud = true;
        self.over_chrome = false;
    }

    fn shown_cue(&self, clip: &Player) -> Option<String> {
        if self.sub_delay.abs() < 0.05 {
            return clip.active_text_cue();
        }
        let target = clip.time() - f64::from(self.sub_delay);
        self.cue_log
            .iter()
            .rev()
            .find(|(at, _)| *at <= target)
            .and_then(|(_, cue)| cue.clone())
    }
}

fn speed_label(rate: f32) -> String {
    if (rate - rate.round()).abs() < 0.01 {
        format!("{}", rate.round())
    } else {
        format!("{rate}")
    }
}

fn hex_color(value: &str) -> Color {
    let h = value.trim_start_matches('#');
    let channel = |i: usize| -> f32 {
        let v =
            u8::from_str_radix(h.get(i..i + 2).unwrap_or("ff"), 16).unwrap_or(255) as f32 / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    Color {
        r: channel(0),
        g: channel(2),
        b: channel(4),
        a: 1.0,
    }
}

fn fmt_time(seconds: f64) -> String {
    let seconds = seconds.max(0.0);
    let h = (seconds / 3600.0) as u64;
    let m = ((seconds % 3600.0) / 60.0) as u64;
    let s = (seconds % 60.0) as u64;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

fn open_dialog(tx: &mut Tx) {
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
            }
        }
        Ok(None) => {}
        Err(e) => s.player.error = Some(format!("Dialog error: {e}")),
    });
}

// ---------------------------------------------------------------------------
// Chrome primitives
// ---------------------------------------------------------------------------

fn round_button(
    t: Theme,
    name: IconName,
    label: &str,
    size: f32,
    on_press: impl Fn(&mut App, &mut Tx) + 'static,
) -> El {
    el().key(label.to_string())
        .size(size, size)
        .radius(size / 2.0)
        .center()
        .hover_fill(t.text.alpha(0.14))
        .motion(motion::SNAPPY)
        .role("button")
        .label(label)
        .on_press_tx(move |s: &mut App, tx: &mut Tx| on_press(s, tx))
        .child(icon(name, (size * 0.45).round()))
}

fn rail_row(
    t: Theme,
    title: impl Into<String>,
    meta: Option<String>,
    active: bool,
    press: impl Fn(&mut App) + 'static,
) -> El {
    let title = title.into();
    let mut body = col().grow(1.0).min_h(0.0).gap(2.0).child(
        text(title)
            .font(TextStyle::new(13.0, 500.0))
            .color(if active { t.text } else { t.text.alpha(0.9) })
            .max_lines(1)
            .truncate(),
    );
    if let Some(meta) = meta {
        body = body.child(
            text(meta)
                .font(TextStyle::new(11.5, 400.0))
                .color(t.muted)
                .max_lines(1)
                .truncate(),
        );
    }
    row()
        .w_full()
        .items_center()
        .gap(10.0)
        .padding(9.0)
        .px(10.0)
        .radius(RADIUS_SM)
        .fill(if active {
            t.text.alpha(0.10)
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(t.text.alpha(0.07))
        .on_press(move |s: &mut App| press(s))
        .child(body)
        .child(if active {
            icon(IconName::Check, 16.0).color(t.accent)
        } else {
            el().w(0.0)
        })
}

fn step_button(
    t: Theme,
    key: String,
    name: IconName,
    label: &'static str,
    press: impl Fn(&mut App) + 'static,
) -> El {
    el().key(key)
        .size(30.0, 30.0)
        .radius(6.0)
        .center()
        .hover_fill(t.text.alpha(0.12))
        .role("button")
        .label(label)
        .on_press(move |s: &mut App| press(s))
        .child(icon(name, 15.0))
}

fn stepper(
    t: Theme,
    key: &str,
    value: String,
    down: impl Fn(&mut App) + 'static,
    up: impl Fn(&mut App) + 'static,
) -> El {
    row()
        .items_center()
        .gap(2.0)
        .radius(RADIUS_SM)
        .fill(t.text.alpha(0.05))
        .child(step_button(
            t,
            format!("{key}-down"),
            IconName::Minus,
            "Decrease",
            down,
        ))
        .child(
            el().grow(1.0).center().child(
                text(value)
                    .font(TextStyle::new(12.0, 600.0))
                    .color(t.text.alpha(0.9)),
            ),
        )
        .child(step_button(
            t,
            format!("{key}-up"),
            IconName::Plus,
            "Increase",
            up,
        ))
}

fn toggle_chip(
    t: Theme,
    key: &str,
    label: &str,
    on: bool,
    press: impl Fn(&mut App) + 'static,
) -> El {
    el().key(key.to_string())
        .padding(8.0)
        .px(12.0)
        .radius(RADIUS_SM)
        .fill(if on {
            t.accent.alpha(0.20)
        } else {
            t.text.alpha(0.06)
        })
        .hover_fill(t.text.alpha(0.12))
        .role("button")
        .label(label.to_string())
        .on_press(move |s: &mut App| press(s))
        .child(
            text(label.to_string())
                .font(TextStyle::new(12.0, 600.0))
                .color(if on { t.text } else { t.muted }),
        )
}

fn swatch(
    t: Theme,
    key: String,
    hex: &str,
    active: bool,
    press: impl Fn(&mut App) + 'static,
) -> El {
    el().key(key)
        .size(28.0, 28.0)
        .radius(14.0)
        .fill(hex_color(hex))
        .border(
            if active { 2.0 } else { 1.0 },
            if active { t.text } else { t.text.alpha(0.25) },
        )
        .on_press(move |s: &mut App| press(s))
}

fn section_label(t: Theme, label: &str) -> El {
    text(label.to_string())
        .font(TextStyle::new(11.5, 600.0))
        .color(t.faint)
}

// ---------------------------------------------------------------------------
// Seek and volume
// ---------------------------------------------------------------------------

fn scrub_bar(s: &App, t: Theme, clip: &Player) -> El {
    let duration = clip.duration().filter(|d| *d > 0.0).unwrap_or(0.0);
    let shown = s
        .player
        .scrub_target
        .unwrap_or_else(|| clip.time())
        .clamp(0.0, duration.max(0.0));
    let progress = if duration > 0.0 {
        (shown / duration).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let knob_x = progress * (s.player.scrub_width - 12.0).max(0.0);
    el().key("scrub")
        .w_full()
        .h(22.0)
        .role("slider")
        .label("Playback position")
        .range_value(shown, 0.0, duration.max(1e-6))
        .a11y_value(format!("{} / {}", fmt_time(shown), fmt_time(duration)))
        .on_set_value(|s: &mut App, value, _| {
            if let Some(clip) = &s.player.clip {
                clip.seek(value);
            }
        })
        .on_step(|s: &mut App, steps: i32, _| {
            if let Some(clip) = &s.player.clip {
                clip.seek(clip.time() + steps as f64 * 5.0);
            }
        })
        .on_layout_tx(|s: &mut App, rect: [f32; 4], _| s.player.scrub_width = rect[2])
        .on_drag(move |s: &mut App, d: &mut Drag, tx: &mut Tx| {
            let Some(clip) = &s.player.clip else { return };
            let duration = clip.duration().filter(|d| *d > 0.0).unwrap_or(0.0);
            let width = s.player.scrub_width.max(1.0);
            let target = (f64::from(d.x / width).clamp(0.0, 1.0)) * duration;
            match d.phase {
                Phase::Down | Phase::Move => {
                    s.player.scrub_target = Some(target);
                    clip.seek_fast(target);
                    tx.instant();
                }
                Phase::Up => {
                    s.player.scrub_target = None;
                    s.player.last_act = tx.clock();
                    clip.seek(if d.cancelled() { clip.time() } else { target });
                }
            }
        })
        .child(
            el().absolute(0.0, 9.0)
                .w_full()
                .h(4.0)
                .radius(2.0)
                .fill(t.text.alpha(0.22)),
        )
        .child(
            el().absolute(0.0, 9.0)
                .h(4.0)
                .radius(2.0)
                .fill(t.accent)
                .w_frac(progress),
        )
        .child(
            el().absolute(knob_x, 5.0)
                .size(12.0, 12.0)
                .radius(6.0)
                .fill(t.accent),
        )
}

fn volume_control(s: &App, t: Theme) -> El {
    let muted = s.player.muted;
    let volume = s.player.volume;
    let fill = if muted { 0.0 } else { volume };
    row()
        .gap(6.0)
        .items_center()
        .child(round_button(
            t,
            if muted || volume == 0.0 {
                IconName::Mute
            } else {
                IconName::Volume
            },
            "Mute",
            36.0,
            |s, _| s.player.toggle_mute(),
        ))
        .child(
            el().key("volume")
                .w(110.0)
                .h(18.0)
                .role("slider")
                .label("Volume")
                .range_value(volume as f64, 0.0, 1.0)
                .on_set_value(|s: &mut App, value, _| s.player.set_volume(value as f32))
                .on_layout_tx(|s: &mut App, rect: [f32; 4], _| s.player.volume_width = rect[2])
                .on_drag(|s: &mut App, d: &mut Drag, tx: &mut Tx| {
                    let width = s.player.volume_width.max(1.0);
                    s.player.set_volume((d.x / width).clamp(0.0, 1.0));
                    tx.instant();
                })
                .child(
                    el().absolute(0.0, 7.0)
                        .w_full()
                        .h(4.0)
                        .radius(2.0)
                        .fill(t.text.alpha(0.22)),
                )
                .child(
                    el().absolute(0.0, 7.0)
                        .h(4.0)
                        .radius(2.0)
                        .fill(t.text)
                        .w_frac(fill.clamp(0.0, 1.0)),
                )
                .child(
                    el().absolute(fill.clamp(0.0, 1.0) * 100.0, 4.0)
                        .size(10.0, 10.0)
                        .radius(5.0)
                        .fill(t.text),
                ),
        )
}

// ---------------------------------------------------------------------------
// Centre and corner states
// ---------------------------------------------------------------------------

fn breathing(clock: f64, since: Option<f64>) -> f32 {
    let at = since.unwrap_or(0.0);
    let phase = ((clock - at) * 3.4) as f32;
    0.55 + 0.45 * (phase.sin() * 0.5 + 0.5)
}

fn wait_screen(s: &App, t: Theme) -> El {
    let pulse = breathing(s.player.clock, None);
    let art_url = s
        .player
        .background
        .as_deref()
        .or(s.player.poster.as_deref());
    col()
        .key("player-wait")
        .w_full()
        .h_full()
        .center()
        .gap(14.0)
        .fill(Color::BLACK)
        .child(if art_url.is_some() {
            el().absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .opacity(0.55)
                .child(art::backdrop(t, art_url))
        } else {
            el().w(0.0)
        })
        .child(logo_mark(64.0).opacity(pulse))
        .child(
            text(s.player.title.clone())
                .font(TextStyle::new(30.0, 700.0))
                .color(t.text)
                .max_lines(2),
        )
        .child(
            text(s.player.line.clone())
                .font(TextStyle::new(14.0, 500.0))
                .color(t.text.alpha(0.72)),
        )
        .child(
            text("Finding a source.")
                .font(TextStyle::new(14.0, 400.0))
                .color(t.text.alpha(0.6)),
        )
        .child(
            el().padding(10.0)
                .px(18.0)
                .radius(PILL)
                .fill(t.text.alpha(0.10))
                .hover_fill(t.text.alpha(0.16))
                .on_press(|s: &mut App| {
                    s.player.close();
                    s.go_back();
                })
                .child(text("Back").font(TextStyle::new(13.0, 600.0)).color(t.text)),
        )
}

fn buffering_layer(s: &App, t: Theme) -> El {
    let pulse = breathing(s.player.clock, s.player.buffering_since);
    col()
        .key("player-buffering")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .center()
        .gap(14.0)
        .child(logo_mark(64.0).opacity(pulse))
        .child(
            text("Buffering")
                .font(TextStyle::new(13.0, 600.0))
                .color(t.text.alpha(0.86)),
        )
        .child(if s.player.stuck {
            el().padding(10.0)
                .px(16.0)
                .radius(RADIUS_SM)
                .fill(t.text.alpha(0.92))
                .hover_fill(t.text)
                .on_press(|s: &mut App| {
                    s.player.close();
                    s.go_back();
                })
                .child(
                    text("Change source")
                        .font(TextStyle::new(13.0, 600.0))
                        .color(t.bg),
                )
        } else {
            el().w(0.0)
        })
}

fn failed_layer(_s: &App, t: Theme, message: &str) -> El {
    col()
        .key("player-failed")
        .absolute(40.0, 0.0)
        .w(430.0)
        .max_w(430.0)
        .h_full()
        .justify_end()
        .pb(150.0)
        .gap(10.0)
        .child(
            text("This source didn't play.")
                .font(TextStyle::new(28.0, 600.0))
                .color(t.text)
                .max_lines(2),
        )
        .child(
            text(message.to_string())
                .font(TextStyle::new(13.0, 400.0))
                .color(t.text.alpha(0.66))
                .max_lines(6),
        )
        .child(
            row()
                .gap(16.0)
                .items_center()
                .child(
                    el().padding(10.0)
                        .px(16.0)
                        .radius(RADIUS_SM)
                        .fill(t.text)
                        .hover_fill(t.text.alpha(0.85))
                        .on_press(|s: &mut App| {
                            s.player.close();
                            s.go_back();
                        })
                        .child(
                            text("Choose another source")
                                .font(TextStyle::new(13.0, 600.0))
                                .color(t.bg),
                        ),
                )
                .child(
                    el().padding(8.0)
                        .px(6.0)
                        .hover_fill(t.text.alpha(0.08))
                        .radius(6.0)
                        .on_press(|s: &mut App| {
                            if let Some(clip) = &s.player.clip {
                                clip.play();
                            }
                        })
                        .child(
                            text("Retry")
                                .font(TextStyle::new(13.0, 600.0))
                                .color(t.text.alpha(0.8)),
                        ),
                ),
        )
}

fn now_card(s: &App, t: Theme) -> El {
    let episode = episode_line(s);
    let duration = s
        .player
        .clip
        .as_ref()
        .and_then(|clip| clip.duration())
        .unwrap_or(0.0);
    let left = duration
        - s.player
            .clip
            .as_ref()
            .map(|clip| clip.time())
            .unwrap_or(0.0);
    let meta = [
        (duration > 0.0).then(|| fmt_time(duration)),
        (left > 0.0).then(|| format!("{} left", fmt_time(left))),
        ((s.player.speed - 1.0).abs() > 0.01).then(|| format!("{}×", speed_label(s.player.speed))),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    let overview = if s.details.meta_id == s.player.meta_id {
        s.details.synopsis.clone()
    } else {
        String::new()
    };
    col()
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .justify_end()
        .items_start()
        .padding(32.0)
        .pb(150.0)
        .child(
            row()
                .key("now-card")
                .gap(18.0)
                .items_end()
                .max_w(700.0)
                .on_press(|s: &mut App| s.player.toggle())
                .child(art::img(t, s.player.poster.as_deref(), 96.0, 144.0, 9.0))
                .child(
                    col()
                        .grow(1.0)
                        .gap(5.0)
                        .pb(4.0)
                        .child(if let Some(episode) = episode {
                            text(episode)
                                .font(TextStyle::new(13.0, 500.0))
                                .color(t.text.alpha(0.66))
                        } else {
                            el().w(0.0)
                        })
                        .child(
                            text(s.player.title.clone())
                                .font(TextStyle::new(26.0, 650.0))
                                .color(t.text)
                                .max_lines(2),
                        )
                        .child(
                            text(meta)
                                .font(TextStyle::new(12.0, 400.0))
                                .color(t.text.alpha(0.72))
                                .max_lines(1)
                                .truncate(),
                        )
                        .child(if overview.is_empty() {
                            el().w(0.0)
                        } else {
                            text(overview)
                                .font(TextStyle::new(13.0, 400.0))
                                .color(t.text.alpha(0.7))
                                .max_lines(3)
                        }),
                ),
        )
}

fn up_next_card(s: &App, t: Theme, episode: &crate::views::details::Episode) -> El {
    let code = format!("S{} E{}", episode.season, episode.number);
    let title = episode.title.clone();
    let art_url = episode
        .still
        .as_deref()
        .or(s.player.background.as_deref())
        .or(s.player.poster.as_deref());
    col()
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .justify_end()
        .items_end()
        .padding(32.0)
        .pb(150.0)
        .child(
            col()
                .key("up-next")
                .w(420.0)
                .max_w(420.0)
                .radius(RADIUS)
                .clip_rounded(RADIUS)
                .fill(t.surface.alpha(0.92))
                .border(1.0, t.line_strong)
                .child(
                    el().w_full()
                        .h(150.0)
                        .child(art::img(t, art_url, 420.0, 150.0, 0.0))
                        .child(
                            row()
                                .absolute(0.0, 0.0)
                                .w_full()
                                .h_full()
                                .justify_end()
                                .items_start()
                                .padding(8.0)
                                .child(
                                    el().size(28.0, 28.0)
                                        .radius(14.0)
                                        .center()
                                        .fill(Color::BLACK.alpha(0.55))
                                        .hover_fill(Color::BLACK.alpha(0.75))
                                        .on_press(|s: &mut App| s.player.next_off = true)
                                        .child(icon(IconName::X, 14.0)),
                                ),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .padding(14.0)
                        .items_center()
                        .gap(12.0)
                        .child(
                            col()
                                .grow(1.0)
                                .gap(3.0)
                                .child(
                                    text("Up next")
                                        .font(TextStyle::new(12.0, 600.0))
                                        .color(t.accent),
                                )
                                .child(
                                    text(title)
                                        .font(TextStyle::new(15.0, 600.0))
                                        .color(t.text)
                                        .max_lines(2),
                                )
                                .child(text(code).font(TextStyle::new(12.0, 400.0)).color(t.muted)),
                        )
                        .child({
                            let season = episode.season;
                            let number = episode.number;
                            let name = episode.title.clone();
                            el().padding(8.0)
                                .px(12.0)
                                .radius(7.0)
                                .fill(t.accent)
                                .hover_fill(t.accent.alpha(0.82))
                                .on_press(move |s: &mut App| {
                                    go_to_episode(s, season, number, name.clone())
                                })
                                .child(
                                    text("Watch now")
                                        .font(TextStyle::new(13.0, 600.0))
                                        .color(t.accent_ink),
                                )
                        }),
                ),
        )
}

fn end_card(t: Theme) -> El {
    col()
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .justify_end()
        .items_end()
        .padding(32.0)
        .pb(150.0)
        .child(
            col()
                .key("end-card")
                .w(360.0)
                .gap(8.0)
                .padding(18.0)
                .radius(RADIUS)
                .fill(t.surface.alpha(0.92))
                .border(1.0, t.line_strong)
                .child(
                    text("End")
                        .font(TextStyle::new(12.0, 600.0))
                        .color(t.accent),
                )
                .child(
                    text("Nothing queued after this one.")
                        .font(TextStyle::new(15.0, 500.0))
                        .color(t.text),
                )
                .child(
                    row().justify_end().child(
                        el().padding(8.0)
                            .px(14.0)
                            .radius(7.0)
                            .fill(t.text.alpha(0.10))
                            .hover_fill(t.text.alpha(0.16))
                            .on_press(|s: &mut App| {
                                s.player.close();
                                s.go_back();
                            })
                            .child(
                                text("Close")
                                    .font(TextStyle::new(13.0, 600.0))
                                    .color(t.text),
                            ),
                    ),
                ),
        )
}

fn subtitle_overlay(s: &App, _t: Theme) -> El {
    let Some(clip) = &s.player.clip else {
        return el().w(0.0);
    };
    let Some(cue) = s.player.shown_cue(clip) else {
        return el().w(0.0);
    };
    let color = hex_color(SUB_COLORS[s.player.sub_color].0);
    let outline = hex_color(OUTLINE_COLORS[s.player.sub_outline_color].0);
    col()
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .justify_end()
        .items_center()
        .pb((100.0 - s.player.sub_pos) * 3.0 + 24.0)
        .child(
            el().max_w(900.0)
                .padding(6.0)
                .px(12.0)
                .radius(6.0)
                .fill(Color::BLACK.alpha(s.player.sub_bg / 100.0))
                .border(
                    if s.player.sub_outline { 1.0 } else { 0.0 },
                    outline.alpha(0.7),
                )
                .child(
                    text(cue)
                        .font(TextStyle::new(s.player.sub_size, 600.0))
                        .color(color),
                ),
        )
}

// ---------------------------------------------------------------------------
// Header and footer
// ---------------------------------------------------------------------------

fn top_bar(s: &App, t: Theme) -> El {
    let episode = episode_line(s);
    let fullscreen = s.player.fullscreen;
    row()
        .key("player-top")
        .w_full()
        .h(92.0)
        .items_center()
        .gap(4.0)
        .padding(20.0)
        .pt(20.0)
        .px(16.0)
        .pl(4.0)
        .window_drag()
        .child(
            icon_button(IconName::Back, "Close player", |s, _| {
                s.player.close();
                s.go_back();
            })
            .ml(12.0),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .px(16.0)
                .child(
                    text(s.player.title.clone())
                        .font(TextStyle::new(19.0, 500.0))
                        .color(t.text.alpha(0.92))
                        .max_lines(1)
                        .truncate(),
                )
                .child(if let Some(episode) = episode {
                    text(episode)
                        .font(TextStyle::new(13.0, 400.0))
                        .color(t.text.alpha(0.6))
                        .max_lines(1)
                        .truncate()
                } else {
                    el().w(0.0)
                }),
        )
        .child(
            row()
                .items_center()
                .gap(4.0)
                .child(round_button(
                    t,
                    if fullscreen {
                        IconName::Compress
                    } else {
                        IconName::Expand
                    },
                    if fullscreen {
                        "Exit fullscreen"
                    } else {
                        "Fullscreen"
                    },
                    36.0,
                    move |s, tx| {
                        s.player.fullscreen = !s.player.fullscreen;
                        tx.set_full_screen(s.player.fullscreen);
                    },
                ))
                .child(round_button(
                    t,
                    IconName::Lock,
                    "Lock controls",
                    36.0,
                    |s, _| s.player.set_locked(true),
                ))
                .child(icon_button(IconName::Minus, "Minimize", |_, tx| {
                    tx.minimize()
                }))
                .child(icon_button(IconName::Expand, "Maximize", |_, tx| {
                    tx.toggle_maximized()
                }))
                .child(icon_button(IconName::X, "Close window", |_, tx| {
                    tx.close_window()
                })),
        )
}

fn bottom_bar(
    s: &App,
    t: Theme,
    clip: &Player,
    next: Option<&crate::views::details::Episode>,
) -> El {
    let duration = clip.duration().unwrap_or(0.0);
    let shown = s.player.scrub_target.unwrap_or_else(|| clip.time());
    let remaining = (duration - shown).max(0.0);
    let playing = clip.is_playing();
    col()
        .key("player-timeline")
        .w_full()
        .gap(6.0)
        .padding(24.0)
        .px(32.0)
        .pb(14.0)
        .on_hover_change(|s: &mut App, inside, _| s.player.over_chrome = inside)
        .child(
            row()
                .w_full()
                .items_center()
                .child(
                    el().w(96.0).center().child(
                        text(fmt_time(shown))
                            .font(TextStyle::new(14.0, 500.0))
                            .color(t.text.alpha(0.9)),
                    ),
                )
                .child(el().grow(1.0).mx(12.0).child(scrub_bar(s, t, clip)))
                .child(
                    el().w(168.0).center().child(
                        text(format!("−{} / {}", fmt_time(remaining), fmt_time(duration)))
                            .font(TextStyle::new(14.0, 500.0))
                            .color(t.text.alpha(0.9)),
                    ),
                ),
        )
        .child(
            row()
                .w_full()
                .items_center()
                .gap(4.0)
                .child(
                    row()
                        .items_center()
                        .gap(2.0)
                        .child(round_button(
                            t,
                            if playing {
                                IconName::Pause
                            } else {
                                IconName::Play
                            },
                            if playing { "Pause" } else { "Play" },
                            48.0,
                            |s, _| s.player.toggle(),
                        ))
                        .child(volume_control(s, t))
                        .child(if next.is_some() {
                            round_button(t, IconName::Next, "Next episode", 44.0, {
                                let season = next.map(|e| e.season);
                                let number = next.map(|e| e.number);
                                let title = next.map(|e| e.title.clone()).unwrap_or_default();
                                move |s, _| {
                                    if let (Some(season), Some(number)) = (season, number) {
                                        go_to_episode(s, season, number, title.clone());
                                    }
                                }
                            })
                        } else {
                            el().w(0.0)
                        }),
                )
                .child(el().grow(1.0))
                .child(
                    row()
                        .items_center()
                        .gap(2.0)
                        .child(round_button(
                            t,
                            IconName::Subtitle,
                            "Subtitles",
                            44.0,
                            |s, _| s.player.open_panel(Panel::Subtitles),
                        ))
                        .child(round_button(
                            t,
                            IconName::Languages,
                            "Audio track",
                            44.0,
                            |s, _| s.player.open_panel(Panel::Audio),
                        ))
                        .child(round_button(t, IconName::Speed, "Speed", 44.0, |s, _| {
                            s.player.open_panel(Panel::Speed)
                        }))
                        .child(round_button(
                            t,
                            IconName::Info,
                            "Stream info",
                            44.0,
                            |s, _| s.player.open_panel(Panel::Info),
                        ))
                        .child(round_button(
                            t,
                            IconName::More,
                            "More actions",
                            44.0,
                            |s, _| s.player.open_panel(Panel::More),
                        )),
                ),
        )
}

// ---------------------------------------------------------------------------
// Panels
// ---------------------------------------------------------------------------

fn panel_head(t: Theme, title: &str) -> El {
    row()
        .w_full()
        .items_center()
        .justify_between()
        .gap(12.0)
        .pb(10.0)
        .child(
            text(title.to_string())
                .font(TextStyle::new(17.0, 600.0))
                .color(t.text),
        )
        .child(
            el().size(30.0, 30.0)
                .radius(RADIUS_SM)
                .center()
                .hover_fill(t.text.alpha(0.12))
                .role("button")
                .label("Close panel")
                .on_press(|s: &mut App| s.player.close_panel())
                .child(icon(IconName::X, 16.0).color(t.text.alpha(0.66))),
        )
}

fn overlay_shell(t: Theme, title: &str, body: El, width: f32) -> El {
    el().key("panel-layer")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .child(
            el().absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .fill(Color::BLACK.alpha(0.46))
                .on_press(|s: &mut App| s.player.close_panel()),
        )
        .child(
            row()
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .justify_end()
                .items_end()
                .padding(24.0)
                .child(
                    col()
                        .key("player-overlay")
                        .w(width)
                        .max_w(width)
                        .max_h(560.0)
                        .gap(6.0)
                        .padding(16.0)
                        .pb(14.0)
                        .radius(RADIUS)
                        .fill(Color::BLACK.alpha(0.84))
                        .border(1.0, t.line_strong)
                        .backdrop_blur(18.0)
                        .on_press(|_: &mut App| {})
                        .child(panel_head(t, title))
                        .child(
                            col()
                                .grow(1.0)
                                .min_h(0.0)
                                .scroll(ScrollSpec::default())
                                .child(body),
                        ),
                ),
        )
}

fn side_shell(t: Theme, title: &str, body: El) -> El {
    el().key("panel-layer")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .child(
            el().absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .fill(Color::BLACK.alpha(0.34))
                .on_press(|s: &mut App| s.player.close_panel()),
        )
        .child(
            row()
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .justify_end()
                .child(
                    col()
                        .key("player-side")
                        .w_full()
                        .max_w(560.0)
                        .h_full()
                        .gap(10.0)
                        .padding(20.0)
                        .pb(14.0)
                        .corners([18.0, 0.0, 0.0, 18.0])
                        .clip_corners([18.0, 0.0, 0.0, 18.0])
                        .fill(t.bg.alpha(0.97))
                        .border(1.0, t.line)
                        .on_press(|_: &mut App| {})
                        .child(panel_head(t, title))
                        .child(
                            col()
                                .grow(1.0)
                                .min_h(0.0)
                                .gap(8.0)
                                .scroll(ScrollSpec::default())
                                .child(body),
                        ),
                ),
        )
}

fn subtitles_panel(s: &App, t: Theme) -> El {
    let (track, cues) = match &s.player.clip {
        Some(clip) => (clip.active_text_track(), clip.active_text_cue()),
        None => (None, None),
    };
    let mut tracks = col().w(200.0).gap(4.0).child(section_label(t, "Languages"));
    tracks = tracks.child(rail_row(t, "None", None, track.is_none(), |s: &mut App| {
        if let Some(clip) = &s.player.clip {
            clip.select_text_track(None);
        }
    }));
    if let Some(id) = track {
        tracks = tracks.child(rail_row(
            t,
            format!("Track {id}"),
            Some("Active".into()),
            true,
            move |s: &mut App| {
                if let Some(clip) = &s.player.clip {
                    clip.select_text_track(Some(id));
                }
            },
        ));
    }

    let mut style = col().w(300.0).gap(10.0).child(section_label(t, "Style"));
    style = style
        .child(
            row()
                .items_center()
                .gap(10.0)
                .child(
                    text("Delay")
                        .font(TextStyle::new(12.0, 500.0))
                        .color(t.muted)
                        .w(70.0),
                )
                .child(stepper(
                    t,
                    "sub-delay",
                    format!("{:+.1}s", s.player.sub_delay),
                    |s: &mut App| {
                        s.player.sub_delay = (s.player.sub_delay - 0.1).clamp(-60.0, 60.0)
                    },
                    |s: &mut App| {
                        s.player.sub_delay = (s.player.sub_delay + 0.1).clamp(-60.0, 60.0)
                    },
                )),
        )
        .child(
            row()
                .items_center()
                .gap(10.0)
                .child(
                    text("Size")
                        .font(TextStyle::new(12.0, 500.0))
                        .color(t.muted)
                        .w(70.0),
                )
                .child(stepper(
                    t,
                    "sub-size",
                    format!("{}", s.player.sub_size as i32),
                    |s: &mut App| s.player.sub_size = (s.player.sub_size - 1.0).clamp(10.0, 90.0),
                    |s: &mut App| s.player.sub_size = (s.player.sub_size + 1.0).clamp(10.0, 90.0),
                )),
        )
        .child(
            row()
                .items_center()
                .gap(10.0)
                .child(
                    text("Position")
                        .font(TextStyle::new(12.0, 500.0))
                        .color(t.muted)
                        .w(70.0),
                )
                .child(stepper(
                    t,
                    "sub-pos",
                    format!("{}", s.player.sub_pos as i32),
                    |s: &mut App| s.player.sub_pos = (s.player.sub_pos - 2.0).clamp(25.0, 100.0),
                    |s: &mut App| s.player.sub_pos = (s.player.sub_pos + 2.0).clamp(25.0, 100.0),
                )),
        )
        .child(
            row()
                .items_center()
                .gap(10.0)
                .child(
                    text("Background")
                        .font(TextStyle::new(12.0, 500.0))
                        .color(t.muted)
                        .w(70.0),
                )
                .child(stepper(
                    t,
                    "sub-bg",
                    format!("{}%", s.player.sub_bg as i32),
                    |s: &mut App| s.player.sub_bg = (s.player.sub_bg - 5.0).clamp(0.0, 100.0),
                    |s: &mut App| s.player.sub_bg = (s.player.sub_bg + 5.0).clamp(0.0, 100.0),
                )),
        )
        .child(
            row()
                .items_center()
                .gap(10.0)
                .child(
                    text("Colour")
                        .font(TextStyle::new(12.0, 500.0))
                        .color(t.muted)
                        .w(70.0),
                )
                .child(
                    row()
                        .gap(6.0)
                        .flex_wrap()
                        .children(SUB_COLORS.iter().enumerate().map(|(i, (hex, name))| {
                            swatch(
                                t,
                                format!("sub-color-{i}"),
                                hex,
                                s.player.sub_color == i,
                                move |s: &mut App| {
                                    s.player.sub_color = i;
                                },
                            )
                            .label(*name)
                        })),
                ),
        )
        .child(
            row()
                .items_center()
                .gap(10.0)
                .child(
                    text("Outline")
                        .font(TextStyle::new(12.0, 500.0))
                        .color(t.muted)
                        .w(70.0),
                )
                .child(toggle_chip(
                    t,
                    "sub-outline",
                    if s.player.sub_outline { "On" } else { "Off" },
                    s.player.sub_outline,
                    |s: &mut App| s.player.sub_outline = !s.player.sub_outline,
                ))
                .child(
                    row()
                        .gap(6.0)
                        .children(OUTLINE_COLORS.iter().enumerate().map(|(i, (hex, name))| {
                            swatch(
                                t,
                                format!("outline-{i}"),
                                hex,
                                s.player.sub_outline_color == i,
                                move |s: &mut App| s.player.sub_outline_color = i,
                            )
                            .label(*name)
                        })),
                ),
        )
        .child(
            col()
                .w_full()
                .gap(4.0)
                .padding(8.0)
                .radius(RADIUS_SM)
                .fill(t.text.alpha(0.04))
                .child(section_label(t, "Preview"))
                .child(
                    text(cues.clone().unwrap_or_else(|| "No active cue.".into()))
                        .font(TextStyle::new(s.player.sub_size.min(24.0), 600.0))
                        .color(hex_color(SUB_COLORS[s.player.sub_color].0))
                        .max_lines(3),
                ),
        );

    row().items_start().gap(18.0).child(tracks).child(style)
}

fn audio_panel(s: &App, t: Theme) -> El {
    let _ = s;
    col().w_full().gap(4.0).child(
        text("No audio tracks available.")
            .font(TextStyle::new(13.0, 400.0))
            .color(t.text.alpha(0.7)),
    )
}

fn speed_panel(s: &App, t: Theme) -> El {
    col().w_full().gap(4.0).children(SPEEDS.iter().map(|rate| {
        let rate = *rate;
        rail_row(
            t,
            format!("{}×", speed_label(rate)),
            None,
            (s.player.speed - rate).abs() < 0.01,
            move |s: &mut App| s.player.set_speed(rate),
        )
    }))
}

fn aspect_panel(s: &App, t: Theme) -> El {
    col()
        .w_full()
        .gap(4.0)
        .child(rail_row(
            t,
            "Fit",
            Some("Whole picture, bars where the shape differs".into()),
            s.player.fit == 0,
            |s: &mut App| s.player.set_fit(0),
        ))
        .child(rail_row(
            t,
            "Fill",
            Some("Crop the edges until the picture fills the window".into()),
            s.player.fit == 1,
            |s: &mut App| s.player.set_fit(1),
        ))
        .child(
            row()
                .w_full()
                .items_center()
                .gap(10.0)
                .padding(9.0)
                .px(10.0)
                .radius(RADIUS_SM)
                .child(
                    col()
                        .grow(1.0)
                        .gap(2.0)
                        .child(
                            text("Stretch")
                                .font(TextStyle::new(13.0, 500.0))
                                .color(t.text.alpha(0.45)),
                        )
                        .child(
                            text("Not supported by Rune video yet")
                                .font(TextStyle::new(11.5, 400.0))
                                .color(t.muted),
                        ),
                ),
        )
}

fn info_group(t: Theme, title: &str, rows: Vec<(&str, String)>) -> El {
    let shown: Vec<(&str, String)> = rows
        .into_iter()
        .filter(|(_, value)| !value.is_empty())
        .collect();
    if shown.is_empty() {
        return el().w(0.0);
    }
    let mut list = col().gap(2.0);
    for (label, value) in shown {
        list = list.child(
            row()
                .w_full()
                .gap(10.0)
                .items_start()
                .child(
                    el().w(96.0).child(
                        text(label.to_string())
                            .font(TextStyle::new(11.5, 400.0))
                            .color(t.text.alpha(0.7)),
                    ),
                )
                .child(
                    text(value)
                        .font(TextStyle::new(12.5, 400.0))
                        .color(t.text.alpha(0.88))
                        .grow(1.0)
                        .max_lines(2),
                ),
        );
    }
    col()
        .w_full()
        .gap(5.0)
        .child(section_label(t, title))
        .child(list)
}

fn info_panel(s: &App, t: Theme) -> El {
    let clip = s.player.clip.as_ref();
    let duration = clip.and_then(|clip| clip.duration()).unwrap_or(0.0);
    let time = clip.map(|clip| clip.time()).unwrap_or(0.0);
    let size = clip.and_then(|clip| clip.natural_size());
    let source = clip
        .map(|clip| source_label(clip.source()))
        .unwrap_or_default();
    let state = clip
        .map(|clip| state_label(&clip.state()))
        .unwrap_or_default();
    let cue = clip.and_then(|clip| clip.active_text_cue());
    let track = clip.and_then(|clip| clip.active_text_track());
    col()
        .w_full()
        .gap(16.0)
        .child(
            col()
                .gap(4.0)
                .child(
                    text(s.player.title.clone())
                        .font(TextStyle::new(15.0, 600.0))
                        .color(t.text.alpha(0.92)),
                )
                .child(
                    text(source.clone())
                        .font(TextStyle::new(11.5, 400.0))
                        .color(t.text.alpha(0.6))
                        .max_lines(2),
                ),
        )
        .child(info_group(
            t,
            "Video",
            vec![
                (
                    "Resolution",
                    size.map(|(w, h)| format!("{w}×{h}"))
                        .unwrap_or_else(|| "Unknown".into()),
                ),
                (
                    "Duration",
                    if duration > 0.0 {
                        fmt_time(duration)
                    } else {
                        "Unknown".into()
                    },
                ),
                ("Position", fmt_time(time)),
                (
                    "Picture",
                    if s.player.fit == 1 {
                        "Fill".into()
                    } else {
                        "Fit".into()
                    },
                ),
            ],
        ))
        .child(info_group(
            t,
            "Playback",
            vec![
                ("State", state),
                ("Speed", format!("{}×", speed_label(s.player.speed))),
                (
                    "Volume",
                    format!("{}%", (s.player.volume * 100.0).round() as i32),
                ),
                (
                    "Muted",
                    if s.player.muted {
                        "Yes".into()
                    } else {
                        "No".into()
                    },
                ),
            ],
        ))
        .child(info_group(
            t,
            "Subtitles",
            vec![
                (
                    "Track",
                    track
                        .map(|id| format!("Track {id}"))
                        .unwrap_or_else(|| "None".into()),
                ),
                ("Cue", cue.unwrap_or_default()),
            ],
        ))
        .child(info_group(
            t,
            "Release",
            vec![
                ("Session", s.player.meta_id.clone()),
                ("Kind", s.player.media_type.clone()),
                (
                    "Episode",
                    s.player
                        .season
                        .map(|season| format!("S{season} E{}", s.player.episode.unwrap_or(0)))
                        .unwrap_or_default(),
                ),
                ("File", s.player.line.clone()),
            ],
        ))
}

fn keys_panel(t: Theme) -> El {
    let rows: [(&str, &str); 14] = [
        ("Space / K", "Play or pause"),
        ("← / →", "Seek 5 seconds"),
        ("J / L", "Seek 10 seconds"),
        ("↑ / ↓", "Volume"),
        ("M", "Mute"),
        ("F", "Fullscreen"),
        ("P", "Picture mode"),
        ("+ / −", "Speed"),
        ("N", "Next episode"),
        ("I", "Stream info"),
        ("?", "Keyboard shortcuts"),
        ("Esc", "Close panel or hide controls"),
        ("0", "Go to the start"),
        ("Double click", "Toggle fullscreen"),
    ];
    let mut left = col().grow(1.0).gap(2.0);
    let mut right = col().grow(1.0).gap(2.0);
    for (i, (keys, what)) in rows.into_iter().enumerate() {
        let item = row()
            .w_full()
            .items_center()
            .gap(12.0)
            .padding(7.0)
            .py(6.0)
            .child(
                el().w(116.0).child(
                    text(keys.to_string())
                        .font(TextStyle::new(11.5, 600.0))
                        .color(t.text.alpha(0.86)),
                ),
            )
            .child(
                text(what.to_string())
                    .font(TextStyle::new(12.0, 400.0))
                    .color(t.text.alpha(0.66)),
            );
        if i % 2 == 0 {
            left = left.child(item);
        } else {
            right = right.child(item);
        }
    }
    row().w_full().gap(36.0).child(left).child(right)
}

fn sources_panel(s: &App, t: Theme) -> El {
    let Some(clip) = &s.player.clip else {
        return el().w(0.0);
    };
    let source = source_label(clip.source());
    let title = s.player.title.clone();
    let line = s.player.line.clone();
    col()
        .w_full()
        .gap(10.0)
        .child(
            text(if line.is_empty() {
                title.clone()
            } else {
                format!("{title} · {line}")
            })
            .font(TextStyle::new(13.0, 400.0))
            .color(t.text.alpha(0.62)),
        )
        .child(
            col()
                .w_full()
                .gap(6.0)
                .padding(14.0)
                .radius(14.0)
                .fill(t.text.alpha(0.055))
                .border(1.0, t.text.alpha(0.06))
                .child(
                    row()
                        .items_center()
                        .gap(10.0)
                        .child(
                            text("Playing")
                                .font(TextStyle::new(10.0, 800.0))
                                .color(t.accent),
                        )
                        .child(el().grow(1.0))
                        .child(
                            el().padding(6.0)
                                .px(10.0)
                                .radius(PILL)
                                .fill(t.text.alpha(0.08))
                                .hover_fill(t.text.alpha(0.14))
                                .on_press(|s: &mut App| {
                                    if let Some(clip) = &s.player.clip {
                                        clip.seek(0.0);
                                        clip.play();
                                    }
                                })
                                .child(
                                    text("Reload")
                                        .font(TextStyle::new(12.0, 600.0))
                                        .color(t.text),
                                ),
                        ),
                )
                .child(
                    text(source)
                        .font(TextStyle::new(12.0, 400.0))
                        .color(t.text.alpha(0.7))
                        .max_lines(3),
                ),
        )
}

fn episodes_panel(s: &App, t: Theme) -> El {
    if s.player.meta_id.is_empty() || s.details.meta_id != s.player.meta_id {
        return empty_note(t, "No episode list is loaded for this title.");
    }
    let mut list = col().w_full().gap(4.0);
    let mut any = false;
    for season in &s.details.seasons {
        if season.episodes.is_empty() {
            continue;
        }
        any = true;
        list = list.child(
            row().w_full().items_center().gap(8.0).padding(6.0).child(
                text(if season.number == 0 {
                    "Specials".into()
                } else {
                    format!("Season {}", season.number)
                })
                .font(TextStyle::new(11.5, 600.0))
                .color(t.faint),
            ),
        );
        for episode in &season.episodes {
            let on = s.player.season == Some(i64::from(episode.season))
                && s.player.episode == Some(i64::from(episode.number));
            let watched = s.details.is_marked(episode.season, episode.number);
            let title = episode.title.clone();
            let overview = episode.overview.clone();
            let pct = episode.progress.clamp(0.0, 1.0);
            let season_no = episode.season;
            let number = episode.number;
            list = list.child(
                row()
                    .w_full()
                    .items_start()
                    .gap(12.0)
                    .padding(10.0)
                    .radius(10.0)
                    .fill(if on {
                        t.text.alpha(0.10)
                    } else {
                        Color::TRANSPARENT
                    })
                    .hover_fill(t.text.alpha(0.07))
                    .on_press(move |s: &mut App| go_to_episode(s, season_no, number, title.clone()))
                    .child(
                        el().w(78.0)
                            .h(44.0)
                            .radius(6.0)
                            .fill(t.surface_2)
                            .clip_rounded(6.0)
                            .child(art::img(t, episode.still.as_deref(), 78.0, 44.0, 6.0)),
                    )
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(3.0)
                            .child(
                                row()
                                    .items_center()
                                    .gap(8.0)
                                    .child(
                                        text(format!("S{} E{}", episode.season, episode.number))
                                            .font(TextStyle::new(12.0, 600.0))
                                            .color(t.text.alpha(0.86)),
                                    )
                                    .child(if on {
                                        text("Playing")
                                            .font(TextStyle::new(10.5, 600.0))
                                            .color(t.accent)
                                    } else if watched {
                                        text("Watched")
                                            .font(TextStyle::new(10.5, 600.0))
                                            .color(t.accent)
                                    } else {
                                        el().w(0.0)
                                    }),
                            )
                            .child(
                                text(episode.title.clone())
                                    .font(TextStyle::new(12.5, 400.0))
                                    .color(t.text.alpha(0.7))
                                    .max_lines(1)
                                    .truncate(),
                            )
                            .child(if overview.is_empty() {
                                el().w(0.0)
                            } else {
                                text(overview)
                                    .font(TextStyle::new(11.5, 400.0))
                                    .color(t.muted)
                                    .max_lines(2)
                            })
                            .child(if pct > 0.0 && !watched {
                                el().w_full()
                                    .h(3.0)
                                    .radius(2.0)
                                    .fill(t.text.alpha(0.14))
                                    .child(el().h(3.0).radius(2.0).fill(t.accent).w_frac(pct))
                            } else {
                                el().w(0.0)
                            }),
                    ),
            );
        }
    }
    if any {
        list
    } else {
        empty_note(t, "No episodes available.")
    }
}

fn chapters_panel(t: Theme) -> El {
    empty_note(t, "No chapters in this stream.")
}

fn empty_note(t: Theme, message: &str) -> El {
    text(message.to_string())
        .font(TextStyle::new(13.0, 400.0))
        .color(t.text.alpha(0.7))
        .padding(8.0)
        .py(12.0)
}

fn more_panel(s: &App, t: Theme) -> El {
    let has_episodes = !s.player.meta_id.is_empty()
        && s.details.meta_id == s.player.meta_id
        && !s.details.seasons.is_empty();
    let mut list = col()
        .w_full()
        .gap(2.0)
        .padding(6.0)
        .radius(RADIUS)
        .fill(t.text.alpha(0.04));
    list = list
        .child(rail_row(t, "Subtitles", None, false, |s: &mut App| {
            s.player.panel = Panel::Subtitles
        }))
        .child(rail_row(t, "Audio tracks", None, false, |s: &mut App| {
            s.player.panel = Panel::Audio
        }))
        .child(rail_row(
            t,
            "Speed",
            Some(format!("{}×", speed_label(s.player.speed))),
            false,
            |s: &mut App| s.player.panel = Panel::Speed,
        ))
        .child(rail_row(
            t,
            "Picture",
            Some(if s.player.fit == 1 {
                "Fill".into()
            } else {
                "Fit".into()
            }),
            false,
            |s: &mut App| s.player.panel = Panel::Aspect,
        ))
        .child(rail_row(t, "Sources", None, false, |s: &mut App| {
            s.player.panel = Panel::Sources
        }))
        .child(rail_row(t, "Chapters", None, false, |s: &mut App| {
            s.player.panel = Panel::Chapters
        }));
    if has_episodes {
        list = list.child(rail_row(t, "Episodes", None, false, |s: &mut App| {
            s.player.panel = Panel::Episodes
        }));
    }
    list.child(rail_row(
        t,
        "Keyboard shortcuts",
        None,
        false,
        |s: &mut App| s.player.panel = Panel::Keys,
    ))
}

fn panel_view(s: &App, t: Theme) -> El {
    match s.player.panel {
        Panel::None => el().w(0.0),
        Panel::Subtitles => {
            overlay_shell(t, Panel::Subtitles.title(), subtitles_panel(s, t), 560.0)
        }
        Panel::Audio => overlay_shell(t, Panel::Audio.title(), audio_panel(s, t), 380.0),
        Panel::Speed => overlay_shell(t, Panel::Speed.title(), speed_panel(s, t), 340.0),
        Panel::Aspect => overlay_shell(t, Panel::Aspect.title(), aspect_panel(s, t), 380.0),
        Panel::Info => overlay_shell(t, Panel::Info.title(), info_panel(s, t), 440.0),
        Panel::Keys => overlay_shell(t, Panel::Keys.title(), keys_panel(t), 680.0),
        Panel::Sources => side_shell(t, Panel::Sources.title(), sources_panel(s, t)),
        Panel::Episodes => side_shell(t, Panel::Episodes.title(), episodes_panel(s, t)),
        Panel::Chapters => side_shell(t, Panel::Chapters.title(), chapters_panel(t)),
        Panel::More => overlay_shell(t, Panel::More.title(), more_panel(s, t), 320.0),
    }
}

// ---------------------------------------------------------------------------
// Small state helpers
// ---------------------------------------------------------------------------

fn source_label(source: &MediaSource) -> String {
    match source {
        MediaSource::File(path) => path.display().to_string(),
        MediaSource::Url(url) => url.clone(),
    }
}

fn state_label(state: &ClipState) -> String {
    match state {
        ClipState::Loading => "Opening".into(),
        ClipState::Ready => "Paused".into(),
        ClipState::Playing => "Playing".into(),
        ClipState::Ended => "Ended".into(),
        ClipState::Failed(message) => message.clone(),
        _ => String::new(),
    }
}

fn episode_line(s: &App) -> Option<String> {
    let season = s.player.season?;
    let episode = s.player.episode?;
    let code = format!("S{season} E{episode}");
    match s.player.episode_title.as_deref() {
        Some(title) if !title.is_empty() => Some(format!("{code} · {title}")),
        _ => Some(code),
    }
}

fn next_episode(s: &App) -> Option<&crate::views::details::Episode> {
    if s.player.meta_id.is_empty() || s.details.meta_id != s.player.meta_id {
        return None;
    }
    let season = s.player.season?;
    let episode = s.player.episode?;
    let all: Vec<&crate::views::details::Episode> = s
        .details
        .seasons
        .iter()
        .flat_map(|season| season.episodes.iter())
        .collect();
    let at = all.iter().position(|entry| {
        i64::from(entry.season) == season && i64::from(entry.number) == episode
    })?;
    all.get(at + 1).copied()
}

fn go_to_episode(s: &mut App, season: u32, episode: u32, title: String) {
    s.details.pending = Some(crate::views::details::EpisodePick {
        season: Some(i64::from(season)),
        episode: Some(i64::from(episode)),
        title: Some(title),
    });
    let id = if s.player.meta_id.is_empty() {
        s.details.meta_id.clone()
    } else {
        s.player.meta_id.clone()
    };
    let kind = if s.player.media_type.is_empty() {
        s.details.media_type.clone()
    } else {
        s.player.media_type.clone()
    };
    s.player.close();
    s.route = Route::Details {
        id,
        kind,
        preview: None,
    };
}

fn start_screen(s: &App, _cx: &mut Cx<App>) -> El {
    let t = s.theme;
    col()
        .key("player-start")
        .w_full()
        .h_full()
        .center()
        .gap(18.0)
        .fill(t.bg)
        .linear_gradient(135.0, [(0.0, t.bg), (0.6, t.bg_2), (1.0, t.surface)])
        .child(logo_mark(64.0))
        .child(
            text("Nothing playing")
                .font(TextStyle::new(28.0, 700.0))
                .color(t.text),
        )
        .child(
            text("Open a video to start playback.")
                .font(TextStyle::new(15.0, 400.0))
                .color(t.muted),
        )
        .child(
            row()
                .gap(10.0)
                .child(
                    el().padding(12.0)
                        .px(20.0)
                        .radius(PILL)
                        .fill(t.accent)
                        .hover_fill(t.accent.alpha(0.9))
                        .motion(motion::SNAPPY)
                        .on_press_tx(|_: &mut App, tx: &mut Tx| open_dialog(tx))
                        .child(
                            text("Open a video")
                                .font(TextStyle::new(15.0, 600.0))
                                .color(t.accent_ink),
                        ),
                )
                .child(
                    el().padding(12.0)
                        .px(20.0)
                        .radius(PILL)
                        .fill(t.text.alpha(0.10))
                        .hover_fill(t.text.alpha(0.16))
                        .motion(motion::SNAPPY)
                        .on_press(|s: &mut App| s.go_back())
                        .child(text("Back").font(TextStyle::new(15.0, 500.0)).color(t.text)),
                ),
        )
}

// ---------------------------------------------------------------------------
// The view
// ---------------------------------------------------------------------------

pub fn view(s: &App, cx: &mut Cx<App>) -> El {
    let t = s.theme;
    let Some(clip) = &s.player.clip else {
        return start_screen(s, cx);
    };
    let state = clip.state();
    let duration = clip.duration().unwrap_or(0.0);
    let started = clip.presented_time().is_some() || duration > 0.0;
    let waiting = matches!(state, ClipState::Loading) && !started;
    let buffering = matches!(state, ClipState::Loading) && started;
    let ended = matches!(state, ClipState::Ended);
    let playing = clip.is_playing();
    let failed = match &state {
        ClipState::Failed(message) => Some(message.clone()),
        _ => s.player.error.clone(),
    };
    let paused = !playing && !waiting && !buffering && !ended && failed.is_none();
    let next = next_episode(s);
    let show_next = next.is_some()
        && !s.player.next_off
        && !s.player.locked
        && failed.is_none()
        && (ended || (duration > 60.0 && clip.time() >= duration - 45.0));
    let panel_open = s.player.panel != Panel::None;
    let show_chrome = s.player.hud && !s.player.locked && !panel_open && !waiting;
    let time = s.player.scrub_target.unwrap_or_else(|| clip.time());
    let progress = if duration > 0.0 {
        (time / duration).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let flash = s.player.flash();
    let show_vol = s.player.clock < s.player.vol_until;

    col()
        .key("player")
        .w_full()
        .h_full()
        .fill(Color::BLACK)
        .on_pointer_move_local(|s: &mut App, _p, tx| {
            s.player.note_activity(tx.clock());
        })
        // 1. The video surface.
        .child(
            el().absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .video(clip, s.player.fit_mode()),
        )
        // A click on the picture toggles playback, or wakes the chrome first.
        .child(
            el().absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .on_press(|s: &mut App| {
                    let playing = s
                        .player
                        .clip
                        .as_ref()
                        .map(|clip| clip.is_playing())
                        .unwrap_or(false);
                    if s.player.hud || !playing {
                        s.player.toggle();
                    } else {
                        s.player.hud = true;
                        s.player.last_act = s.player.clock;
                    }
                }),
        )
        // 2. Top and bottom shades.
        .child(el().absolute(0.0, 0.0).w_full().h(180.0).linear_gradient(
            180.0,
            [(0.0, Color::BLACK.alpha(0.72)), (1.0, Color::TRANSPARENT)],
        ))
        .child(
            col()
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .justify_end()
                .child(el().w_full().h(280.0).linear_gradient(
                    0.0,
                    [(0.0, Color::TRANSPARENT), (1.0, Color::BLACK.alpha(0.86))],
                )),
        )
        // Subtitles sit over the picture under the chrome.
        .child(subtitle_overlay(s, t))
        // 3. Waiting and buffering.
        .child(if waiting {
            wait_screen(s, t)
        } else {
            el().w(0.0)
        })
        .child(if buffering {
            buffering_layer(s, t)
        } else {
            el().w(0.0)
        })
        // 4. Failed source.
        .child(if let Some(message) = &failed {
            failed_layer(s, t, message)
        } else {
            el().w(0.0)
        })
        // 5. Next-up and end cards.
        .child(if show_next {
            next.map(|episode| up_next_card(s, t, episode))
                .unwrap_or_else(|| el().w(0.0))
        } else {
            el().w(0.0)
        })
        .child(
            if ended && next.is_none() && failed.is_none() && !s.player.locked {
                end_card(t)
            } else {
                el().w(0.0)
            },
        )
        // 6. Paused now-playing card.
        .child(if paused && !panel_open && !s.player.locked && !show_next {
            now_card(s, t)
        } else {
            el().w(0.0)
        })
        // 7. Header.
        .child(if show_chrome {
            top_bar(s, t)
        } else {
            el().w(0.0)
        })
        .child(el().grow(1.0))
        // 8. Timeline and transport.
        .child(if show_chrome {
            bottom_bar(s, t, clip, next)
        } else {
            el().w(0.0)
        })
        // 9. Transient reads.
        .child(if let Some((label, value)) = flash {
            el().absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .justify_end()
                .items_center()
                .pb(150.0)
                .child(
                    el().padding(10.0)
                        .px(18.0)
                        .radius(PILL)
                        .fill(Color::BLACK.alpha(0.72))
                        .border(1.0, Color::WHITE.alpha(0.12))
                        .child(
                            text(format!("{label} {value}"))
                                .font(TextStyle::new(13.0, 600.0))
                                .color(t.text),
                        ),
                )
        } else {
            el().w(0.0)
        })
        .child(if show_vol {
            el().absolute(0.0, 0.0).w_full().h_full().center().child(
                col()
                    .gap(14.0)
                    .items_center()
                    .padding(20.0)
                    .px(28.0)
                    .radius(RADIUS)
                    .fill(Color::BLACK.alpha(0.72))
                    .border(1.0, Color::WHITE.alpha(0.12))
                    .child(
                        icon(
                            if s.player.muted || s.player.volume == 0.0 {
                                IconName::Mute
                            } else {
                                IconName::Volume
                            },
                            64.0,
                        )
                        .color(t.text),
                    )
                    .child(
                        el().w(104.0)
                            .h(4.0)
                            .radius(2.0)
                            .fill(t.text.alpha(0.24))
                            .child(
                                el().h(4.0)
                                    .radius(2.0)
                                    .fill(t.text)
                                    .w_frac(if s.player.muted { 0.0 } else { s.player.volume }),
                            ),
                    ),
            )
        } else {
            el().w(0.0)
        })
        // 10. Locked layer.
        .child(if s.player.locked && failed.is_none() {
            locked_layer(s, t, progress, time, duration)
        } else {
            el().w(0.0)
        })
        // 11. One panel at a time.
        .child(panel_view(s, t))
}

fn locked_layer(s: &App, t: Theme, progress: f32, time: f64, duration: f64) -> El {
    let _ = s;
    col()
        .key("player-locked")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .justify_between()
        .padding(40.0)
        .fill(Color::BLACK.alpha(0.28))
        .on_press(|s: &mut App| s.player.set_locked(false))
        .child(el().h(24.0))
        .child(
            col()
                .center()
                .gap(10.0)
                .child(
                    el().size(64.0, 64.0)
                        .radius(32.0)
                        .center()
                        .fill(Color::BLACK.alpha(0.6))
                        .border(1.0, Color::WHITE.alpha(0.14))
                        .hover_fill(Color::BLACK.alpha(0.75))
                        .on_press(|s: &mut App| s.player.set_locked(false))
                        .child(icon(IconName::Lock, 30.0).color(t.text)),
                )
                .child(
                    text("Tap to unlock")
                        .font(TextStyle::new(12.5, 400.0))
                        .color(t.text.alpha(0.84)),
                ),
        )
        .child(
            col()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(
                    el().w_full()
                        .h(3.0)
                        .radius(2.0)
                        .fill(t.text.alpha(0.22))
                        .child(
                            el().h(3.0)
                                .radius(2.0)
                                .fill(t.accent)
                                .w_frac(progress.clamp(0.0, 1.0)),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .child(
                            text(fmt_time(time))
                                .font(TextStyle::new(11.5, 500.0))
                                .color(t.text.alpha(0.8)),
                        )
                        .child(
                            text(fmt_time(duration))
                                .font(TextStyle::new(11.5, 500.0))
                                .color(t.text.alpha(0.8)),
                        ),
                ),
        )
}

// ---------------------------------------------------------------------------
// Poll, keys and setup
// ---------------------------------------------------------------------------

/// Settles playback state once per frame; requests wakes while the clip runs.
pub fn poll(s: &mut App, now: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    s.player.clock = now;

    if std::mem::take(&mut s.player.pending_close) {
        s.player.generation = None;
        if let Some(core) = &s.core {
            core.player_close();
        }
        changed = true;
    }

    let Some((time, duration, playing, seeking, started, state, cue)) =
        s.player.clip.as_ref().map(|clip| {
            (
                clip.time(),
                clip.duration().unwrap_or(0.0),
                clip.is_playing(),
                clip.is_seeking(),
                clip.presented_time().is_some() || clip.duration().is_some_and(|d| d > 0.0),
                clip.state(),
                clip.active_text_cue(),
            )
        })
    else {
        return changed;
    };

    // The Rune player owns the clock; the core owns the session it saves.
    if let Some(core) = &s.core {
        core.player_progress(time, duration, !playing, false);
    }

    if (time - s.player.last_time).abs() > 1e-3 || playing != s.player.last_playing {
        s.player.last_time = time;
        s.player.last_playing = playing;
        changed = true;
    }

    if cue != s.player.last_cue {
        s.player.cue_log.push((time, cue.clone()));
        if s.player.cue_log.len() > 240 {
            s.player.cue_log.remove(0);
        }
        s.player.last_cue = cue;
        changed = true;
    }

    let buffering = matches!(state, ClipState::Loading) && started;
    if buffering {
        let since = *s.player.buffering_since.get_or_insert(now);
        if !s.player.stuck && now - since > 20.0 {
            s.player.stuck = true;
            changed = true;
        }
        tx.wake_after(Duration::from_millis(120));
    } else if s.player.buffering_since.take().is_some() {
        s.player.stuck = false;
        changed = true;
    }

    let waiting = matches!(state, ClipState::Loading) && !started;
    let ended = matches!(state, ClipState::Ended);
    let failed = matches!(state, ClipState::Failed(_)) || s.player.error.is_some();
    let panel_open = s.player.panel != Panel::None;
    let hold_chrome = waiting
        || buffering
        || ended
        || failed
        || panel_open
        || s.player.locked
        || s.player.over_chrome
        || s.player.scrub_target.is_some();

    if s.player.hud && !hold_chrome {
        if now - s.player.last_act >= AUTO_HIDE {
            s.player.hud = false;
            s.player.over_chrome = false;
            changed = true;
        } else {
            tx.wake_after(Duration::from_millis(120));
        }
    }

    if s.player.flash_until > now || s.player.vol_until > now {
        tx.wake_after(Duration::from_millis(120));
    }

    if waiting {
        tx.wake_after(Duration::from_millis(120));
    }
    if playing || seeking || buffering {
        tx.wake_after(Duration::from_millis(33));
    }
    changed
}

pub fn on_key(s: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    if s.route != Route::Player || s.player.clip.is_none() {
        return false;
    }
    let clock = tx.clock();
    if s.player.locked {
        if matches!(event.key, Key::Escape) {
            s.player.set_locked(false);
            s.player.note_activity(clock);
            return true;
        }
        return false;
    }
    if s.player.panel != Panel::None && !matches!(event.key, Key::Escape) {
        return false;
    }
    match &event.key {
        Key::Text(t) if t == " " || t == "k" || t == "K" => s.player.toggle(),
        Key::Text(t) if t == "m" || t == "M" => s.player.toggle_mute(),
        Key::Text(t) if t == "f" || t == "F" => {
            s.player.fullscreen = !s.player.fullscreen;
            tx.set_full_screen(s.player.fullscreen);
        }
        Key::Text(t) if t == "p" || t == "P" => s.player.cycle_fit(),
        Key::Text(t) if t == "+" || t == "=" => {
            let at = SPEEDS
                .iter()
                .position(|rate| (rate - s.player.speed).abs() < 0.01)
                .unwrap_or(2);
            s.player.set_speed(SPEEDS[(at + 1).min(SPEEDS.len() - 1)]);
        }
        Key::Text(t) if t == "-" || t == "_" => {
            let at = SPEEDS
                .iter()
                .position(|rate| (rate - s.player.speed).abs() < 0.01)
                .unwrap_or(2);
            s.player.set_speed(SPEEDS[at.saturating_sub(1)]);
        }
        Key::Text(t) if t == "i" || t == "I" => s.player.open_panel(Panel::Info),
        Key::Text(t) if t == "?" => s.player.open_panel(Panel::Keys),
        Key::Text(t) if t == "0" => {
            if let Some(clip) = &s.player.clip {
                clip.seek(0.0);
            }
        }
        Key::Text(t) if t == "n" || t == "N" => {
            let Some(next) = next_episode(s) else {
                return false;
            };
            let (season, number, title) = (next.season, next.number, next.title.clone());
            go_to_episode(s, season, number, title);
        }
        Key::Left => s
            .player
            .seek_by(-(if event.mods.shift { 60.0 } else { 5.0 })),
        Key::Right => s.player.seek_by(if event.mods.shift { 60.0 } else { 5.0 }),
        Key::Text(t) if t == "j" || t == "J" => s.player.seek_by(-10.0),
        Key::Text(t) if t == "l" || t == "L" => s.player.seek_by(10.0),
        Key::Up => s.player.set_volume(s.player.volume + 0.05),
        Key::Down => s.player.set_volume(s.player.volume - 0.05),
        Key::Escape => {
            if s.player.panel != Panel::None {
                s.player.close_panel();
            } else if next_episode(s).is_some()
                && !s.player.next_off
                && s.player
                    .clip
                    .as_ref()
                    .map(|clip| {
                        let d = clip.duration().unwrap_or(0.0);
                        d > 60.0 && clip.time() >= d - 45.0
                    })
                    .unwrap_or(false)
            {
                s.player.next_off = true;
            } else if s.player.fullscreen {
                s.player.fullscreen = false;
                tx.set_full_screen(false);
            } else {
                s.player.hud = false;
            }
        }
        _ => return false,
    }
    s.player.note_activity(clock);
    true
}

pub fn setup(s: &mut App, waker: Waker) {
    s.player.waker = Some(waker.clone());
    if let Some(clip) = &s.player.clip {
        clip.set_waker(waker);
    }
}
