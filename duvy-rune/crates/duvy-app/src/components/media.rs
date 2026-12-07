//! Poster cards, continue cards, rails and the home hero.

use rune::tok::motion;
use rune::{Color, El, TextStyle, col, el, row, text};

use crate::components::art;
use crate::components::icons::{IconName, icon};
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

/// A 2:3 poster tile with real artwork: image, hover veil, progress and caption.
pub fn poster_art(
    t: Theme,
    name: &str,
    sub: &str,
    poster: Option<&str>,
    progress: Option<f32>,
    on_press: impl Fn(&mut App) + 'static,
) -> El {
    let (w, h) = (200.0, 300.0);
    let mut frame = el()
        .key(name.to_string())
        .w(w)
        .h(h)
        .radius(RADIUS)
        .clip_rounded(RADIUS)
        .fill(t.text.alpha(0.05))
        .hover_group()
        .role("button")
        .label(name)
        .on_press(move |s: &mut App| on_press(s))
        .child(
            col().w(w).h(h).center().child(
                text(initial(name))
                    .font(TextStyle::new(34.0, 600.0))
                    .color(t.muted),
            ),
        )
        .child(
            art::img(t, poster, w, h, RADIUS)
                .absolute(0.0, 0.0)
                .group_opacity(1.0, 0.5),
        )
        .child(
            col()
                .absolute(0.0, 0.0)
                .w(w)
                .h(h)
                .center()
                .padding(16.0)
                .group_opacity(0.0, 1.0)
                .child(
                    text(name.to_string())
                        .font(TextStyle::new(14.0, 700.0))
                        .color(t.text),
                )
                .child(
                    text(sub.to_string())
                        .font(TextStyle::new(12.0, 500.0))
                        .color(t.text.alpha(0.8)),
                ),
        );
    if let Some(progress) = progress {
        frame = frame.child(
            row()
                .absolute(0.0, h - 3.0)
                .w(w)
                .h(3.0)
                .fill(rune::Color::BLACK.alpha(0.55))
                .child(el().h(3.0).w_frac(progress.clamp(0.0, 1.0)).fill(t.text)),
        );
    }
    col()
        .w(w)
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

/// A 16:9 continue-watching card with real artwork, an optional badge and progress.
pub fn continue_art(
    t: Theme,
    name: &str,
    sub: &str,
    art_url: Option<&str>,
    progress: f32,
    badge: Option<&str>,
    on_press: impl Fn(&mut App) + 'static,
) -> El {
    continue_tile(t, name, sub, art_url, None, progress, badge, on_press)
}

/// continue_art with a logo shown over the still on hover.
pub fn continue_feature(
    t: Theme,
    name: &str,
    sub: &str,
    art_url: Option<&str>,
    logo: Option<&str>,
    progress: f32,
    badge: Option<&str>,
    on_press: impl Fn(&mut App) + 'static,
) -> El {
    continue_tile(t, name, sub, art_url, logo, progress, badge, on_press)
}

fn continue_tile(
    t: Theme,
    name: &str,
    sub: &str,
    art_url: Option<&str>,
    logo: Option<&str>,
    progress: f32,
    badge: Option<&str>,
    on_press: impl Fn(&mut App) + 'static,
) -> El {
    let (w, h) = (290.0, 163.125);
    let mut frame = el()
        .key(name.to_string())
        .w(w)
        .h(h)
        .radius(RADIUS)
        .clip_rounded(RADIUS)
        .fill(t.surface_2)
        .hover_group()
        .role("button")
        .label(name)
        .on_press(move |s: &mut App| on_press(s))
        .child(
            col().w(w).h(h).center().child(
                text(initial(name))
                    .font(TextStyle::new(30.0, 600.0))
                    .color(t.muted),
            ),
        )
        .child(
            art::img(t, art_url, w, h, RADIUS)
                .absolute(0.0, 0.0)
                .group_opacity(1.0, 0.5),
        )
        .child(
            col()
                .absolute(0.0, 0.0)
                .w(w)
                .h(h)
                .center()
                .padding(16.0)
                .gap(2.0)
                .group_opacity(0.0, 1.0)
                .child(match logo {
                    Some(url) => {
                        art::img_fit(t, Some(url), 160.0, 44.0, 0.0, rune::SurfaceFit::Fit)
                    }
                    None => text(name.to_string())
                        .font(TextStyle::new(14.0, 700.0))
                        .color(t.text),
                })
                .child(
                    text(sub.to_string())
                        .font(TextStyle::new(12.0, 400.0))
                        .color(t.text.alpha(0.8)),
                ),
        )
        .child(
            row()
                .absolute(0.0, h - 3.0)
                .w(w)
                .h(3.0)
                .fill(t.text.alpha(0.25))
                .child(el().h(3.0).w_frac(progress.clamp(0.0, 1.0)).fill(t.text)),
        );
    if let Some(badge) = badge {
        frame = frame.child(
            el().absolute(8.0, 8.0)
                .padding(4.0)
                .px(8.0)
                .radius(6.0)
                .fill(rune::Color::BLACK.alpha(0.72))
                .child(
                    text(badge.to_string())
                        .font(TextStyle::new(11.0, 600.0))
                        .color(t.text),
                ),
        );
    }
    col()
        .w(w)
        .gap(10.0)
        .child(frame)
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

/// One entry in the featured hero's meta strip.
pub struct HeroMeta {
    pub icon: IconName,
    pub value: String,
}

/// Everything the featured hero draws.
pub struct HeroData<'a> {
    pub name: &'a str,
    pub logo: Option<&'a str>,
    pub backdrop: Option<&'a str>,
    pub meta: Vec<HeroMeta>,
    pub synopsis: &'a str,
    pub in_library: bool,
}

/// A full-bleed art-led hero matching the original `.hero`: backdrop under a
/// three-way scrim, copy anchored bottom-left, and circular actions.
pub fn hero_feature(
    t: Theme,
    data: HeroData<'_>,
    height: f32,
    on_play: impl Fn(&mut App) + 'static,
    on_library: impl Fn(&mut App) + 'static,
    on_info: impl Fn(&mut App) + 'static,
) -> El {
    use std::f32::consts::{FRAC_PI_2, PI};

    // Backdrop plus the CSS scrims (bottom, left, top) and a fade into the page.
    let art_layer = el()
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .child(match data.backdrop {
            Some(url) => art::backdrop(t, Some(url)),
            None => el().w_full().h_full().fill(t.bg_2),
        })
        .child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .linear_gradient(
                    0.0,
                    [(0.0, Color::BLACK.alpha(0.4)), (0.5, Color::TRANSPARENT)],
                ),
        )
        .child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .linear_gradient(
                    FRAC_PI_2,
                    [
                        (0.0, Color::BLACK.alpha(0.55)),
                        (0.34, Color::BLACK.alpha(0.18)),
                        (0.62, Color::TRANSPARENT),
                    ],
                ),
        )
        .child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .linear_gradient(
                    PI,
                    [(0.0, Color::BLACK.alpha(0.5)), (0.24, Color::TRANSPARENT)],
                ),
        )
        .child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .linear_gradient(
                    0.0,
                    [
                        (0.0, t.bg),
                        (0.14, t.bg.alpha(0.0)),
                        (1.0, Color::TRANSPARENT),
                    ],
                ),
        );

    let title = match data.logo {
        Some(url) => art::img_fit(t, Some(url), 320.0, 96.0, 0.0, rune::SurfaceFit::Fit),
        None => text(data.name.to_string())
            .font(TextStyle::new(56.0, 700.0).tracking(-1.6))
            .color(t.text)
            .max_w(560.0)
            .max_lines(2),
    };

    let mut meta_row = row().items_center().flex_wrap().gap(12.0);
    if !data.meta.is_empty() {
        let mut items = Vec::new();
        for (at, entry) in data.meta.iter().enumerate() {
            if at > 0 {
                items.push(
                    text("•")
                        .font(TextStyle::new(11.0, 500.0))
                        .color(t.text.alpha(0.6)),
                );
            }
            items.push(
                row()
                    .items_center()
                    .gap(6.0)
                    .child(icon(entry.icon, 16.0).color(t.text))
                    .child(
                        text(entry.value.clone())
                            .font(TextStyle::new(16.0, 500.0))
                            .color(t.text),
                    ),
            );
        }
        meta_row = meta_row.children(items);
    }

    let play = el()
        .key("hero-play")
        .size(50.0, 50.0)
        .radius(PILL)
        .center()
        .fill(Color::WHITE)
        .hover_fill(Color::WHITE.alpha(0.9))
        .motion(motion::SNAPPY)
        .role("button")
        .label("Play")
        .on_press(move |s: &mut App| on_play(s))
        .child(icon(IconName::Play, 22.0).color(t.bg));

    let library_label = if data.in_library {
        "Remove from library"
    } else {
        "Add to library"
    };
    let library = el()
        .key(library_label.to_string())
        .size(50.0, 50.0)
        .radius(PILL)
        .center()
        .fill(t.text.alpha(0.1))
        .border(1.0, t.text.alpha(0.16))
        .hover_fill(t.text.alpha(0.18))
        .motion(motion::SNAPPY)
        .role("button")
        .label(library_label)
        .on_press(move |s: &mut App| on_library(s))
        .child(
            icon(
                if data.in_library {
                    IconName::Check
                } else {
                    IconName::Plus
                },
                22.0,
            )
            .color(t.text),
        );

    let info = el()
        .key("hero-info")
        .size(50.0, 50.0)
        .radius(PILL)
        .center()
        .fill(t.text.alpha(0.1))
        .border(1.0, t.text.alpha(0.16))
        .hover_fill(t.text.alpha(0.18))
        .motion(motion::SNAPPY)
        .role("button")
        .label("More info")
        .on_press(move |s: &mut App| on_info(s))
        .child(icon(IconName::Info, 22.0).color(t.text));

    let mut copy = col().gap(24.0).child(meta_row);
    if !data.synopsis.is_empty() {
        copy = copy.child(
            text(data.synopsis.to_string())
                .font(TextStyle::new(18.0, 500.0).lh(27.9))
                .color(t.text)
                .max_w(576.0)
                .max_lines(3),
        );
    }
    copy = copy.child(
        row()
            .items_center()
            .gap(12.0)
            .child(play)
            .child(library)
            .child(info),
    );

    col()
        .key("hero")
        .w_full()
        .min_h(height)
        .justify_end()
        .child(art_layer)
        .child(
            col()
                .w_full()
                .max_w(672.0)
                .padding(48.0)
                .pt(96.0)
                .pb(72.0)
                .child(col().gap(24.0).child(title).child(copy)),
        )
}
