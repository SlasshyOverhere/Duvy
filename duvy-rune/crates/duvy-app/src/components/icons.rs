//! The Duvy icon set, ported from the original `ui.tsx` SVG paths.
//!
//! Each icon is a 24-unit SVG drawn in its element's colour. Filled details keep
//! the original `fill="currentColor"`; everything else strokes at 1.8, the 18px look.

use rune::text::Icon;
use rune::{El, icon as rune_icon};

pub static ICON_REPLAY10: Icon = Icon::svg(
    "replay10",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="M4.6 12a7.4 7.4 0 1 0 2.3-5.3" />
      <path d="M4 4.4v3.8h3.8" />
      <path d="M10.3 12.1 11.4 11.1v4.4" stroke-width="1.3" />
      <path d="M14.6 10.9a1.7 2.3 0 1 1 0 4.6 1.7 2.3 0 1 1 0-4.6Z" stroke-width="1.3" />
    </svg>"#,
);

pub static ICON_SPEED: Icon = Icon::svg(
    "speed",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="M4.2 17.5a8.4 8.4 0 1 1 15.6 0" />
      <path d="m12 13.6 4.1-4.2" />
      <circle cx="12" cy="14.4" r="1.6" fill="currentColor" stroke="none" />
    </svg>"#,
);

pub static ICON_NEXT: Icon = Icon::svg(
    "next",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="M6.5 5.6 15 12l-8.5 6.4z" />
      <path d="M18.6 5.4v13.2" />
    </svg>"#,
);

pub static ICON_LANGUAGES: Icon = Icon::svg(
    "languages",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="m5 8 6 6" />
      <path d="m4 14 6-6-2-3" />
      <path d="M2 5h12" />
      <path d="M7 2h1" />
      <path d="m22 22-5-10-5 10" />
      <path d="M14 18h6" />
    </svg>"#,
);

pub static ICON_ASPECT: Icon = Icon::svg(
    "aspect",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <rect x="3.2" y="5.2" width="17.6" height="13.6" rx="2.2" />
      <path d="M6.4 8.4h11.2M6.4 15.6h11.2" />
    </svg>"#,
);

pub static ICON_MORE: Icon = Icon::svg(
    "more",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <circle cx="5.6" cy="12" r="1.5" fill="currentColor" stroke="none" />
      <circle cx="12" cy="12" r="1.5" fill="currentColor" stroke="none" />
      <circle cx="18.4" cy="12" r="1.5" fill="currentColor" stroke="none" />
    </svg>"#,
);

pub static ICON_EXPAND: Icon = Icon::svg(
    "expand",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="M8 3H5a2 2 0 0 0-2 2v3" />
      <path d="M21 8V5a2 2 0 0 0-2-2h-3" />
      <path d="M3 16v3a2 2 0 0 0 2 2h3" />
      <path d="M16 21h3a2 2 0 0 0 2-2v-3" />
    </svg>"#,
);

pub static ICON_COMPRESS: Icon = Icon::svg(
    "compress",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="M8 3v3a2 2 0 0 1-2 2H3" />
      <path d="M21 8h-3a2 2 0 0 1-2-2V3" />
      <path d="M3 16h3a2 2 0 0 1 2 2v3" />
      <path d="M16 21v-3a2 2 0 0 1 2-2h3" />
    </svg>"#,
);

pub static ICON_HOME: Icon = Icon::svg(
    "home",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="M3.5 10.5 12 3.5l8.5 7" />
      <path d="M5.5 9.5v10a1 1 0 0 0 1 1h11a1 1 0 0 0 1-1v-10" />
      <path d="M9.5 20.5v-6h5v6" />
    </svg>"#,
);

pub static ICON_SEARCH: Icon = Icon::svg(
    "search",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <circle cx="10.8" cy="10.8" r="6.3" />
      <path d="m15.5 15.5 4 4" />
    </svg>"#,
);

pub static ICON_LIBRARY: Icon = Icon::svg(
    "library",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="M4 5.5A1.5 1.5 0 0 1 5.5 4H8a1 1 0 0 1 1 1v14a1 1 0 0 1-1 1H5.5A1.5 1.5 0 0 1 4 18.5v-13Z" />
      <path d="M11 5h3.5A1.5 1.5 0 0 1 16 6.5v11a1.5 1.5 0 0 1-1.5 1.5H11" />
      <path d="m18 6 2 .6a1 1 0 0 1 .7 1.2l-3 10.6" />
    </svg>"#,
);

pub static ICON_PUZZLE: Icon = Icon::svg(
    "puzzle",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="M9 4.5h2.2a1.3 1.3 0 0 1 1.3 1.3v.9a1.6 1.6 0 0 0 3.2 0v-.9a1.3 1.3 0 0 1 1.3-1.3H19a1 1 0 0 1 1 1v3.2a1.3 1.3 0 0 1-1.3 1.3h-.9a1.6 1.6 0 0 0 0 3.2h.9A1.3 1.3 0 0 1 20 14.5V19a1 1 0 0 1-1 1h-4.4a1.3 1.3 0 0 1-1.3-1.3v-.9a1.6 1.6 0 0 0-3.2 0v.9A1.3 1.3 0 0 1 8.8 20H4.5a1 1 0 0 1-1-1v-4.4a1.3 1.3 0 0 1 1.3-1.3h.9a1.6 1.6 0 0 0 0-3.2h-.9A1.3 1.3 0 0 1 3.5 8.8V5.5a1 1 0 0 1 1-1H9Z" />
    </svg>"#,
);

pub static ICON_SETTINGS: Icon = Icon::svg(
    "settings",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <circle cx="12" cy="12" r="3.1" />
      <path d="M19.4 13.5a7.8 7.8 0 0 0 0-3l1.4-1.1-1.7-3-1.7.7a7.6 7.6 0 0 0-2.6-1.5L14.4 3h-3.4l-.4 2.6a7.6 7.6 0 0 0-2.6 1.5l-1.7-.7-1.7 3 1.4 1.1a7.8 7.8 0 0 0 0 3L4.6 14.6l1.7 3 1.7-.7a7.6 7.6 0 0 0 2.6 1.5l.4 2.6h3.4l.4-2.6a7.6 7.6 0 0 0 2.6-1.5l1.7.7 1.7-3-1.4-1.1Z" />
    </svg>"#,
);

pub static ICON_PLAY: Icon = Icon::svg(
    "play",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="M8.5 5.2v13.6l11-6.8-11-6.8Z" fill="currentColor" stroke="none" />
    </svg>"#,
);

pub static ICON_PAUSE: Icon = Icon::svg(
    "pause",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <rect x="7" y="5" width="3.4" height="14" rx="1" fill="currentColor" stroke="none" />
      <rect x="13.6" y="5" width="3.4" height="14" rx="1" fill="currentColor" stroke="none" />
    </svg>"#,
);

pub static ICON_PLUS: Icon = Icon::svg(
    "plus",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="M12 5v14M5 12h14" />
    </svg>"#,
);

pub static ICON_CHECK: Icon = Icon::svg(
    "check",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="m5 12.5 4.5 4.5L19 7" />
    </svg>"#,
);

pub static ICON_X: Icon = Icon::svg(
    "x",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="m6 6 12 12M18 6 6 18" />
    </svg>"#,
);

pub static ICON_BACK: Icon = Icon::svg(
    "back",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="M15.5 5 8 12l7.5 7" />
    </svg>"#,
);

pub static ICON_FORWARD: Icon = Icon::svg(
    "forward",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="M8.5 5 16 12l-7.5 7" />
    </svg>"#,
);

pub static ICON_VOLUME: Icon = Icon::svg(
    "volume",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5" />
      <path d="M15.54 8.46a5 5 0 0 1 0 7.07" />
      <path d="M19.07 4.93a10 10 0 0 1 0 14.14" />
    </svg>"#,
);

pub static ICON_MUTE: Icon = Icon::svg(
    "mute",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5" />
      <path d="m22 9-6 6M16 9l6 6" />
    </svg>"#,
);

pub static ICON_SUBTITLE: Icon = Icon::svg(
    "subtitle",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <rect x="3" y="5.5" width="18" height="13" rx="2.5" />
      <path d="M7 12h4M13 12h4M7 15.5h6M15 15.5h2" />
    </svg>"#,
);

pub static ICON_EXTERNAL: Icon = Icon::svg(
    "external",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="M13 5h6v6" />
      <path d="M19 5l-8 8" />
      <path d="M18 14v4.5a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 4 18.5v-11A1.5 1.5 0 0 1 5.5 6H10" />
    </svg>"#,
);

pub static ICON_ARROW_UP_RIGHT: Icon = Icon::svg(
    "arrowUpRight",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="M7 17 17 7M9 7h8v8" />
    </svg>"#,
);

pub static ICON_TRASH: Icon = Icon::svg(
    "trash",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="M4.5 7h15M9 7V4.5h6V7" />
      <path d="M6.5 7l.8 12a1.5 1.5 0 0 0 1.5 1.4h6.4a1.5 1.5 0 0 0 1.5-1.4L17.5 7" />
      <path d="M10.5 11v5.5M13.5 11v5.5" />
    </svg>"#,
);

pub static ICON_REFRESH: Icon = Icon::svg(
    "refresh",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="M20 12a8 8 0 1 1-2.4-5.7" />
      <path d="M20 4v5h-5" />
    </svg>"#,
);

pub static ICON_SLIDERS: Icon = Icon::svg(
    "sliders",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="M4 7h9M17 7h3M4 12h3M11 12h9M4 17h11M19 17h1" />
      <circle cx="15" cy="7" r="2" />
      <circle cx="9" cy="12" r="2" />
      <circle cx="17" cy="17" r="2" />
    </svg>"#,
);

pub static ICON_FILM: Icon = Icon::svg(
    "film",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <rect x="3" y="4.5" width="18" height="15" rx="2" />
      <path d="M7.5 4.5v15M16.5 4.5v15M3 12h18M3 8.2h4.5M3 15.8h4.5M16.5 8.2H21M16.5 15.8H21" />
    </svg>"#,
);

pub static ICON_TV: Icon = Icon::svg(
    "tv",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <rect x="3" y="6.5" width="18" height="12" rx="2" />
      <path d="m8 3.5 4 3 4-3" />
    </svg>"#,
);

pub static ICON_CHEVRON: Icon = Icon::svg(
    "chevron",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="m9 6 6 6-6 6" />
    </svg>"#,
);

pub static ICON_STAR: Icon = Icon::svg(
    "star",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="M12 3.6l2.5 5.1 5.6.8-4 3.9.9 5.6-5-2.6-5 2.6.9-5.6-4-3.9 5.6-.8Z" fill="currentColor" stroke="none" />
    </svg>"#,
);

pub static ICON_CALENDAR: Icon = Icon::svg(
    "calendar",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <rect x="3.5" y="5" width="17" height="15" rx="2" />
      <path d="M8 3v4M16 3v4M3.5 10h17" />
    </svg>"#,
);

pub static ICON_CLOCK: Icon = Icon::svg(
    "clock",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <circle cx="12" cy="12" r="8.5" />
      <path d="M12 7.5V12l3 1.8" />
    </svg>"#,
);

pub static ICON_TAG: Icon = Icon::svg(
    "tag",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="M12.6 3.4a2 2 0 0 0-1.4-.6H4.4a1.6 1.6 0 0 0-1.6 1.6v6.8a2 2 0 0 0 .6 1.4l7.6 7.6a2 2 0 0 0 2.8 0l6-6a2 2 0 0 0 0-2.8Z" />
      <circle cx="8" cy="8" r="1.2" fill="currentColor" stroke="none" />
    </svg>"#,
);

pub static ICON_STOP: Icon = Icon::svg(
    "stop",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <rect x="7" y="7" width="10" height="10" rx="2" fill="currentColor" stroke="none" />
    </svg>"#,
);

pub static ICON_MONITOR: Icon = Icon::svg(
    "monitor",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <rect x="3" y="4.5" width="18" height="12.5" rx="2" />
      <path d="M9 20.5h6M12 17v3.5" />
    </svg>"#,
);

pub static ICON_KEY: Icon = Icon::svg(
    "key",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <circle cx="8" cy="12" r="3.5" />
      <path d="M11.5 12H21M17 12v3M20 12v2.5" />
    </svg>"#,
);

pub static ICON_INFO: Icon = Icon::svg(
    "info",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <circle cx="12" cy="12" r="8.5" />
      <path d="M12 11v5.5M12 7.8v.4" />
    </svg>"#,
);

pub static ICON_ALERT: Icon = Icon::svg(
    "alert",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="M12 4.2 21 19.4H3L12 4.2Z" />
      <path d="M12 9.8v4.2M12 16.9v.3" />
    </svg>"#,
);

pub static ICON_DOWNLOAD: Icon = Icon::svg(
    "download",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="M12 4v11M7.5 11l4.5 4.5L16.5 11" />
      <path d="M4.5 19.5h15" />
    </svg>"#,
);

pub static ICON_CHAPTERS: Icon = Icon::svg(
    "chapters",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="M9 6.5h11M9 12h11M9 17.5h11" />
      <circle cx="4.6" cy="6.5" r="1.2" fill="currentColor" stroke="none" />
      <circle cx="4.6" cy="12" r="1.2" fill="currentColor" stroke="none" />
      <circle cx="4.6" cy="17.5" r="1.2" fill="currentColor" stroke="none" />
    </svg>"#,
);

pub static ICON_SOURCES: Icon = Icon::svg(
    "sources",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="M12 3.5 20.5 8 12 12.5 3.5 8 12 3.5Z" />
      <path d="m3.5 12.4 8.5 4.5 8.5-4.5" />
      <path d="m3.5 16.7 8.5 4.5 8.5-4.5" />
    </svg>"#,
);

pub static ICON_EPISODES: Icon = Icon::svg(
    "episodes",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <rect x="3" y="8" width="18" height="12" rx="2" />
      <path d="M6.5 4.5h11M5.5 6.2h13" />
    </svg>"#,
);

pub static ICON_LOCK: Icon = Icon::svg(
    "lock",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <rect x="4.8" y="10.5" width="14.4" height="9.5" rx="2.2" />
      <path d="M8.4 10.5V8a3.6 3.6 0 0 1 7.2 0v2.5" />
    </svg>"#,
);

pub static ICON_MINUS: Icon = Icon::svg(
    "minus",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="M5 12h14" />
    </svg>"#,
);

pub static ICON_CLOUD: Icon = Icon::svg(
    "cloud",
    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
      <path d="M18 10h-1.26A8 8 0 1 0 9 20h9a5 5 0 0 0 0-10Z" />
    </svg>"#,
);

/// Every icon in the original set.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IconName {
    Home,
    Search,
    Library,
    Puzzle,
    Settings,
    Play,
    Pause,
    Plus,
    Check,
    X,
    Back,
    Forward,
    Volume,
    Mute,
    Subtitle,
    External,
    Trash,
    Refresh,
    Sliders,
    Film,
    Tv,
    Chevron,
    Monitor,
    Stop,
    Key,
    Info,
    Alert,
    Download,
    Expand,
    Compress,
    Replay10,
    Speed,
    Languages,
    Aspect,
    More,
    Next,
    Chapters,
    Sources,
    Episodes,
    Lock,
    Cloud,
    Star,
    Calendar,
    Clock,
    Tag,
    Minus,
    ArrowUpRight,
}

impl IconName {
    /// The icon's accessible name.
    pub fn label(self) -> &'static str {
        match self {
            IconName::Home => "Home",
            IconName::Search => "Search",
            IconName::Library => "Library",
            IconName::Puzzle => "Extensions",
            IconName::Settings => "Settings",
            IconName::Play => "Play",
            IconName::Pause => "Pause",
            IconName::Plus => "Add",
            IconName::Check => "Done",
            IconName::X => "Close",
            IconName::Back => "Back",
            IconName::Forward => "Forward",
            IconName::Volume => "Volume",
            IconName::Mute => "Mute",
            IconName::Subtitle => "Subtitles",
            IconName::External => "Open externally",
            IconName::Trash => "Delete",
            IconName::Refresh => "Refresh",
            IconName::Sliders => "Filters",
            IconName::Film => "Movies",
            IconName::Tv => "TV",
            IconName::Chevron => "Chevron",
            IconName::Monitor => "Display",
            IconName::Stop => "Stop",
            IconName::Key => "API key",
            IconName::Info => "Info",
            IconName::Alert => "Warning",
            IconName::Download => "Download",
            IconName::Expand => "Expand",
            IconName::Compress => "Collapse",
            IconName::Replay10 => "Replay 10 seconds",
            IconName::Speed => "Playback speed",
            IconName::Languages => "Languages",
            IconName::Aspect => "Aspect ratio",
            IconName::More => "More",
            IconName::Next => "Next",
            IconName::Chapters => "Chapters",
            IconName::Sources => "Sources",
            IconName::Episodes => "Episodes",
            IconName::Lock => "Locked",
            IconName::Cloud => "Cloud",
            IconName::Star => "Favorite",
            IconName::Calendar => "Calendar",
            IconName::Clock => "Clock",
            IconName::Tag => "Tag",
            IconName::Minus => "Remove",
            IconName::ArrowUpRight => "Open link",
        }
    }
}

/// Draws `name` at `size` points square, in the element's colour.
pub fn icon(name: IconName, size: f32) -> El {
    rune_icon(
        match name {
            IconName::Home => &ICON_HOME,
            IconName::Search => &ICON_SEARCH,
            IconName::Library => &ICON_LIBRARY,
            IconName::Puzzle => &ICON_PUZZLE,
            IconName::Settings => &ICON_SETTINGS,
            IconName::Play => &ICON_PLAY,
            IconName::Pause => &ICON_PAUSE,
            IconName::Plus => &ICON_PLUS,
            IconName::Check => &ICON_CHECK,
            IconName::X => &ICON_X,
            IconName::Back => &ICON_BACK,
            IconName::Forward => &ICON_FORWARD,
            IconName::Volume => &ICON_VOLUME,
            IconName::Mute => &ICON_MUTE,
            IconName::Subtitle => &ICON_SUBTITLE,
            IconName::External => &ICON_EXTERNAL,
            IconName::Trash => &ICON_TRASH,
            IconName::Refresh => &ICON_REFRESH,
            IconName::Sliders => &ICON_SLIDERS,
            IconName::Film => &ICON_FILM,
            IconName::Tv => &ICON_TV,
            IconName::Chevron => &ICON_CHEVRON,
            IconName::Monitor => &ICON_MONITOR,
            IconName::Stop => &ICON_STOP,
            IconName::Key => &ICON_KEY,
            IconName::Info => &ICON_INFO,
            IconName::Alert => &ICON_ALERT,
            IconName::Download => &ICON_DOWNLOAD,
            IconName::Expand => &ICON_EXPAND,
            IconName::Compress => &ICON_COMPRESS,
            IconName::Replay10 => &ICON_REPLAY10,
            IconName::Speed => &ICON_SPEED,
            IconName::Languages => &ICON_LANGUAGES,
            IconName::Aspect => &ICON_ASPECT,
            IconName::More => &ICON_MORE,
            IconName::Next => &ICON_NEXT,
            IconName::Chapters => &ICON_CHAPTERS,
            IconName::Sources => &ICON_SOURCES,
            IconName::Episodes => &ICON_EPISODES,
            IconName::Lock => &ICON_LOCK,
            IconName::Cloud => &ICON_CLOUD,
            IconName::Star => &ICON_STAR,
            IconName::Calendar => &ICON_CALENDAR,
            IconName::Clock => &ICON_CLOCK,
            IconName::Tag => &ICON_TAG,
            IconName::Minus => &ICON_MINUS,
            IconName::ArrowUpRight => &ICON_ARROW_UP_RIGHT,
        },
        size,
    )
}

static LOGO_MARK: Icon = Icon::svg(
    "logo",
    r#"<svg viewBox="0 0 100 100">
      <path fill="currentColor" fill-rule="evenodd" d="M23.65 14H44.35A36 36 0 0 1 44.35 86H23.65Z M39.5 28L67 50L39.5 72Z" />
    </svg>"#,
);

/// The Duvy mark on its own, one filled path on a 100-unit grid. Tint it with `.color()`.
pub fn logo_mark(size: f32) -> El {
    rune_icon(&LOGO_MARK, size)
}
