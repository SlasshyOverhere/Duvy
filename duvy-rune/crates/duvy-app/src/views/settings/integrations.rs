//! Settings sections backed by accounts and addons.
//!
//! The backend is not wired in this build. Every control edits a thread-local
//! IntegrationsState instead, so tabs, toggles, fields and list actions still
//! respond; a real install or sign-in replaces those edits later.

use std::cell::RefCell;

use rune::tok::motion;
use rune::{Cx, El, Key, KeyEvent, TextStyle, Tx, col, el, row, text};

use crate::components::media::poster_card;
use crate::components::ui::{ButtonKind, IconName, button, icon, input, switch};
use crate::route::SettingsSection;
use crate::state::{App, ToastTone};
use crate::theme::{PILL, RADIUS, RADIUS_SM, Theme};

// ---------------------------------------------------------------------------
// Local UI state
// ---------------------------------------------------------------------------

/// A text field in these panels; each maps to one string in IntegrationsState.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    AddonUrl,
    DebridKey,
    ServerUrl,
    ServerUser,
    ServerPassword,
    TraktClientId,
    TraktClientSecret,
    AccountEmail(Account),
    AccountPassword(Account),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Account {
    Nuvio,
    Stremio,
}

fn account_slug(account: Account) -> &'static str {
    match account {
        Account::Nuvio => "nuvio",
        Account::Stremio => "stremio",
    }
}

fn account_name(account: Account) -> &'static str {
    match account {
        Account::Nuvio => "Nuvio Cloud",
        Account::Stremio => "Stremio",
    }
}

#[derive(Clone)]
struct AddonRow {
    name: String,
    url: String,
    version: &'static str,
    description: &'static str,
    resources: &'static str,
    catalogs: usize,
    enabled: bool,
    builtin: bool,
    setup_required: bool,
    configure_url: Option<&'static str>,
}

#[derive(Clone)]
struct ServerRow {
    kind: usize,
    name: String,
    url: String,
    user: String,
}

#[derive(Clone, Default)]
struct AccountState {
    email: String,
    password: String,
    signed_in: bool,
    auto: bool,
    note: Option<String>,
    bad: bool,
    last_sync: Option<String>,
    profiles: Vec<String>,
    profile: usize,
}

const PROVIDERS: [(&str, &str); 4] = [
    (
        "Real-Debrid",
        "Private API token from real-debrid.com/apitoken.",
    ),
    ("AllDebrid", "API key from alldebrid.com/apikeys."),
    ("Premiumize", "API key from your Premiumize account page."),
    ("TorBox", "API key from torbox.app/settings."),
];

const SERVER_KINDS: [&str; 2] = ["Jellyfin", "Emby"];

struct IntegrationsState {
    addon_url: String,
    addon_error: Option<String>,
    addons: Vec<AddonRow>,
    remove_confirm: Option<usize>,
    debrid_tab: usize,
    debrid_keys: [String; 4],
    debrid_connected: [bool; 4],
    debrid_revealed: [bool; 4],
    debrid_error: Option<String>,
    server_keys: [String; 3],
    server_kind: usize,
    server_error: Option<String>,
    servers: Vec<ServerRow>,
    browse: Option<usize>,
    trail: Vec<String>,
    trakt_connected: bool,
    trakt_scrobble: bool,
    trakt_note: Option<String>,
    trakt_code: Option<String>,
    trakt_client_id: String,
    trakt_client_secret: String,
    trakt_result: Option<String>,
    nuvio: AccountState,
    stremio: AccountState,
    auto_update: bool,
    update_note: Option<String>,
    show_notes: bool,
}

impl Default for IntegrationsState {
    fn default() -> Self {
        IntegrationsState {
            addon_url: String::new(),
            addon_error: None,
            addons: vec![
                AddonRow {
                    name: "Cinemeta".into(),
                    url: "https://v3-cinemeta.strem.io".into(),
                    version: "3.0.0",
                    description: "Metadata and catalogs for movies and shows.",
                    resources: "Metadata · Catalogs",
                    catalogs: 4,
                    enabled: true,
                    builtin: true,
                    setup_required: false,
                    configure_url: None,
                },
                AddonRow {
                    name: "OpenSubtitles v3".into(),
                    url: "https://opensubtitles-v3.strem.io".into(),
                    version: "1.2.0",
                    description: "Subtitles in every language the community has uploaded.",
                    resources: "Subtitles",
                    catalogs: 0,
                    enabled: true,
                    builtin: false,
                    setup_required: false,
                    configure_url: None,
                },
                AddonRow {
                    name: "Torrentio".into(),
                    url: "https://torrentio.strem.fun".into(),
                    version: "0.1.14",
                    description: "Streams from public torrent indexes, filtered by quality.",
                    resources: "Streams",
                    catalogs: 0,
                    enabled: true,
                    builtin: false,
                    setup_required: false,
                    configure_url: Some("https://torrentio.strem.fun/configure"),
                },
                AddonRow {
                    name: "Community Subtitles".into(),
                    url: "https://subtitles.example/manifest.json".into(),
                    version: "0.4.2",
                    description: "A sideloaded subtitle addon, kept installed but switched off.",
                    resources: "Subtitles",
                    catalogs: 0,
                    enabled: false,
                    builtin: false,
                    setup_required: true,
                    configure_url: Some("https://subtitles.example/configure"),
                },
            ],
            remove_confirm: None,
            debrid_tab: 0,
            debrid_keys: std::array::from_fn(|_| String::new()),
            debrid_connected: [false; 4],
            debrid_revealed: [false; 4],
            debrid_error: None,
            server_keys: std::array::from_fn(|_| String::new()),
            server_kind: 0,
            server_error: None,
            servers: vec![
                ServerRow {
                    kind: 0,
                    name: "Living Room".into(),
                    url: "http://192.168.1.10:8096".into(),
                    user: "duvy".into(),
                },
                ServerRow {
                    kind: 1,
                    name: "Office".into(),
                    url: "http://192.168.1.22:8096".into(),
                    user: "duvy".into(),
                },
            ],
            browse: None,
            trail: Vec::new(),
            trakt_connected: false,
            trakt_scrobble: true,
            trakt_note: None,
            trakt_code: None,
            trakt_client_id: String::new(),
            trakt_client_secret: String::new(),
            trakt_result: None,
            nuvio: AccountState {
                email: "you@example.com".into(),
                signed_in: true,
                auto: true,
                last_sync: Some("Just now".into()),
                profiles: vec!["Main".into(), "Kids".into()],
                profile: 0,
                ..AccountState::default()
            },
            stremio: AccountState::default(),
            auto_update: true,
            update_note: None,
            show_notes: true,
        }
    }
}

impl IntegrationsState {
    fn field_mut(&mut self, field: Field) -> &mut String {
        match field {
            Field::AddonUrl => &mut self.addon_url,
            Field::DebridKey => &mut self.debrid_keys[self.debrid_tab],
            Field::ServerUrl => &mut self.server_keys[0],
            Field::ServerUser => &mut self.server_keys[1],
            Field::ServerPassword => &mut self.server_keys[2],
            Field::TraktClientId => &mut self.trakt_client_id,
            Field::TraktClientSecret => &mut self.trakt_client_secret,
            Field::AccountEmail(account) => &mut self.account_mut(account).email,
            Field::AccountPassword(account) => &mut self.account_mut(account).password,
        }
    }

    fn account(&self, account: Account) -> &AccountState {
        match account {
            Account::Nuvio => &self.nuvio,
            Account::Stremio => &self.stremio,
        }
    }

    fn account_mut(&mut self, account: Account) -> &mut AccountState {
        match account {
            Account::Nuvio => &mut self.nuvio,
            Account::Stremio => &mut self.stremio,
        }
    }
}

thread_local! {
    /// UI-only state for these panels, one per UI thread.
    static STATE: RefCell<IntegrationsState> = RefCell::new(IntegrationsState::default());
}

fn with_state<R>(f: impl FnOnce(&mut IntegrationsState) -> R) -> R {
    STATE.with(|state| f(&mut state.borrow_mut()))
}

// ---------------------------------------------------------------------------
// Shared pieces
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum Tone {
    Good,
    Warn,
    Muted,
}

fn panel(t: Theme) -> El {
    col()
        .w_full()
        .padding(22.0)
        .px(24.0)
        .radius(16.0)
        .fill(t.surface)
        .border(1.0, t.line)
}

fn panel_title(t: Theme, title: &str) -> El {
    text(title).font(TextStyle::new(15.0, 650.0)).color(t.text)
}

fn hint(t: Theme, body: &str) -> El {
    text(body)
        .font(TextStyle::new(12.5, 400.0))
        .color(t.text.alpha(0.58))
        .w_full()
        .wrap()
        .pt(5.0)
}

fn note(t: Theme, body: &str) -> El {
    row()
        .w_full()
        .items_start()
        .gap(9.0)
        .padding(11.0)
        .px(13.0)
        .radius(10.0)
        .fill(t.text.alpha(0.03))
        .border(1.0, t.text.alpha(0.05))
        .child(icon(IconName::Info, 14.0).color(t.faint).mt(1.0))
        .child(
            text(body)
                .font(TextStyle::new(11.5, 400.0))
                .color(t.muted)
                .grow(1.0)
                .min_w(0.0)
                .wrap(),
        )
}

fn badge(t: Theme, label: &str, tone: Tone) -> El {
    let color = match tone {
        Tone::Good => t.good,
        Tone::Warn => t.warn,
        Tone::Muted => t.faint,
    };
    let mark = text(label).font(TextStyle::new(10.5, 600.0)).color(color);
    match tone {
        Tone::Muted => mark,
        _ => el()
            .radius(PILL)
            .padding(2.0)
            .px(8.0)
            .border(1.0, color.alpha(0.42))
            .child(mark),
    }
}

fn settings_row(t: Theme, title: &str, desc: &str, control: El) -> El {
    row()
        .w_full()
        .items_center()
        .gap(24.0)
        .py(14.0)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(text(title).font(TextStyle::new(13.5, 600.0)).color(t.text))
                .children((!desc.is_empty()).then(|| {
                    text(desc)
                        .font(TextStyle::new(12.5, 400.0))
                        .color(t.text.alpha(0.58))
                        .w_full()
                        .wrap()
                })),
        )
        .child(control)
}

fn value_row(t: Theme, label: &str, value: &str) -> El {
    settings_row(
        t,
        label,
        "",
        text(value).font(TextStyle::new(13.0, 500.0)).color(t.muted),
    )
}

fn toggle_row(
    t: Theme,
    key: &str,
    title: &str,
    desc: &str,
    on: bool,
    on_toggle: impl Fn(&mut App) + 'static,
) -> El {
    col()
        .w_full()
        .gap(3.0)
        .child(switch(t, key, title, on, on_toggle))
        .children((!desc.is_empty()).then(|| {
            text(desc)
                .font(TextStyle::new(12.5, 400.0))
                .color(t.text.alpha(0.58))
                .pl(8.0)
                .w_full()
                .wrap()
        }))
}

fn labelled(t: Theme, label: &str, control: El) -> El {
    col()
        .grow(1.0)
        .min_w(180.0)
        .gap(6.0)
        .child(text(label).font(TextStyle::new(11.5, 600.0)).color(t.faint))
        .child(control)
}

fn segment(
    t: Theme,
    key: &str,
    label: &str,
    active: bool,
    on_press: impl Fn(&mut App) + 'static,
) -> El {
    el().key(key)
        .padding(7.0)
        .px(15.0)
        .radius(PILL)
        .fill(if active {
            t.text.alpha(0.09)
        } else {
            rune::Color::TRANSPARENT
        })
        .hover_fill(t.text.alpha(0.06))
        .motion(motion::SNAPPY)
        .role("tab")
        .label(label)
        .checked(active)
        .on_press(move |s: &mut App| on_press(s))
        .child(
            text(label)
                .font(TextStyle::new(12.5, 600.0))
                .color(if active { t.text } else { t.muted }),
        )
}

fn tab_bar(t: Theme, items: Vec<El>) -> El {
    row()
        .flex_wrap()
        .items_center()
        .gap(2.0)
        .padding(3.0)
        .radius(PILL)
        .fill(t.text.alpha(0.04))
        .border(1.0, t.text.alpha(0.06))
        .children(items)
}

fn icon_action(
    t: Theme,
    key: String,
    name: IconName,
    label: &str,
    enabled: bool,
    rotate: f32,
    on_press: impl Fn(&mut App) + 'static,
) -> El {
    el().key(key)
        .size(32.0, 32.0)
        .radius(RADIUS_SM)
        .center()
        .hover_fill(if enabled {
            t.text.alpha(0.08)
        } else {
            rune::Color::TRANSPARENT
        })
        .disabled(!enabled)
        .motion(motion::SNAPPY)
        .role("button")
        .label(label)
        .on_press(move |s: &mut App| {
            if enabled {
                on_press(s);
            }
        })
        .child(icon(name, 15.0).rotate(rotate).color(if enabled {
            t.muted
        } else {
            t.faint.alpha(0.45)
        }))
}

fn link(t: Theme, label: &str, on_press: impl Fn(&mut App) + 'static) -> El {
    el().role("button")
        .label(label.to_string())
        .padding(4.0)
        .radius(RADIUS_SM)
        .hover_fill(t.text.alpha(0.04))
        .on_press(move |s: &mut App| on_press(s))
        .child(
            text(label.to_string())
                .font(TextStyle::new(13.0, 500.0))
                .color(t.accent),
        )
}

fn field(t: Theme, key: &str, placeholder: &str, value: &str, target: Field) -> El {
    input(t, key, placeholder, value)
        .focusable(true)
        .focus_on_press()
        .role("textbox")
        .label(placeholder)
        .focus_ring(1.0, 0.0, t.accent)
        .on_key(move |s: &mut App, key: &KeyEvent, tx: &mut Tx| edit_key(target, s, key, tx))
}

// ---------------------------------------------------------------------------
// Text editing
// ---------------------------------------------------------------------------

fn edit_key(target: Field, s: &mut App, key: &KeyEvent, tx: &mut Tx) -> bool {
    match &key.key {
        Key::Text(typed) if !(key.mods.cmd || key.mods.ctrl || key.mods.alt) => {
            with_state(|state| state.field_mut(target).push_str(typed));
            true
        }
        Key::Backspace => {
            with_state(|state| {
                state.field_mut(target).pop();
            });
            true
        }
        Key::Escape => {
            tx.blur();
            true
        }
        Key::Enter => {
            submit_field(target, s);
            true
        }
        _ => false,
    }
}

fn submit_field(target: Field, s: &mut App) {
    match target {
        Field::AddonUrl => install_addon(s),
        Field::DebridKey => connect_debrid(s),
        Field::ServerUrl | Field::ServerUser | Field::ServerPassword => add_server(s),
        Field::TraktClientId | Field::TraktClientSecret => begin_trakt_device(s),
        Field::AccountEmail(account) | Field::AccountPassword(account) => {
            submit_account(s, account, false)
        }
    }
}

// ---------------------------------------------------------------------------
// Addons
// ---------------------------------------------------------------------------

fn normalize_addon_url(raw: &str) -> Result<String, &'static str> {
    let value = raw.trim();
    if value.is_empty() {
        return Err("Enter an addon URL.");
    }
    let with_scheme = if let Some(rest) = value.strip_prefix("stremio://") {
        format!("https://{rest}")
    } else if value.contains("://") {
        value.to_string()
    } else {
        format!("https://{value}")
    };
    if !(with_scheme.starts_with("http://") || with_scheme.starts_with("https://")) {
        return Err("Addon URL must start with http:// or https://.");
    }
    let host = with_scheme
        .split("://")
        .nth(1)
        .unwrap_or("")
        .split('/')
        .next()
        .unwrap_or("");
    let hostname = host.split(':').next().unwrap_or("");
    if hostname.is_empty() || (!hostname.contains('.') && hostname != "localhost") {
        return Err("That does not look like a valid host.");
    }
    Ok(with_scheme.trim_end_matches('/').to_string())
}

fn addon_name(url: &str) -> String {
    let host = url.split("://").nth(1).unwrap_or(url);
    let host = host.split('/').next().unwrap_or(host);
    host.trim_start_matches("www.").to_string()
}

fn fail_addon(s: &mut App, message: &str) {
    with_state(|state| state.addon_error = Some(message.to_string()));
    s.toast(ToastTone::Error, message);
}

fn install_addon(s: &mut App) {
    let raw = with_state(|state| state.addon_url.clone());
    let url = match normalize_addon_url(&raw) {
        Ok(url) => url,
        Err(message) => {
            fail_addon(s, message);
            return;
        }
    };
    if with_state(|state| state.addons.iter().any(|addon| addon.url == url)) {
        fail_addon(s, "That addon is already installed.");
        return;
    }
    let name = addon_name(&url);
    with_state(|state| {
        state.addons.push(AddonRow {
            name: name.clone(),
            url,
            version: "1.0.0",
            description: "Installed from a manifest URL.",
            resources: "Catalogs · Metadata",
            catalogs: 0,
            enabled: true,
            builtin: false,
            setup_required: false,
            configure_url: None,
        });
        state.addon_url.clear();
        state.addon_error = None;
    });
    s.toast(ToastTone::Success, format!("{name} installed"));
}

fn quick_cinemeta(s: &mut App) {
    let installed = with_state(|state| state.addons.iter().any(|addon| addon.builtin));
    if installed {
        s.toast(ToastTone::Info, "Cinemeta is installed by default");
    }
}

fn toggle_addon(index: usize, s: &mut App) {
    let changed = with_state(|state| {
        let Some(addon) = state.addons.get_mut(index) else {
            return None;
        };
        addon.enabled = !addon.enabled;
        Some((addon.name.clone(), addon.enabled))
    });
    if let Some((name, on)) = changed {
        s.toast(
            ToastTone::Info,
            format!("{name} {}", if on { "enabled" } else { "disabled" }),
        );
    }
}

fn move_addon(index: usize, delta: isize) {
    with_state(|state| {
        let target = index as isize + delta;
        if target >= 0 && (target as usize) < state.addons.len() {
            state.addons.swap(index, target as usize);
        }
    });
}

fn refresh_addon(s: &mut App, index: usize) {
    let name = with_state(|state| state.addons.get(index).map(|addon| addon.name.clone()));
    if let Some(name) = name {
        s.toast(ToastTone::Success, format!("{name} refreshed"));
    }
}

fn remove_addon(s: &mut App, index: usize) {
    let name = with_state(|state| {
        state.remove_confirm = None;
        if index < state.addons.len() {
            Some(state.addons.remove(index).name)
        } else {
            None
        }
    });
    if let Some(name) = name {
        s.toast(ToastTone::Info, format!("{name} removed"));
    }
}

fn addon_card(t: Theme, index: usize, addon: &AddonRow, total: usize, confirming: bool) -> El {
    let dim = if addon.enabled { 1.0 } else { 0.55 };
    let initial = addon
        .name
        .chars()
        .next()
        .unwrap_or('?')
        .to_uppercase()
        .to_string();
    let tags = if addon.catalogs > 0 {
        format!(
            "{} · {} {}",
            addon.resources,
            addon.catalogs,
            if addon.catalogs == 1 {
                "catalog"
            } else {
                "catalogs"
            }
        )
    } else {
        addon.resources.to_string()
    };

    let toggle = if addon.builtin {
        row()
            .items_center()
            .gap(9.0)
            .child(
                text("Enabled")
                    .font(TextStyle::new(12.5, 500.0))
                    .color(t.text),
            )
            .child(
                text("Installed by default.")
                    .font(TextStyle::new(11.5, 400.0))
                    .color(t.text.alpha(0.46)),
            )
    } else {
        row()
            .items_center()
            .gap(9.0)
            .flex_wrap()
            .child(el().w(54.0).child(switch(
                t,
                &format!("addon-toggle-{index}"),
                "",
                addon.enabled,
                move |s: &mut App| toggle_addon(index, s),
            )))
            .child(
                text(if addon.enabled { "Enabled" } else { "Disabled" })
                    .font(TextStyle::new(12.5, 500.0))
                    .color(t.text),
            )
            .child(
                text(if addon.enabled {
                    "Used for catalogs, metadata and streams."
                } else {
                    "Installed, but switched off."
                })
                .font(TextStyle::new(11.5, 400.0))
                .color(t.text.alpha(0.46)),
            )
    };

    let actions = if confirming {
        row()
            .items_center()
            .gap(6.0)
            .child(button(
                t,
                "Remove",
                ButtonKind::Danger,
                Some(IconName::Trash),
                move |s: &mut App| remove_addon(s, index),
            ))
            .child(button(t, "Keep", ButtonKind::Text, None, |_: &mut App| {
                with_state(|state| state.remove_confirm = None)
            }))
    } else {
        row()
            .items_center()
            .gap(2.0)
            .flex_wrap()
            .child(icon_action(
                t,
                format!("addon-up-{index}"),
                IconName::Chevron,
                "Move addon up",
                index > 0,
                -std::f32::consts::FRAC_PI_2,
                move |_s| move_addon(index, -1),
            ))
            .child(icon_action(
                t,
                format!("addon-down-{index}"),
                IconName::Chevron,
                "Move addon down",
                index + 1 < total,
                std::f32::consts::FRAC_PI_2,
                move |_s| move_addon(index, 1),
            ))
            .child(icon_action(
                t,
                format!("addon-refresh-{index}"),
                IconName::Refresh,
                "Refresh addon",
                true,
                0.0,
                move |s| refresh_addon(s, index),
            ))
            .children(addon.configure_url.map(|url| {
                button(
                    t,
                    "Configure",
                    ButtonKind::Ghost,
                    Some(IconName::External),
                    move |s: &mut App| s.toast(ToastTone::Info, format!("Opened {url}")),
                )
            }))
            .child(icon_action(
                t,
                format!("addon-remove-{index}"),
                IconName::Trash,
                "Remove addon",
                true,
                0.0,
                move |_s| with_state(|state| state.remove_confirm = Some(index)),
            ))
    };

    row()
        .key(format!("addon-card-{index}"))
        .w_full()
        .items_start()
        .gap(18.0)
        .padding(18.0)
        .px(20.0)
        .radius(14.0)
        .fill(t.surface)
        .border(1.0, t.line)
        .child(
            el().size(48.0, 48.0).center().child(
                text(initial)
                    .font(TextStyle::new(20.0, 650.0))
                    .color(t.faint.alpha(dim)),
            ),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(
                    row()
                        .items_center()
                        .gap(9.0)
                        .flex_wrap()
                        .child(
                            text(addon.name.clone())
                                .font(TextStyle::new(14.5, 650.0))
                                .color(t.text.alpha(dim)),
                        )
                        .child(
                            text(format!("v{}", addon.version))
                                .font(TextStyle::new(11.0, 400.0))
                                .color(t.faint),
                        )
                        .children(
                            addon
                                .setup_required
                                .then(|| badge(t, "Setup required", Tone::Warn)),
                        ),
                )
                .child(
                    text(addon.url.clone())
                        .font(TextStyle::new(11.0, 400.0))
                        .color(t.text.alpha(0.48))
                        .max_lines(1)
                        .truncate(),
                )
                .child(
                    text(addon.description)
                        .font(TextStyle::new(12.5, 400.0))
                        .color(t.muted.alpha(dim))
                        .w_full()
                        .wrap(),
                )
                .child(
                    text(tags)
                        .font(TextStyle::new(11.0, 400.0))
                        .color(t.text.alpha(0.48))
                        .pt(3.0),
                )
                .child(el().pt(12.0).child(toggle)),
        )
        .child(actions)
}

fn install_card(t: Theme, url: &str, error: Option<&str>) -> El {
    col().w_full().gap(16.0).padding(22.0).px(24.0).radius(16.0)
        .fill(t.surface).border(1.0, t.line)
        .child(
            col().gap(4.0)
                .child(panel_title(t, "Install from URL"))
                .child(hint(t, "Paste an addon link. A trailing manifest.json is resolved automatically.")),
        )
        .child(
            row().w_full().items_center().gap(10.0).flex_wrap()
                .child(
                    el().grow(1.0).min_w(260.0).child(field(
                        t,
                        "addons-url",
                        "https://example.com/manifest.json",
                        url,
                        Field::AddonUrl,
                    )),
                )
                .child(
                    button(t, "Install", ButtonKind::Primary, Some(IconName::Download), |s: &mut App| {
                        install_addon(s)
                    })
                    .key("addons-install"),
                ),
        )
        .child(
            row().items_center().gap(12.0).flex_wrap()
                .child(button(t, "Add Cinemeta (metadata only)", ButtonKind::Soft, None, |s: &mut App| {
                    quick_cinemeta(s)
                }))
                .child(
                    text("Catalog and metadata addon. Add a stream addon of your choice for playback.")
                        .font(TextStyle::new(11.5, 400.0))
                        .color(t.text.alpha(0.55))
                        .max_w(420.0)
                        .wrap(),
                ),
        )
        .children(error.map(|message| {
            text(message).font(TextStyle::new(12.0, 400.0)).color(t.danger).w_full().wrap()
        }))
}

fn addon_empty(t: Theme) -> El {
    col()
        .w_full()
        .gap(8.0)
        .padding(48.0)
        .items_center()
        .justify_center()
        .child(icon(IconName::Puzzle, 26.0).color(t.faint))
        .child(
            text("No addons installed")
                .font(TextStyle::new(18.0, 600.0))
                .color(t.text),
        )
        .child(
            text("Without a catalog addon the home screen stays empty. Without a stream addon, playback has no sources.")
                .font(TextStyle::new(13.0, 400.0))
                .color(t.muted)
                .wrap(),
        )
}

fn addons(s: &App) -> El {
    let t = s.theme;
    let (url, error, rows, confirm) = with_state(|state| {
        (
            state.addon_url.clone(),
            state.addon_error.clone(),
            state.addons.clone(),
            state.remove_confirm,
        )
    });
    let total = rows.len();
    col().w_full().gap(12.0)
        .child(install_card(t, &url, error.as_deref()))
        .children(rows.is_empty().then(|| addon_empty(t)))
        .child(
            col().w_full().gap(12.0)
                .children(rows.iter().enumerate().map(|(index, addon)| {
                    addon_card(t, index, addon, total, confirm == Some(index))
                })),
        )
        .child(note(
            t,
            "Stream addons supply the sources. Debrid keys and media servers are set up in Settings.",
        ))
}

// ---------------------------------------------------------------------------
// Debrid
// ---------------------------------------------------------------------------

fn connect_debrid(s: &mut App) {
    let (provider, key) = with_state(|state| {
        (
            PROVIDERS[state.debrid_tab].0,
            state.debrid_keys[state.debrid_tab].trim().to_string(),
        )
    });
    if key.is_empty() {
        let message = format!("Enter your {provider} key first.");
        with_state(|state| state.debrid_error = Some(message.clone()));
        s.toast(ToastTone::Error, message);
        return;
    }
    with_state(|state| {
        let tab = state.debrid_tab;
        state.debrid_connected[tab] = true;
        state.debrid_error = None;
    });
    s.toast(ToastTone::Success, format!("{provider} connected"));
}

fn disconnect_debrid(s: &mut App) {
    let provider = with_state(|state| {
        let tab = state.debrid_tab;
        state.debrid_connected[tab] = false;
        state.debrid_keys[tab].clear();
        state.debrid_error = None;
        PROVIDERS[tab].0
    });
    s.toast(ToastTone::Info, format!("{provider} disconnected"));
}

fn masked(value: &str) -> String {
    "•".repeat(value.chars().count())
}

fn form_error(t: Theme, message: &str) -> El {
    text(message.to_string())
        .font(TextStyle::new(12.0, 400.0))
        .color(t.danger)
        .w_full()
        .wrap()
        .pt(8.0)
}

fn debrid(s: &App) -> El {
    let t = s.theme;
    let (tab, key, connected, revealed, error) = with_state(|state| {
        (
            state.debrid_tab,
            state.debrid_keys[state.debrid_tab].clone(),
            state.debrid_connected[state.debrid_tab],
            state.debrid_revealed[state.debrid_tab],
            state.debrid_error.clone(),
        )
    });
    let (_, provider_hint) = PROVIDERS[tab];
    let shown = if revealed { key } else { masked(&key) };
    let tabs: Vec<El> = PROVIDERS
        .iter()
        .copied()
        .enumerate()
        .map(|(index, (name, _))| {
            segment(
                t,
                &format!("debrid-tab-{index}"),
                name,
                tab == index,
                move |_s: &mut App| {
                    with_state(|state| {
                        state.debrid_tab = index;
                        state.debrid_error = None;
                    })
                },
            )
        })
        .collect();
    col().w_full().gap(16.0)
        .child(
            panel(t)
                .child(
                    row().w_full().items_center().justify_between().gap(14.0)
                        .child(panel_title(t, "Debrid accounts"))
                        .child(badge(
                            t,
                            if connected { "Connected" } else { "Not connected" },
                            if connected { Tone::Good } else { Tone::Muted },
                        )),
                )
                .child(hint(
                    t,
                    "A debrid account turns a torrent the provider already has cached into a direct HTTPS link, so playback starts without waiting on peers.",
                ))
                .child(el().pt(14.0).child(tab_bar(t, tabs)))
                .child(
                    row().w_full().items_center().gap(10.0).flex_wrap().pt(14.0)
                        .child(
                            el().grow(1.0).min_w(240.0).child(field(
                                t,
                                &format!("debrid-key-{tab}"),
                                if connected {
                                    "Paste a new key to replace the stored one"
                                } else {
                                    "Paste your API key"
                                },
                                &shown,
                                Field::DebridKey,
                            )),
                        )
                        .child(button(
                            t,
                            if revealed { "Hide" } else { "Show" },
                            ButtonKind::Soft,
                            Some(IconName::Key),
                            |_s: &mut App| {
                                with_state(|state| {
                                    let tab = state.debrid_tab;
                                    state.debrid_revealed[tab] = !state.debrid_revealed[tab];
                                })
                            },
                        ))
                        .child(button(
                            t,
                            if connected { "Replace" } else { "Connect" },
                            ButtonKind::Primary,
                            Some(IconName::Check),
                            connect_debrid,
                        ))
                        .children(connected.then(|| {
                            button(t, "Disconnect", ButtonKind::Danger, Some(IconName::X), disconnect_debrid)
                        })),
                )
                .child(hint(t, provider_hint))
                .children(error.map(|message| form_error(t, &message))),
        )
        .child(note(
            t,
            "One connected account is enough. Playback prefers any provider that already has the torrent cached; otherwise it is queued and the request waits up to 30 seconds.",
        ))
}

// ---------------------------------------------------------------------------
// Media servers
// ---------------------------------------------------------------------------

fn server_name(url: &str) -> String {
    let host = url
        .split("://")
        .nth(1)
        .unwrap_or(url)
        .split('/')
        .next()
        .unwrap_or(url);
    let host = host.split(':').next().unwrap_or(host);
    if host.is_empty() {
        "Media server".to_string()
    } else {
        host.to_string()
    }
}

fn fail_server(s: &mut App, message: &str) {
    with_state(|state| state.server_error = Some(message.to_string()));
    s.toast(ToastTone::Error, message);
}

fn add_server(s: &mut App) {
    let (url, user, kind) = with_state(|state| {
        (
            state.server_keys[0].trim().to_string(),
            state.server_keys[1].trim().to_string(),
            state.server_kind,
        )
    });
    if url.is_empty() {
        fail_server(s, "Enter the server address.");
        return;
    }
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        fail_server(s, "Server address must start with http:// or https://.");
        return;
    }
    if user.is_empty() {
        fail_server(s, "Enter the username.");
        return;
    }
    let name = server_name(&url);
    with_state(|state| {
        state.servers.push(ServerRow {
            kind,
            name: name.clone(),
            url,
            user,
        });
        state.server_keys = std::array::from_fn(|_| String::new());
        state.server_error = None;
        state.browse = None;
        state.trail.clear();
    });
    s.toast(ToastTone::Success, format!("{name} added"));
}

fn remove_server(s: &mut App, index: usize) {
    let removed = with_state(|state| {
        if index >= state.servers.len() {
            return None;
        }
        let server = state.servers.remove(index);
        match state.browse {
            Some(current) if current == index => {
                state.browse = None;
                state.trail.clear();
            }
            Some(current) if current > index => state.browse = Some(current - 1),
            _ => {}
        }
        Some(server.name)
    });
    if let Some(name) = removed {
        s.toast(ToastTone::Info, format!("{name} removed"));
    }
}

fn browse_server(index: usize) {
    with_state(|state| {
        if state.browse == Some(index) {
            state.browse = None;
            state.trail.clear();
        } else {
            state.browse = Some(index);
            state.trail.clear();
        }
    });
}

fn library_items(trail: &[String]) -> Vec<(String, String, bool)> {
    let path = trail.join("/");
    let rows: &[(&str, &str, bool)] = match path.as_str() {
        "" => &[("Movies", "12 movies", true), ("Shows", "6 shows", true)],
        "Movies" => &[
            ("Dune: Part Two", "Movie · 2024", false),
            ("Arrival", "Movie · 2016", false),
            ("The Batman", "Movie · 2022", false),
            ("Spirited Away", "Movie · 2001", false),
        ],
        "Shows" => &[
            ("Severance", "Show · 2022", true),
            ("The Bear", "Show · 2022", true),
        ],
        "Shows/Severance" => &[("Season 1", "10 episodes", true)],
        "Shows/The Bear" => &[("Season 1", "8 episodes", true)],
        "Shows/Severance/Season 1" => &[
            ("Good News About Hell", "S1E1 · Episode", false),
            ("Half Loop", "S1E2 · Episode", false),
            ("In Perpetuity", "S1E3 · Episode", false),
            ("The You You Are", "S1E4 · Episode", false),
        ],
        "Shows/The Bear/Season 1" => &[
            ("System", "S1E1 · Episode", false),
            ("Hands", "S1E2 · Episode", false),
            ("Brigade", "S1E3 · Episode", false),
            ("Dogs", "S1E4 · Episode", false),
        ],
        _ => &[],
    };
    rows.iter()
        .map(|(name, sub, folder)| (name.to_string(), sub.to_string(), *folder))
        .collect()
}

fn browse_panel(t: Theme, trail: &[String]) -> El {
    let items = library_items(trail);
    let mut head = row().w_full().items_center().gap(10.0).flex_wrap();
    if !trail.is_empty() {
        head = head.child(button(
            t,
            "Back",
            ButtonKind::Ghost,
            Some(IconName::Back),
            |_s: &mut App| {
                with_state(|state| {
                    state.trail.pop();
                })
            },
        ));
    }
    head = head
        .child(
            text(if trail.is_empty() {
                "Movies and shows".to_string()
            } else {
                trail.join(" / ")
            })
            .font(TextStyle::new(13.0, 600.0))
            .color(t.muted)
            .grow(1.0)
            .min_w(0.0)
            .max_lines(1)
            .truncate(),
        )
        .child(
            text(format!("{} items", items.len()))
                .font(TextStyle::new(11.5, 400.0))
                .color(t.faint),
        );
    let grid = if items.is_empty() {
        hint(t, "Nothing here. Go back and pick another folder.")
    } else {
        row()
            .w_full()
            .flex_wrap()
            .gap(14.0)
            .children(items.into_iter().map(|(name, sub, folder)| {
                if folder {
                    let target = name.clone();
                    row()
                        .key(format!("folder-{name}"))
                        .w(200.0)
                        .h(64.0)
                        .items_center()
                        .gap(12.0)
                        .padding(12.0)
                        .px(14.0)
                        .radius(RADIUS)
                        .fill(t.text.alpha(0.04))
                        .hover_fill(t.text.alpha(0.08))
                        .motion(motion::SNAPPY)
                        .role("button")
                        .label(format!("Open {name}"))
                        .on_press(move |_s: &mut App| {
                            with_state(|state| state.trail.push(target.clone()))
                        })
                        .child(icon(IconName::Library, 18.0).color(t.muted))
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(2.0)
                                .child(
                                    text(name)
                                        .font(TextStyle::new(13.0, 600.0))
                                        .color(t.text)
                                        .max_lines(1)
                                        .truncate(),
                                )
                                .child(text(sub).font(TextStyle::new(11.0, 400.0)).color(t.faint)),
                        )
                        .child(icon(IconName::Chevron, 14.0).color(t.faint))
                } else {
                    let target = name.clone();
                    poster_card(t, &name, &sub, None, false, move |s: &mut App| {
                        s.toast(ToastTone::Info, format!("{target} would play here"));
                    })
                }
            }))
    };
    col()
        .w_full()
        .gap(14.0)
        .padding(16.0)
        .px(18.0)
        .radius(12.0)
        .fill(t.surface_2)
        .border(1.0, t.text.alpha(0.05))
        .child(head)
        .child(grid)
}

fn servers(s: &App) -> El {
    let t = s.theme;
    let (rows, kind, keys, error, browse, trail) = with_state(|state| {
        (
            state.servers.clone(),
            state.server_kind,
            state.server_keys.clone(),
            state.server_error.clone(),
            state.browse,
            state.trail.clone(),
        )
    });
    let kinds: Vec<El> = SERVER_KINDS
        .iter()
        .copied()
        .enumerate()
        .map(|(index, name)| {
            segment(
                t,
                &format!("server-kind-{index}"),
                name,
                kind == index,
                move |_s: &mut App| with_state(|state| state.server_kind = index),
            )
        })
        .collect();
    let list = rows.iter().enumerate().map(|(index, server)| {
        let browsing = browse == Some(index);
        col()
            .w_full()
            .child(settings_row(
                t,
                &server.name,
                &format!("{} · {}", server.url, server.user),
                row()
                    .items_center()
                    .gap(8.0)
                    .flex_wrap()
                    .child(badge(t, SERVER_KINDS[server.kind], Tone::Muted))
                    .child(button(
                        t,
                        if browsing { "Hide" } else { "Browse" },
                        ButtonKind::Soft,
                        Some(IconName::Library),
                        move |_s: &mut App| browse_server(index),
                    ))
                    .child(button(
                        t,
                        "Remove",
                        ButtonKind::Danger,
                        Some(IconName::Trash),
                        move |s: &mut App| remove_server(s, index),
                    )),
            ))
            .children(browsing.then(|| browse_panel(t, &trail)))
    });
    col().w_full().gap(16.0)
        .child(
            panel(t)
                .child(panel_title(t, "Media servers"))
                .child(hint(t, "Browse a Jellyfin or Emby library without leaving the app. The password is only used to sign in; the access token stays in the local database."))
                .children(rows.is_empty().then(|| hint(t, "No servers yet. Add one below.")))
                .children(list),
        )
        .child(
            panel(t)
                .child(panel_title(t, "Add a server"))
                .child(hint(t, "Use the address of the server itself, port included. The same account you use in the Jellyfin or Emby app works here."))
                .child(
                    row().items_center().gap(10.0).pt(14.0)
                        .child(text("Kind").font(TextStyle::new(11.5, 600.0)).color(t.faint))
                        .child(tab_bar(t, kinds)),
                )
                .child(
                    row().w_full().gap(12.0).flex_wrap().pt(14.0)
                        .child(labelled(t, "Address", field(t, "server-url", "http://192.168.1.10:8096", &keys[0], Field::ServerUrl)))
                        .child(labelled(t, "Username", field(t, "server-user", "duvy", &keys[1], Field::ServerUser)))
                        .child(labelled(t, "Password", field(t, "server-password", "Never stored", &masked(&keys[2]), Field::ServerPassword))),
                )
                .children(error.map(|message| form_error(t, &message)))
                .child(
                    row().w_full().justify_end().pt(14.0)
                        .child(button(t, "Add server", ButtonKind::Primary, Some(IconName::Plus), add_server)),
                ),
        )
        .child(note(t, "Posters load without a token, so a server that hides artwork from anonymous visitors shows an empty frame. Stream links stay on this machine."))
}

// ---------------------------------------------------------------------------
// Trakt
// ---------------------------------------------------------------------------

fn begin_trakt_device(s: &mut App) {
    if with_state(|state| state.trakt_connected) {
        return;
    }
    with_state(|state| {
        state.trakt_code = Some("K7Q4-M2XP".to_string());
        state.trakt_note = None;
        state.trakt_result = None;
    });
    s.toast(ToastTone::Info, "Waiting for approval on trakt.tv/activate");
}

fn cancel_trakt_code(s: &mut App) {
    with_state(|state| state.trakt_code = None);
    s.toast(ToastTone::Info, "Stopped waiting for approval");
}

fn finish_trakt(s: &mut App) {
    with_state(|state| {
        state.trakt_connected = true;
        state.trakt_code = None;
        state.trakt_note = Some("Connected as duvy.".to_string());
        state.trakt_result = None;
        state.trakt_client_secret.clear();
    });
    s.toast(ToastTone::Success, "Trakt connected");
}

fn sync_trakt(s: &mut App) {
    with_state(|state| {
        state.trakt_result =
            Some("Sync finished: 24 rows pulled from Trakt, 3 rows pushed back.".to_string())
    });
    s.toast(ToastTone::Success, "Trakt synced");
}

fn disconnect_trakt(s: &mut App) {
    with_state(|state| {
        state.trakt_connected = false;
        state.trakt_note = None;
        state.trakt_result = None;
        state.trakt_code = None;
    });
    s.toast(ToastTone::Info, "Trakt disconnected");
}

fn code_block(t: Theme, code: &str) -> El {
    text(code.to_string())
        .font(TextStyle::new(30.0, 700.0))
        .color(t.text)
        .padding(10.0)
        .px(20.0)
        .radius(RADIUS)
        .border(1.0, t.line_strong)
}

fn trakt(s: &App) -> El {
    let t = s.theme;
    let (connected, scrobble, note_text, code, client_id, client_secret, result) =
        with_state(|state| {
            (
                state.trakt_connected,
                state.trakt_scrobble,
                state.trakt_note.clone(),
                state.trakt_code.clone(),
                state.trakt_client_id.clone(),
                state.trakt_client_secret.clone(),
                state.trakt_result.clone(),
            )
        });

    let head = |title: &str, label: &str, tone: Tone| {
        row()
            .w_full()
            .items_center()
            .justify_between()
            .gap(14.0)
            .child(panel_title(t, title))
            .child(badge(t, label, tone))
    };

    let body = if connected {
        panel(t)
            .child(head("Trakt", "Connected", Tone::Good))
            .child(hint(
                t,
                "Watched flags, episode history and resume points move both ways through your own Trakt API app.",
            ))
            .child(settings_row(
                t,
                "duvy",
                "History merges newest-write-wins, so neither device overwrites the other blindly.",
                badge(t, "Connected", Tone::Good),
            ))
            .child(settings_row(
                t,
                "Last sync",
                "Never synced from this device.",
                button(t, "Sync now", ButtonKind::Soft, Some(IconName::Refresh), sync_trakt),
            ))
            .child(toggle_row(
                t,
                "trakt-scrobble",
                "Scrobble while playing",
                "Report playback starts, pauses and stops to Trakt.",
                scrobble,
                |_s: &mut App| with_state(|state| state.trakt_scrobble = !state.trakt_scrobble),
            ))
            .children(result.map(|message| hint(t, &message)))
            .child(row().w_full().pt(14.0).child(button(
                t,
                "Disconnect",
                ButtonKind::Danger,
                Some(IconName::Trash),
                disconnect_trakt,
            )))
            .child(note(
                t,
                "Pulling reads watched movies, watched episodes and paused playback. Pushing uploads local watched rows Trakt has not seen.",
            ))
    } else if let Some(code) = code {
        panel(t)
            .child(head("Approve this device", "Waiting", Tone::Warn))
            .child(hint(
                t,
                "Type the code below at trakt.tv/activate while signed in to Trakt. This window checks back every five seconds and finishes on its own.",
            ))
            .child(
                row()
                    .w_full()
                    .items_center()
                    .gap(20.0)
                    .flex_wrap()
                    .pt(4.0)
                    .pb(18.0)
                    .child(code_block(t, &code))
                    .child(button(
                        t,
                        "Open trakt.tv/activate",
                        ButtonKind::Ghost,
                        Some(IconName::External),
                        |s: &mut App| s.toast(ToastTone::Info, "Opened trakt.tv/activate"),
                    )),
            )
            .child(
                row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(12.0)
                    .flex_wrap()
                    .child(
                        row()
                            .items_center()
                            .gap(8.0)
                            .child(el().size(14.0, 14.0).radius(7.0).border(2.0, t.line_strong))
                            .child(
                                text("Waiting for approval…")
                                    .font(TextStyle::new(13.0, 600.0))
                                    .color(t.muted),
                            ),
                    )
                    .child(
                        row()
                            .gap(8.0)
                            .child(button(
                                t,
                                "Cancel",
                                ButtonKind::Ghost,
                                Some(IconName::X),
                                cancel_trakt_code,
                            ))
                            .child(button(
                                t,
                                "Finish sign-in",
                                ButtonKind::Primary,
                                Some(IconName::Check),
                                finish_trakt,
                            )),
                    ),
            )
            .child(note(
                t,
                "This window stops checking after five minutes. Cancel ends it sooner, and you can request a new code any time.",
            ))
    } else {
        panel(t)
            .child(head("Trakt", "Not connected", Tone::Muted))
            .child(hint(
                t,
                "Trakt does not issue a shared API key. Create a free API app, set its redirect URI to urn:ietf:wg:oauth:2.0:oob, then paste the client id and secret here.",
            ))
            .child(
                row()
                    .w_full()
                    .gap(12.0)
                    .flex_wrap()
                    .pt(14.0)
                    .child(labelled(
                        t,
                        "Client ID",
                        field(
                            t,
                            "trakt-client-id",
                            "Client id from your Trakt API app",
                            &client_id,
                            Field::TraktClientId,
                        ),
                    ))
                    .child(labelled(
                        t,
                        "Client secret",
                        field(
                            t,
                            "trakt-client-secret",
                            "Client secret from your Trakt API app",
                            &masked(&client_secret),
                            Field::TraktClientSecret,
                        ),
                    )),
            )
            .child(
                row()
                    .w_full()
                    .pt(14.0)
                    .child(button(
                        t,
                        "Connect with a device code",
                        ButtonKind::Primary,
                        Some(IconName::Key),
                        begin_trakt_device,
                    )),
            )
            .child(note(
                t,
                "The pair is stored in the local database. Leave both fields empty to reuse the saved credentials.",
            ))
    };

    col()
        .w_full()
        .gap(16.0)
        .child(body)
        .children(note_text.map(|message| hint(t, &message)))
        .child(note(
            t,
            "Trakt is a third-party service. Duvy is not affiliated with or endorsed by Trakt.",
        ))
}

// ---------------------------------------------------------------------------
// Sync accounts
// ---------------------------------------------------------------------------

fn submit_account(s: &mut App, account: Account, sign_up: bool) {
    let name = account_name(account);
    let (email, password) = with_state(|state| {
        let account_state = state.account_mut(account);
        (
            account_state.email.trim().to_string(),
            account_state.password.clone(),
        )
    });
    if email.is_empty() || password.is_empty() {
        let message = "Enter your email and password first.".to_string();
        with_state(|state| {
            let account_state = state.account_mut(account);
            account_state.note = Some(message.clone());
            account_state.bad = true;
        });
        s.toast(ToastTone::Error, message);
        return;
    }
    with_state(|state| {
        let account_state = state.account_mut(account);
        account_state.signed_in = true;
        account_state.password.clear();
        account_state.last_sync = Some("Just now".into());
        account_state.note = Some(
            if sign_up {
                "Account created. First sync queued."
            } else {
                "Signed in. First sync queued."
            }
            .to_string(),
        );
        account_state.bad = false;
    });
    s.toast(
        ToastTone::Success,
        if sign_up {
            format!("{name} account created")
        } else {
            format!("Signed in to {name}")
        },
    );
}

fn sync_account(s: &mut App, account: Account) {
    let message = match account {
        Account::Nuvio => "Pulled 18 progress, 7 watched, 4 library rows and 3 addons; pushed 5.",
        Account::Stremio => "Pulled 3 addons, 18 progress, 7 watched and 4 library rows; pushed 5.",
    };
    with_state(|state| {
        let account_state = state.account_mut(account);
        account_state.note = Some(message.to_string());
        account_state.bad = false;
        account_state.last_sync = Some("Just now".into());
    });
    s.toast(
        ToastTone::Success,
        format!("{} synced", account_name(account)),
    );
}

fn sign_out_account(s: &mut App, account: Account) {
    with_state(|state| {
        let account_state = state.account_mut(account);
        account_state.signed_in = false;
        account_state.auto = false;
        account_state.note = None;
        account_state.bad = false;
        account_state.last_sync = None;
    });
    s.toast(
        ToastTone::Info,
        format!("Signed out of {}", account_name(account)),
    );
}

fn account_card(t: Theme, account: Account, state: &AccountState) -> El {
    let name = account_name(account);
    let slug = account_slug(account);
    let signed_in = state.signed_in;
    let hint_copy = match (account, signed_in) {
        (_, true) => "Watched flags and resume points merge newest-write-wins.",
        (Account::Nuvio, false) => {
            "Use the email and password of your Nuvio account. Everything Nuvio already knows about your watching lands here on the first sync, and anything you watch here goes back."
        }
        (Account::Stremio, false) => {
            "Use the email and password of your Stremio account. Addons, library rows and resume points land here on the first sync, and anything you watch here goes back."
        }
    };
    let mut card = panel(t)
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .gap(14.0)
                .child(panel_title(t, name))
                .child(badge(
                    t,
                    if signed_in {
                        "connected"
                    } else {
                        "not connected"
                    },
                    if signed_in { Tone::Good } else { Tone::Muted },
                )),
        )
        .child(hint(t, hint_copy));
    if signed_in {
        let profile_row = (state.profiles.len() > 1).then(|| {
            let chips = row()
                .gap(6.0)
                .flex_wrap()
                .children(state.profiles.iter().cloned().enumerate().map(|(index, label)| {
                    let active = index == state.profile;
                    let switch_label = label.clone();
                    el()
                        .key(format!("{slug}-profile-{index}"))
                        .padding(6.0)
                        .px(12.0)
                        .radius(PILL)
                        .border(1.0, if active { t.accent.alpha(0.62) } else { t.line })
                        .fill(if active { t.text.alpha(0.09) } else { rune::Color::TRANSPARENT })
                        .hover_fill(t.text.alpha(0.06))
                        .motion(motion::SNAPPY)
                        .role("button")
                        .label(format!("Switch to {switch_label} profile"))
                        .checked(active)
                        .on_press(move |s: &mut App| {
                            with_state(|state| {
                                let account_state = state.account_mut(account);
                                account_state.profile = index;
                                account_state.note = Some(format!("{switch_label} loaded. The previous profile's history was saved first."));
                            });
                            s.toast(ToastTone::Info, format!("{switch_label} profile loaded"));
                        })
                        .child(
                            text(label)
                                .font(TextStyle::new(12.0, 600.0))
                                .color(if active { t.text } else { t.muted }),
                        )
                }));
            settings_row(
                t,
                "Profile",
                "Each profile keeps its own history. Switching saves this profile first, then loads the selected one.",
                chips,
            )
        });
        card = card
            .child(settings_row(
                t,
                &state.email,
                state.last_sync.as_deref().unwrap_or("Never synced from this desktop."),
                badge(t, "connected", Tone::Good),
            ))
            .children(profile_row)
            .child(toggle_row(
                t,
                &format!("{slug}-auto"),
                "Sync automatically",
                "Pull on launch and every few minutes while the app is open.",
                state.auto,
                move |_s: &mut App| {
                    with_state(|state| {
                        let account_state = state.account_mut(account);
                        account_state.auto = !account_state.auto;
                    })
                },
            ))
            .child(
                row()
                    .w_full()
                    .gap(10.0)
                    .pt(14.0)
                    .child(button(
                        t,
                        "Sync now",
                        ButtonKind::Soft,
                        Some(IconName::Refresh),
                        move |s: &mut App| sync_account(s, account),
                    ))
                    .child(button(
                        t,
                        "Sign out",
                        ButtonKind::Danger,
                        Some(IconName::Trash),
                        move |s: &mut App| sign_out_account(s, account),
                    )),
            )
            .child(note(
                t,
                "Merges are newest-write-wins on both sides. Watched flags and resume points are uploaded after every pull, so deleting and re-installing this app is safe.",
            ));
    } else {
        card = card
            .child(
                row()
                    .w_full()
                    .gap(12.0)
                    .flex_wrap()
                    .pt(14.0)
                    .child(labelled(
                        t,
                        "Email",
                        field(
                            t,
                            &format!("{slug}-email"),
                            "you@example.com",
                            &state.email,
                            Field::AccountEmail(account),
                        ),
                    ))
                    .child(labelled(
                        t,
                        "Password",
                        field(
                            t,
                            &format!("{slug}-password"),
                            "Never stored on this machine",
                            &masked(&state.password),
                            Field::AccountPassword(account),
                        ),
                    )),
            )
            .child(
                row()
                    .w_full()
                    .items_center()
                    .gap(10.0)
                    .pt(14.0)
                    .child(button(
                        t,
                        "Sign in",
                        ButtonKind::Primary,
                        Some(IconName::Key),
                        move |s: &mut App| submit_account(s, account, false),
                    ))
                    .children((account == Account::Nuvio).then(|| {
                        link(t, "Create an account", move |s: &mut App| {
                            submit_account(s, account, true)
                        })
                    })),
            )
            .child(note(
                t,
                match account {
                    Account::Nuvio => "The session token is kept in the local database; the password is only sent once to the Nuvio auth endpoint.",
                    Account::Stremio => "The password is sent once to Stremio's own API; only the session key is kept locally. Addons are matched by manifest URL, so the same addon is never stored twice.",
                },
            ));
    }
    card.children(state.note.as_deref().map(|message| {
        if state.bad {
            form_error(t, message)
        } else {
            hint(t, message)
        }
    }))
}

fn sync(s: &App) -> El {
    let t = s.theme;
    let (nuvio, stremio) = with_state(|state| {
        (
            state.account(Account::Nuvio).clone(),
            state.account(Account::Stremio).clone(),
        )
    });
    col().w_full().gap(16.0)
        .child(account_card(t, Account::Nuvio, &nuvio))
        .child(account_card(t, Account::Stremio, &stremio))
        .child(note(t, "Merges are newest-write-wins on both sides. The session token is kept in the local database; passwords are never stored."))
}

// ---------------------------------------------------------------------------
// Updates
// ---------------------------------------------------------------------------

fn check_update(s: &mut App) {
    with_state(|state| state.update_note = Some("You are on the newest release.".to_string()));
    s.toast(ToastTone::Info, "No update available");
}

fn updates(s: &App) -> El {
    let t = s.theme;
    let (auto, note_text, show_notes) = with_state(|state| {
        (
            state.auto_update,
            state.update_note.clone(),
            state.show_notes,
        )
    });
    col().w_full().gap(16.0)
        .child(
            panel(t)
                .child(
                    row().w_full().items_center().justify_between().gap(14.0)
                        .child(panel_title(t, "Updates"))
                        .child(badge(t, if auto { "Automatic" } else { "Manual" }, if auto { Tone::Good } else { Tone::Warn })),
                )
                .child(value_row(t, "Version", env!("CARGO_PKG_VERSION")))
                .child(toggle_row(
                    t,
                    "auto-update",
                    "Automatic checks",
                    "Look for a new release on launch, then every 5 minutes.",
                    auto,
                    |_s: &mut App| with_state(|state| state.auto_update = !state.auto_update),
                ))
                .child(settings_row(
                    t,
                    "Check for updates",
                    note_text.as_deref().unwrap_or("Every download is checked against the app's signing key before it runs."),
                    button(t, "Check now", ButtonKind::Soft, Some(IconName::Refresh), check_update),
                ))
                .children(show_notes.then(|| {
                    col().w_full().gap(5.0).padding(13.0).px(14.0).radius(10.0)
                        .fill(t.bg_2).border(1.0, t.text.alpha(0.06))
                        .child(text("What changed in 0.1.17").font(TextStyle::new(12.0, 650.0)).color(t.muted))
                        .child(
                            text("Settings integrations are wired: addons, debrid, media servers, Trakt and sync respond to every control.")
                                .font(TextStyle::new(11.5, 400.0)).color(t.muted).w_full().wrap(),
                        )
                        .child(
                            text("The native rewrite replaces the Tauri webview with Rune.")
                                .font(TextStyle::new(11.5, 400.0)).color(t.muted).w_full().wrap(),
                        )
                }))
                .child(
                    row().w_full().justify_end().pt(10.0)
                        .child(button(
                            t,
                            if show_notes { "Hide release notes" } else { "Show release notes" },
                            ButtonKind::Text,
                            Some(IconName::Download),
                            |_s: &mut App| with_state(|state| state.show_notes = !state.show_notes),
                        )),
                ),
        )
        .child(note(t, "This is a native build. Releases are downloaded from the project's release page and installed by your platform."))
}

// ---------------------------------------------------------------------------
// Section dispatch
// ---------------------------------------------------------------------------

pub fn view(s: &App, _cx: &mut Cx<App>, section: SettingsSection) -> El {
    match section {
        SettingsSection::Addons => addons(s),
        SettingsSection::Debrid => debrid(s),
        SettingsSection::Servers => servers(s),
        SettingsSection::Trakt => trakt(s),
        SettingsSection::Sync => sync(s),
        SettingsSection::Updates => updates(s),
        _ => col().w_full(),
    }
}
