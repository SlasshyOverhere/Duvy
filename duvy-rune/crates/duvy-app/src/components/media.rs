//! Poster cards, continue cards, rails and the home hero.

use rune::tok::motion;
use rune::{El, TextStyle, col, el, row, text};

use crate::state::App;
use crate::theme::{PILL, RADIUS, Theme};

fn initial(name: &str) -> String {
    name.chars()
        .next()
        .unwrap_or('?')
        .to_uppercase()
        .to_string()
}

/// A 2:3 poster tile with its caption, matching the original `.poster-card`.
pub fn poster_card(
    t: Theme,
    name: &str,
    sub: &str,
    progress: Option<f32>,
    wide: bool,
    on_press: impl Fn(&mut App) + 'static,
) -> El {
    let width = if wide { 320.0 } else { 200.0 };
    let height = if wide {
        width * 9.0 / 16.0
    } else {
        width * 3.0 / 2.0
    };
    let mut frame = el()
        .key(name.to_string())
        .w(width)
        .h(height)
        .radius(RADIUS)
        .clip_rounded(RADIUS)
        .fill(t.text.alpha(0.05))
        .hover_fill(t.text.alpha(0.09))
        .motion(motion::SNAPPY)
        .role("button")
        .label(name)
        .on_press(move |s: &mut App| on_press(s))
        .child(
            col().w_full().h_full().justify_end().child(
                col().w_full().grow(1.0).min_h(0.0).center().child(
                    text(initial(name))
                        .font(TextStyle::new(34.0, 600.0))
                        .color(t.muted),
                ),
            ),
        );
    if let Some(progress) = progress {
        frame = frame.child(
            row()
                .w_full()
                .h(3.0)
                .fill(rune::Color::BLACK.alpha(0.55))
                .child(el().h(3.0).w_frac(progress.clamp(0.0, 1.0)).fill(t.text)),
        );
    }
    col()
        .w(width)
        .gap(9.0)
        .child(frame)
        .child(
            text(name.to_string())
                .font(TextStyle::new(15.0, 600.0))
                .color(t.text)
                .max_lines(1)
                .truncate(),
        )
        .child(
            text(sub.to_string())
                .font(TextStyle::new(13.0, 400.0))
                .color(t.faint)
                .max_lines(1)
                .truncate(),
        )
}

/// A 16:9 continue-watching card with its caption.
pub fn continue_card(
    t: Theme,
    name: &str,
    sub: &str,
    progress: f32,
    on_press: impl Fn(&mut App) + 'static,
) -> El {
    col()
        .w(290.0)
        .gap(10.0)
        .child(
            el().w_full()
                .h(290.0 * 9.0 / 16.0)
                .radius(RADIUS)
                .clip_rounded(RADIUS)
                .fill(t.surface_2)
                .hover_fill(t.surface)
                .motion(motion::SNAPPY)
                .role("button")
                .label(name)
                .on_press(move |s: &mut App| on_press(s))
                .child(
                    col()
                        .w_full()
                        .h_full()
                        .justify_end()
                        .child(
                            col().w_full().grow(1.0).min_h(0.0).center().child(
                                text(initial(name))
                                    .font(TextStyle::new(30.0, 600.0))
                                    .color(t.muted),
                            ),
                        )
                        .child(
                            row()
                                .w_full()
                                .h(3.0)
                                .fill(t.text.alpha(0.25))
                                .child(el().h(3.0).w_frac(progress.clamp(0.0, 1.0)).fill(t.text)),
                        ),
                ),
        )
        .child(
            text(name.to_string())
                .font(TextStyle::new(14.0, 600.0))
                .color(t.text)
                .max_lines(1)
                .truncate(),
        )
        .child(
            text(sub.to_string())
                .font(TextStyle::new(12.0, 400.0))
                .color(t.faint)
                .max_lines(1)
                .truncate(),
        )
}

/// A titled horizontal rail with drag/scroll.
pub fn rail(
    t: Theme,
    title: &str,
    detail: Option<&str>,
    children: impl IntoIterator<Item = El>,
) -> El {
    let mut head = row().w_full().items_center().justify_between().child(
        text(title.to_string())
            .font(TextStyle::new(20.0, 600.0))
            .color(t.text),
    );
    if let Some(detail) = detail {
        head = head.child(
            text(detail.to_string())
                .font(TextStyle::new(12.0, 400.0))
                .color(t.faint),
        );
    }
    col().w_full().gap(14.0).mb(48.0).child(head).child(
        row()
            .w_full()
            .gap(16.0)
            .padding(8.0)
            .px(4.0)
            .scroll_x()
            .children(children),
    )
}

/// The home hero: a tall art-led band with title, synopsis and actions.
pub fn hero(
    t: Theme,
    title: &str,
    tagline: &str,
    synopsis: &str,
    on_play: impl Fn(&mut App) + 'static,
    on_info: impl Fn(&mut App) + 'static,
) -> El {
    col()
        .w_full()
        .h(620.0)
        .justify_end()
        .padding(64.0)
        .gap(16.0)
        .fill(t.bg_2)
        .child(
            text(title.to_string())
                .font(TextStyle::new(56.0, 700.0))
                .color(t.text)
                .max_lines(2),
        )
        .child(
            text(tagline.to_string())
                .font(TextStyle::new(14.0, 500.0))
                .color(t.muted),
        )
        .child(
            text(synopsis.to_string())
                .font(TextStyle::new(16.0, 400.0))
                .color(t.muted)
                .max_lines(3)
                .max_w(560.0),
        )
        .child(
            row()
                .gap(12.0)
                .child(
                    el().padding(12.0)
                        .px(20.0)
                        .radius(PILL)
                        .fill(t.accent)
                        .hover_fill(t.accent.alpha(0.9))
                        .motion(motion::SNAPPY)
                        .on_press(move |s: &mut App| on_play(s))
                        .child(
                            row()
                                .gap(8.0)
                                .items_center()
                                .child(crate::components::icons::icon(
                                    crate::components::icons::IconName::Play,
                                    16.0,
                                ))
                                .child(
                                    text("Play")
                                        .font(TextStyle::new(15.0, 600.0))
                                        .color(t.accent_ink),
                                ),
                        ),
                )
                .child(
                    el().padding(12.0)
                        .px(20.0)
                        .radius(PILL)
                        .fill(t.text.alpha(0.10))
                        .hover_fill(t.text.alpha(0.16))
                        .motion(motion::SNAPPY)
                        .on_press(move |s: &mut App| on_info(s))
                        .child(
                            text("More info")
                                .font(TextStyle::new(15.0, 500.0))
                                .color(t.text),
                        ),
                ),
        )
}
