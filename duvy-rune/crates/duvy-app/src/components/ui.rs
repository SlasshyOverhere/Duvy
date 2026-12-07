//! Shared primitives: buttons, pills, cards, inputs, toasts.

use rune::tok::motion;
use rune::{El, TextStyle, col, el, row, text};

pub use crate::components::icons::{IconName, icon};
use crate::state::App;
use crate::theme::{PILL, RADIUS, RADIUS_SM, Theme};

fn label_style() -> TextStyle {
    TextStyle::new(13.0, 500.0)
}

fn body_style() -> TextStyle {
    TextStyle::new(14.0, 400.0)
}

/// A text button. Variants mirror the original `btn` classes.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonKind {
    #[default]
    Ghost,
    Primary,
    Soft,
    Danger,
    Text,
}

pub fn button(
    theme: Theme,
    label: &str,
    kind: ButtonKind,
    icon_name: Option<IconName>,
    on_press: impl Fn(&mut App) + 'static,
) -> El {
    let (fill, ink) = match kind {
        ButtonKind::Primary => (theme.accent, theme.accent_ink),
        ButtonKind::Danger => (theme.danger, rune::Color::WHITE),
        ButtonKind::Soft => (theme.text.alpha(0.10), theme.text),
        ButtonKind::Ghost => (rune::Color::TRANSPARENT, theme.text),
        ButtonKind::Text => (rune::Color::TRANSPARENT, theme.muted),
    };
    let mut b = el()
        .padding(10.0)
        .px(14.0)
        .radius(RADIUS_SM)
        .items_center()
        .gap(7.0)
        .fill(fill)
        .hover_fill(if kind == ButtonKind::Primary {
            theme.accent.alpha(0.9)
        } else {
            theme.text.alpha(0.08)
        })
        .motion(motion::SNAPPY)
        .on_press(move |s: &mut App| on_press(s));
    if kind == ButtonKind::Ghost {
        b = b.border(1.0, theme.line);
    }
    if let Some(name) = icon_name {
        b = b.child(icon(name, 17.0));
    }
    b.child(text(label).font(TextStyle::new(14.0, 500.0)).color(ink))
}

pub fn icon_button(
    name: IconName,
    label: &str,
    on_press: impl Fn(&mut App, &mut rune::Tx) + 'static,
) -> El {
    el().key(label.to_string())
        .size(34.0, 34.0)
        .radius(RADIUS_SM)
        .center()
        .hover_fill(rune::Color::WHITE.alpha(0.08))
        .motion(motion::SNAPPY)
        .role("button")
        .label(label)
        .on_press_tx(move |s: &mut App, tx: &mut rune::Tx| on_press(s, tx))
        .child(icon(name, 17.0))
}

/// A small capsule of metadata.
pub fn pill(theme: Theme, label: &str, tone: crate::state::ToastTone) -> El {
    let color = match tone {
        crate::state::ToastTone::Success => theme.good,
        crate::state::ToastTone::Error => theme.danger,
        crate::state::ToastTone::Info => theme.muted,
    };
    el().radius(PILL)
        .padding(4.0)
        .px(10.0)
        .fill(theme.text.alpha(0.06))
        .child(text(label).font(TextStyle::new(12.0, 500.0)).color(color))
}

/// A panel with the app's one dark surface tone.
pub fn card(theme: Theme) -> El {
    el().radius(RADIUS)
        .fill(theme.surface)
        .border(1.0, theme.line)
        .padding(16.0)
}

/// A section heading row: title on the left, optional action on the right.
pub fn section_head(theme: Theme, title: &str, action: Option<El>) -> El {
    let mut r = row().w_full().items_center().justify_between().child(
        text(title)
            .font(TextStyle::new(20.0, 600.0))
            .color(theme.text),
    );
    if let Some(action) = action {
        r = r.child(action);
    }
    r
}

/// An empty state block.
pub fn empty(theme: Theme, title: &str, body: &str) -> El {
    col()
        .w_full()
        .padding(48.0)
        .gap(8.0)
        .items_center()
        .justify_center()
        .child(
            text(title)
                .font(TextStyle::new(18.0, 600.0))
                .color(theme.text),
        )
        .child(text(body).font(body_style()).color(theme.muted))
}

/// An editable single-line field. The form owns the `TextEdit` in its state and
/// maps it back through `on_edit`.
pub fn text_field(
    theme: Theme,
    edit: &rune::TextEdit,
    placeholder: &str,
    on_edit: impl Fn(&mut App) -> &mut rune::TextEdit + 'static,
) -> El {
    rune::text_input(edit, TextStyle::new(14.0, 400.0))
        .w_full()
        .h(38.0)
        .radius(RADIUS_SM)
        .fill(theme.surface_2)
        .border(1.0, theme.line)
        .padding(10.0)
        .px(12.0)
        .color(theme.text)
        .placeholder(placeholder, theme.faint)
        .on_edit(on_edit)
}

/// A text input. `value` is the current text, `on_input` receives the new text.
pub fn input(theme: Theme, key: &str, placeholder: &str, value: &str) -> El {
    let shown = if value.is_empty() { placeholder } else { value };
    el().key(key.to_string())
        .w_full()
        .h(38.0)
        .radius(RADIUS_SM)
        .fill(theme.surface_2)
        .border(1.0, theme.line)
        .padding(10.0)
        .px(12.0)
        .items_center()
        .child(text(shown).font(body_style()).color(if value.is_empty() {
            theme.faint
        } else {
            theme.text
        }))
}

/// A labelled switch row.
pub fn switch(
    theme: Theme,
    key: &str,
    label: &str,
    on: bool,
    on_toggle: impl Fn(&mut App) + 'static,
) -> El {
    let knob_x = if on { 18.0 } else { 2.0 };
    row()
        .key(key.to_string())
        .w_full()
        .items_center()
        .justify_between()
        .padding(8.0)
        .child(text(label).font(body_style()).color(theme.text))
        .child(
            el().key("switch")
                .role("switch")
                .label(label)
                .checked(on)
                .focusable(true)
                .size(38.0, 22.0)
                .radius(11.0)
                .fill(if on {
                    theme.accent
                } else {
                    theme.text.alpha(0.16)
                })
                .motion(motion::SNAPPY)
                .on_press(move |s: &mut App| on_toggle(s))
                .child(
                    el().size(18.0, 18.0)
                        .radius(9.0)
                        .fill(if on { theme.accent_ink } else { theme.text })
                        .absolute(knob_x, 2.0),
                ),
        )
}

/// A modal confirm sheet, drawn above the page.
pub fn confirm(s: &App) -> El {
    let t = s.theme;
    let Some(dialog) = &s.confirm else {
        return el().w(0.0);
    };
    el().key("confirm-scrim")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(rune::Color::BLACK.alpha(0.55))
        .center()
        .on_press(|s: &mut App| s.confirm = None)
        .child(
            col()
                .key("confirm")
                .w(420.0)
                .gap(14.0)
                .padding(22.0)
                .radius(RADIUS)
                .fill(t.surface_2)
                .border(1.0, t.line_strong)
                .child(
                    text(dialog.title.clone())
                        .font(TextStyle::new(18.0, 600.0))
                        .color(t.text),
                )
                .child(
                    text(dialog.body.clone())
                        .font(TextStyle::new(14.0, 400.0))
                        .color(t.muted),
                )
                .child(
                    row()
                        .w_full()
                        .justify_end()
                        .gap(8.0)
                        .child(button(
                            t,
                            "Cancel",
                            ButtonKind::Ghost,
                            None,
                            |s: &mut App| s.confirm = None,
                        ))
                        .child(button(
                            t,
                            &dialog.accept,
                            if dialog.danger {
                                ButtonKind::Danger
                            } else {
                                ButtonKind::Primary
                            },
                            None,
                            |s: &mut App| s.confirm = None,
                        )),
                ),
        )
}

/// Toast stack drawn above the page.
pub fn toasts(s: &App) -> El {
    let t = s.theme;
    col()
        .key("toasts")
        .absolute(0.0, 0.0)
        .w_full()
        .padding(24.0)
        .gap(8.0)
        .items_end()
        .children(s.toasts.iter().map(|toast| {
            let tone = match toast.tone {
                crate::state::ToastTone::Success => t.good,
                crate::state::ToastTone::Error => t.danger,
                crate::state::ToastTone::Info => t.muted,
            };
            let id = toast.id;
            row()
                .key(id.to_string())
                .gap(10.0)
                .padding(12.0)
                .px(14.0)
                .radius(RADIUS_SM)
                .fill(t.surface_2)
                .border(1.0, t.line)
                .child(el().size(8.0, 8.0).radius(4.0).fill(tone))
                .child(
                    text(toast.text.clone())
                        .font(TextStyle::new(13.0, 400.0))
                        .color(t.text),
                )
                .child(
                    el().padding(4.0)
                        .radius(4.0)
                        .hover_fill(t.text.alpha(0.08))
                        .on_press(move |s: &mut App| s.dismiss_toast(id))
                        .child(icon(IconName::X, 14.0)),
                )
        }))
}
