//! First-run onboarding: welcome, addons, playback, privacy, appearance, finish.

use std::time::Duration;

use duvy_core::Job;
use duvy_core::settings::Settings;
use rune::tok::motion;
use rune::{Cx, El, TextStyle, Tx, col, el, row, text};

use crate::components::icons::{IconName, icon, logo_mark};
use crate::components::ui::{ButtonKind, button, switch};
use crate::route::Route;
use crate::state::{App, ToastTone};
use crate::theme::{Accent, RADIUS, RADIUS_LG, RADIUS_SM, Theme};

const STAGE_W: f32 = 620.0;

const ACCENTS: [Accent; 5] = [
    Accent::Mono,
    Accent::Ember,
    Accent::Violet,
    Accent::Mint,
    Accent::Rose,
];

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Step {
    #[default]
    Welcome,
    Addons,
    Playback,
    Privacy,
    Appearance,
    Finish,
}

impl Step {
    const ALL: [Step; 6] = [
        Step::Welcome,
        Step::Addons,
        Step::Playback,
        Step::Privacy,
        Step::Appearance,
        Step::Finish,
    ];

    fn index(self) -> usize {
        Step::ALL.iter().position(|step| *step == self).unwrap_or(0)
    }

    fn next(self) -> Step {
        match self {
            Step::Welcome => Step::Addons,
            Step::Addons => Step::Playback,
            Step::Playback => Step::Privacy,
            Step::Privacy => Step::Appearance,
            Step::Appearance => Step::Finish,
            Step::Finish => Step::Finish,
        }
    }

    fn back(self) -> Step {
        match self {
            Step::Welcome => Step::Welcome,
            Step::Addons => Step::Welcome,
            Step::Playback => Step::Addons,
            Step::Privacy => Step::Playback,
            Step::Appearance => Step::Privacy,
            Step::Finish => Step::Appearance,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Step::Welcome => "Welcome",
            Step::Addons => "Bring your own addons",
            Step::Playback => "Pick up where you left off",
            Step::Privacy => "Your data stays yours",
            Step::Appearance => "Make it yours",
            Step::Finish => "You're all set",
        }
    }

    fn lede(self) -> &'static str {
        match self {
            Step::Welcome => {
                "Your addons, library and resume points, in one window. A few choices now, then you're watching."
            }
            Step::Addons => {
                "Duvy works best with a catalog addon. Install the default now, add more later from Settings."
            }
            Step::Playback => "Small defaults that make the next episode feel seamless.",
            Step::Privacy => "Duvy works without an account. Sharing is opt-in and off by default.",
            Step::Appearance => "Pick an accent. Everything in the app follows it.",
            Step::Finish => "Everything is ready. You can change any of this later in Settings.",
        }
    }
}

pub struct OnboardingState {
    pub step: Step,
    pub cinemeta: bool,
    pub autoplay_next: bool,
    pub resume: bool,
    pub subtitles: bool,
    pub telemetry: bool,
    pub crash_reports: bool,
    pub accent: Accent,
    adopted: bool,
    settings_job: Option<Job<Settings>>,
}

impl Default for OnboardingState {
    fn default() -> Self {
        Self {
            step: Step::Welcome,
            cinemeta: true,
            autoplay_next: true,
            resume: true,
            subtitles: false,
            telemetry: false,
            crash_reports: false,
            accent: Accent::Mono,
            adopted: false,
            settings_job: None,
        }
    }
}

fn next(s: &mut App) {
    s.onboarding.step = s.onboarding.step.next();
}

fn back(s: &mut App) {
    s.onboarding.step = s.onboarding.step.back();
}

fn finish(s: &mut App) {
    let job = s
        .core
        .as_ref()
        .map(|core| core.settings_set(serde_json::json!({ "onboarded": true })));
    s.onboarding.settings_job = job;
    s.onboarded = true;
    s.navigate(Route::Home);
}

/// Adopts the stored accent once and settles the finish write.
pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let mut changed = false;
    if let Some(mut job) = s.onboarding.settings_job.take() {
        match job.poll() {
            Some(Ok(_)) => changed = true,
            Some(Err(error)) => {
                s.toast(ToastTone::Error, format!("Setup not saved: {error}"));
                changed = true;
            }
            None => {
                s.onboarding.settings_job = Some(job);
                tx.wake_after(Duration::from_millis(100));
            }
        }
    }
    if !s.onboarded && !s.onboarding.adopted {
        let stored = s.core.as_ref().map(|core| core.settings_get());
        if let Some(settings) = stored {
            let accent = Accent::from_name(&settings.accent);
            s.onboarding.accent = accent;
            s.set_accent(accent);
            s.onboarding.adopted = true;
            changed = true;
        }
    }
    changed
}

fn accent_title(accent: Accent) -> &'static str {
    match accent {
        Accent::Mono => "Mono",
        Accent::Ember => "Ember",
        Accent::Violet => "Violet",
        Accent::Mint => "Mint",
        Accent::Rose => "Rose",
    }
}

fn progress(s: &App, step: Step) -> El {
    let t = s.theme;
    let current = step.index();
    row()
        .key("ob-progress")
        .w_full()
        .items_center()
        .gap(8.0)
        .children(Step::ALL.into_iter().enumerate().map(|(i, _)| {
            el().key(format!("ob-progress-{i}"))
                .h(3.0)
                .grow(1.0)
                .radius(2.0)
                .fill(if i <= current {
                    t.accent
                } else {
                    t.text.alpha(0.12)
                })
        }))
        .child(
            text(format!("{} / {}", current + 1, Step::ALL.len()))
                .font(TextStyle::new(12.0, 500.0))
                .color(t.faint),
        )
}

fn lede(s: &App, step: Step) -> El {
    let t = s.theme;
    text(step.lede())
        .font(TextStyle::new(15.5, 400.0).lh(24.0))
        .color(t.muted)
        .max_w(520.0)
        .wrap()
}

fn header(s: &App, step: Step) -> El {
    let t = s.theme;
    if step == Step::Welcome {
        return col()
            .key("ob-head")
            .gap(14.0)
            .child(logo_mark(60.0).color(t.accent))
            .child(
                text("Duvy")
                    .font(TextStyle::new(62.0, 700.0).tracking(-1.8))
                    .color(t.text),
            )
            .child(lede(s, step));
    }
    col()
        .key("ob-head")
        .gap(10.0)
        .child(
            row()
                .items_center()
                .gap(8.0)
                .child(logo_mark(18.0).color(t.accent))
                .child(
                    text("Duvy")
                        .font(TextStyle::new(13.5, 600.0))
                        .color(t.muted),
                ),
        )
        .child(
            text(step.title())
                .font(TextStyle::new(32.0, 700.0).tracking(-0.8))
                .color(t.text),
        )
        .child(lede(s, step))
}

fn toggle_card(
    s: &App,
    key: &str,
    label: &str,
    note: &str,
    on: bool,
    flip: impl Fn(&mut App) + 'static,
) -> El {
    let t = s.theme;
    col()
        .key(key.to_string())
        .w_full()
        .padding(4.0)
        .radius(RADIUS)
        .fill(t.surface_2)
        .border(1.0, t.line)
        .child(switch(t, &format!("{key}-switch"), label, on, flip))
        .child(
            text(note.to_string())
                .font(TextStyle::new(12.5, 400.0))
                .color(t.faint)
                .px(8.0)
                .pb(8.0)
                .wrap(),
        )
}

fn addons(s: &App) -> El {
    let t = s.theme;
    col()
        .key("ob-addons")
        .w_full()
        .gap(10.0)
        .child(toggle_card(
            s,
            "addon-cinemeta",
            "Cinemeta",
            "Catalogs, posters and episode metadata from IMDb.",
            s.onboarding.cinemeta,
            |s: &mut App| s.onboarding.cinemeta = !s.onboarding.cinemeta,
        ))
        .child(
            text("More addons live in Settings, under Addons.")
                .font(TextStyle::new(12.5, 400.0))
                .color(t.faint),
        )
}

fn playback(s: &App) -> El {
    col()
        .key("ob-playback")
        .w_full()
        .gap(10.0)
        .child(toggle_card(
            s,
            "playback-autoplay",
            "Autoplay the next episode",
            "Start the next one when an episode ends.",
            s.onboarding.autoplay_next,
            |s: &mut App| s.onboarding.autoplay_next = !s.onboarding.autoplay_next,
        ))
        .child(toggle_card(
            s,
            "playback-resume",
            "Resume where I left off",
            "Keep my place across sessions and devices.",
            s.onboarding.resume,
            |s: &mut App| s.onboarding.resume = !s.onboarding.resume,
        ))
        .child(toggle_card(
            s,
            "playback-subtitles",
            "Subtitles on by default",
            "Show the last chosen track when one exists.",
            s.onboarding.subtitles,
            |s: &mut App| s.onboarding.subtitles = !s.onboarding.subtitles,
        ))
}

fn privacy(s: &App) -> El {
    let t = s.theme;
    col()
        .key("ob-privacy")
        .w_full()
        .gap(10.0)
        .child(toggle_card(
            s,
            "privacy-telemetry",
            "Share anonymous usage data",
            "Which screens open and how long a session lasts, so the app can be shaped around it.",
            s.onboarding.telemetry,
            |s: &mut App| s.onboarding.telemetry = !s.onboarding.telemetry,
        ))
        .child(toggle_card(
            s,
            "privacy-crash",
            "Send crash reports",
            "A stack trace when something breaks, so it can be fixed.",
            s.onboarding.crash_reports,
            |s: &mut App| s.onboarding.crash_reports = !s.onboarding.crash_reports,
        ))
        .child(
            text("Both are off unless you turn them on.")
                .font(TextStyle::new(12.5, 400.0))
                .color(t.faint),
        )
}

fn appearance(s: &App) -> El {
    let t = s.theme;
    let current = s.onboarding.accent;
    col()
        .key("ob-appearance")
        .w_full()
        .gap(16.0)
        .child(
            row()
                .key("ob-accents")
                .items_center()
                .gap(12.0)
                .children(ACCENTS.into_iter().map(move |accent| {
                    let selected = accent == current;
                    el().key(format!("accent-{}", accent.name()))
                        .role("radio")
                        .label(accent_title(accent))
                        .checked(selected)
                        .focusable(true)
                        .size(40.0, 40.0)
                        .radius(20.0)
                        .center()
                        .border(
                            2.0,
                            if selected {
                                t.text
                            } else {
                                rune::Color::TRANSPARENT
                            },
                        )
                        .motion(motion::SNAPPY)
                        .on_press(move |s: &mut App| {
                            s.onboarding.accent = accent;
                            s.set_accent(accent);
                        })
                        .child(
                            el().size(28.0, 28.0)
                                .radius(14.0)
                                .fill(Theme::new(accent).accent),
                        )
                })),
        )
        .child(
            text(format!("{} accent", accent_title(current)))
                .font(TextStyle::new(13.0, 500.0))
                .color(t.muted),
        )
        .child(
            row()
                .w_full()
                .items_center()
                .gap(10.0)
                .padding(14.0)
                .radius(RADIUS)
                .fill(t.surface_2)
                .border(1.0, t.line)
                .child(el().size(8.0, 8.0).radius(4.0).fill(t.accent))
                .child(
                    text("Continue watching")
                        .font(TextStyle::new(13.5, 500.0))
                        .color(t.text),
                )
                .child(el().grow(1.0))
                .child(
                    el().padding(8.0)
                        .px(12.0)
                        .radius(RADIUS_SM)
                        .fill(t.accent)
                        .child(
                            text("Play")
                                .font(TextStyle::new(13.0, 600.0))
                                .color(t.accent_ink),
                        ),
                ),
        )
}

fn summary_row(t: Theme, label: &str, value: &str, on: bool) -> El {
    row()
        .w_full()
        .items_center()
        .justify_between()
        .padding(10.0)
        .px(12.0)
        .radius(RADIUS_SM)
        .fill(t.surface_2)
        .child(
            text(label.to_string())
                .font(TextStyle::new(13.5, 500.0))
                .color(t.text),
        )
        .child(
            row()
                .items_center()
                .gap(6.0)
                .child(
                    icon(if on { IconName::Check } else { IconName::X }, 14.0).color(if on {
                        t.good
                    } else {
                        t.faint
                    }),
                )
                .child(
                    text(value.to_string())
                        .font(TextStyle::new(12.5, 400.0))
                        .color(t.muted),
                ),
        )
}

fn finish_summary(s: &App) -> El {
    let t = s.theme;
    let st = &s.onboarding;
    let sharing = st.telemetry || st.crash_reports;
    col()
        .key("ob-summary")
        .w_full()
        .gap(8.0)
        .child(summary_row(
            t,
            "Catalog addon",
            if st.cinemeta { "Cinemeta" } else { "Skipped" },
            st.cinemeta,
        ))
        .child(summary_row(
            t,
            "Playback",
            if st.resume { "Resume on" } else { "Resume off" },
            st.resume,
        ))
        .child(summary_row(
            t,
            "Privacy",
            if sharing { "Sharing on" } else { "Sharing off" },
            !sharing,
        ))
}

fn body(s: &App, step: Step) -> Option<El> {
    match step {
        Step::Welcome => None,
        Step::Addons => Some(addons(s)),
        Step::Playback => Some(playback(s)),
        Step::Privacy => Some(privacy(s)),
        Step::Appearance => Some(appearance(s)),
        Step::Finish => Some(finish_summary(s)),
    }
}

fn actions(s: &App, step: Step) -> El {
    let t = s.theme;
    let mut left = row().items_center().gap(8.0);
    if step != Step::Welcome {
        left = left.child(button(
            t,
            "Back",
            ButtonKind::Text,
            Some(IconName::Back),
            back,
        ));
    }
    let mut right = row().items_center().gap(16.0);
    if step != Step::Finish {
        right = right.child(button(t, "Skip", ButtonKind::Text, None, finish));
    }
    right = right.child(match step {
        Step::Welcome => button(t, "Get started", ButtonKind::Primary, None, next),
        Step::Finish => button(t, "Start watching", ButtonKind::Primary, None, finish),
        _ => button(t, "Next", ButtonKind::Primary, None, next),
    });
    row()
        .key("ob-actions")
        .w_full()
        .items_center()
        .justify_between()
        .child(left)
        .child(right)
}

fn card(s: &App, step: Step) -> El {
    let t = s.theme;
    let mut c = col()
        .key("ob-card")
        .w_full()
        .gap(24.0)
        .padding(32.0)
        .radius(RADIUS_LG)
        .fill(t.surface)
        .border(1.0, t.line)
        .child(progress(s, step))
        .child(header(s, step));
    if let Some(content) = body(s, step) {
        c = c.child(content);
    }
    c.child(actions(s, step))
}

pub fn view(s: &App, _cx: &mut Cx<App>) -> El {
    let t = s.theme;
    col()
        .key("onboarding")
        .w_full()
        .h_full()
        .fill(t.bg)
        .items_center()
        .justify_center()
        .padding(32.0)
        .child(
            col()
                .key("ob-stage")
                .w_full()
                .max_w(STAGE_W)
                .child(card(s, s.onboarding.step)),
        )
}
