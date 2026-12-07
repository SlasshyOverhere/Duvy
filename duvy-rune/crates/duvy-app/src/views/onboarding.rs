//! First run: the welcome mark, then the sync accounts.

use std::time::Duration;

use duvy_core::settings::Settings;
use duvy_core::{Job, NuvioStatus, StremioStatus};
use rune::tok::motion;
use rune::{Color, Cx, El, TextEdit, TextStyle, Tx, col, el, row, text, text_input};

use crate::components::icons::{IconName, icon, logo_mark};
use crate::route::Route;
use crate::state::{App, ToastTone};
use crate::theme::{PILL, RADIUS};
use crate::views::shell::window_controls;

const STAGE_W: f32 = 620.0;
/// The artwork is inset in its square, so pull the svg back onto the copy edge.
const MARK_INSET: f32 = 0.2365;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Step {
    #[default]
    Welcome,
    Account,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Provider {
    Nuvio,
    Stremio,
}

impl Provider {
    const ALL: [Provider; 2] = [Provider::Nuvio, Provider::Stremio];

    fn name(self) -> &'static str {
        match self {
            Provider::Nuvio => "Nuvio Cloud",
            Provider::Stremio => "Stremio",
        }
    }

    fn note(self) -> &'static str {
        match self {
            Provider::Nuvio => "Library, progress and watched state",
            Provider::Stremio => "Addons, library and resume points",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Provider::Nuvio => "nuvio",
            Provider::Stremio => "stremio",
        }
    }
}

#[derive(Clone, Copy)]
enum Cred {
    Email,
    Password,
}

pub struct OnboardingState {
    pub step: Step,
    chosen: Vec<Provider>,
    signed_in: Vec<Provider>,
    nuvio_email: TextEdit,
    nuvio_password: TextEdit,
    stremio_email: TextEdit,
    stremio_password: TextEdit,
    busy: bool,
    error: Option<String>,
    settings_job: Option<Job<Settings>>,
    nuvio_job: Option<Job<NuvioStatus>>,
    stremio_job: Option<Job<StremioStatus>>,
    adopted: bool,
    /// Pointer position the lamp follows, in window points.
    lamp: [f32; 2],
}

impl Default for OnboardingState {
    fn default() -> Self {
        Self {
            step: Step::Welcome,
            chosen: Vec::new(),
            signed_in: Vec::new(),
            nuvio_email: TextEdit::default(),
            nuvio_password: TextEdit::default(),
            stremio_email: TextEdit::default(),
            stremio_password: TextEdit::default(),
            busy: false,
            error: None,
            settings_job: None,
            nuvio_job: None,
            stremio_job: None,
            adopted: false,
            lamp: [0.5, 0.04],
        }
    }
}

fn cred_edit(s: &mut App, provider: Provider, field: Cred) -> &mut TextEdit {
    match (provider, field) {
        (Provider::Nuvio, Cred::Email) => &mut s.onboarding.nuvio_email,
        (Provider::Nuvio, Cred::Password) => &mut s.onboarding.nuvio_password,
        (Provider::Stremio, Cred::Email) => &mut s.onboarding.stremio_email,
        (Provider::Stremio, Cred::Password) => &mut s.onboarding.stremio_password,
    }
}

fn pending(s: &App) -> Vec<Provider> {
    Provider::ALL
        .into_iter()
        .filter(|p| s.onboarding.chosen.contains(p) && !s.onboarding.signed_in.contains(p))
        .collect()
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

fn toggle(s: &mut App, provider: Provider) {
    if s.onboarding.busy || s.onboarding.signed_in.contains(&provider) {
        return;
    }
    if s.onboarding.chosen.contains(&provider) {
        s.onboarding.chosen.retain(|p| *p != provider);
    } else {
        s.onboarding.chosen.push(provider);
    }
    s.onboarding.error = None;
}

fn sign_in(s: &mut App) {
    if s.onboarding.busy {
        return;
    }
    let pending = pending(s);
    if pending.is_empty() {
        return;
    }
    let mut work = Vec::new();
    for provider in pending {
        let (email, password) = match provider {
            Provider::Nuvio => (
                s.onboarding.nuvio_email.text.trim().to_string(),
                s.onboarding.nuvio_password.text.clone(),
            ),
            Provider::Stremio => (
                s.onboarding.stremio_email.text.trim().to_string(),
                s.onboarding.stremio_password.text.clone(),
            ),
        };
        if email.is_empty() || password.is_empty() {
            s.onboarding.error = Some(format!(
                "Enter an email and password for {}.",
                provider.name()
            ));
            return;
        }
        work.push((provider, email, password));
    }
    let Some(core) = s.core.as_ref() else {
        s.onboarding.error = Some("Accounts are unavailable right now.".into());
        return;
    };
    for (provider, email, password) in work {
        match provider {
            Provider::Nuvio => {
                s.onboarding.nuvio_job = Some(core.nuvio_sign_in(email, password, None));
            }
            Provider::Stremio => {
                s.onboarding.stremio_job = Some(core.stremio_sign_in(email, password));
            }
        }
    }
    s.onboarding.busy = true;
    s.onboarding.error = None;
}

/// Settles the finish write, the sign-in jobs and the stored accent.
pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let mut changed = false;
    let mut waiting = false;

    if let Some(mut job) = s.onboarding.settings_job.take() {
        match job.poll() {
            Some(Ok(_)) => changed = true,
            Some(Err(error)) => {
                s.toast(ToastTone::Error, format!("Setup not saved: {error}"));
                changed = true;
            }
            None => {
                s.onboarding.settings_job = Some(job);
                waiting = true;
            }
        }
    }

    if let Some(mut job) = s.onboarding.nuvio_job.take() {
        match job.poll() {
            Some(Ok(_)) => {
                if !s.onboarding.signed_in.contains(&Provider::Nuvio) {
                    s.onboarding.signed_in.push(Provider::Nuvio);
                }
                s.toast(ToastTone::Success, "Signed in to Nuvio Cloud.");
                changed = true;
            }
            Some(Err(error)) => {
                s.onboarding.error = Some(format!("Nuvio Cloud: {error}"));
                s.toast(ToastTone::Error, format!("Nuvio sign-in failed: {error}"));
                changed = true;
            }
            None => {
                s.onboarding.nuvio_job = Some(job);
                waiting = true;
            }
        }
    }

    if let Some(mut job) = s.onboarding.stremio_job.take() {
        match job.poll() {
            Some(Ok(_)) => {
                if !s.onboarding.signed_in.contains(&Provider::Stremio) {
                    s.onboarding.signed_in.push(Provider::Stremio);
                }
                s.toast(ToastTone::Success, "Signed in to Stremio.");
                changed = true;
            }
            Some(Err(error)) => {
                s.onboarding.error = Some(format!("Stremio: {error}"));
                s.toast(ToastTone::Error, format!("Stremio sign-in failed: {error}"));
                changed = true;
            }
            None => {
                s.onboarding.stremio_job = Some(job);
                waiting = true;
            }
        }
    }

    if s.onboarding.busy && s.onboarding.nuvio_job.is_none() && s.onboarding.stremio_job.is_none() {
        s.onboarding.busy = false;
        changed = true;
    }

    if waiting {
        tx.wake_after(Duration::from_millis(100));
    }

    if !s.onboarded && !s.onboarding.adopted {
        if let Some(settings) = s.core.as_ref().map(|core| core.settings_get()) {
            let accent = crate::theme::Accent::from_name(&settings.accent);
            s.set_accent(accent);
            s.onboarding.adopted = true;
            changed = true;
        }
    }
    changed
}

fn primary(s: &App, label: &str, on_press: impl Fn(&mut App) + 'static) -> El {
    let t = s.theme;
    el().key(label.to_string())
        .h(41.0)
        .px(24.0)
        .radius(PILL)
        .center()
        .fill(t.accent)
        .hover_fill(t.accent.alpha(0.82))
        .motion(motion::SNAPPY)
        .role("button")
        .label(label)
        .on_press(move |s: &mut App| on_press(s))
        .child(
            text(label.to_string())
                .font(TextStyle::new(14.0, 600.0))
                .color(t.accent_ink),
        )
}

fn text_action(s: &App, label: &str, on_press: impl Fn(&mut App) + 'static) -> El {
    let t = s.theme;
    el().key(label.to_string())
        .hover_group()
        .role("button")
        .label(label)
        .on_press(move |s: &mut App| on_press(s))
        .child(
            text(label.to_string())
                .font(TextStyle::new(13.5, 400.0))
                .color(t.faint)
                .group_color(t.text),
        )
}

fn mark(s: &App, size: f32) -> El {
    logo_mark(size).ml(-size * MARK_INSET).color(s.theme.accent)
}

fn lede(s: &App, copy: &'static str) -> El {
    text(copy)
        .font(TextStyle::new(15.5, 400.0).lh(24.8))
        .color(s.theme.muted)
        .max_w(520.0)
        .wrap()
}

fn welcome_head(s: &App) -> El {
    let t = s.theme;
    col()
        .key("ob-head")
        .gap(18.0)
        .child(mark(s, 72.0))
        .child(
            text("Duvy")
                .font(TextStyle::new(62.0, 700.0).tracking(-1.86).lh(63.0))
                .color(t.text),
        )
        .child(lede(
            s,
            "Your addons, library and resume points, in one window. Sign in to bring them across, or start clean.",
        ))
}

fn account_head(s: &App) -> El {
    let t = s.theme;
    col()
        .key("ob-head")
        .gap(18.0)
        .child(
            row()
                .items_center()
                .gap(10.0)
                .child(mark(s, 24.0))
                .child(
                    text("Duvy")
                        .font(TextStyle::new(13.5, 600.0))
                        .color(t.muted),
                ),
        )
        .child(
            text("Bring your history with you")
                .font(TextStyle::new(34.0, 700.0).tracking(-1.02).lh(37.0))
                .color(t.text),
        )
        .child(lede(
            s,
            "Pick where your library already lives, one or both. Nothing is uploaded until you sign in.",
        ))
}

fn provider_card(s: &App, provider: Provider) -> El {
    let t = s.theme;
    let done = s.onboarding.signed_in.contains(&provider);
    let picked = done || s.onboarding.chosen.contains(&provider);
    let disabled = s.onboarding.busy || done;
    el().key(format!("provider-{}", provider.key()))
        .w_full()
        .padding(17.0)
        .px(20.0)
        .radius(RADIUS)
        .items_center()
        .justify_between()
        .gap(16.0)
        .fill(t.text.alpha(if picked { 0.08 } else { 0.04 }))
        .border(1.0, if picked { t.line_strong } else { t.line })
        .hover_border(t.line_strong)
        .motion(motion::SNAPPY)
        .disabled(disabled)
        .checked(picked)
        .role("button")
        .label(provider.name())
        .on_press(move |s: &mut App| toggle(s, provider))
        .child(
            col()
                .gap(3.0)
                .child(
                    text(provider.name())
                        .font(TextStyle::new(15.0, 600.0))
                        .color(t.text),
                )
                .child(
                    text(if done { "Signed in" } else { provider.note() })
                        .font(TextStyle::new(12.5, 400.0))
                        .color(t.faint),
                ),
        )
        .child(if picked {
            icon(IconName::Check, 16.0).color(t.accent)
        } else {
            el()
        })
}

fn credentials(s: &App, provider: Provider) -> El {
    let t = s.theme;
    let field = |label: &'static str, cred: Cred, secure: bool| {
        let mut input = text_input(
            match (provider, cred) {
                (Provider::Nuvio, Cred::Email) => &s.onboarding.nuvio_email,
                (Provider::Nuvio, Cred::Password) => &s.onboarding.nuvio_password,
                (Provider::Stremio, Cred::Email) => &s.onboarding.stremio_email,
                (Provider::Stremio, Cred::Password) => &s.onboarding.stremio_password,
            },
            TextStyle::new(13.5, 400.0),
        )
        .w_full()
        .h(38.0)
        .radius(10.0)
        .fill(t.text.alpha(0.04))
        .border(1.0, t.text.alpha(0.08))
        .padding(9.0)
        .px(12.0)
        .color(t.text)
        .placeholder(
            if secure {
                "Your password"
            } else {
                "you@example.com"
            },
            t.faint,
        )
        .disabled(s.onboarding.busy)
        .on_edit(move |s: &mut App| cred_edit(s, provider, cred));
        if secure {
            input = input.secure();
        }
        col()
            .gap(6.0)
            .child(text(label).font(TextStyle::new(11.5, 600.0)).color(t.faint))
            .child(input)
    };
    col()
        .key(format!("fields-{}", provider.key()))
        .w_full()
        .gap(16.0)
        .px(20.0)
        .pb(8.0)
        .child(field("Email", Cred::Email, false))
        .child(field("Password", Cred::Password, true))
}

fn provider_group(s: &App, provider: Provider) -> El {
    let done = s.onboarding.signed_in.contains(&provider);
    let picked = done || s.onboarding.chosen.contains(&provider);
    let mut group = col()
        .key(format!("provider-group-{}", provider.key()))
        .w_full()
        .gap(14.0)
        .child(provider_card(s, provider));
    if picked && !done {
        group = group.child(credentials(s, provider));
    }
    group
}

fn actions(s: &App) -> El {
    let t = s.theme;
    let mut line = row()
        .key("ob-actions")
        .w_full()
        .items_center()
        .gap(20.0)
        .flex_wrap();
    match s.onboarding.step {
        Step::Welcome => {
            line = line.child(primary(s, "Get started", |s: &mut App| {
                s.onboarding.step = Step::Account
            }));
        }
        Step::Account => {
            if s.onboarding.busy {
                line = line.child(
                    text("Syncing your library…")
                        .font(TextStyle::new(13.5, 500.0))
                        .color(t.muted),
                );
            } else {
                let pending = pending(s);
                if pending.is_empty() {
                    let label = if s.onboarding.signed_in.is_empty() {
                        "Continue without an account"
                    } else {
                        "Continue"
                    };
                    line = line.child(primary(s, label, finish));
                } else {
                    let label = if pending.len() > 1 {
                        "Sign in to both"
                    } else {
                        "Sign in"
                    };
                    line = line.child(primary(s, label, sign_in)).child(text_action(
                        s,
                        "Skip for now",
                        finish,
                    ));
                }
            }
        }
    }
    line
}

fn account_form(s: &App) -> El {
    col()
        .key("ob-form")
        .w_full()
        .gap(20.0)
        .child(
            col()
                .key("ob-providers")
                .w_full()
                .gap(10.0)
                .children(Provider::ALL.into_iter().map(|p| provider_group(s, p))),
        )
        .children(s.onboarding.error.as_ref().map(|message| {
            text(message.clone())
                .key("ob-error")
                .font(TextStyle::new(13.0, 400.0))
                .color(s.theme.danger)
                .max_w(520.0)
                .wrap()
        }))
        .child(actions(s))
}

fn stage(s: &App) -> El {
    let mut frame = col().key("ob-stage").w_full().max_w(STAGE_W).gap(34.0);
    match s.onboarding.step {
        Step::Welcome => {
            frame = frame.child(welcome_head(s)).child(actions(s));
        }
        Step::Account => {
            frame = frame.child(account_head(s)).child(account_form(s));
        }
    }
    frame
}

pub fn view(s: &App, cx: &mut Cx<App>) -> El {
    let t = s.theme;
    let (ww, wh) = cx.window_size();
    let [lx, ly] = s.onboarding.lamp;
    let center = [
        (lx / ww.max(1.0)).clamp(0.0, 1.0),
        (ly / wh.max(1.0)).clamp(0.0, 1.0),
    ];
    let pad = (wh * 0.06).clamp(32.0, 72.0);
    col()
        .key("onboarding")
        .w_full()
        .h_full()
        .fill(t.bg)
        .items_center()
        .justify_center()
        .padding(pad)
        .on_pointer_move_local(|s: &mut App, point, _| {
            s.onboarding.lamp = [point.x, point.y];
        })
        .child(
            el().key("ob-substrate")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .radial_gradient(
                    [0.1, -0.1],
                    [1100.0, 700.0],
                    [
                        (0.0, t.accent.alpha(0.05)),
                        (0.58, Color::TRANSPARENT),
                        (1.0, Color::TRANSPARENT),
                    ],
                ),
        )
        .child(
            el().key("ob-lamp")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .radial_gradient(
                    center,
                    [640.0, 512.0],
                    [
                        (0.0, t.warn.alpha(0.13)),
                        (0.7, Color::TRANSPARENT),
                        (1.0, Color::TRANSPARENT),
                    ],
                ),
        )
        .child(stage(s))
        .child(
            row()
                .key("chrome")
                .absolute(0.0, 24.0)
                .w_full()
                .justify_end()
                .pr(24.0)
                .child(window_controls(s)),
        )
}

#[cfg(test)]
mod flow_tests {
    use super::*;
    use crate::state::App;
    use rune::{Env, Runtime};

    fn click(rt: &mut Runtime<App>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no {key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
    }

    #[test]
    fn welcome_leads_to_account_and_a_choice_opens_its_fields() {
        let mut rt = Runtime::new(
            App::placeholder(),
            view,
            (1440.0, 920.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        let stage = rt.presented("ob-stage").expect("stage").0;
        assert!(
            (stage[0] - (1440.0 - stage[2]) / 2.0).abs() < 1.0,
            "stage {stage:?}"
        );
        assert!(
            rt.presented("provider-nuvio").is_none(),
            "welcome shows no accounts"
        );
        click(&mut rt, "Get started");
        assert!(
            rt.presented("provider-nuvio").is_some(),
            "account step lists providers"
        );
        click(&mut rt, "provider-nuvio");
        assert!(
            rt.presented("fields-nuvio").is_some(),
            "a chosen provider opens its fields"
        );
        click(&mut rt, "Skip for now");
        assert!(rt.state.onboarded, "skip finishes first run");
    }
}
