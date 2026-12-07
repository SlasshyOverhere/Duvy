//! Floating top bar, routed page and footer.

use rune::tok::motion;
use rune::{Color, Cx, El, ScrollSpec, Shadow, TextStyle, Tx, col, el, row, text};

use crate::components::ui::{IconName, icon};
use crate::route::Route;
use crate::state::App;
use crate::theme::{PILL, Theme};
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

fn wordmark(s: &App) -> El {
    let t = s.theme;
    el().key("wordmark")
        .hover_group()
        .on_press(|s: &mut App| s.navigate(Route::Home))
        .child(
            text("Duvy")
                .font(TextStyle::new(21.6, 700.0).tracking(-0.65))
                .color(t.text)
                .group_color(t.text.alpha(0.72)),
        )
}

fn back_button(s: &App) -> El {
    let t = s.theme;
    el().key("back")
        .size(40.0, 40.0)
        .radius(8.0)
        .center()
        .hover_fill(t.text.alpha(0.08))
        .motion(motion::SNAPPY)
        .role("button")
        .label("Back")
        .on_press(|s: &mut App| s.go_back())
        .child(icon(IconName::Back, 18.0).color(t.text.alpha(0.86)))
}

/// One window button: 40x40, radius 8, hover fill, danger glyph on close.
pub(crate) fn win_button(
    t: Theme,
    label: &'static str,
    name: IconName,
    danger: bool,
    action: fn(&mut App, &mut Tx),
) -> El {
    el().key(label)
        .size(40.0, 40.0)
        .radius(8.0)
        .center()
        .hover_fill(t.text.alpha(0.10))
        .hover_group()
        .motion(motion::SNAPPY)
        .role("button")
        .label(label)
        .on_press_tx(move |s: &mut App, tx: &mut Tx| action(s, tx))
        .child(
            icon(name, 17.0)
                .color(t.text.alpha(0.60))
                .group_color(if danger { t.danger } else { t.text.alpha(0.96) }),
        )
}

/// The frameless window's controls, shared by the shell and first run.
pub(crate) fn window_controls(s: &App) -> El {
    let t = s.theme;
    row()
        .key("win-bar")
        .items_center()
        .gap(10.0)
        .child(win_button(
            t,
            "Minimise",
            IconName::Minus,
            false,
            |_, tx| tx.minimize(),
        ))
        .child(win_button(
            t,
            "Maximise",
            IconName::Expand,
            false,
            |_, tx| tx.toggle_maximized(),
        ))
        .child(win_button(t, "Close", IconName::X, true, |_, tx| {
            tx.close_window()
        }))
}

fn now_playing(s: &App) -> Option<El> {
    let t = s.theme;
    s.player.clip.as_ref().map(|_| {
        el().key("now-playing")
            .items_center()
            .gap(8.0)
            .max_w(210.0)
            .py(4.0)
            .on_press(|s: &mut App| s.navigate(Route::Player))
            .child(el().size(6.0, 6.0).radius(3.0).fill(t.accent))
            .child(
                text(s.player.title.clone())
                    .font(TextStyle::new(12.0, 600.0))
                    .color(t.text)
                    .max_lines(1),
            )
    })
}

fn dock_item(s: &App, index: usize, label: &str, target: &Route) -> El {
    let t = s.theme;
    let active = is_active(&s.route, target);
    el().key(format!("dock-item-{index}"))
        .h(42.0)
        .px(18.0)
        .radius(PILL)
        .center()
        .hover_group()
        .press_fill(t.text.alpha(0.12))
        .on_press({
            let target = target.clone();
            move |s: &mut App| s.navigate(target.clone())
        })
        .child(
            text(label.to_string())
                .font(TextStyle::new(16.0, if active { 600.0 } else { 500.0 }).tracking(-0.16))
                .color(if active { t.text } else { t.text.alpha(0.85) })
                .group_color(t.text)
                .text_shadow(0.0, 1.0, 8.0, Color::BLACK.alpha(0.28)),
        )
}

/// The one sliding surface behind the active item, placed from last frame's layout.
fn dock_pill(s: &App, cx: &mut Cx<App>, active: usize) -> Option<El> {
    let dock = cx.layout("dock")?;
    let item = cx.layout(&format!("dock-item-{active}"))?;
    let t = s.theme;
    Some(
        el().key(format!("dock-pill-{active}"))
            .absolute(item[0] - dock[0], item[1] - dock[1])
            .size(item[2], item[3])
            .radius(PILL)
            .paint_order(-1)
            .fill(t.text.alpha(0.10))
            .border(1.0, t.text.alpha(0.24))
            .backdrop_blur(12.0)
            .box_shadow(Shadow {
                y: 1.0,
                color: t.text.alpha(0.18),
                inset: true,
                ..Shadow::default()
            })
            .box_shadow(Shadow {
                y: -1.0,
                color: Color::BLACK.alpha(0.06),
                inset: true,
                ..Shadow::default()
            })
            .matched("dock-pill")
            .matched_in_place()
            .matched_motion(motion::SNAPPY),
    )
}

fn dock(s: &App, cx: &mut Cx<App>) -> El {
    let active = NAV
        .iter()
        .position(|(_, target)| is_active(&s.route, target));
    row()
        .key("dock")
        .items_center()
        .gap(4.0)
        .children(active.and_then(|index| dock_pill(s, cx, index)))
        .children(
            NAV.iter()
                .enumerate()
                .map(|(index, (label, target))| dock_item(s, index, label, target)),
        )
}

fn top_bar(s: &App, cx: &mut Cx<App>) -> El {
    let t = s.theme;
    let mut left = row().items_center().gap(8.0);
    if s.route != Route::Home {
        left = left.child(back_button(s));
    }
    left = left.child(wordmark(s));

    let mut right = row().items_center().gap(12.0);
    if let Some(chip) = now_playing(s) {
        right = right.child(chip);
    }
    right = right.child(window_controls(s));

    el().key("topbar")
        .absolute(0.0, 0.0)
        .w_full()
        .window_drag()
        .child(
            el().key("topbar-scrim")
                .absolute(0.0, 0.0)
                .w_full()
                .h(116.0)
                .paint_order(-1)
                .linear_gradient(
                    180.0,
                    [
                        (0.0, t.bg.alpha(0.92)),
                        (0.46, t.bg.alpha(0.86)),
                        (0.72, t.bg.alpha(0.42)),
                        (1.0, Color::TRANSPARENT),
                    ],
                ),
        )
        .child(
            row()
                .w_full()
                .pt(24.0)
                .pr(16.0)
                .pl(48.0)
                .items_start()
                .justify_between()
                .child(left)
                .child(right),
        )
        .child(
            row()
                .key("dock-slot")
                .absolute(0.0, 16.0)
                .w_full()
                .justify_center()
                .child(dock(s, cx)),
        )
}

fn footer(s: &App) -> El {
    let t = s.theme;
    col()
        .w_full()
        .padding(48.0)
        .gap(6.0)
        .child(text("Duvy").font(TextStyle::new(14.0, 600.0)).color(t.faint))
        .child(
            text("Duvy does not host, store, or distribute any media files. All content is sourced from third-party providers.")
                .font(TextStyle::new(12.0, 400.0))
                .color(t.faint),
        )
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
    on_press: impl Fn(&mut App, &mut Tx) + 'static,
) -> El {
    let t = s.theme;
    el().key(label.to_string())
        .w_full()
        .padding(8.0)
        .px(10.0)
        .radius(6.0)
        .gap(9.0)
        .items_center()
        .fill(Color::TRANSPARENT)
        .hover_fill(if disabled {
            Color::TRANSPARENT
        } else {
            t.text.alpha(0.08)
        })
        .on_press_tx(move |s: &mut App, tx: &mut Tx| {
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
                .fill(t.surface)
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

#[cfg(test)]
mod dock_tests {
    use super::*;
    use crate::state::App;
    use rune::{Env, Runtime};

    fn settle(rt: &mut Runtime<App>) {
        for _ in 0..120 {
            rt.frame(1.0 / 60.0);
        }
    }

    #[test]
    fn pill_sits_on_the_active_item_and_moves_with_the_route() {
        let mut rt = Runtime::new(
            App::placeholder(),
            view,
            (1440.0, 920.0),
            Env::new(true, 1.0),
        );
        settle(&mut rt);
        let item = rt.presented("dock-item-0").expect("home item").0;
        let pill = rt.presented("dock-pill-0").expect("pill").0;
        assert!(
            (item[0] - pill[0]).abs() < 1.0,
            "item {item:?} pill {pill:?}"
        );
        assert!(
            (item[2] - pill[2]).abs() < 1.0,
            "item {item:?} pill {pill:?}"
        );
        rt.update(|s: &mut App, _| s.route = Route::Library);
        settle(&mut rt);
        let item = rt.presented("dock-item-2").expect("library item").0;
        let pill = rt.presented("dock-pill-2").expect("moved pill").0;
        assert!(
            (item[0] - pill[0]).abs() < 1.0,
            "item {item:?} pill {pill:?}"
        );
        assert!(
            (item[2] - pill[2]).abs() < 1.0,
            "item {item:?} pill {pill:?}"
        );
    }
}
