//! Full-window native playback with the Duvy HUD.

use std::path::PathBuf;
use std::time::Duration;

use duvy_core::DuvyCore;
use duvy_core::models::PlaybackSession;
use rune::tok::motion;
use rune::{
    Cx, Drag, El, FileDialogOptions, Key, KeyEvent, Phase, Player, SurfaceFit, TextStyle, Tx,
    Waker, col, el, row, text,
};

use crate::components::icons::{IconName, icon};
use crate::components::ui::icon_button;
use crate::state::App;
use crate::theme::{PILL, RADIUS, Theme};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Panel {
    #[default]
    None,
    Tracks,
    Speed,
    Fit,
    Info,
}

pub struct PlayerState {
    pub clip: Option<Player>,
    pub title: String,
    pub line: String,
    pub hud: bool,
    pub panel: Panel,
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
}

impl Default for PlayerState {
    fn default() -> Self {
        PlayerState {
            clip: None,
            title: String::new(),
            line: String::new(),
            hud: true,
            panel: Panel::None,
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
        let clip = Player::file(path);
        self.apply(clip, name, "Local file".into());
    }

    pub fn open_url(&mut self, url: String, title: String, line: String) {
        let clip = Player::url(url.clone());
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
        self.open_url(url, title, line);
        self.generation = Some(core.player_open(session, self.title.clone()));
    }

    fn apply(&mut self, clip: Player, title: String, line: String) {
        if let Some(waker) = &self.waker {
            clip.set_waker(waker.clone());
        }
        clip.set_volume(self.volume);
        clip.set_muted(self.muted);
        clip.play();
        self.title = title;
        self.line = line;
        self.error = None;
        self.hud = true;
        self.panel = Panel::None;
        self.last_time = 0.0;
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
        if self.fit == 0 {
            SurfaceFit::Fit
        } else {
            SurfaceFit::Fill
        }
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
        .child(crate::components::icons::logo_mark(64.0))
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

fn scrub_bar(s: &App, t: Theme, clip: &Player) -> El {
    let duration = clip.duration().filter(|d| *d > 0.0).unwrap_or(0.0);
    let shown = s
        .player
        .scrub_target
        .unwrap_or_else(|| clip.time())
        .clamp(0.0, duration.max(0.0));
    let progress = if duration > 0.0 {
        (shown / duration) as f32
    } else {
        0.0
    };
    el().key("scrub")
        .w_full()
        .h(18.0)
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
                    clip.seek(if d.cancelled() { clip.time() } else { target });
                }
            }
        })
        .child(
            col()
                .w_full()
                .h_full()
                .justify_center()
                .child(el().w_full().h(4.0).radius(2.0).fill(t.text.alpha(0.22))),
        )
        .child(
            el().absolute(0.0, 7.0)
                .h(4.0)
                .radius(2.0)
                .fill(t.text)
                .w_frac(progress.clamp(0.0, 1.0)),
        )
}

fn volume_control(s: &App, t: Theme) -> El {
    let muted = s.player.muted;
    let volume = s.player.volume;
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
            |s, _| {
                s.player.muted = !s.player.muted;
                if let Some(clip) = &s.player.clip {
                    clip.set_muted(s.player.muted);
                }
            },
        ))
        .child(
            el().key("volume")
                .w(110.0)
                .h(16.0)
                .role("slider")
                .label("Volume")
                .range_value(volume as f64, 0.0, 1.0)
                .on_set_value(|s: &mut App, value, _| {
                    s.player.volume = value as f32;
                    s.player.muted = false;
                    if let Some(clip) = &s.player.clip {
                        clip.set_volume(value as f32);
                        clip.set_muted(false);
                    }
                })
                .on_layout_tx(|s: &mut App, rect: [f32; 4], _| s.player.volume_width = rect[2])
                .on_drag(|s: &mut App, d: &mut Drag, tx: &mut Tx| {
                    let width = s.player.volume_width.max(1.0);
                    let value = (d.x / width).clamp(0.0, 1.0);
                    s.player.volume = value;
                    s.player.muted = false;
                    if let Some(clip) = &s.player.clip {
                        clip.set_volume(value);
                        clip.set_muted(false);
                    }
                    tx.instant();
                })
                .child(
                    col()
                        .w_full()
                        .h_full()
                        .justify_center()
                        .child(el().w_full().h(4.0).radius(2.0).fill(t.text.alpha(0.22))),
                )
                .child(
                    el().absolute(0.0, 6.0)
                        .h(4.0)
                        .radius(2.0)
                        .fill(t.text)
                        .w_frac(if muted { 0.0 } else { volume }),
                ),
        )
}

fn panel(s: &App, t: Theme) -> El {
    let content = match s.player.panel {
        Panel::None => return col().w(0.0),
        Panel::Tracks => {
            let cues = s
                .player
                .clip
                .as_ref()
                .and_then(|clip| clip.active_text_cue())
                .unwrap_or_default();
            col()
                .gap(8.0)
                .child(
                    text("Subtitles")
                        .font(TextStyle::new(16.0, 600.0))
                        .color(t.text),
                )
                .child(
                    text(if cues.is_empty() {
                        "No active subtitle track."
                    } else {
                        cues.as_str()
                    })
                    .font(TextStyle::new(13.0, 400.0))
                    .color(t.muted),
                )
        }
        Panel::Speed => col()
            .gap(6.0)
            .child(
                text("Speed")
                    .font(TextStyle::new(16.0, 600.0))
                    .color(t.text),
            )
            .children([0.5, 0.75, 1.0, 1.25, 1.5, 2.0].into_iter().map(|rate| {
                let active = (s.player.speed - rate as f32).abs() < 0.01;
                el().key(format!("speed-{rate}"))
                    .padding(8.0)
                    .px(10.0)
                    .radius(6.0)
                    .fill(if active {
                        t.text.alpha(0.12)
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .hover_fill(t.text.alpha(0.08))
                    .on_press(move |s: &mut App| {
                        s.player.speed = rate as f32;
                        if let Some(clip) = &s.player.clip {
                            clip.set_rate(rate as f32);
                        }
                    })
                    .child(
                        text(format!("{rate}x"))
                            .font(TextStyle::new(13.0, 500.0))
                            .color(if active { t.text } else { t.muted }),
                    )
            })),
        Panel::Fit => col()
            .gap(6.0)
            .child(
                text("Aspect")
                    .font(TextStyle::new(16.0, 600.0))
                    .color(t.text),
            )
            .children(["Fit", "Fill"].into_iter().enumerate().map(|(i, label)| {
                let active = s.player.fit == i;
                el().key(label.to_string())
                    .padding(8.0)
                    .px(10.0)
                    .radius(6.0)
                    .fill(if active {
                        t.text.alpha(0.12)
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .hover_fill(t.text.alpha(0.08))
                    .on_press(move |s: &mut App| s.player.fit = i)
                    .child(
                        text(label)
                            .font(TextStyle::new(13.0, 500.0))
                            .color(if active { t.text } else { t.muted }),
                    )
            })),
        Panel::Info => {
            let (duration, size) = match &s.player.clip {
                Some(clip) => (clip.duration().unwrap_or(0.0), clip.natural_size()),
                None => (0.0, None),
            };
            col()
                .gap(6.0)
                .child(
                    text("Stream info")
                        .font(TextStyle::new(16.0, 600.0))
                        .color(t.text),
                )
                .child(
                    text(format!("Title: {}", s.player.title))
                        .font(TextStyle::new(13.0, 400.0))
                        .color(t.muted),
                )
                .child(
                    text(format!("Source: {}", s.player.line))
                        .font(TextStyle::new(13.0, 400.0))
                        .color(t.muted),
                )
                .child(
                    text(format!("Duration: {}", fmt_time(duration)))
                        .font(TextStyle::new(13.0, 400.0))
                        .color(t.muted),
                )
                .child(
                    text(match size {
                        Some((w, h)) => format!("Resolution: {w}x{h}"),
                        None => "Resolution: unknown".into(),
                    })
                    .font(TextStyle::new(13.0, 400.0))
                    .color(t.muted),
                )
        }
    };
    col()
        .key("panel")
        .w(280.0)
        .gap(10.0)
        .padding(16.0)
        .radius(RADIUS)
        .fill(rune::Color::BLACK.alpha(0.82))
        .border(1.0, t.line_strong)
        .child(content)
}

fn hud(s: &App, t: Theme, clip: &Player) -> El {
    let duration = clip.duration().unwrap_or(0.0);
    let shown = s.player.scrub_target.unwrap_or_else(|| clip.time());
    let playing = clip.is_playing();
    col()
        .key("hud")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .justify_between()
        .child(
            row()
                .w_full()
                .padding(24.0)
                .items_center()
                .gap(12.0)
                .linear_gradient(
                    180.0,
                    [
                        (0.0, rune::Color::BLACK.alpha(0.72)),
                        (1.0, rune::Color::TRANSPARENT),
                    ],
                )
                .window_drag()
                .child(icon_button(IconName::Back, "Back", |s, _| {
                    s.player.close();
                    s.go_back();
                }))
                .child(
                    col()
                        .gap(2.0)
                        .grow(1.0)
                        .child(
                            text(s.player.title.clone())
                                .font(TextStyle::new(17.0, 600.0))
                                .color(t.text)
                                .max_lines(1),
                        )
                        .child(
                            text(s.player.line.clone())
                                .font(TextStyle::new(12.0, 400.0))
                                .color(t.text.alpha(0.7))
                                .max_lines(1),
                        ),
                )
                .child(round_button(
                    t,
                    IconName::Info,
                    "Stream info",
                    36.0,
                    |s, _| {
                        s.player.panel = if s.player.panel == Panel::Info {
                            Panel::None
                        } else {
                            Panel::Info
                        }
                    },
                ))
                .child(icon_button(IconName::Sliders, "Settings", |_, _| {})),
        )
        .child(if !playing {
            el().absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .center()
                .child(round_button(t, IconName::Play, "Play", 76.0, |s, _| {
                    s.player.toggle()
                }))
        } else {
            el().w(0.0)
        })
        .child(
            col()
                .w_full()
                .gap(6.0)
                .padding(24.0)
                .pt(48.0)
                .linear_gradient(
                    0.0,
                    [
                        (0.0, rune::Color::TRANSPARENT),
                        (1.0, rune::Color::BLACK.alpha(0.82)),
                    ],
                )
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .gap(12.0)
                        .child(
                            text(fmt_time(shown))
                                .font(TextStyle::new(12.0, 500.0))
                                .color(t.text.alpha(0.8)),
                        )
                        .child(el().grow(1.0).child(scrub_bar(s, t, clip)))
                        .child(
                            text(fmt_time(duration))
                                .font(TextStyle::new(12.0, 500.0))
                                .color(t.text.alpha(0.8)),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .gap(4.0)
                        .child(round_button(
                            t,
                            IconName::Replay10,
                            "Back 10 seconds",
                            40.0,
                            |s, _| s.player.seek_by(-10.0),
                        ))
                        .child(round_button(
                            t,
                            if playing {
                                IconName::Pause
                            } else {
                                IconName::Play
                            },
                            if playing { "Pause" } else { "Play" },
                            44.0,
                            |s, _| s.player.toggle(),
                        ))
                        .child(round_button(
                            t,
                            IconName::Next,
                            "Forward 10 seconds",
                            40.0,
                            |s, _| s.player.seek_by(10.0),
                        ))
                        .child(volume_control(s, t))
                        .child(el().grow(1.0))
                        .child(round_button(
                            t,
                            IconName::Subtitle,
                            "Subtitles",
                            40.0,
                            |s, _| {
                                s.player.panel = if s.player.panel == Panel::Tracks {
                                    Panel::None
                                } else {
                                    Panel::Tracks
                                }
                            },
                        ))
                        .child(round_button(t, IconName::Speed, "Speed", 40.0, |s, _| {
                            s.player.panel = if s.player.panel == Panel::Speed {
                                Panel::None
                            } else {
                                Panel::Speed
                            }
                        }))
                        .child(round_button(t, IconName::Aspect, "Aspect", 40.0, |s, _| {
                            s.player.panel = if s.player.panel == Panel::Fit {
                                Panel::None
                            } else {
                                Panel::Fit
                            }
                        }))
                        .child(round_button(
                            t,
                            if s.player.fullscreen {
                                IconName::Compress
                            } else {
                                IconName::Expand
                            },
                            "Full screen",
                            40.0,
                            |s, tx| {
                                s.player.fullscreen = !s.player.fullscreen;
                                tx.set_full_screen(s.player.fullscreen);
                            },
                        )),
                ),
        )
}

pub fn view(s: &App, cx: &mut Cx<App>) -> El {
    let t = s.theme;
    let Some(clip) = &s.player.clip else {
        return start_screen(s, cx);
    };
    el().key("player")
        .w_full()
        .h_full()
        .fill(rune::Color::BLACK)
        .child(
            el().absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .video(clip, s.player.fit_mode()),
        )
        .child(
            el().key("hud-layer")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .on_hover_change(|s: &mut App, inside, _| s.player.hud = inside)
                .child(if s.player.hud {
                    hud(s, t, clip)
                } else {
                    el().w(0.0)
                }),
        )
        .child(el().absolute(24.0, 24.0).on_press(|_: &mut App| {}).child(
            if s.player.panel != Panel::None {
                panel(s, t)
            } else {
                el().w(0.0)
            },
        ))
}

/// Settles playback state once per frame; requests wakes while the clip runs.
pub fn poll(s: &mut App, now: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    if std::mem::take(&mut s.player.pending_close) {
        s.player.generation = None;
        if let Some(core) = &s.core {
            core.player_close();
        }
        changed = true;
    }
    let Some(clip) = &s.player.clip else {
        return changed;
    };
    let time = clip.time();
    let duration = clip.duration().unwrap_or(0.0);
    let playing = clip.is_playing();
    let seeking = clip.is_seeking();
    // The Rune player owns the clock; the core owns the session it saves.
    if let Some(core) = &s.core {
        core.player_progress(time, duration, !playing, false);
    }
    if (time - s.player.last_time).abs() > 1e-3 || playing != s.player.last_playing {
        s.player.last_time = time;
        s.player.last_playing = playing;
        changed = true;
    }
    if playing || seeking {
        tx.wake_after(Duration::from_millis(33));
    }
    let _ = now;
    changed
}

pub fn on_key(s: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    if s.route != crate::route::Route::Player || s.player.clip.is_none() {
        return false;
    }
    match &event.key {
        Key::Text(t) if t == " " => s.player.toggle(),
        Key::Text(t) if t == "m" => {
            s.player.muted = !s.player.muted;
            if let Some(clip) = &s.player.clip {
                clip.set_muted(s.player.muted);
            }
        }
        Key::Text(t) if t == "f" => {
            s.player.fullscreen = !s.player.fullscreen;
            tx.set_full_screen(s.player.fullscreen);
        }
        Key::Text(t) if t == "k" => s.player.toggle(),
        Key::Left => s.player.seek_by(-5.0),
        Key::Right => s.player.seek_by(5.0),
        Key::Up => {
            s.player.volume = (s.player.volume + 0.05).min(1.0);
            if let Some(clip) = &s.player.clip {
                clip.set_volume(s.player.volume);
            }
        }
        Key::Down => {
            s.player.volume = (s.player.volume - 0.05).max(0.0);
            if let Some(clip) = &s.player.clip {
                clip.set_volume(s.player.volume);
            }
        }
        Key::Escape => {
            if s.player.panel != Panel::None {
                s.player.panel = Panel::None;
            } else if s.player.fullscreen {
                s.player.fullscreen = false;
                tx.set_full_screen(false);
            } else {
                s.player.close();
                s.go_back();
            }
        }
        _ => return false,
    }
    true
}

pub fn setup(s: &mut App, waker: Waker) {
    s.player.waker = Some(waker.clone());
    if let Some(clip) = &s.player.clip {
        clip.set_waker(waker);
    }
}
