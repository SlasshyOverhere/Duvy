//! Floating top bar, routed page and footer.

use rune::tok::motion;
use rune::{Cx, El, ScrollSpec, TextStyle, col, el, row, text};

use crate::components::ui::{IconName, icon, icon_button};
use crate::route::Route;
use crate::state::App;
use crate::theme::PILL;
use crate::views;

const NAV: [(&str, Route); 4] = [
    ("Home", Route::Home),
    (
        "Search",
        Route::Search {
            query: String::new(),
        },
    ),
    ("Library", Route::Library),
    (
        "Settings",
        Route::Settings {
            section: crate::route::SettingsSection::General,
        },
    ),
];

fn is_active(route: &Route, target: &Route) -> bool {
    match target {
        Route::Home => matches!(
            route,
            Route::Home | Route::Details { .. } | Route::Person { .. }
        ),
        Route::Library => matches!(route, Route::Library | Route::Watched),
        other => std::mem::discriminant(route) == std::mem::discriminant(other),
    }
}

fn dock_item(s: &App, label: &str, target: &Route) -> El {
    let t = s.theme;
    let active = is_active(&s.route, target);
    el().key(label.to_string())
        .h(42.0)
        .px(18.0)
        .radius(PILL)
        .center()
        .fill(if active {
            t.text.alpha(0.10)
        } else {
            rune::Color::TRANSPARENT
        })
        .border(
            if active { 1.0 } else { 0.0 },
            if active {
                t.text.alpha(0.24)
            } else {
                rune::Color::TRANSPARENT
            },
        )
        .motion(motion::SNAPPY)
        .on_press({
            let target = target.clone();
            move |s: &mut App| s.navigate(target.clone())
        })
        .child(
            text(label.to_string())
                .font(TextStyle::new(16.0, if active { 600.0 } else { 500.0 }))
                .color(if active { t.text } else { t.text.alpha(0.85) }),
        )
}

fn top_bar(s: &App, _cx: &mut Cx<App>) -> El {
    let t = s.theme;
    // The page gutter is 48pt; the bar pads 16, so the left group carries the rest.
    let mut left = row().items_center().gap(8.0).pl(32.0);
    if s.route != Route::Home {
        left = left.child(
            el().key("back")
                .size(40.0, 40.0)
                .radius(8.0)
                .center()
                .hover_fill(t.text.alpha(0.10))
                .on_press(|s: &mut App| s.go_back())
                .child(icon(IconName::Back, 18.0)),
        );
    }
    left = left.child(
        el().key("wordmark")
            .padding(4.0)
            .on_press(|s: &mut App| s.navigate(Route::Home))
            .child(text("Duvy").font(TextStyle::new(21.6, 700.0)).color(t.text)),
    );

    let dock = row().key("dock").items_center().gap(4.0).children(
        NAV.iter()
            .map(|(label, target)| dock_item(s, label, target)),
    );

    let mut right = row().items_center().gap(12.0);
    if s.player.clip.is_some() {
        right = right.child(
            el().key("now-playing")
                .padding(4.0)
                .gap(8.0)
                .items_center()
                .on_press(|s: &mut App| s.navigate(Route::Player))
                .child(el().size(6.0, 6.0).radius(3.0).fill(t.accent))
                .child(
                    text(s.player.title.clone())
                        .font(TextStyle::new(12.0, 600.0))
                        .color(t.text)
                        .max_lines(1),
                ),
        );
    }
    right = right
        .child(icon_button(IconName::Minus, "Minimize", |_, tx| {
            tx.minimize()
        }))
        .child(icon_button(IconName::Expand, "Maximize", |_, tx| {
            tx.toggle_maximized()
        }))
        .child(icon_button(IconName::X, "Close", |_, tx| tx.close_window()));

    el().key("topbar")
        .absolute(0.0, 0.0)
        .w_full()
        .h(116.0)
        .linear_gradient(
            180.0,
            [
                (0.0, t.bg.alpha(0.92)),
                (0.46, t.bg.alpha(0.86)),
                (0.72, t.bg.alpha(0.42)),
                (1.0, rune::Color::TRANSPARENT),
            ],
        )
        .window_drag()
        .child(
            row()
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .padding(24.0)
                .pt(24.0)
                .px(16.0)
                .items_start()
                .justify_between()
                .child(left)
                .child(right),
        )
        .child(
            row()
                .absolute(0.0, 16.0)
                .w_full()
                .justify_center()
                .child(dock),
        )
}

fn footer(s: &App) -> El {
    let t = s.theme;
    col().w_full().padding(48.0).gap(6.0)
        .child(text("Duvy").font(TextStyle::new(14.0, 600.0)).color(t.faint))
        .child(text("Duvy does not host, store, or distribute any media files. All content is sourced from third-party providers.")
            .font(TextStyle::new(12.0, 400.0)).color(t.faint))
}

fn page(s: &App, cx: &mut Cx<App>) -> El {
    match &s.route {
        Route::Home => views::home::view(s, cx),
        Route::Search { query } => views::search::view(s, cx, query),
        Route::Library => views::library::view(s, cx),
        Route::Watched => views::watched::view(s, cx),
        Route::Settings { section } => views::settings::view(s, cx, *section),
        Route::Details { id, kind, .. } => views::details::view(s, cx, id, kind),
        Route::Person { id } => views::person::view(s, cx, id),
        Route::Player => views::player::view(s, cx),
    }
}

fn menu_item(
    s: &App,
    label: &str,
    icon_name: IconName,
    disabled: bool,
    on_press: impl Fn(&mut App, &mut rune::Tx) + 'static,
) -> El {
    let t = s.theme;
    el().key(label.to_string())
        .w_full()
        .padding(8.0)
        .px(10.0)
        .radius(6.0)
        .gap(9.0)
        .items_center()
        .fill(rune::Color::TRANSPARENT)
        .hover_fill(if disabled {
            rune::Color::TRANSPARENT
        } else {
            t.text.alpha(0.08)
        })
        .on_press_tx(move |s: &mut App, tx: &mut rune::Tx| {
            if !disabled {
                s.menu = None;
                on_press(s, tx);
            }
        })
        .child(icon(icon_name, 16.0))
        .child(
            text(label.to_string())
                .font(TextStyle::new(13.0, 400.0))
                .color(if disabled { t.faint } else { t.text }),
        )
}

fn context_menu(s: &App) -> El {
    let t = s.theme;
    let Some((x, y)) = s.menu else {
        return el().w(0.0);
    };
    let on_home = s.route == Route::Home;
    el().key("app-menu")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .on_press(|s: &mut App| s.menu = None)
        .child(
            col()
                .key("app-menu-panel")
                .absolute(x.min(1100.0), y.min(700.0))
                .w(220.0)
                .padding(6.0)
                .gap(2.0)
                .radius(10.0)
                .fill(t.surface_2)
                .border(1.0, t.line_strong)
                .child(menu_item(s, "Back", IconName::Back, on_home, |s, _| {
                    s.go_back()
                }))
                .child(menu_item(s, "Home", IconName::Home, false, |s, _| {
                    s.navigate(Route::Home)
                }))
                .child(menu_item(
                    s,
                    "Settings",
                    IconName::Settings,
                    false,
                    |s, _| {
                        s.navigate(Route::Settings {
                            section: crate::route::SettingsSection::General,
                        })
                    },
                ))
                .child(el().w_full().h(1.0).my(4.0).fill(t.line))
                .child(menu_item(s, "Close window", IconName::X, false, |_, tx| {
                    tx.close_window()
                })),
        )
}

pub fn view(s: &App, cx: &mut Cx<App>) -> El {
    let t = s.theme;
    col()
        .key("shell")
        .w_full()
        .h_full()
        .fill(t.bg)
        .on_secondary_press(|s: &mut App, point, _| s.menu = Some((point.x, point.y)))
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(page(s, cx))
                .child(footer(s)),
        )
        .child(top_bar(s, cx))
        .child(context_menu(s))
        .child(crate::components::ui::toasts(s))
        .child(crate::components::ui::confirm(s))
}
