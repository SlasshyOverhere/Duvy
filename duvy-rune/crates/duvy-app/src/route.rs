//! Navigation routes, mirroring the original store.tsx Route union.

/// A screen the shell can show.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Route {
    #[default]
    Home,
    Search {
        query: String,
    },
    Library,
    Watched,
    Settings {
        section: SettingsSection,
    },
    Details {
        id: String,
        kind: String,
        preview: Option<Preview>,
    },
    Person {
        id: String,
    },
    Player,
}

/// A card's cached paint, so a details page opens instantly from the feed.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Preview {
    pub name: Option<String>,
    pub poster: Option<String>,
    pub background: Option<String>,
    pub description: Option<String>,
    pub year: Option<String>,
}

/// Settings groups, matching the original grouped navigation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SettingsSection {
    #[default]
    General,
    Appearance,
    Playback,
    Addons,
    Debrid,
    Servers,
    Trakt,
    Sync,
    Updates,
    Privacy,
    About,
}

impl SettingsSection {
    pub fn label(self) -> &'static str {
        match self {
            SettingsSection::General => "General",
            SettingsSection::Appearance => "Appearance",
            SettingsSection::Playback => "Playback",
            SettingsSection::Addons => "Addons",
            SettingsSection::Debrid => "Debrid",
            SettingsSection::Servers => "Media servers",
            SettingsSection::Trakt => "Trakt",
            SettingsSection::Sync => "Sync",
            SettingsSection::Updates => "Updates",
            SettingsSection::Privacy => "Privacy",
            SettingsSection::About => "About",
        }
    }

    pub const ALL: [SettingsSection; 11] = [
        SettingsSection::General,
        SettingsSection::Appearance,
        SettingsSection::Playback,
        SettingsSection::Addons,
        SettingsSection::Debrid,
        SettingsSection::Servers,
        SettingsSection::Trakt,
        SettingsSection::Sync,
        SettingsSection::Updates,
        SettingsSection::Privacy,
        SettingsSection::About,
    ];
}
