//! Window state: route, theme, toasts and one state struct per view.

use duvy_core::{CoreEvent, CoreOptions, DuvyCore};
use rune::{AppHandle, KeyEvent, Tx, Waker};
use tokio::sync::broadcast::error::TryRecvError;

use crate::route::Route;
use crate::theme::{Accent, Theme};
use crate::views;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum ToastTone {
    #[default]
    Info,
    Success,
    Error,
}

pub struct Toast {
    pub id: u64,
    pub tone: ToastTone,
    pub text: String,
    pub detail: Option<String>,
}

/// A modal yes/no question, the native dialog's replacement.
pub struct Confirm {
    pub title: String,
    pub body: String,
    pub accept: String,
    pub danger: bool,
}

pub struct App {
    pub handle: Option<AppHandle<App>>,
    pub core: Option<DuvyCore>,
    pub events: Option<tokio::sync::broadcast::Receiver<CoreEvent>>,
    pub waker: Option<Waker>,
    pub boot_error: Option<String>,
    pub route: Route,
    pub back: Vec<Route>,
    pub theme: Theme,
    pub accent: Accent,
    pub booting: bool,
    pub onboarded: bool,
    pub toasts: Vec<Toast>,
    pub confirm: Option<Confirm>,
    pub menu: Option<(f32, f32)>,
    next_toast: u64,
    pub home: views::home::HomeState,
    pub search: views::search::SearchState,
    pub details: views::details::DetailsState,
    pub person: views::person::PersonState,
    pub library: views::library::LibraryState,
    pub watched: views::watched::WatchedState,
    pub settings: views::settings::SettingsState,
    pub onboarding: views::onboarding::OnboardingState,
    pub player: views::player::PlayerState,
}

impl App {
    pub fn new(handle: AppHandle<App>) -> App {
        let mut app = App {
            handle: Some(handle),
            ..App::base()
        };
        match DuvyCore::open(CoreOptions::new(data_dir(), env!("CARGO_PKG_VERSION"))) {
            Ok(core) => {
                let settings = core.settings_cached();
                app.set_accent(Accent::from_name(&settings.accent));
                app.onboarded = settings.onboarded;
                app.events = Some(core.subscribe());
                app.core = Some(core);
            }
            Err(error) => app.boot_error = Some(error.to_string()),
        }
        app
    }

    /// Only for `AppSpec::new`; `App::new` replaces it before any view runs.
    pub fn placeholder() -> App {
        App::base()
    }

    fn base() -> App {
        App {
            handle: None,
            core: None,
            events: None,
            waker: None,
            boot_error: None,
            route: Route::Home,
            back: Vec::new(),
            theme: Theme::get().clone(),
            accent: Accent::Mono,
            booting: false,
            onboarded: true,
            toasts: Vec::new(),
            confirm: None,
            menu: None,
            next_toast: 1,
            home: Default::default(),
            search: Default::default(),
            details: Default::default(),
            person: Default::default(),
            library: Default::default(),
            watched: Default::default(),
            settings: Default::default(),
            onboarding: Default::default(),
            player: Default::default(),
        }
    }

    pub fn navigate(&mut self, route: Route) {
        if self.route == route {
            return;
        }
        self.back.push(self.route.clone());
        self.route = route;
    }

    pub fn go_back(&mut self) {
        if let Some(previous) = self.back.pop() {
            self.route = previous;
        }
    }

    pub fn toast(&mut self, tone: ToastTone, text: impl Into<String>) {
        let id = self.next_toast;
        self.next_toast += 1;
        self.toasts.push(Toast {
            id,
            tone,
            text: text.into(),
            detail: None,
        });
    }

    pub fn dismiss_toast(&mut self, id: u64) {
        self.toasts.retain(|toast| toast.id != id);
    }

    pub fn set_accent(&mut self, accent: Accent) {
        self.accent = accent;
        self.theme = Theme::new(accent);
    }

    /// Background threads wake the UI through this waker.
    pub fn setup(&mut self, waker: Waker) {
        self.waker = Some(waker.clone());
        views::player::setup(self, waker.clone());
        crate::components::art::init(waker.clone());
        if let Some(core) = &self.core {
            core.events().set_waker(waker);
        }
    }

    /// Runs before every frame: drains background results into state.
    pub fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        let mut changed = views::player::poll(self, now, tx);
        changed |= crate::components::art::poll(self.core.as_ref(), tx);
        changed |= views::home::poll(self, tx);
        changed |= views::search::poll(self, tx);
        changed |= views::details::poll(self, tx);
        changed |= views::person::poll(self, tx);
        changed |= views::library::poll(self, tx);
        changed |= views::watched::poll(self, tx);
        changed |= views::settings::poll(self, tx);
        changed |= views::onboarding::poll(self, tx);
        if let Some(mut receiver) = self.events.take() {
            let mut closed = false;
            loop {
                match receiver.try_recv() {
                    Ok(event) => {
                        self.apply(event, tx);
                        changed = true;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Lagged(_)) => changed = true,
                    Err(TryRecvError::Closed) => {
                        closed = true;
                        break;
                    }
                }
            }
            if !closed {
                self.events = Some(receiver);
            }
        }
        changed
    }

    fn apply(&mut self, event: CoreEvent, tx: &mut Tx) {
        match event {
            CoreEvent::Error(message) => self.toast(ToastTone::Error, message),
            CoreEvent::PlayerClosed { .. } => {
                if self.route == Route::Player {
                    self.player.close();
                    self.go_back();
                }
            }
            CoreEvent::PlayerEnded { .. } => {}
            _ => {}
        }
        let _ = tx;
    }

    pub fn on_key(&mut self, key: &KeyEvent, tx: &mut Tx) -> bool {
        views::player::on_key(self, key, tx)
    }
}

/// The per-user data directory the desktop app uses. Debug builds keep
/// their database apart from a real install, as the Tauri app did.
pub fn data_dir() -> std::path::PathBuf {
    let id = if cfg!(debug_assertions) {
        "app.duvy.desktop.dev"
    } else {
        "app.duvy.desktop"
    };
    std::env::var_os("APPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join(id)
}
