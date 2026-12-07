//! Duvy, rebuilt natively in Rust on Rune.

#![forbid(unsafe_code)]

mod components;
mod route;
mod state;
mod theme;
mod views;

use rune::AppSpec;

fn view(s: &state::App, cx: &mut rune::Cx<state::App>) -> rune::El {
    views::root(s, cx)
}

fn scenes() -> &'static [(&'static str, fn(&mut state::App))] {
    &[
        ("home", |s| s.onboarded = true),
        ("search", |s| {
            s.onboarded = true;
            s.route = route::Route::Search {
                query: "dune".into(),
            }
        }),
        ("library", |s| {
            s.onboarded = true;
            s.route = route::Route::Library
        }),
        ("watched", |s| {
            s.onboarded = true;
            s.route = route::Route::Watched
        }),
        ("settings", |s| {
            s.onboarded = true;
            s.route = route::Route::Settings {
                section: route::SettingsSection::General,
            }
        }),
        ("settings-addons", |s| {
            s.onboarded = true;
            s.route = route::Route::Settings {
                section: route::SettingsSection::Addons,
            }
        }),
        ("details", |s| {
            s.onboarded = true;
            s.route = route::Route::Details {
                id: "tt1160419".into(),
                kind: "movie".into(),
                preview: None,
            }
        }),
        ("person", |s| {
            s.onboarded = true;
            s.route = route::Route::Person { id: "1".into() }
        }),
        ("onboarding", |s| s.onboarded = false),
        ("player", |s| {
            s.onboarded = true;
            s.route = route::Route::Player
        }),
    ]
}

fn main() {
    let spec = AppSpec::<state::App> {
        scenes: scenes(),
        fonts: &[
            include_bytes!("../assets/Inter.ttf"),
            include_bytes!("../assets/Inter-Italic.ttf"),
        ],
        families: ("Inter", "ui-monospace"),
        setup: Some(state::App::setup),
        poll: Some(state::App::poll),
        on_key: Some(state::App::on_key),
        ..AppSpec::new("Duvy", (1440.0, 900.0), state::App::placeholder, view)
    };
    let app = rune::App::new(spec).titlebar(rune::Titlebar::new(88.0).controls(false));
    let handle = app.handle();
    app.init(move || state::App::new(handle)).run();
}
