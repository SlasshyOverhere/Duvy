pub mod details;
pub mod home;
pub mod library;
pub mod onboarding;
pub mod person;
pub mod player;
pub mod search;
pub mod settings;
pub mod shell;
pub mod watched;

use rune::{Cx, El, col, el, text};

use crate::state::App;

/// The whole window: onboarding, the player, or the shell with a routed page.
pub fn root(s: &App, cx: &mut Cx<App>) -> El {
    if let Some(error) = &s.boot_error {
        let t = s.theme;
        return col()
            .w_full()
            .h_full()
            .center()
            .gap(10.0)
            .fill(t.bg)
            .child(
                text("Duvy could not start")
                    .font(rune::TextStyle::new(28.0, 700.0))
                    .color(t.text),
            )
            .child(
                text(error.clone())
                    .font(rune::TextStyle::new(14.0, 400.0))
                    .color(t.muted),
            )
            .child(
                el().padding(10.0)
                    .px(16.0)
                    .radius(8.0)
                    .fill(t.accent)
                    .on_press(|s: &mut App| {
                        s.boot_error = None;
                        s.onboarded = true;
                    })
                    .child(
                        text("Continue anyway")
                            .font(rune::TextStyle::new(14.0, 600.0))
                            .color(t.accent_ink),
                    ),
            );
    }
    if !s.onboarded {
        return onboarding::view(s, cx);
    }
    if s.route == crate::route::Route::Player {
        return player::view(s, cx);
    }
    shell::view(s, cx)
}
