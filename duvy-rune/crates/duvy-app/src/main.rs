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

fn spec() -> AppSpec<state::App> {
    AppSpec::<state::App> {
        scenes: scenes(),
        fonts: &[
            include_bytes!("../assets/Inter.ttf"),
            include_bytes!("../assets/Inter-Italic.ttf"),
        ],
        families: ("Inter", "ui-monospace"),
        setup: Some(state::App::setup),
        poll: Some(state::App::poll),
        on_key: Some(state::App::on_key),
        min_size: Some((1024.0, 640.0)),
        ..AppSpec::new("Duvy", (1440.0, 920.0), state::App::placeholder, view)
    }
}

fn main() {
    let app = rune::App::new(spec())
        .titlebar(rune::Titlebar::new(88.0).controls(false))
        .color_scheme(rune::ColorScheme::Dark);
    let handle = app.handle();
    app.init(move || state::App::new(handle)).run();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_scene_renders() {
        for (name, setup) in scenes() {
            let mut state = state::App::placeholder();
            setup(&mut state);
            let mut rt =
                rune::Runtime::new(state, view, (1440.0, 920.0), rune::Env::new(true, 1.0));
            rt.frame(0.0);
            let tree = rt.accessibility_tree();
            assert!(!tree.nodes.is_empty(), "scene {name} rendered nothing");
        }
    }

    /// Writes every scene to a PNG through Rune's headless tooling, so snapshots
    /// can be checked even while a running app holds the main executable.
    #[test]
    fn renders_every_scene_to_png() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/snaps");
        std::fs::create_dir_all(&dir).unwrap();
        for (name, _) in scenes() {
            let out = dir.join(format!("{name}.png"));
            let args = rune::tooling::Args::parse_from(vec![
                "duvy-app".to_string(),
                "--snap".to_string(),
                out.to_string_lossy().into_owned(),
                "--scene".to_string(),
                name.to_string(),
            ]);
            rune::tooling::headless(rune::App::new(spec()), args);
            assert!(out.exists(), "scene {name} wrote no png");
        }
    }
}
